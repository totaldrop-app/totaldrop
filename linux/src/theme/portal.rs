// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! xdg-desktop-portal appearance settings: colour scheme, accent colour and
//! reduced motion. Every desktop that ships a portal backend answers these
//! (GNOME, Hyprland through the GTK backend, KDE, COSMIC and others).

use ashpd::desktop::settings::{
    APPEARANCE_NAMESPACE, ColorScheme, Contrast, ReducedMotion, Settings,
};
use futures_util::StreamExt;

use super::color::Rgb;
use super::kde;

const GNOME_INTERFACE: &str = "org.gnome.desktop.interface";
const GNOME_A11Y_INTERFACE: &str = "org.gnome.desktop.a11y.interface";
const CINNAMON_INTERFACE: &str = "org.cinnamon.desktop.interface";
const MATE_INTERFACE: &str = "org.mate.interface";
const KDE_COLORS_WINDOW: &str = "org.kde.kdeglobals.Colors:Window";
const KDE_GENERAL: &str = "org.kde.kdeglobals.General";
const KDE_GROUP: &str = "org.kde.kdeglobals.KDE";

/// GNOME's named accents, as libadwaita draws them.
pub fn gnome_accent(name: &str) -> Option<Rgb> {
    let hex = match name {
        "blue" => "#3584e4",
        "teal" => "#2190a4",
        "green" => "#3a944a",
        "yellow" => "#c88800",
        "orange" => "#ed5b00",
        "red" => "#e62d42",
        "pink" => "#d56199",
        "purple" => "#9141ac",
        "slate" => "#6f8396",
        _ => return None,
    };
    Rgb::parse(hex)
}

/// What the portal says.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Appearance {
    /// `Some(true)` for dark, `Some(false)` for light, `None` for no preference.
    pub dark: Option<bool>,
    /// The person's accent colour, if the desktop has one.
    pub accent: Option<Rgb>,
    /// High-contrast theme accessibility toggle (WCAG AAA).
    pub high_contrast: bool,
    /// Animations should stop.
    pub reduced_motion: bool,
}

async fn read(s: &Settings) -> Appearance {
    let dark = match s.color_scheme().await {
        Ok(ColorScheme::PreferDark) => Some(true),
        Ok(ColorScheme::PreferLight) => Some(false),
        _ => None,
    };
    let accent = match s.accent_color().await {
        Ok(c) => Rgb::from_unit(c.red(), c.green(), c.blue()),
        // Older GTK backends (as on Hyprland) only pass GNOME's own key.
        Err(_) => s
            .read::<String>(GNOME_INTERFACE, "accent-color")
            .await
            .ok()
            .and_then(|name| gnome_accent(&name)),
    };
    let high_contrast = match s.contrast().await {
        Ok(Contrast::High) => true,
        _ => match s.read::<bool>(GNOME_A11Y_INTERFACE, "high-contrast").await {
            Ok(v) => v,
            Err(_) => s
                .read::<u32>(GNOME_A11Y_INTERFACE, "high-contrast")
                .await
                .map(|v| v == 1)
                .unwrap_or(false),
        },
    };
    let reduced_motion = match s.reduced_motion().await {
        Ok(r) => r == ReducedMotion::ReducedMotion,
        Err(_) => s
            .read::<bool>(GNOME_INTERFACE, "enable-animations")
            .await
            .is_ok_and(|on| !on),
    };
    Appearance {
        dark,
        accent,
        high_contrast,
        reduced_motion,
    }
}

/// Whether a portal `SettingChanged` signal can change TotalDrop's
/// [`kde::Globals`] (`ForegroundPositive`, `ForegroundNegative`, or
/// `AnimationDurationFactor`) (#299).
pub fn is_kde_globals_change(namespace: &str, key: &str) -> bool {
    matches!(
        (namespace, key),
        (
            KDE_COLORS_WINDOW,
            "ForegroundPositive" | "ForegroundNegative"
        ) | (KDE_GROUP, "AnimationDurationFactor")
            | (KDE_GENERAL, "ColorScheme")
            | (APPEARANCE_NAMESPACE, "color-scheme" | "reduced-motion")
    )
}

async fn read_kde_animation_off(s: &Settings) -> Option<bool> {
    if let Ok(raw) = s.read::<String>(KDE_GROUP, "AnimationDurationFactor").await {
        return kde::parse_animation_factor(&raw);
    }
    s.read::<f64>(KDE_GROUP, "AnimationDurationFactor")
        .await
        .ok()
        .filter(|f| f.is_finite())
        .map(|f| f <= 0.0)
}

async fn read_kde_globals(s: &Settings) -> Option<kde::Globals> {
    let positive_raw = s
        .read::<String>(KDE_COLORS_WINDOW, "ForegroundPositive")
        .await;
    let negative_raw = s
        .read::<String>(KDE_COLORS_WINDOW, "ForegroundNegative")
        .await;
    let anim_off = read_kde_animation_off(s).await;
    // Detect `xdg-desktop-portal-kde` even when a Plasma scheme omits custom
    // positive/negative entries or leaves AnimationDurationFactor at default,
    // so switching back to defaults clears previously cached values (#299).
    let has_portal_kde = positive_raw.is_ok()
        || negative_raw.is_ok()
        || anim_off.is_some()
        || s.read::<String>(KDE_GENERAL, "ColorScheme").await.is_ok();
    if !has_portal_kde {
        return None;
    }
    Some(kde::Globals {
        positive: positive_raw.ok().and_then(|v| Rgb::parse_kde(&v)),
        negative: negative_raw.ok().and_then(|v| Rgb::parse_kde(&v)),
        animations_off: anim_off.unwrap_or(false),
    })
}

/// Read KDE's `kdeglobals` theme fields (`org.kde.kdeglobals.*`) through the
/// Settings portal, returning `None` when the portal does not expose KDE
/// namespaces (#299).
pub async fn kde_globals() -> Option<kde::Globals> {
    let s = Settings::new().await.ok()?;
    read_kde_globals(&s).await
}

/// Watch `org.kde.kdeglobals.*` changes through the Settings portal and call
/// `on_change` whenever TotalDrop's KDE fields change (#299). Returns if the
/// portal is missing or goes away.
pub async fn watch_kde_globals(mut on_change: impl FnMut(kde::Globals)) {
    let Ok(s) = Settings::new().await else { return };
    let changes = s.receive_setting_changed().await;
    let mut last = read_kde_globals(&s).await;
    if let Some(g) = last {
        on_change(g);
    }
    let Ok(mut changes) = changes else {
        return;
    };
    while let Some(setting) = changes.next().await {
        if !is_kde_globals_change(setting.namespace(), setting.key()) {
            continue;
        }
        if let Some(now) = read_kde_globals(&s).await
            && Some(now) != last
        {
            last = Some(now);
            on_change(now);
        }
    }
}

/// The GTK theme's name (`gtk-theme`), checking GNOME, Cinnamon, and MATE
/// interface settings.
async fn read_gtk_theme(s: &Settings, preferred_ns: Option<&str>) -> Option<String> {
    if let Some(ns) = preferred_ns
        && let Ok(name) = s.read::<String>(ns, "gtk-theme").await
    {
        return Some(name);
    }
    for ns in [GNOME_INTERFACE, CINNAMON_INTERFACE, MATE_INTERFACE] {
        if preferred_ns == Some(ns) {
            continue;
        }
        if let Ok(name) = s.read::<String>(ns, "gtk-theme").await {
            return Some(name);
        }
    }
    None
}

pub async fn gtk_theme() -> Option<String> {
    let s = Settings::new().await.ok()?;
    read_gtk_theme(&s, None).await
}

/// Call `on_change` with the GTK theme's name each time it changes, as
/// GNOME Tweaks, nwg-look, Cinnamon, MATE or `gsettings` set it. Returns if the
/// portal is missing or goes away.
pub async fn watch_gtk_theme(mut on_change: impl FnMut(Option<String>)) {
    let Ok(s) = Settings::new().await else { return };
    let Ok(mut changes) = s.receive_setting_changed().await else {
        return;
    };
    while let Some(setting) = changes.next().await {
        let ns = setting.namespace();
        if (ns == GNOME_INTERFACE || ns == CINNAMON_INTERFACE || ns == MATE_INTERFACE)
            && setting.key() == "gtk-theme"
        {
            on_change(read_gtk_theme(&s, Some(ns)).await);
        }
    }
}

/// Read the appearance once.
pub async fn current() -> Option<Appearance> {
    let s = Settings::new().await.ok()?;
    Some(read(&s).await)
}

/// Read the appearance now and call `on_change` with it, then again after
/// every change. Returns if the portal is missing or goes away.
pub async fn watch(mut on_change: impl FnMut(Appearance)) {
    let Ok(s) = Settings::new().await else { return };
    let mut last = read(&s).await;
    on_change(last);
    let Ok(mut changes) = s.receive_setting_changed().await else {
        return;
    };
    while let Some(setting) = changes.next().await {
        if setting.namespace() != APPEARANCE_NAMESPACE
            && setting.namespace() != GNOME_INTERFACE
            && setting.namespace() != GNOME_A11Y_INTERFACE
        {
            continue;
        }
        let now = read(&s).await;
        if now != last {
            last = now;
            on_change(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_kde_portal_changes() {
        assert!(is_kde_globals_change(
            "org.kde.kdeglobals.Colors:Window",
            "ForegroundPositive"
        ));
        assert!(is_kde_globals_change(
            "org.kde.kdeglobals.Colors:Window",
            "ForegroundNegative"
        ));
        assert!(is_kde_globals_change(
            "org.kde.kdeglobals.KDE",
            "AnimationDurationFactor"
        ));
        assert!(is_kde_globals_change(
            "org.kde.kdeglobals.General",
            "ColorScheme"
        ));
        assert!(is_kde_globals_change(APPEARANCE_NAMESPACE, "color-scheme"));
        assert!(is_kde_globals_change(
            APPEARANCE_NAMESPACE,
            "reduced-motion"
        ));
        assert!(!is_kde_globals_change(
            "org.kde.kdeglobals.Colors:View",
            "ForegroundPositive"
        ));
        assert!(!is_kde_globals_change("org.kde.kdeglobals.General", "font"));
        assert!(!is_kde_globals_change(GNOME_INTERFACE, "gtk-theme"));
    }
}
