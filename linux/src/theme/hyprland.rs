// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Hyprland.
//!
//! The compositor draws the window frame, so the app has no decoration of
//! its own. What the app does take from Hyprland is its corner rounding,
//! so cards inside the window have the same corners as the window itself.
//! The value is read again whenever Hyprland reloads its configuration.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

/// Maximum time spent querying Hyprland's IPC socket for corner rounding (#770).
const ROUNDING_TIMEOUT: Duration = Duration::from_secs(2);
/// Maximum bytes accepted from a single Hyprland IPC reply or event line (#770).
const MAX_IPC_BYTES: usize = 16 * 1024;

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
    socket_dir_from(
        super::host::sandboxed(),
        std::env::var_os("XDG_RUNTIME_DIR"),
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE"),
    )
}

/// Whether this session runs under Hyprland.
pub fn running() -> bool {
    socket_dir().is_some_and(|d| d.join(".socket.sock").exists())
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

/// `decoration:rounding`, in pixels.
pub async fn rounding() -> Option<i32> {
    rounding_at(&socket_dir()?.join(".socket.sock")).await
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
