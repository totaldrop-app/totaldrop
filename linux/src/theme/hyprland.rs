// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Hyprland.
//!
//! The compositor draws the window frame, so the app has no decoration of
//! its own. What the app does take from Hyprland is its corner rounding,
//! so cards inside the window have the same corners as the window itself.
//! The value is read again whenever Hyprland reloads its configuration.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

/// Maximum time spent querying Hyprland's IPC socket for corner rounding (#770).
const ROUNDING_TIMEOUT: Duration = Duration::from_secs(2);
/// Maximum bytes accepted from a single Hyprland IPC reply or event line (#770).
const MAX_IPC_BYTES: usize = 16 * 1024;
/// Maximum recursion depth when following `source =` lines in `hyprland.conf` (#770).
const MAX_SOURCE_DEPTH: usize = 8;
/// Maximum total bytes read across `hyprland.conf` and its sourced files (#770).
const MAX_CONFIG_BYTES: usize = 2 * 1024 * 1024;

fn valid_signature(sig: &OsString) -> bool {
    if sig.is_empty() {
        return false;
    }
    let Some(s) = sig.to_str() else {
        return false;
    };
    if s.contains(['/', '\0']) {
        return false;
    }
    let mut comps = Path::new(s).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn socket_dir_from(
    sandboxed: bool,
    runtime: Option<OsString>,
    sig: Option<OsString>,
) -> Option<PathBuf> {
    if sandboxed {
        return None;
    }
    let runtime = runtime.filter(|r| !r.is_empty())?;
    let sig = sig.filter(valid_signature)?;
    Some(PathBuf::from(runtime).join("hypr").join(sig))
}

fn socket_dir() -> Option<PathBuf> {
    let e = super::host::env();
    socket_dir_from(
        super::host::sandboxed(),
        e.xdg_runtime_dir.clone(),
        e.hyprland_instance_signature.clone(),
    )
}

fn desktop_mentions_hyprland(desktop: &str) -> bool {
    desktop
        .split(':')
        .any(|d| d.eq_ignore_ascii_case("hyprland"))
}

fn running_from(
    sandboxed: bool,
    socket: Option<&Path>,
    sig: Option<&OsString>,
    desktop: &str,
    config_dir: Option<&Path>,
) -> bool {
    if !sandboxed {
        return socket.is_some_and(|d| d.join(".socket.sock").exists());
    }
    let in_hyprland = sig.is_some_and(valid_signature) || desktop_mentions_hyprland(desktop);
    in_hyprland && config_dir.is_some_and(|c| c.join("hypr/hyprland.conf").is_file())
}

/// Whether this session runs under Hyprland.
pub fn running() -> bool {
    let e = super::host::env();
    let sock = socket_dir();
    let cfg = super::host::config_dir();
    running_from(
        super::host::sandboxed(),
        sock.as_deref(),
        e.hyprland_instance_signature.as_ref(),
        &e.xdg_current_desktop,
        cfg.as_deref(),
    )
}

async fn rounding_at(socket: &Path) -> Option<i32> {
    tokio::time::timeout(ROUNDING_TIMEOUT, async {
        let mut s = UnixStream::connect(socket).await.ok()?;
        s.write_all(b"j/getoption decoration:rounding").await.ok()?;
        let mut reply = Vec::new();
        s.take(MAX_IPC_BYTES as u64 + 1)
            .read_to_end(&mut reply)
            .await
            .ok()?;
        if reply.len() > MAX_IPC_BYTES {
            return None;
        }
        let text = std::str::from_utf8(&reply).ok()?;
        parse_rounding(text)
    })
    .await
    .ok()
    .flatten()
}

/// Strip a Hyprland `#` comment while preserving escaped `##` literals.
fn strip_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            if bytes.get(i + 1) == Some(&b'#') {
                i += 2;
                continue;
            }
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn clamp_rounding(val: &str) -> Option<i32> {
    let n: i64 = val.trim().parse().ok()?;
    i32::try_from(n.clamp(0, 64)).ok()
}

fn resolve_source_path(raw: &str, parent: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    if trimmed.is_empty() || trimmed.contains(['\0', '*', '?', '[', ']']) {
        return None;
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("$HOME/"))
    {
        return home.map(|h| h.join(rest));
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        Some(p.to_path_buf())
    } else {
        Some(parent.join(p))
    }
}

struct ConfigReader<'a> {
    allowed_roots: &'a [PathBuf],
    home: Option<&'a Path>,
    visited: HashSet<PathBuf>,
    remaining: usize,
    out: Option<i32>,
}

impl ConfigReader<'_> {
    fn read_file(&mut self, path: &Path, depth: usize) {
        let Ok(canon) = std::fs::canonicalize(path) else {
            return;
        };
        if !self.allowed_roots.iter().any(|r| canon.starts_with(r))
            || !self.visited.insert(canon.clone())
        {
            return;
        }
        let file_limit = self
            .remaining
            .min(usize::try_from(super::THEME_FILE_MAX).unwrap_or(usize::MAX))
            as u64;
        if file_limit == 0 {
            return;
        }
        let Some(text) = super::read_bounded(&canon, file_limit) else {
            return;
        };
        self.remaining = self.remaining.saturating_sub(text.len());
        let parent = canon.parent().unwrap_or(Path::new("/"));
        let mut blocks: Vec<String> = Vec::new();

        for raw_line in text.lines() {
            let line = strip_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            let eq_pos = line.find('=');
            let brace_pos = line.find(['{', '}']);
            // An assignment whose `=` precedes any `{`/`}` (e.g. a `bind = ...`
            // command containing braces) must not alter the block stack.
            if brace_pos.is_none() || eq_pos.is_some_and(|e| brace_pos.is_some_and(|b| e < b)) {
                self.apply_statement(line, &blocks, parent, depth);
                continue;
            }
            let mut start = 0;
            for (i, ch) in line.char_indices() {
                if !matches!(ch, '{' | '}') {
                    continue;
                }
                let seg = line[start..i].trim();
                start = i + 1;
                match ch {
                    '{' => blocks.push(seg.to_ascii_lowercase()),
                    '}' => {
                        if !seg.is_empty() {
                            self.apply_statement(seg, &blocks, parent, depth);
                        }
                        blocks.pop();
                    }
                    _ => {}
                }
            }
            let tail = line[start..].trim();
            if !tail.is_empty() {
                self.apply_statement(tail, &blocks, parent, depth);
            }
        }
    }

    fn apply_statement(&mut self, stmt: &str, blocks: &[String], parent: &Path, depth: usize) {
        let Some((raw_key, raw_val)) = stmt.split_once('=') else {
            return;
        };
        let key = raw_key.trim();
        if blocks.is_empty() && key.eq_ignore_ascii_case("source") {
            if depth > 0
                && let Some(target) = resolve_source_path(raw_val, parent, self.home)
            {
                self.read_file(&target, depth - 1);
            }
            return;
        }
        let is_rounding = (blocks.len() == 1
            && blocks[0] == "decoration"
            && key.eq_ignore_ascii_case("rounding"))
            || (blocks.is_empty() && key.eq_ignore_ascii_case("decoration:rounding"));
        if is_rounding && let Some(r) = clamp_rounding(raw_val) {
            self.out = Some(r);
        }
    }
}

fn rounding_from_config_in(
    config_dir: Option<&Path>,
    data_dir: Option<&Path>,
    state_dir: Option<&Path>,
    home: Option<&Path>,
) -> Option<i32> {
    let config = config_dir?;
    let entry = config.join("hypr/hyprland.conf");
    let mut allowed = Vec::new();
    for candidate in [
        Some(config.join("hypr")),
        Some(config.join("omarchy")),
        data_dir.map(|d| d.join("omarchy")),
        state_dir.map(|s| s.join("omarchy")),
    ]
    .into_iter()
    .flatten()
    {
        if let Ok(c) = std::fs::canonicalize(candidate) {
            allowed.push(c);
        }
    }
    if allowed.is_empty() {
        return None;
    }
    let mut reader = ConfigReader {
        allowed_roots: &allowed,
        home,
        visited: HashSet::new(),
        remaining: MAX_CONFIG_BYTES,
        out: None,
    };
    reader.read_file(&entry, MAX_SOURCE_DEPTH);
    reader.out
}

fn rounding_from_config() -> Option<i32> {
    let config = super::host::config_dir();
    let data = super::host::data_dir();
    let state = super::host::state_dir();
    let home = super::host::host_home_dir();
    rounding_from_config_in(
        config.as_deref(),
        data.as_deref(),
        state.as_deref(),
        home.as_deref(),
    )
}

/// `decoration:rounding`, in pixels.
///
/// Outside Flatpak this queries Hyprland's IPC socket; inside Flatpak (where
/// `xdg-run/hypr` is intentionally never mounted because `:ro` does not block
/// Unix socket `connect()`/`write()`), it parses the read-only
/// `hyprland.conf` and confined Omarchy `source =` files (#770).
pub async fn rounding() -> Option<i32> {
    if let Some(dir) = socket_dir()
        && let Some(r) = rounding_at(&dir.join(".socket.sock")).await
    {
        return Some(r);
    }
    rounding_from_config()
}

fn parse_rounding(reply: &str) -> Option<i32> {
    let v: serde_json::Value = serde_json::from_str(reply).ok()?;
    let n = v.get("int")?.as_i64()?;
    i32::try_from(n.clamp(0, 64)).ok()
}

/// Read one `\n`-terminated line up to `limit` bytes, discarding excess bytes
/// until the next newline so an unbounded event line cannot grow memory (#770).
async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    limit: usize,
) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let mut overflow = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if buf.is_empty() && !overflow {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if !overflow && buf.len() + pos <= limit {
                buf.extend_from_slice(&available[..pos]);
            } else {
                overflow = true;
            }
            reader.consume(pos + 1);
            break;
        }
        let n = available.len();
        if !overflow && buf.len() + n <= limit {
            buf.extend_from_slice(available);
        } else {
            overflow = true;
        }
        reader.consume(n);
    }
    if overflow {
        return Ok(Some(String::new()));
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

/// Call `on_reload` each time Hyprland reloads its configuration. Returns
/// when the event socket closes.
pub async fn on_config_reload(mut on_reload: impl FnMut()) {
    let Some(dir) = socket_dir() else { return };
    let Ok(s) = UnixStream::connect(dir.join(".socket2.sock")).await else {
        return;
    };
    let mut reader = BufReader::new(s);
    while let Ok(Some(line)) = read_bounded_line(&mut reader, MAX_IPC_BYTES).await {
        if line.starts_with("configreloaded>>") {
            on_reload();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_getoption() {
        assert_eq!(
            parse_rounding(r#"{"option": "decoration:rounding", "int": 0, "set": true }"#),
            Some(0)
        );
        assert_eq!(parse_rounding(r#"{"int": 10}"#), Some(10));
        assert_eq!(parse_rounding("no such option"), None);
    }

    #[test]
    fn socket_dir_rejects_sandbox_and_traversal() {
        let rt = Some(OsString::from("/run/user/1000"));
        assert_eq!(
            socket_dir_from(false, rt.clone(), Some(OsString::from("abc123_1700"))),
            Some(PathBuf::from("/run/user/1000/hypr/abc123_1700"))
        );
        assert_eq!(
            socket_dir_from(true, rt.clone(), Some(OsString::from("abc123_1700"))),
            None
        );
        for bad in ["", ".", "..", "../escape", "a/b", "/abs", "bad\0sig"] {
            assert_eq!(
                socket_dir_from(false, rt.clone(), Some(OsString::from(bad))),
                None,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn running_in_sandbox_uses_desktop_and_readonly_config() {
        let dir = std::env::temp_dir().join(format!("totaldrop-hypr-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let hypr_dir = dir.join("hypr");
        std::fs::create_dir_all(&hypr_dir).unwrap();
        assert!(!running_from(true, None, None, "Hyprland", Some(&dir)));
        std::fs::write(
            hypr_dir.join("hyprland.conf"),
            "decoration { rounding = 0 }\n",
        )
        .unwrap();
        assert!(running_from(true, None, None, "Hyprland", Some(&dir)));
        assert!(running_from(
            true,
            None,
            Some(&OsString::from("abc_123")),
            "KDE",
            Some(&dir)
        ));
        assert!(!running_from(true, None, None, "KDE", Some(&dir)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_fallback_parses_blocks_sources_confinement_and_cycles() {
        let root = std::env::temp_dir().join(format!("totaldrop-hypr-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let config = root.join(".config");
        let data = root.join(".local/share");
        let state = root.join(".local/state");
        std::fs::create_dir_all(config.join("hypr")).unwrap();
        std::fs::create_dir_all(config.join("omarchy/current/theme")).unwrap();
        std::fs::create_dir_all(data.join("omarchy/default/hypr")).unwrap();
        std::fs::create_dir_all(root.join("outside")).unwrap();

        // Outside file that an untrusted source= line must never read.
        std::fs::write(
            root.join("outside/secret.conf"),
            "decoration {\n  rounding = 42\n}\n",
        )
        .unwrap();
        // Cycle file under hypr/.
        std::fs::write(
            config.join("hypr/cycle.conf"),
            "source = ~/.config/hypr/hyprland.conf\n",
        )
        .unwrap();
        // Omarchy default sets rounding = 10, theme overrides to 0.
        std::fs::write(
            data.join("omarchy/default/hypr/looknfeel.conf"),
            "decoration {\n  blur {\n    enabled = true\n  }\n  rounding = 10 # comment\n}\n",
        )
        .unwrap();
        std::fs::write(
            config.join("omarchy/current/theme/hyprland.conf"),
            "bind = SUPER, B, exec, sh -c 'echo {notablock}'\ndecoration:rounding = 0\n",
        )
        .unwrap();
        std::fs::write(
            config.join("hypr/hyprland.conf"),
            concat!(
                "source = ~/.local/share/omarchy/default/hypr/looknfeel.conf\n",
                "source = ~/.config/omarchy/current/theme/hyprland.conf\n",
                "source = ~/.config/hypr/cycle.conf\n",
                "source = ~/outside/secret.conf\n",
                "# decoration { rounding = 99 }\n",
            ),
        )
        .unwrap();

        assert_eq!(
            rounding_from_config_in(Some(&config), Some(&data), Some(&state), Some(&root)),
            Some(0)
        );

        // Inline single-line override + clamping > 64.
        std::fs::write(
            config.join("hypr/hyprland.conf"),
            "decoration { rounding = 999 }\n",
        )
        .unwrap();
        assert_eq!(
            rounding_from_config_in(Some(&config), Some(&data), Some(&state), Some(&root)),
            Some(64)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn bounded_line_discards_oversized_events_and_keeps_following_ones() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut input = vec![b'a'; 64];
            input.push(b'\n');
            input.extend_from_slice(b"configreloaded>>\n");
            let mut reader = BufReader::new(&input[..]);
            assert_eq!(
                read_bounded_line(&mut reader, 16).await.unwrap(),
                Some(String::new())
            );
            assert_eq!(
                read_bounded_line(&mut reader, 16).await.unwrap(),
                Some("configreloaded>>".to_owned())
            );
            assert_eq!(read_bounded_line(&mut reader, 16).await.unwrap(), None);
        });
    }

    #[test]
    fn rounding_at_caps_oversized_reply() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let sock =
                std::env::temp_dir().join(format!("totaldrop-hypr-{}.sock", std::process::id()));
            let _ = std::fs::remove_file(&sock);
            let listener = tokio::net::UnixListener::bind(&sock).unwrap();
            let server = tokio::spawn(async move {
                if let Ok((mut s, _)) = listener.accept().await {
                    let mut req = [0u8; 64];
                    let _ = s.read(&mut req).await;
                    let big = vec![b' '; MAX_IPC_BYTES + 128];
                    let _ = s.write_all(&big).await;
                }
            });
            assert_eq!(rounding_at(&sock).await, None);
            let _ = server.await;
            let _ = std::fs::remove_file(&sock);
        });
    }
}
