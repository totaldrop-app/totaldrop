// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Desktop services: the portal file chooser, notifications, QR codes,
//! TotalDrop links and code entry helpers.
//!
//! Files are chosen through xdg-desktop-portal, so the desktop's own dialog
//! opens (KDE's under Plasma, GTK's under Hyprland and GNOME) and the app
//! works unchanged inside Flatpak.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
use ashpd::desktop::notification::{Notification, NotificationProxy};

/// Maximum dimensions and memory budget when decoding an untrusted QR image (#770).
const MAX_QR_DIMENSION: u32 = 8192;
const MAX_QR_ALLOC_BYTES: u64 = 64 * 1024 * 1024;

/// Where received files go: `~/Downloads/TotalDrop` (localized by XDG).
/// Inside Snap, `snapd` redirects `HOME` to `$SNAP_USER_DATA`; use
/// `$SNAP_REAL_HOME/Downloads/TotalDrop` so received files land in the folder
/// granted by the `totaldrop-downloads` `personal-files` plug (#762).
/// The command line's Flatpak default is the same folder: keep it equal to
/// `downloads` in `crates/totaldrop-cli/src/sandbox.rs`.
pub fn downloads() -> PathBuf {
    downloads_for_env(
        crate::theme::host::is_snap(),
        crate::theme::host::host_home_dir(),
        crate::theme::host::download_dir(),
        crate::theme::host::home_dir(),
    )
}

/// The folder for what `dirs` found, made absolute against the current
/// folder (#441): `dirs` takes a relative `$HOME` as it is, and with no
/// download folder and no home the folder is `./TotalDrop`, which as a
/// `file://` URL names another place. Only if the current folder cannot be
/// read does it stay relative.
fn downloads_for_env(
    snap: bool,
    host_home: Option<PathBuf>,
    download: Option<PathBuf>,
    home: Option<PathBuf>,
) -> PathBuf {
    let base = if snap {
        host_home
            .map(|h| h.join("Downloads"))
            .or(download)
            .or_else(|| home.map(|h| h.join("Downloads")))
    } else {
        download.or_else(|| home.map(|h| h.join("Downloads")))
    };
    let dir = base.unwrap_or_else(|| PathBuf::from(".")).join("TotalDrop");
    std::path::absolute(&dir).unwrap_or(dir)
}

/// A `file://` URL for an absolute path, with every byte outside the
/// unreserved set and `/` percent-encoded, so that `#`, `?` and `%` in a
/// folder's name stay part of the path when Qt reads the URL (#427).
/// A relative path has no `file://` URL (its first part would be read as
/// a host name), so it gives an empty string and the app shows no
/// "Open folder" for it.
pub fn file_url(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    if !path.is_absolute() {
        return String::new();
    }
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Decode `%XX` escapes of a file URL path into raw bytes.
fn percent_decode_bytes(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(Ok(v)) = s.get(i + 1..i + 3).map(|h| u8::from_str_radix(h, 16))
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// Decode `%XX` escapes of a file URL path.
#[cfg(test)]
fn percent_decode(s: &str) -> String {
    String::from_utf8_lossy(&percent_decode_bytes(s)).into_owned()
}

/// Convert a local `file://` URI into an absolute filesystem [`PathBuf`] (#770).
///
/// Accepts only an empty authority (`file:///...`) or case-insensitive
/// `localhost` (`file://localhost/...`), rejecting remote hosts, non-absolute
/// paths, and NUL bytes (`%00` or raw `\0`).
pub fn local_file_url_to_path(url: &str) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    let prefix = url.get(..7)?;
    if !prefix.eq_ignore_ascii_case("file://") {
        return None;
    }
    let rest = &url[7..];
    let slash = rest.find('/')?;
    let host = &rest[..slash];
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let raw_path = &rest[slash..];
    let path_part = raw_path.split(['?', '#']).next().unwrap_or(raw_path);
    let decoded = percent_decode_bytes(path_part);
    if decoded.is_empty() || decoded[0] != b'/' || decoded.contains(&0) {
        return None;
    }
    Some(PathBuf::from(OsString::from_vec(decoded)))
}

/// Total size of the regular files under `dir`.
pub fn folder_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t) if t.is_file() => total += e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    total
}

/// The code in what was typed or pasted, in its English form
/// (`7-harbor-rocket`): any letter case, spaces or hyphens, invisible format
/// characters dropped, and found inside a whole share message
/// ([`totaldrop_proto::TransferCode::find`]). `None` if there is no code.
pub fn normalize_code(input: &str) -> Option<String> {
    totaldrop_proto::TransferCode::find(input).map(|c| c.to_string())
}

/// Code words that start with `prefix`.
pub fn completions(prefix: &str, limit: usize) -> Vec<&'static str> {
    let prefix = prefix.trim().to_lowercase();
    if prefix.is_empty() || prefix.chars().any(|c| !c.is_ascii_lowercase()) {
        return Vec::new();
    }
    (0..2048u16)
        .filter_map(totaldrop_proto::english_word)
        .filter(|w| w.starts_with(&prefix))
        .take(limit)
        .collect()
}

/// The link a QR code carries. The code sits after `#`, so it never
/// reaches a web server (shared with Android via [`totaldrop_proto::TransferCode::qr_link`]).
pub fn link_for(code: &str) -> String {
    totaldrop_proto::TransferCode::parse(code).map_or_else(
        |_| format!("https://totaldrop.app/r#{code}"),
        |parsed| parsed.qr_link(),
    )
}

/// The code in a TotalDrop link or a bare code, normalized; strict, so a
/// file name or a text with a date in it does not become a code
/// ([`totaldrop_proto::TransferCode::from_link`], shared with Android).
pub fn code_from_link(text: &str) -> Option<String> {
    totaldrop_proto::TransferCode::from_link(text).map(|c| c.to_string())
}

/// QR modules for `text` as a row-major string of `1` (dark) and `0`, and
/// the side length.
pub fn qr_modules(text: &str) -> (String, i32) {
    use qrcode::{Color, EcLevel, QrCode};
    let Ok(code) = QrCode::with_error_correction_level(text, EcLevel::M) else {
        return (String::new(), 0);
    };
    let s: String = code
        .to_colors()
        .iter()
        .map(|c| if *c == Color::Dark { '1' } else { '0' })
        .collect();
    (s, i32::try_from(code.width()).unwrap_or(0))
}

/// Read the first QR code in the image at `path`, dark on light or light
/// on dark, enforcing strict pixel-dimension and allocation caps (#770).
pub fn read_qr(path: &Path) -> Option<String> {
    let mut reader = image::ImageReader::open(path).ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_QR_DIMENSION);
    limits.max_image_height = Some(MAX_QR_DIMENSION);
    limits.max_alloc = Some(MAX_QR_ALLOC_BYTES);
    reader.limits(limits);
    let img = reader.decode().ok()?.to_luma8();
    let try_decode = |img: image::GrayImage| {
        let mut prepared = rqrr::PreparedImage::prepare(img);
        prepared
            .detect_grids()
            .into_iter()
            .find_map(|g| g.decode().ok().map(|(_, content)| content))
    };
    if let Some(c) = try_decode(img.clone()) {
        return Some(c);
    }
    let mut inverted = img;
    image::imageops::invert(&mut inverted);
    try_decode(inverted)
}

fn file_path(u: &ashpd::Uri) -> Option<PathBuf> {
    local_file_url_to_path(u.as_str())
}

/// Ask the desktop's file chooser for files to send.
pub async fn pick_files(title: &str) -> Vec<String> {
    let request = SelectedFiles::open_file()
        .title(title)
        .modal(true)
        .multiple(true)
        .send()
        .await;
    let Ok(request) = request else {
        return Vec::new();
    };
    let Ok(files) = request.response() else {
        return Vec::new();
    };
    files
        .uris()
        .iter()
        .filter_map(file_path)
        .map(|p| p.display().to_string())
        .collect()
}

/// Ask the desktop's file chooser for one image.
pub async fn pick_image(title: &str) -> Option<PathBuf> {
    let images = FileFilter::new("Images")
        .mimetype("image/png")
        .mimetype("image/jpeg")
        .mimetype("image/webp");
    let request = SelectedFiles::open_file()
        .title(title)
        .modal(true)
        .multiple(false)
        .filter(images)
        .send()
        .await
        .ok()?;
    let files = request.response().ok()?;
    files.uris().first().and_then(file_path)
}

async fn notify_direct(
    conn: &zbus::Connection,
    title: &str,
    body: &str,
) -> Result<(), zbus::Error> {
    let hints: HashMap<&str, zbus::Variant<'_>> =
        HashMap::from([("desktop-entry", zbus::Variant::from(crate::APP_ID))]);
    conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "TotalDrop",
            0u32,
            crate::APP_ID,
            title,
            body,
            Vec::<&str>::new(),
            hints,
            -1i32,
        ),
    )
    .await?;
    Ok(())
}

async fn notify_portal(title: &str, body: &str) -> Result<(), ashpd::Error> {
    let proxy = NotificationProxy::new().await?;
    let notif = Notification::new(title).body(body);
    proxy.add_notification("transfer", notif).await
}

/// A desktop notification:
/// - Inside Flatpak/Snap sandboxes: uses `ashpd::desktop::notification::NotificationProxy`
///   first, falling back to direct `org.freedesktop.Notifications` if the portal fails.
/// - Outside sandbox on the host: calls `org.freedesktop.Notifications` directly first,
///   falling back to `NotificationProxy` if the session daemon is unavailable.
pub async fn notify(title: String, body: String) {
    if crate::theme::host::sandboxed() {
        if notify_portal(&title, &body).await.is_ok() {
            return;
        }
        if let Ok(conn) = zbus::Connection::session().await {
            let _ = notify_direct(&conn, &title, &body).await;
        }
    } else {
        if let Ok(conn) = zbus::Connection::session().await
            && notify_direct(&conn, &title, &body).await.is_ok()
        {
            return;
        }
        let _ = notify_portal(&title, &body).await;
    }
}

/// Reveal `path` in the desktop's file manager or open the folder containing it.
///
/// In Flatpak/Snap sandboxes, calls `ashpd::desktop::open_uri::OpenDirectoryRequest`
/// passing an open file descriptor.
/// On the host, invokes `org.freedesktop.FileManager1.ShowItems` via D-Bus.
/// Returns `true` if opened via sandbox portal or host D-Bus, `false` otherwise.
pub async fn reveal_in_file_manager(path: &Path) -> bool {
    let abs_path = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(abs) = std::path::absolute(path) {
        abs
    } else {
        path.to_path_buf()
    };

    if crate::theme::host::sandboxed() {
        let dir_to_open = if abs_path.is_dir() {
            abs_path.clone()
        } else {
            abs_path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| abs_path.clone())
        };

        if let Ok(file) = std::fs::File::open(&dir_to_open) {
            use ashpd::desktop::open_uri::OpenDirectoryRequest;
            if OpenDirectoryRequest::default().send(&file).await.is_ok() {
                return true;
            }
        }
    } else if let Ok(conn) = zbus::Connection::session().await {
        let uri = file_url(&abs_path);
        if !uri.is_empty() {
            let uris = vec![uri.as_str()];
            let res = conn
                .call_method(
                    Some("org.freedesktop.FileManager1"),
                    "/org/freedesktop/FileManager1",
                    Some("org.freedesktop.FileManager1"),
                    "ShowItems",
                    &(uris, ""),
                )
                .await;
            if res.is_ok() {
                return true;
            }
        }
    }

    false
}

/// Open folder in file manager, using sandbox portal or host D-Bus ShowItems.
/// Returns `true` if opened via sandbox portal or host D-Bus, `false` otherwise.
pub async fn open_folder(path: &Path) -> bool {
    reveal_in_file_manager(path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #427: "Open folder" opens the folder itself, also when its name has
    /// characters a URL gives a meaning to. Qt reads the URL; before, the
    /// QML built `"file://" + folder`, which Qt cut at `#` and `?` and
    /// decoded at `%`.
    #[test]
    fn a_folder_url_names_the_folder_for_qt() {
        use cxx_qt_lib::{QString, QUrl};
        let local = |url: &str| {
            QUrl::from(&QString::from(url))
                .to_local_file()
                .map(|p| p.to_string())
        };
        for folder in [
            "/home/o/İndirilenler/Proje #2",
            "/home/o/a?b",
            "/home/o/100%25 done",
            "/home/o/50% off",
            "/home/o/two  spaces",
            "/home/o/a\nb",
            "/home/o/🙂",
            "/home/o/plain",
        ] {
            assert_eq!(
                local(&file_url(Path::new(folder))).as_deref(),
                Some(folder),
                "{folder}"
            );
        }
        // Before, the QML built "file://" + folder, which Qt (TolerantMode)
        // cut at `#` and `?` and decoded at `%`. That is Qt's behaviour, not
        // ours, so it is not pinned here.
    }

    /// A relative path has no URL: `file://TotalDrop` would name a host.
    #[test]
    fn a_relative_folder_has_no_url() {
        assert_eq!(file_url(Path::new("TotalDrop")), "");
        assert_eq!(file_url(Path::new("./TotalDrop")), "");
        assert_eq!(file_url(Path::new("/TotalDrop")), "file:///TotalDrop");
    }

    /// The URL is plain ASCII and round-trips through the app's own reader
    /// of `file://` URLs, for every ASCII character a file name may hold
    /// and for letters outside ASCII.
    #[test]
    fn a_folder_url_round_trips() {
        let mut name: String = (1u8..=127).filter(|&b| b != b'/').map(char::from).collect();
        name.push_str("İçğüşö 文件 🙂");
        let path = format!("/tmp/{name}");
        let url = file_url(Path::new(&path));
        assert!(url.is_ascii());
        assert!(!url.contains(['#', '?', ' ']));
        assert_eq!(percent_decode(url.strip_prefix("file://").unwrap()), path);
    }

    #[test]
    fn the_downloads_folder_is_always_absolute() {
        // #441: a relative folder became `file://./TotalDrop`, and "Open
        // folder" asked for host `.`.
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(
            downloads_for_env(false, None, None, None),
            cwd.join("TotalDrop")
        );
        assert_eq!(
            downloads_for_env(false, None, None, Some(PathBuf::from("ada"))),
            cwd.join("ada/Downloads/TotalDrop")
        );
        assert_eq!(
            downloads_for_env(false, None, Some(PathBuf::from("dl")), None),
            cwd.join("dl/TotalDrop")
        );
        assert_eq!(
            downloads_for_env(
                false,
                None,
                Some(PathBuf::from("/home/ada/İndirilenler")),
                Some(PathBuf::from("/home/ada"))
            ),
            PathBuf::from("/home/ada/İndirilenler/TotalDrop")
        );
        assert_eq!(
            downloads_for_env(false, None, None, Some(PathBuf::from("/home/ada"))),
            PathBuf::from("/home/ada/Downloads/TotalDrop")
        );
        // Inside Snap (#762), prefer $SNAP_REAL_HOME/Downloads/TotalDrop over
        // the snap-confined $SNAP_USER_DATA downloads path so files land in the
        // folder granted by the `totaldrop-downloads` personal-files plug.
        assert_eq!(
            downloads_for_env(
                true,
                Some(PathBuf::from("/home/ada")),
                Some(PathBuf::from("/home/ada/snap/totaldrop/1/Downloads")),
                Some(PathBuf::from("/home/ada/snap/totaldrop/1")),
            ),
            PathBuf::from("/home/ada/Downloads/TotalDrop")
        );
    }

    #[test]
    fn codes_from_links_and_typing() {
        assert_eq!(
            normalize_code(" 7 Abandon  ability "),
            Some("7-abandon-ability".into())
        );
        assert_eq!(normalize_code("seven words"), None);
        assert_eq!(
            code_from_link("https://totaldrop.app/r#7-abandon-ability"),
            Some("7-abandon-ability".into())
        );
        assert_eq!(
            code_from_link("totaldrop://r/12-zoo-zone-able"),
            Some("12-zoo-zone-able".into())
        );
        assert_eq!(code_from_link("https://example.com"), None);
        // Files opened with TotalDrop, and QR codes, are not searched.
        for text in [
            "/home/u/Photos/2024-10-30/beach.jpg",
            "IMG 7-abandon-ability.jpg",
            "Get my files with TotalDrop. Code: 7-abandon-ability",
        ] {
            assert_eq!(code_from_link(text), None, "{text:?}");
        }
    }

    #[test]
    fn codes_typed_with_arabic_indic_digits() {
        // Arabic, Persian and Urdu keyboards; what connects is ASCII.
        for code in ["\u{0667}-abandon-ability", "\u{06F7} abandon ability"] {
            assert_eq!(
                normalize_code(code),
                Some("7-abandon-ability".into()),
                "{code:?}"
            );
        }
    }

    #[test]
    fn codes_in_a_pasted_share_message() {
        // The whole message, pasted into the field or read from the clipboard.
        for text in [
            "Get my files with TotalDrop. Code: \u{2068}7-abandon-ability\u{2069}",
            "استلم ملفاتي عبر TotalDrop. الرمز: \u{2068}7-abandon-ability\u{2069}",
        ] {
            assert_eq!(
                normalize_code(text),
                Some("7-abandon-ability".into()),
                "{text:?}"
            );
        }
    }

    #[test]
    fn codes_pasted_from_a_right_to_left_message() {
        // The Android share text isolates the code (U+2068 … U+2069); a copy
        // of the code alone can carry the isolates or other direction marks.
        for code in [
            "\u{2068}7-abandon-ability\u{2069}",
            "\u{2066}7 abandon ability\u{2069}",
            "\u{2067}7-abandon-ability\u{2069}\u{200F}",
            "\u{200E}7-\u{202D}abandon\u{202C}-ability\u{061C}",
        ] {
            assert_eq!(
                normalize_code(code),
                Some("7-abandon-ability".into()),
                "{code:?}"
            );
        }
        assert_eq!(normalize_code("\u{2068}\u{2069}"), None);
        for link in [
            "\u{2068}totaldrop://r/7-abandon-ability\u{2069}",
            "\u{2068}https://totaldrop.app/r#7-abandon-ability\u{2069}",
            "totaldrop://r/\u{2068}7-abandon-ability\u{2069}",
            "totaldrop://r/%E2%81%A87-abandon-ability%E2%81%A9",
            "\u{FEFF}totaldrop://r/7-aban\u{200B}don-ability",
        ] {
            assert_eq!(
                code_from_link(link),
                Some("7-abandon-ability".into()),
                "{link:?}"
            );
        }
    }

    #[test]
    fn completes_words() {
        assert_eq!(completions("abo", 5), vec!["about", "above"]);
        assert!(completions("", 5).is_empty());
        assert!(completions("Ä", 5).is_empty());
    }

    #[test]
    fn qr_round_trip() {
        let (m, n) = qr_modules(&link_for("7-abandon-ability"));
        assert!(n >= 21);
        assert_eq!(m.len(), (n * n) as usize);
    }

    #[test]
    fn decodes_file_urls() {
        assert_eq!(percent_decode("/home/a%20b/%C3%A7.txt"), "/home/a b/ç.txt");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn local_file_url_accepts_only_local_non_nul_paths() {
        assert_eq!(
            local_file_url_to_path("file:///home/a%20b/file.txt"),
            Some(PathBuf::from("/home/a b/file.txt"))
        );
        assert_eq!(
            local_file_url_to_path("file://localhost/tmp/test.txt"),
            Some(PathBuf::from("/tmp/test.txt"))
        );
        assert_eq!(
            local_file_url_to_path("FILE://LOCALHOST/tmp/x%231.txt?ignored#frag"),
            Some(PathBuf::from("/tmp/x#1.txt"))
        );
        // Remote hosts, non-file schemes, relative paths, and NUL bytes are rejected.
        for bad in [
            "file://evil.example/etc/passwd",
            "file://127.0.0.1/etc/passwd",
            "https://totaldrop.app/r#7-abandon-ability",
            "file://localhost",
            "file:///tmp/bad%00name.txt",
            "file:///tmp/bad\0name.txt",
            "/tmp/plain.txt",
        ] {
            assert_eq!(local_file_url_to_path(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn read_qr_rejects_oversized_png_dimensions() {
        // Minimal PNG signature + IHDR chunk claiming 10000x10000 pixels (> MAX_QR_DIMENSION).
        let mut png = Vec::new();
        png.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        png.extend_from_slice(&13u32.to_be_bytes());
        let mut ihdr = Vec::with_capacity(17);
        ihdr.extend_from_slice(b"IHDR");
        ihdr.extend_from_slice(&10_000u32.to_be_bytes());
        ihdr.extend_from_slice(&10_000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        // Standard IEEE CRC-32 over "IHDR" + 13 data bytes.
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in &ihdr {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        png.extend_from_slice(&ihdr);
        png.extend_from_slice(&(!crc).to_be_bytes());
        let tmp =
            std::env::temp_dir().join(format!("totaldrop-qr-bomb-{}.png", std::process::id()));
        std::fs::write(&tmp, &png).unwrap();
        assert_eq!(read_qr(&tmp), None);
        let _ = std::fs::remove_file(&tmp);
    }
}
