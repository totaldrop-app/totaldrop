// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Where `receive` saves inside the Flatpak sandbox (#350).
//!
//! The Flatpak may write to `~/Downloads/TotalDrop` (`packaging/flatpak`)
//! and to its own folders on disk. The rest of what the sandbox shows,
//! the home folder among it, lives on the sandbox's own tmpfs and is gone
//! when the command ends. So inside Flatpak `receive` saves to
//! `~/Downloads/TotalDrop` when no `--out` is given, the same folder as the
//! window, and refuses a folder that would not be kept rather than say
//! "Saved" for a file that is about to vanish.

use std::path::{Path, PathBuf};

/// Whether the program runs inside a Flatpak sandbox.
pub fn sandboxed() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// `~/Downloads/TotalDrop`, localized by XDG: the folder the window saves
/// to too. Keep it the same as `downloads` in `linux/src/desktop.rs`.
pub fn downloads() -> PathBuf {
    downloads_in(dirs::download_dir(), dirs::home_dir())
}

/// The folder for what `dirs` found, made absolute against the current
/// folder (#441): `dirs` takes a relative `$HOME` as it is, and with no
/// download folder and no home the folder is `./TotalDrop`. Only if the
/// current folder cannot be read does it stay relative.
fn downloads_in(download: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    let dir = download
        .or_else(|| home.map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("TotalDrop");
    std::path::absolute(&dir).unwrap_or(dir)
}

/// The folder to save into when no `--out` is given: the `current` folder,
/// or inside the sandbox the one folder Flatpak keeps, `downloads`.
pub fn default_destination(
    sandboxed: bool,
    current: impl FnOnce() -> std::io::Result<PathBuf>,
    downloads: impl FnOnce() -> PathBuf,
) -> std::io::Result<PathBuf> {
    if sandboxed {
        Ok(downloads())
    } else {
        current()
    }
}

/// Whether a file written into `dir` (an absolute, canonical path) is kept,
/// judged from `mountinfo` (`/proc/self/mountinfo`). It is not when the
/// mount that holds `dir` is the sandbox's own memory: a tmpfs or ramfs
/// that bubblewrap made itself. Such a mount has no peer group. A memory
/// folder of the person's own that Flatpak was allowed to see is bound in
/// from outside and carries `master:` or `shared:`, so it is kept. An
/// unreadable table says nothing, so the folder counts as kept.
pub fn kept(mountinfo: &str, dir: &Path) -> bool {
    totaldrop_core::sandbox::from_host(mountinfo, dir)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_downloads_folder_is_always_absolute() {
        // #441: with no download folder and no home, or a relative `$HOME`
        // (`dirs` takes `$HOME` as it is), the folder was relative, and a
        // `file://` URL made from it named another place.
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(downloads_in(None, None), cwd.join("TotalDrop"));
        assert_eq!(
            downloads_in(None, Some(PathBuf::from("ada"))),
            cwd.join("ada").join("Downloads").join("TotalDrop")
        );
        assert_eq!(
            downloads_in(Some(PathBuf::from("dl")), None),
            cwd.join("dl").join("TotalDrop")
        );
        // An absolute folder is kept as it is. Built from the current
        // folder, so that it is absolute on Windows too, where this module
        // is compiled and tested as well.
        let home = cwd.join("home").join("ada");
        assert_eq!(
            downloads_in(Some(home.join("İndirilenler")), Some(home.clone())),
            home.join("İndirilenler").join("TotalDrop")
        );
        assert_eq!(
            downloads_in(None, Some(home.clone())),
            home.join("Downloads").join("TotalDrop")
        );
    }

    #[test]
    fn without_out_the_sandbox_saves_to_downloads() {
        // #350: the current folder was used inside Flatpak too, and the
        // file was lost with the sandbox's memory-only home.
        let cwd = || Ok(PathBuf::from("/home/ada"));
        let dl = || PathBuf::from("/home/ada/Downloads/TotalDrop");
        assert_eq!(default_destination(true, cwd, dl).unwrap(), dl());
        assert_eq!(default_destination(false, cwd, dl).unwrap(), cwd().unwrap());
        // Inside the sandbox the current folder is not even asked for.
        let gone = || Err(std::io::Error::other("no current folder"));
        assert_eq!(default_destination(true, gone, dl).unwrap(), dl());
    }

    #[test]
    fn kept_delegates_to_core_mountinfo_check() {
        // Detailed mountinfo parsing and Flatpak fixture tests live in
        // `totaldrop_core::sandbox::tests`.
        let table = "\
1 0 0:40 / / rw - tmpfs tmpfs rw
2 1 0:41 / /home/ada/Downloads/TotalDrop rw master:1 - ext4 /dev/sda1 rw
";
        assert!(!kept(table, Path::new("/home/ada")));
        assert!(kept(
            table,
            Path::new("/home/ada/Downloads/TotalDrop/a.pdf")
        ));
    }
}
