// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Where the desktop keeps its theme files.
//!
//! Inside Flatpak the XDG base directories point into the app's own
//! `~/.var/app/app.totaldrop.TotalDrop/`, but the desktop's theme files
//! (`kdeglobals`, Omarchy's theme folder, GTK's settings) stay in the
//! person's own folders. The Flatpak manifest (`packaging/flatpak`) exposes
//! exactly those read-only, at the same paths as on the host. Flatpak passes
//! the host's own `XDG_*_HOME` on as `HOST_XDG_*_HOME` when the host set
//! them; otherwise they are the XDG defaults under `$HOME`.
//!
//! Outside Flatpak these are the usual XDG directories.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Whether TotalDrop runs inside a Flatpak sandbox.
pub fn is_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// Whether TotalDrop runs inside a Snap sandbox.
pub fn is_snap() -> bool {
    std::env::var_os("SNAP").is_some()
}

/// Whether TotalDrop runs inside a sandboxed package (Flatpak or Snap).
pub fn sandboxed() -> bool {
    is_flatpak() || is_snap()
}

/// The real user home directory on the host.
///
/// Inside Snap, `snapd` sets `HOME` to `$SNAP_USER_DATA` and exposes the user's
/// real home directory in `SNAP_REAL_HOME`; read-only `personal-files` plugs
/// mount host theme files under `$SNAP_REAL_HOME`.
pub fn host_home_dir() -> Option<PathBuf> {
    resolve_host_home(
        is_snap(),
        std::env::var_os("SNAP_REAL_HOME"),
        dirs::home_dir(),
    )
}

fn resolve_host_home(
    snap: bool,
    snap_real_home: Option<OsString>,
    home: Option<PathBuf>,
) -> Option<PathBuf> {
    if snap
        && let Some(real) = snap_real_home
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    {
        return Some(real);
    }
    home
}

/// The desktop's configuration folder, usually `~/.config`.
pub fn config_dir() -> Option<PathBuf> {
    pick(
        sandboxed(),
        is_flatpak()
            .then(|| std::env::var_os("HOST_XDG_CONFIG_HOME"))
            .flatten(),
        host_home_dir(),
        ".config",
        dirs::config_dir,
    )
}

/// The desktop's data folder, usually `~/.local/share`.
pub fn data_dir() -> Option<PathBuf> {
    pick(
        sandboxed(),
        is_flatpak()
            .then(|| std::env::var_os("HOST_XDG_DATA_HOME"))
            .flatten(),
        host_home_dir(),
        ".local/share",
        dirs::data_dir,
    )
}

/// The desktop's state folder, usually `~/.local/state`.
///
/// Flatpak has no `xdg-state` location, so the manifest grants the
/// default `~/.local/state/omarchy`: inside the sandbox the host's
/// `XDG_STATE_HOME` is not followed, since that folder would not be visible.
pub fn state_dir() -> Option<PathBuf> {
    pick(
        sandboxed(),
        None,
        host_home_dir(),
        ".local/state",
        dirs::state_dir,
    )
}

/// Outside the sandbox, `outside`. Inside, the host's value when it is an
/// absolute path (the XDG specification ignores relative ones), otherwise
/// `default` under `home`.
fn pick(
    sandboxed: bool,
    host: Option<OsString>,
    home: Option<PathBuf>,
    default: &str,
    outside: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if !sandboxed {
        return outside();
    }
    host.map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| h.join(default)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> Option<PathBuf> {
        Some(PathBuf::from("/home/deck"))
    }

    #[test]
    fn outside_the_sandbox_the_usual_folder() {
        let got = pick(false, Some("/elsewhere".into()), home(), ".config", || {
            Some(PathBuf::from("/home/deck/.var/app/x/config"))
        });
        assert_eq!(got, Some(PathBuf::from("/home/deck/.var/app/x/config")));
    }

    #[test]
    fn inside_the_sandbox_the_default_under_home() {
        let got = pick(true, None, home(), ".config", || {
            Some(PathBuf::from("/home/deck/.var/app/x/config"))
        });
        assert_eq!(got, Some(PathBuf::from("/home/deck/.config")));
    }

    #[test]
    fn inside_the_sandbox_the_hosts_own_value() {
        let got = pick(true, Some("/data/conf".into()), home(), ".config", || None);
        assert_eq!(got, Some(PathBuf::from("/data/conf")));
    }

    #[test]
    fn a_relative_host_value_is_ignored() {
        let got = pick(true, Some("conf".into()), home(), ".local/state", || None);
        assert_eq!(got, Some(PathBuf::from("/home/deck/.local/state")));
        let got = pick(true, Some("".into()), home(), ".local/state", || None);
        assert_eq!(got, Some(PathBuf::from("/home/deck/.local/state")));
    }

    #[test]
    fn no_home_no_folder() {
        assert_eq!(pick(true, None, None, ".config", || None), None);
    }

    #[test]
    fn snap_uses_absolute_snap_real_home() {
        let snap_home = Some(PathBuf::from("/home/deck/snap/totaldrop/1"));
        assert_eq!(
            resolve_host_home(true, Some("/home/deck".into()), snap_home.clone()),
            Some(PathBuf::from("/home/deck"))
        );
        // Relative SNAP_REAL_HOME is ignored and falls back to HOME.
        assert_eq!(
            resolve_host_home(true, Some("relative/home".into()), snap_home.clone()),
            snap_home
        );
        // Outside Snap, SNAP_REAL_HOME is ignored.
        assert_eq!(
            resolve_host_home(false, Some("/other".into()), home()),
            home()
        );
    }
}
