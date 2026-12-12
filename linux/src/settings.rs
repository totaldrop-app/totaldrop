// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Settings kept in `~/.config/totaldrop/settings.toml`.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// What the person changed. Unset means the default.
#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Settings {
    /// Rendezvous server, a `wss://` URL.
    pub server: Option<String>,
    /// Privacy mode: transfers go through the relay only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub privacy_mode: bool,
}

/// Maximum size of `settings.toml` read into memory (#770).
const SETTINGS_FILE_MAX: u64 = 64 * 1024;

fn path() -> Option<PathBuf> {
    crate::theme::host::app_config_dir().map(|d| d.join("totaldrop/settings.toml"))
}

impl Settings {
    /// Read the settings, or the defaults.
    pub fn load() -> Self {
        path().and_then(|p| Self::load_from(&p)).unwrap_or_default()
    }

    fn load_from(p: &Path) -> Option<Self> {
        let text = crate::theme::read_bounded(p, SETTINGS_FILE_MAX)?;
        toml::from_str(&text).ok()
    }

    /// Write the settings; failures leave the old file. True if written.
    pub fn save(&self) -> bool {
        let Some(p) = path() else { return false };
        self.save_to(&p)
    }

    fn save_to(&self, p: &Path) -> bool {
        let Ok(text) = toml::to_string(self) else {
            return false;
        };
        let Some(dir) = p.parent() else {
            return false;
        };
        if std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .is_err()
        {
            return false;
        }
        let pid = std::process::id();
        for _ in 0..16 {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp = dir.join(format!(".settings.toml.tmp.{pid}.{seq}"));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)
            {
                Ok(mut file) => {
                    let ok = file.write_all(text.as_bytes()).is_ok()
                        && file.sync_all().is_ok()
                        && std::fs::rename(&tmp, p).is_ok();
                    if !ok {
                        let _ = std::fs::remove_file(&tmp);
                    }
                    return ok;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return false,
            }
        }
        false
    }

    /// A server URL the app accepts: strictly `wss://` with a valid host,
    /// optional port/path, and no userinfo, query, fragment, whitespace, or
    /// control characters (also verified by `totaldrop_core::relay::check_url`; #770).
    pub fn valid_server(url: &str) -> bool {
        let Some(rest) = url.strip_prefix("wss://") else {
            return false;
        };
        if rest.is_empty()
            || url.len() > 2048
            || url
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '?' | '#'))
            || totaldrop_core::relay::check_url(url).is_err()
        {
            return false;
        }
        let (authority, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        if authority.is_empty() || authority.contains('@') || path.contains('\\') {
            return false;
        }
        let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
            let Some(close) = after_open.find(']') else {
                return false;
            };
            let ipv6 = &after_open[..close];
            if ipv6.parse::<std::net::Ipv6Addr>().is_err() {
                return false;
            }
            let tail = &after_open[close + 1..];
            if tail.is_empty() {
                (ipv6, None)
            } else if let Some(p) = tail.strip_prefix(':') {
                (ipv6, Some(p))
            } else {
                return false;
            }
        } else if let Some((h, p)) = authority.rsplit_once(':') {
            (h, Some(p))
        } else {
            (authority, None)
        };
        if let Some(p) = port {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            if p.parse::<u16>().ok().filter(|&n| n > 0).is_none() {
                return false;
            }
        }
        if authority.starts_with('[') {
            return true;
        }
        if host.is_empty()
            || host.starts_with('.')
            || host.ends_with('.')
            || host.contains("..")
            || host.contains(':')
        {
            return false;
        }
        host.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn validates_servers() {
        assert!(Settings::valid_server("wss://rendezvous.totaldrop.app"));
        assert!(Settings::valid_server(
            "wss://rendezvous.totaldrop.app:8443/v0"
        ));
        assert!(Settings::valid_server("wss://[2001:db8::1]:443"));
        assert!(!Settings::valid_server("ws://insecure.example"));
        assert!(!Settings::valid_server("wss://"));
        assert!(!Settings::valid_server(
            "wss://user:pass@rendezvous.totaldrop.app"
        ));
        assert!(!Settings::valid_server(
            "wss://rendezvous.totaldrop.app?x=1"
        ));
        assert!(!Settings::valid_server(
            "wss://rendezvous.totaldrop.app#frag"
        ));
        assert!(!Settings::valid_server(
            "wss://rendezvous.totaldrop.app:99999"
        ));
        assert!(!Settings::valid_server("wss://rendezvous.totaldrop.app:0"));
        assert!(!Settings::valid_server("wss://bad host.example"));
        assert!(!Settings::valid_server("wss://bad\n.example"));
        assert!(!Settings::valid_server("wss://.leading.dot"));
    }

    #[test]
    fn save_to_uses_0600_permissions_and_atomic_replace() {
        let dir = std::env::temp_dir().join(format!("totaldrop-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("totaldrop/settings.toml");
        let s = Settings {
            server: Some("wss://rendezvous.totaldrop.app".into()),
            privacy_mode: true,
        };
        assert!(s.save_to(&file));
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let loaded = Settings::load_from(&file).unwrap();
        assert_eq!(
            loaded.server.as_deref(),
            Some("wss://rendezvous.totaldrop.app")
        );
        assert!(loaded.privacy_mode);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn privacy_mode_is_off_unless_saved() {
        // Files written before privacy mode existed still load.
        let old: Settings = toml::from_str("server = \"wss://example.org\"").unwrap();
        assert!(!old.privacy_mode);
        // Off is not written at all; on is.
        assert_eq!(toml::to_string(&Settings::default()).unwrap(), "");
        let on = Settings {
            privacy_mode: true,
            ..Settings::default()
        };
        let text = toml::to_string(&on).unwrap();
        assert!(toml::from_str::<Settings>(&text).unwrap().privacy_mode);
    }
}
