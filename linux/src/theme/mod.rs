// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Where the interface takes its look from.
//!
//! TotalDrop has no look of its own on Linux: colours, light or dark,
//! accent, corner rounding, fonts, icons and motion all come from the
//! desktop (docs/tasarim.md, "Match the system one hundred percent"). This
//! module decides which desktop facility to follow and combines what they
//! report into one [`Look`]. Only the mark keeps its own colours.

pub mod color;
pub mod cosmic;
pub mod gtk;
pub mod host;
pub mod hyprland;
pub mod kde;
pub mod niri;
pub mod omarchy;
pub mod portal;

use std::io::Read;
use std::path::Path;

use color::Palette;

/// Maximum size of a single desktop theme file read into memory (#770).
pub(crate) const THEME_FILE_MAX: u64 = 1024 * 1024;

/// Read a regular UTF-8 file up to `limit` bytes, returning `None` for
/// special files (FIFOs, devices, directories) or files exceeding `limit` (#770).
pub(crate) fn read_bounded(path: &Path, limit: u64) -> Option<String> {
    read_bounded_counted(path, limit).0
}

/// Like [`read_bounded`], also returning bytes read before UTF-8 validation or
/// read failure so traversals can charge failed reads against their budget.
pub(crate) fn read_bounded_counted(path: &Path, limit: u64) -> (Option<String>, usize) {
    // Open with O_NONBLOCK so a FIFO swapped in at `path` (TOCTOU) cannot
    // block the calling thread during open; then check file type and size
    // directly on the opened descriptor (#770).
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK);
    }
    let Ok(file) = opts.open(path) else {
        return (None, 0);
    };
    let Ok(meta) = file.metadata() else {
        return (None, 0);
    };
    if !meta.is_file() || meta.len() > limit {
        return (None, 0);
    }
    let mut buf = Vec::with_capacity(usize::try_from(meta.len().min(limit)).unwrap_or(0));
    if file
        .take(limit.saturating_add(1))
        .read_to_end(&mut buf)
        .is_err()
    {
        return (None, buf.len());
    }
    let consumed = buf.len();
    if u64::try_from(consumed).unwrap_or(u64::MAX) > limit {
        return (None, consumed);
    }
    (String::from_utf8(buf).ok(), consumed)
}

/// Which facility gives the colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The active Omarchy theme's `colors.toml`.
    Omarchy,
    /// The Qt palette the platform theme hands every application: Plasma,
    /// qt6ct, hyprqt6engine, LXQt, Deepin or UKUI. The interface reads it directly.
    System,
    /// The GTK theme's colours (Adwaita on GNOME), with the portal's colour
    /// scheme and accent.
    Portal,
    /// Aurora only (forced with `TOTALDROP_THEME=aurora`).
    Aurora,
    /// The active COSMIC desktop RON theme.
    Cosmic,
}

impl Source {
    /// The name QML sees.
    pub fn name(self) -> &'static str {
        match self {
            Source::Omarchy => "omarchy",
            Source::System => "system",
            Source::Portal => "portal",
            Source::Aurora => "aurora",
            Source::Cosmic => "cosmic",
        }
    }
}

/// Facts about the session that decide the [`Source`].
#[derive(Clone, Debug, Default)]
pub struct Session {
    /// `TOTALDROP_THEME`, for testing a given path.
    pub forced: Option<String>,
    /// `XDG_CURRENT_DESKTOP`.
    pub desktop: String,
    /// `QT_QPA_PLATFORMTHEME`.
    pub platform_theme: String,
    /// An Omarchy theme folder exists.
    pub omarchy: bool,
}

impl Session {
    /// Read the facts from the startup environment snapshot.
    pub fn current() -> Self {
        let e = host::env();
        Self {
            forced: e.totaldrop_theme.clone(),
            desktop: e.xdg_current_desktop.clone(),
            platform_theme: e.qt_qpa_platformtheme.clone(),
            omarchy: omarchy::theme_dir().is_some(),
        }
    }

    /// Whether Budgie is running (does not override GTK theme with libadwaita).
    pub fn is_budgie(&self) -> bool {
        self.desktop
            .split(':')
            .any(|d| d.eq_ignore_ascii_case("budgie"))
    }

    /// A GNOME session: libadwaita's palette, whatever `gtk-theme` says (except Budgie).
    pub fn is_gnome(&self) -> bool {
        self.desktop
            .split(':')
            .any(|d| d.eq_ignore_ascii_case("gnome"))
            && !self.is_budgie()
    }

    /// A KDE Plasma session.
    pub fn is_kde(&self) -> bool {
        self.desktop
            .split(':')
            .any(|d| d.eq_ignore_ascii_case("kde"))
    }

    /// A COSMIC desktop session.
    pub fn is_cosmic(&self) -> bool {
        self.desktop
            .split(':')
            .any(|d| d.eq_ignore_ascii_case("cosmic"))
    }

    /// A platform theme that sets the Qt palette for every application.
    pub fn has_qt_palette(&self) -> bool {
        let t = self.platform_theme.to_ascii_lowercase();
        let known_themes = [
            "kde",
            "qt6ct",
            "qt5ct",
            "hyprqt6engine",
            "lxqt",
            "deepin",
            "dde",
            "ukui",
        ];
        let has_theme = known_themes
            .iter()
            .any(|known| t.split(';').any(|p| p.trim() == *known));
        let d = self.desktop.to_ascii_lowercase();
        let is_qt_desktop = ["lxqt", "deepin", "dde", "ukui"]
            .iter()
            .any(|known| d.split(':').any(|p| p.trim() == *known));
        has_theme || is_qt_desktop
    }

    /// Decide the source.
    pub fn source(&self) -> Source {
        match self.forced.as_deref() {
            Some("omarchy") => return Source::Omarchy,
            Some("system" | "kde") => return Source::System,
            Some("portal" | "hyprland") => return Source::Portal,
            Some("aurora") => return Source::Aurora,
            Some("cosmic") => return Source::Cosmic,
            _ => {}
        }
        if self.is_kde() {
            Source::System
        } else if self.is_cosmic() {
            Source::Cosmic
        } else if self.omarchy {
            Source::Omarchy
        } else if self.has_qt_palette() {
            Source::System
        } else {
            Source::Portal
        }
    }
}

/// Everything the interface needs, combined from all inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Where the colours come from.
    pub source: Source,
    /// The colours. With [`Source::System`] the interface takes the Qt
    /// palette instead; success and error still come from here.
    pub palette: Palette,
    /// Corner radius for cards and windows, in pixels.
    pub radius: i32,
    /// Corner radius for buttons and fields, in pixels.
    pub control_radius: i32,
    /// High-contrast theme accessibility toggle (WCAG AAA).
    pub high_contrast: bool,
    /// Animations should stop.
    pub reduced_motion: bool,
    /// Ask for `-symbolic` icons: freedesktop themes (Adwaita, Yaru,
    /// Papirus) keep their single-colour icons under that suffix. Breeze
    /// icons are single-colour under their plain names.
    pub symbolic_icons: bool,
}

/// What each input last reported.
#[derive(Clone, Debug)]
pub struct Inputs {
    /// The decided source.
    pub source: Source,
    /// The session is KDE Plasma.
    pub kde: bool,
    /// Last Omarchy theme read.
    pub omarchy: Option<Palette>,
    /// Last COSMIC theme read.
    pub cosmic: Option<cosmic::CosmicTheme>,
    /// The GTK palettes, light and dark, last read (portal source only).
    pub gtk: Option<[gtk::Gtk; 2]>,
    /// The GTK theme's name the portal last gave.
    pub gtk_theme: Option<String>,
    /// Last portal reading.
    pub portal: portal::Appearance,
    /// Last `kdeglobals` reading.
    pub kde_globals: kde::Globals,
    /// Hyprland's rounding, if Hyprland runs.
    pub hyprland_rounding: Option<i32>,
    /// Niri's corner rounding, if Niri runs.
    pub niri_rounding: Option<i32>,
}

/// The GTK palettes for `session`, light then dark. `theme` is the GTK
/// theme's name if the portal gave it.
pub fn gtk_palettes(session: &Session, theme: Option<&str>) -> [gtk::Gtk; 2] {
    let name = theme.map(str::to_owned).or_else(gtk::settings_theme);
    let gnome = session.is_gnome();
    [false, true].map(|dark| gtk::palette(dark, name.as_deref(), gnome))
}

/// Breeze's frame radius.
const BREEZE_RADIUS: i32 = 5;
/// Rounding used where the desktop says nothing (GNOME's cards).
const DEFAULT_RADIUS: i32 = 12;

impl Inputs {
    /// Start from what can be read without waiting.
    pub fn new(session: &Session) -> Self {
        let source = session.source();
        Self {
            source,
            kde: session.is_kde(),
            omarchy: if source == Source::Omarchy {
                omarchy::theme_dir().and_then(|d| omarchy::read(&d))
            } else {
                None
            },
            cosmic: if source == Source::Cosmic {
                cosmic::read()
            } else {
                None
            },
            gtk: (source == Source::Portal).then(|| gtk_palettes(session, None)),
            gtk_theme: None,
            portal: portal::Appearance::default(),
            kde_globals: if session.is_kde() {
                kde::read()
            } else {
                kde::Globals::default()
            },
            hyprland_rounding: None,
            niri_rounding: if niri::running() {
                niri::read_rounding()
            } else {
                None
            },
        }
    }

    /// Combine the inputs.
    pub fn look(&self) -> Look {
        let portal_dark = self.portal.dark;
        let mut high_contrast = self.portal.high_contrast;

        let mut palette = match self.source {
            Source::Cosmic => match &self.cosmic {
                Some(c) => {
                    if c.is_high_contrast {
                        high_contrast = true;
                    }
                    c.palette()
                }
                None => {
                    let dark = portal_dark.unwrap_or(true);
                    match self.portal.accent {
                        Some(a) => Palette::aurora(dark).with_accent(a),
                        None => Palette::aurora(dark),
                    }
                }
            },
            Source::Omarchy => self
                .omarchy
                .unwrap_or_else(|| Palette::aurora(portal_dark.unwrap_or(true))),
            Source::Portal => {
                let dark = portal_dark.unwrap_or(false);
                match (self.gtk, self.portal.accent) {
                    (Some([light, dark_g]), accent) => {
                        let g = if dark { dark_g } else { light };
                        let mut p = g.palette;
                        // An accent the theme or the person's gtk.css names
                        // wins, as in GTK; the portal always reports one.
                        if let Some(a) = accent.filter(|_| !g.own_accent) {
                            p.accent = a;
                            p.accent_text = gtk::accent_text(a, &p);
                        }
                        p
                    }
                    (None, Some(a)) => Palette::aurora(dark).with_accent(a),
                    (None, None) => Palette::aurora(dark),
                }
            }
            Source::System | Source::Aurora => Palette::aurora(portal_dark.unwrap_or(false)),
        };
        if self.source == Source::System {
            if let Some(p) = self.kde_globals.positive {
                palette.success = p;
            }
            if let Some(n) = self.kde_globals.negative {
                palette.error = n;
            }
        }
        if high_contrast {
            palette = palette.with_high_contrast();
        }

        let (radius, control_radius) = match (
            self.source,
            self.kde,
            self.hyprland_rounding,
            self.niri_rounding,
        ) {
            (Source::Cosmic, _, _, _) => {
                let radii = self
                    .cosmic
                    .as_ref()
                    .map(|c| c.corner_radii)
                    .unwrap_or_default();
                (radii.radius_m, radii.radius_s)
            }
            (_, true, _, _) => (BREEZE_RADIUS, BREEZE_RADIUS),
            (_, false, Some(r), _) => (r, r.min(6)),
            (_, false, None, Some(r)) => (r, r.min(6)),
            (_, false, None, None) => (DEFAULT_RADIUS, 6),
        };

        Look {
            source: self.source,
            palette,
            radius,
            control_radius,
            high_contrast,
            reduced_motion: self.portal.reduced_motion || self.kde_globals.animations_off,
            symbolic_icons: !self.kde,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(desktop: &str, qpa: &str, omarchy: bool) -> Session {
        Session {
            forced: None,
            desktop: desktop.into(),
            platform_theme: qpa.into(),
            omarchy,
        }
    }

    #[test]
    fn picks_the_source() {
        assert_eq!(session("KDE", "", true).source(), Source::System);
        assert_eq!(session("Hyprland", "", true).source(), Source::Omarchy);
        assert_eq!(
            session("Hyprland", "hyprqt6engine", false).source(),
            Source::System
        );
        assert_eq!(session("Hyprland", "", false).source(), Source::Portal);
        assert_eq!(session("GNOME", "", false).source(), Source::Portal);
        assert_eq!(session("COSMIC", "", false).source(), Source::Cosmic);
        assert_eq!(session("LXQt", "", false).source(), Source::System);
        assert_eq!(session("Budgie:GNOME", "", false).source(), Source::Portal);
        assert!(!session("Budgie:GNOME", "", false).is_gnome());
        assert!(session("GNOME", "", false).is_gnome());
        let mut s = session("Hyprland", "", true);
        s.forced = Some("portal".into());
        assert_eq!(s.source(), Source::Portal);
    }

    #[test]
    fn radius_follows_the_desktop() {
        let mut i = Inputs::new(&session("Hyprland", "", false));
        i.niri_rounding = None;
        assert_eq!(i.look().radius, DEFAULT_RADIUS);
        i.niri_rounding = Some(14);
        assert_eq!(i.look().radius, 14);
        i.hyprland_rounding = Some(0);
        assert_eq!(i.look().radius, 0);
        i.kde = true;
        assert_eq!(i.look().radius, BREEZE_RADIUS);
    }

    #[test]
    fn gtk_desktops_take_gtk_colours() {
        let mut i = Inputs::new(&session("GNOME", "", false));
        i.gtk = Some(plain_gtk());
        i.portal.dark = Some(true);
        assert_eq!(i.look().palette.background.hex(), "#222226");
        i.portal.dark = Some(false);
        assert_eq!(i.look().palette.background.hex(), "#fafafb");
        // Not Aurora's lavender (#170, #174).
        assert_ne!(
            i.look().palette.background,
            Palette::aurora(false).background
        );
    }

    /// Adwaita with nothing on top, whatever files this machine has.
    fn plain_gtk() -> [gtk::Gtk; 2] {
        [false, true].map(|dark| gtk::Gtk {
            palette: gtk::adwaita(dark),
            own_accent: false,
        })
    }

    #[test]
    fn a_themes_own_accent_beats_the_portals() {
        let mut i = Inputs::new(&session("Hyprland", "", false));
        let mut g = plain_gtk();
        g[0].palette.accent = color::Rgb(0x52, 0x94, 0xe2);
        g[0].own_accent = true;
        i.gtk = Some(g);
        i.portal.dark = Some(false);
        i.portal.accent = Some(color::Rgb(53, 132, 228));
        assert_eq!(i.look().palette.accent.hex(), "#5294e2");
        i.gtk = Some(plain_gtk());
        assert_eq!(i.look().palette.accent.hex(), "#3584e4");
    }

    #[test]
    fn portal_accent_and_scheme() {
        let mut i = Inputs::new(&session("GNOME", "", false));
        i.gtk = Some(plain_gtk());
        i.portal = portal::Appearance {
            dark: Some(true),
            accent: Some(color::Rgb(53, 132, 228)),
            high_contrast: false,
            reduced_motion: true,
        };
        let look = i.look();
        assert!(look.palette.dark);
        assert_eq!(look.palette.accent.hex(), "#3584e4");
        assert!(look.reduced_motion);
    }

    #[test]
    fn cosmic_missing_files_fall_back_to_portal_scheme_and_accent() {
        let mut i = Inputs::new(&session("COSMIC", "", false));
        i.cosmic = None;
        i.portal.dark = Some(false);
        i.portal.accent = Some(color::Rgb(0xe0, 0x1b, 0x24));
        let look = i.look();
        assert!(!look.palette.dark);
        assert_eq!(look.palette.accent.hex(), "#e01b24");
    }

    #[test]
    fn read_bounded_enforces_size_and_file_type() {
        let d = std::env::temp_dir().join(format!("totaldrop-theme-bound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let small = d.join("small.txt");
        let big = d.join("big.txt");
        std::fs::write(&small, "hello").unwrap();
        std::fs::write(&big, "0123456789").unwrap();
        assert_eq!(read_bounded(&small, 8).as_deref(), Some("hello"));
        assert_eq!(read_bounded(&big, 8), None);
        assert_eq!(read_bounded(&d, 64), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn read_bounded_rejects_fifo_without_blocking() {
        let d = std::env::temp_dir().join(format!("totaldrop-theme-fifo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let fifo = d.join("theme.conf");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(status.success(), "mkfifo failed");
        assert_eq!(read_bounded(&fifo, THEME_FILE_MAX), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
