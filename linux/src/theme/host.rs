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
//! Inside Snap, `snapd` redirects `HOME` to `$SNAP_USER_DATA` and exposes the
//! user's real home directory in `SNAP_REAL_HOME`; read-only `personal-files`
//! plugs mount host theme files under `$SNAP_REAL_HOME`.
//!
//! Outside sandboxes these are the usual XDG directories.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Startup snapshot of every environment variable and XDG directory read by
/// `totaldrop-linux` after single-threaded startup (#770).
///
/// Populated once in `main()` via [`init_env`] before Tokio worker threads or
/// Qt start so that Wayland `qputenv("XDG_ACTIVATION_TOKEN", ...)` on the Qt
/// GUI thread never races with Rust `std::env::var_os` reads.
#[derive(Clone, Debug)]
pub struct Env {
    /// `HOST_XDG_CONFIG_HOME` passed by Flatpak.
    pub host_xdg_config_home: Option<OsString>,
    /// `HOST_XDG_DATA_HOME` passed by Flatpak.
    pub host_xdg_data_home: Option<OsString>,
    /// `XDG_RUNTIME_DIR`.
    pub xdg_runtime_dir: Option<OsString>,
    /// `HYPRLAND_INSTANCE_SIGNATURE`.
    pub hyprland_instance_signature: Option<OsString>,
    /// `TOTALDROP_THEME`, when non-empty.
    pub totaldrop_theme: Option<String>,
    /// `XDG_CURRENT_DESKTOP`.
    pub xdg_current_desktop: String,
    /// `QT_QPA_PLATFORMTHEME`.
    pub qt_qpa_platformtheme: String,
    /// `dirs::home_dir()`.
    pub home_dir: Option<PathBuf>,
    /// `dirs::config_dir()`.
    pub config_dir: Option<PathBuf>,
    /// `dirs::data_dir()`.
    pub data_dir: Option<PathBuf>,
    /// `dirs::state_dir()`.
    pub state_dir: Option<PathBuf>,
    /// `dirs::download_dir()`.
    pub download_dir: Option<PathBuf>,
    /// Whether `SNAP` is present.
    pub is_snap: bool,
    /// `SNAP_REAL_HOME` when inside Snap.
    pub snap_real_home: Option<OsString>,
    /// `NIRI_SOCKET`, when running under the Niri Wayland compositor.
    pub niri_socket: Option<OsString>,
    /// `XDG_DATA_DIRS`, used to locate GTK themes without racing env reads.
    pub xdg_data_dirs: Option<OsString>,
}

static ENV: OnceLock<Env> = OnceLock::new();

impl Env {
    fn read_now() -> Self {
        let is_snap = std::env::var_os("SNAP").is_some();
        let snap_real_home = is_snap
            .then(|| std::env::var_os("SNAP_REAL_HOME"))
            .flatten();
        Self {
            host_xdg_config_home: std::env::var_os("HOST_XDG_CONFIG_HOME"),
            host_xdg_data_home: std::env::var_os("HOST_XDG_DATA_HOME"),
            xdg_runtime_dir: std::env::var_os("XDG_RUNTIME_DIR"),
            hyprland_instance_signature: std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE"),
            totaldrop_theme: std::env::var("TOTALDROP_THEME")
                .ok()
                .filter(|s| !s.is_empty()),
            xdg_current_desktop: std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
            qt_qpa_platformtheme: std::env::var("QT_QPA_PLATFORMTHEME").unwrap_or_default(),
            home_dir: dirs::home_dir(),
            config_dir: dirs::config_dir(),
            data_dir: dirs::data_dir(),
            state_dir: dirs::state_dir(),
            download_dir: dirs::download_dir(),
            is_snap,
            snap_real_home,
            niri_socket: std::env::var_os("NIRI_SOCKET"),
            xdg_data_dirs: std::env::var_os("XDG_DATA_DIRS"),
        }
    }
}

/// Capture the process environment once before spawning worker threads (#770).
pub fn init_env() {
    let _ = ENV.get_or_init(Env::read_now);
}

/// The snapshotted startup environment.
pub fn env() -> &'static Env {
    ENV.get_or_init(Env::read_now)
}

/// Whether TotalDrop runs inside a Flatpak sandbox.
pub fn is_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// Whether TotalDrop runs inside a Snap sandbox.
pub fn is_snap() -> bool {
    env().is_snap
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
    let e = env();
    resolve_host_home(e.is_snap, e.snap_real_home.clone(), e.home_dir.clone())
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

/// The person's home directory, from the startup snapshot.
pub fn home_dir() -> Option<PathBuf> {
    env().home_dir.clone()
}

/// The app's own XDG configuration directory (`dirs::config_dir()`), from the
/// startup snapshot.
pub fn app_config_dir() -> Option<PathBuf> {
    env().config_dir.clone()
}

/// The person's XDG downloads directory (`dirs::download_dir()`), from the
/// startup snapshot.
pub fn download_dir() -> Option<PathBuf> {
    env().download_dir.clone()
}

/// The desktop's configuration folder, usually `~/.config`.
pub fn config_dir() -> Option<PathBuf> {
    let e = env();
    pick(
        sandboxed(),
        is_flatpak()
            .then(|| e.host_xdg_config_home.clone())
            .flatten(),
        host_home_dir(),
        ".config",
        || e.config_dir.clone(),
    )
}

/// The desktop's data folder, usually `~/.local/share`.
pub fn data_dir() -> Option<PathBuf> {
    let e = env();
    pick(
        sandboxed(),
        is_flatpak().then(|| e.host_xdg_data_home.clone()).flatten(),
        host_home_dir(),
        ".local/share",
        || e.data_dir.clone(),
    )
}

/// The desktop's state folder, usually `~/.local/state`.
///
/// Flatpak has no `xdg-state` location, so the manifest grants the
/// default `~/.local/state/omarchy`: inside the sandbox the host's
/// `XDG_STATE_HOME` is not followed, since that folder would not be visible.
pub fn state_dir() -> Option<PathBuf> {
    let e = env();
    pick(sandboxed(), None, host_home_dir(), ".local/state", || {
        e.state_dir.clone()
    })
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
