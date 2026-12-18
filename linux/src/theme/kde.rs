// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! KDE Plasma.
//!
//! Plasma's Qt platform theme already gives every Qt application its
//! palette, accent included, and updates it live. Two things it does not
//! carry come from KDE's globals: the positive and negative text colours
//! (for success and error) and whether animations are turned off.
//!
//! Where `xdg-desktop-portal-kde` serves `org.kde.kdeglobals.*` over the
//! Settings portal ([`super::portal::kde_globals`]), those values update
//! live inside Flatpak without bind-mounting `kdeglobals` (#299). Reading
//! `~/.config/kdeglobals` directly remains as the fallback outside the
//! sandbox.

use std::path::PathBuf;

use super::color::Rgb;

/// `~/.config/kdeglobals`.
pub fn kdeglobals() -> Option<PathBuf> {
    super::host::config_dir().map(|d| d.join("kdeglobals"))
}

/// What TotalDrop takes from `kdeglobals`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Globals {
    /// `[Colors:Window] ForegroundPositive`.
    pub positive: Option<Rgb>,
    /// `[Colors:Window] ForegroundNegative`.
    pub negative: Option<Rgb>,
    /// `[KDE] AnimationDurationFactor` is 0.
    pub animations_off: bool,
}

/// Parse `[KDE] AnimationDurationFactor`: `Some(true)` when animations are
/// turned off (`<= 0`), `Some(false)` when positive, `None` when unreadable.
pub fn parse_animation_factor(value: &str) -> Option<bool> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|f| f.is_finite())
        .map(|f| f <= 0.0)
}

/// Read `kdeglobals`, or nothing if it is missing.
pub fn read() -> Globals {
    kdeglobals()
        .and_then(|p| super::read_bounded(&p, super::THEME_FILE_MAX))
        .map(|t| parse(&t))
        .unwrap_or_default()
}

/// Parse the INI text of `kdeglobals`.
pub fn parse(text: &str) -> Globals {
    let mut out = Globals::default();
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match (section, key) {
            ("Colors:Window", "ForegroundPositive") => out.positive = Rgb::parse_kde(value),
            ("Colors:Window", "ForegroundNegative") => out.negative = Rgb::parse_kde(value),
            ("KDE", "AnimationDurationFactor") => {
                out.animations_off = parse_animation_factor(value).unwrap_or(false);
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_breeze_dark() {
        let g = parse(
            "[Colors:View]\nForegroundPositive=1,1,1\n\n[Colors:Window]\nBackgroundNormal=32,35,38\nForegroundNegative=218,68,83\nForegroundPositive=39,174,96\n\n[KDE]\nAnimationDurationFactor=0\n",
        );
        assert_eq!(g.positive, Some(Rgb(39, 174, 96)));
        assert_eq!(g.negative, Some(Rgb(218, 68, 83)));
        assert!(g.animations_off);
    }

    #[test]
    fn animations_default_on() {
        assert!(!parse("[KDE]\nAnimationDurationFactor=0.5\n").animations_off);
        assert!(!parse("").animations_off);
        assert_eq!(parse_animation_factor("0"), Some(true));
        assert_eq!(parse_animation_factor(" 0.0 "), Some(true));
        assert_eq!(parse_animation_factor("-1"), Some(true));
        assert_eq!(parse_animation_factor("0.5"), Some(false));
        assert_eq!(parse_animation_factor("NaN"), None);
        assert_eq!(parse_animation_factor("inf"), None);
        assert_eq!(parse_animation_factor("fast"), None);
    }
}
