// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! COSMIC desktop theme support.
//!
//! Reads COSMIC's RON configuration files from `$HOST_XDG_CONFIG_HOME/cosmic/`
//! or `~/.config/cosmic/` for dark/light mode, palette colours, high contrast,
//! and corner rounding metrics.

use std::path::{Path, PathBuf};

use crate::theme::color::{Palette, Rgb, best_text};
use crate::theme::host;

/// Standard corner radii metrics used in the COSMIC desktop design system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CornerRadii {
    pub radius_0: i32,
    pub radius_xs: i32,
    pub radius_s: i32,
    pub radius_m: i32,
    pub radius_l: i32,
    pub radius_xl: i32,
}

impl Default for CornerRadii {
    fn default() -> Self {
        Self {
            radius_0: 0,
            radius_xs: 4,
            radius_s: 8,
            radius_m: 12,
            radius_l: 16,
            radius_xl: 20,
        }
    }
}

/// A parsed COSMIC desktop theme.
#[derive(Clone, Debug, PartialEq)]
pub struct CosmicTheme {
    /// Dark theme preference.
    pub is_dark: bool,
    /// High-contrast theme accessibility toggle.
    pub is_high_contrast: bool,
    /// Corner radii metrics.
    pub corner_radii: CornerRadii,
    /// Accent colour.
    pub accent: Option<Rgb>,
    /// Background surface colour.
    pub background: Option<Rgb>,
    /// Primary button/container colour.
    pub primary: Option<Rgb>,
    /// Secondary container colour.
    pub secondary: Option<Rgb>,
    /// Destructive (error) colour.
    pub destructive: Option<Rgb>,
    /// Success colour.
    pub success: Option<Rgb>,
    /// Warning colour.
    pub warning: Option<Rgb>,
}

impl Default for CosmicTheme {
    fn default() -> Self {
        Self {
            is_dark: true,
            is_high_contrast: false,
            corner_radii: CornerRadii::default(),
            accent: None,
            background: None,
            primary: None,
            secondary: None,
            destructive: None,
            success: None,
            warning: None,
        }
    }
}

impl CosmicTheme {
    /// Convert this COSMIC theme into TotalDrop's [`Palette`].
    pub fn palette(&self) -> Palette {
        let dark = self.is_dark;
        let bg = self.background.unwrap_or(if dark {
            Rgb(36, 34, 32)
        } else {
            Rgb(246, 246, 246)
        });
        let is_dark_resolved = bg.is_dark();

        let raised = self
            .primary
            .or(self.secondary)
            .unwrap_or(if is_dark_resolved {
                Rgb(50, 48, 46)
            } else {
                Rgb(255, 255, 255)
            });

        let ink = if is_dark_resolved {
            Rgb(255, 255, 255)
        } else {
            Rgb(30, 30, 30)
        };
        let muted = if is_dark_resolved {
            Rgb(166, 166, 168)
        } else {
            Rgb(110, 110, 113)
        };
        let rule = if is_dark_resolved {
            Rgb(62, 62, 66)
        } else {
            Rgb(220, 220, 222)
        };
        let accent = self.accent.unwrap_or(Rgb(53, 132, 228));
        let accent_text = best_text(accent, &[bg, ink, Rgb::WHITE, Rgb::BLACK]);
        let success = self.success.unwrap_or(if is_dark_resolved {
            Rgb(120, 233, 171)
        } else {
            Rgb(27, 133, 83)
        });
        let error = self.destructive.unwrap_or(if is_dark_resolved {
            Rgb(255, 147, 140)
        } else {
            Rgb(192, 28, 40)
        });

        let mut p = Palette {
            dark: is_dark_resolved,
            background: bg,
            raised,
            ink,
            muted,
            rule,
            accent,
            accent_text,
            success,
            error,
        };

        if self.is_high_contrast {
            p = p.with_high_contrast();
        }

        p
    }
}

/// The base configuration directory for the COSMIC desktop.
pub fn cosmic_dir() -> Option<PathBuf> {
    host::config_dir().map(|d| d.join("cosmic"))
}

/// Strip line comments (`//...`) and block comments (`/*...*/`) from input.
fn strip_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' {
            match chars.peek() {
                Some('/') => {
                    // Line comment
                    chars.next();
                    for next_c in chars.by_ref() {
                        if next_c == '\n' {
                            out.push('\n');
                            break;
                        }
                    }
                }
                Some('*') => {
                    // Block comment
                    chars.next();
                    let mut prev = ' ';
                    for next_c in chars.by_ref() {
                        if prev == '*' && next_c == '/' {
                            break;
                        }
                        prev = next_c;
                    }
                }
                _ => out.push(c),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Parse a boolean from a RON value string.
pub fn parse_ron_bool(s: &str) -> Option<bool> {
    let clean = strip_comments(s);
    for word in clean
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
    {
        if word.eq_ignore_ascii_case("true") {
            return Some(true);
        }
        if word.eq_ignore_ascii_case("false") {
            return Some(false);
        }
    }
    None
}

/// Locate a named RON field (`field: value`) on an identifier boundary and
/// return the trimmed remainder immediately following `:`.
fn find_ron_field<'a>(clean: &'a str, field: &str) -> Option<&'a str> {
    let mut offset = 0;
    while let Some(rel) = clean[offset..].find(field) {
        let start = offset + rel;
        let end = start + field.len();
        let before_ok = clean[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if before_ok && let Some(rest) = clean[end..].trim_start().strip_prefix(':') {
            return Some(rest.trim_start());
        }
        offset = end;
    }
    None
}

/// Parse a single finite RON floating-point or integer literal (including
/// optional sign and scientific notation like `1.5e-4`) at the start of `s`.
fn parse_leading_ron_number(s: &str) -> Option<(f64, usize)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    if matches!(bytes.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    let mut has_digit = false;
    while matches!(bytes.get(i), Some(b'0'..=b'9')) {
        has_digit = true;
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while matches!(bytes.get(i), Some(b'0'..=b'9')) {
            has_digit = true;
            i += 1;
        }
    }
    if !has_digit {
        return None;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let exp_start = i;
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let mut exp_digits = false;
        while matches!(bytes.get(i), Some(b'0'..=b'9')) {
            exp_digits = true;
            i += 1;
        }
        if !exp_digits {
            i = exp_start;
        }
    }
    let v = s.get(..i)?.parse::<f64>().ok()?;
    v.is_finite().then_some((v, i))
}

fn channels_to_rgb(r: f64, g: f64, b: f64) -> Option<Rgb> {
    // COSMIC stores sRGB channels as unit floats [0.0, 1.0], occasionally
    // slightly outside [0.0, 1.0] due to Oklab/sRGB gamut conversion rounding.
    if (-0.5..=1.5).contains(&r) && (-0.5..=1.5).contains(&g) && (-0.5..=1.5).contains(&b) {
        Rgb::from_unit(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0))
    } else {
        Some(Rgb(
            (r.clamp(0.0, 255.0)).round() as u8,
            (g.clamp(0.0, 255.0)).round() as u8,
            (b.clamp(0.0, 255.0)).round() as u8,
        ))
    }
}

/// Parse an RGB colour from a RON value string.
///
/// Supports:
/// - Hex strings: `"#rrggbb"`, `"#rrggbbaa"`, `0xrrggbb`
/// - Named struct fields: `(red: 0.2, green: 0.5, blue: 0.9, ...)` or `(r: ..., g: ..., b: ...)`
/// - Positional tuples: `(0.2, 0.5, 0.9, 1.0)` or `(255, 128, 0)`
pub fn parse_ron_color(s: &str) -> Option<Rgb> {
    let clean = strip_comments(s);
    let trimmed = clean.trim();

    // Check for hex string
    if let Some(rgb) = Rgb::parse(trimmed) {
        return Some(rgb);
    }

    // Try finding named fields like red:, green:, blue: or r:, g:, b:
    let parse_channel = |field_names: &[&str]| -> Option<f64> {
        for field in field_names {
            if let Some(rest) = find_ron_field(&clean, field)
                && let Some((v, _)) = parse_leading_ron_number(rest)
            {
                return Some(v);
            }
        }
        None
    };

    let r_opt = parse_channel(&["red", "r"]);
    let g_opt = parse_channel(&["green", "g"]);
    let b_opt = parse_channel(&["blue", "b"]);

    if let (Some(r), Some(g), Some(b)) = (r_opt, g_opt, b_opt) {
        return channels_to_rgb(r, g, b);
    }

    // Try positional tuple: `(r, g, b)`
    let mut numbers = Vec::new();
    let bytes = clean.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let prev_ident = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
        if !prev_ident
            && matches!(bytes[i], b'0'..=b'9' | b'-' | b'+')
            && let Some((v, consumed)) = parse_leading_ron_number(&clean[i..])
        {
            numbers.push(v);
            i += consumed;
            continue;
        }
        i += 1;
    }

    if numbers.len() >= 3 {
        return channels_to_rgb(numbers[0], numbers[1], numbers[2]);
    }

    None
}

/// Parse corner radii metrics from a RON string.
///
/// Accepts both scalar fields (`radius_s: 8`) and COSMIC's 4-corner tuple/array
/// form (`radius_s: (8.0, 8.0, 8.0, 8.0)` or `[8.0, 8.0, 8.0, 8.0]`).
pub fn parse_ron_corner_radii(s: &str) -> CornerRadii {
    let clean = strip_comments(s);
    let mut radii = CornerRadii::default();

    let parse_field = |field: &str| -> Option<i32> {
        let rest = find_ron_field(&clean, field)?;
        let rest = rest.trim_start_matches(['(', '[']).trim_start();
        let (v, _) = parse_leading_ron_number(rest)?;
        Some((v.round() as i32).clamp(0, 64))
    };

    if let Some(v) = parse_field("radius_0") {
        radii.radius_0 = v;
    }
    if let Some(v) = parse_field("radius_xs") {
        radii.radius_xs = v;
    }
    if let Some(v) = parse_field("radius_s") {
        radii.radius_s = v;
    }
    if let Some(v) = parse_field("radius_m") {
        radii.radius_m = v;
    }
    if let Some(v) = parse_field("radius_l") {
        radii.radius_l = v;
    }
    if let Some(v) = parse_field("radius_xl") {
        radii.radius_xl = v;
    }

    radii
}

/// Read whether the COSMIC desktop is configured for dark mode.
pub fn read_is_dark(cosmic_dir: &Path) -> bool {
    let mode_path = cosmic_dir.join("com.system76.CosmicTheme.Mode/v1/is_dark");
    if let Some(text) = super::read_bounded(&mode_path, super::THEME_FILE_MAX) {
        parse_ron_bool(&text).unwrap_or(true)
    } else {
        true
    }
}

/// Read the active COSMIC theme from `$HOST_XDG_CONFIG_HOME/cosmic/`.
pub fn read() -> Option<CosmicTheme> {
    let dir = cosmic_dir()?;
    if !dir.exists() {
        return None;
    }
    Some(read_from_dir(&dir))
}

/// Read the theme from the given COSMIC configuration directory.
pub fn read_from_dir(dir: &Path) -> CosmicTheme {
    let is_dark = read_is_dark(dir);
    let sub = if is_dark {
        "com.system76.CosmicTheme.Dark/v1"
    } else {
        "com.system76.CosmicTheme.Light/v1"
    };
    let theme_dir = dir.join(sub);

    let read_val = |key: &str| -> Option<String> {
        let p = theme_dir.join(key);
        super::read_bounded(&p, super::THEME_FILE_MAX)
    };

    let is_high_contrast = read_val("is_high_contrast")
        .and_then(|s| parse_ron_bool(&s))
        .unwrap_or(false);

    let corner_radii = read_val("corner_radii")
        .map(|s| parse_ron_corner_radii(&s))
        .unwrap_or_default();

    let accent = read_val("accent").and_then(|s| parse_ron_color(&s));
    let background = read_val("background").and_then(|s| parse_ron_color(&s));
    let primary = read_val("primary").and_then(|s| parse_ron_color(&s));
    let secondary = read_val("secondary").and_then(|s| parse_ron_color(&s));
    let destructive = read_val("destructive").and_then(|s| parse_ron_color(&s));
    let success = read_val("success").and_then(|s| parse_ron_color(&s));
    let warning = read_val("warning").and_then(|s| parse_ron_color(&s));

    CosmicTheme {
        is_dark,
        is_high_contrast,
        corner_radii,
        accent,
        background,
        primary,
        secondary,
        destructive,
        success,
        warning,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ron_bool() {
        assert_eq!(parse_ron_bool("true"), Some(true));
        assert_eq!(parse_ron_bool("false"), Some(false));
        assert_eq!(parse_ron_bool("(is_dark: true)"), Some(true));
        assert_eq!(parse_ron_bool("/* comment */ false"), Some(false));
        assert_eq!(parse_ron_bool("invalid"), None);
    }

    #[test]
    fn parses_ron_colors() {
        assert_eq!(parse_ron_color("#3584e4"), Some(Rgb(0x35, 0x84, 0xe4)));
        let named = "(red: 0.2, green: 0.5, blue: 0.8, alpha: 1.0)";
        let c = parse_ron_color(named).expect("parses named float");
        assert_eq!(c, Rgb(51, 128, 204));

        let int_named = "Rgba((r: 255, g: 128, b: 0))";
        assert_eq!(parse_ron_color(int_named), Some(Rgb(255, 128, 0)));

        let tuple = "(0.0, 1.0, 0.0)";
        assert_eq!(parse_ron_color(tuple), Some(Rgb(0, 255, 0)));
    }

    #[test]
    fn parses_ron_corner_radii() {
        let text =
            "(radius_0: 0, radius_xs: 4, radius_s: 8, radius_m: 16, radius_l: 24, radius_xl: 32)";
        let radii = parse_ron_corner_radii(text);
        assert_eq!(radii.radius_s, 8);
        assert_eq!(radii.radius_m, 16);
    }

    #[test]
    fn parses_ron_colors_edge_cases() {
        assert_eq!(parse_ron_color("#3584e4ff"), Some(Rgb(0x35, 0x84, 0xe4)));
        assert_eq!(
            parse_ron_color("/* color */ // hex\n#112233"),
            Some(Rgb(0x11, 0x22, 0x33))
        );
        assert_eq!(parse_ron_color("(255, 128, 0)"), Some(Rgb(255, 128, 0)));
        assert_eq!(parse_ron_color("(0.2, 0.4, 0.8)"), Some(Rgb(51, 102, 204)));
        assert_eq!(
            parse_ron_color("(r: 10, g: 20, b: 30)"),
            Some(Rgb(10, 20, 30))
        );
    }

    #[test]
    fn parses_ron_corner_radii_bounds() {
        let clamped = "(radius_s: -5, radius_m: 100)";
        let radii = parse_ron_corner_radii(clamped);
        assert_eq!(radii.radius_s, 0);
        assert_eq!(radii.radius_m, 64);

        let missing = "()";
        let radii = parse_ron_corner_radii(missing);
        assert_eq!(radii.radius_s, 8);
        assert_eq!(radii.radius_m, 12);
    }

    #[test]
    fn parses_libcosmic_tuple_radii_and_adversarial_ron() {
        // Real libcosmic 4-corner tuple format.
        let libcosmic = "(
            radius_0: (0.0, 0.0, 0.0, 0.0),
            radius_xs: (4.0, 4.0, 4.0, 4.0),
            radius_s: (6.0, 6.0, 6.0, 6.0),
            radius_m: (14.5, 14.5, 14.5, 14.5),
            radius_l: [-100.0, -100.0, -100.0, -100.0],
            radius_xl: (999999.0, 999999.0, 999999.0, 999999.0),
        )";
        let radii = parse_ron_corner_radii(libcosmic);
        assert_eq!(radii.radius_0, 0);
        assert_eq!(radii.radius_xs, 4);
        assert_eq!(radii.radius_s, 6);
        assert_eq!(radii.radius_m, 15);
        assert_eq!(radii.radius_l, 0);
        assert_eq!(radii.radius_xl, 64);

        // Out-of-order named channels inside wrapper structs must not match letters in struct names.
        assert_eq!(
            parse_ron_color("Rgba(b: 0, g: 128, r: 255)"),
            Some(Rgb(255, 128, 0))
        );
        assert_eq!(
            parse_ron_color("Srgba(alpha: 1.0, blue: 0.8, green: 0.5, red: 0.2)"),
            Some(Rgb(51, 128, 204))
        );

        // Unclosed comments, `/*/`, empty strings, and non-finite inputs never panic or misparse.
        assert_eq!(parse_ron_bool("/* unclosed comment true"), None);
        assert_eq!(parse_ron_bool("/*/ true"), None);
        assert_eq!(parse_ron_bool(""), None);
        assert_eq!(parse_ron_color("/* unclosed #ffffff"), None);
        assert_eq!(parse_ron_color("/*/ #ffffff"), None);
        assert_eq!(parse_ron_color("(red: NaN, green: 0.5, blue: inf)"), None);

        // Scientific notation and slightly out-of-gamut unit floats clamp to [0, 1] -> [0, 255].
        assert_eq!(
            parse_ron_color("(red: 1.5e-5, green: 1.0002, blue: 5.0E-1)"),
            Some(Rgb(0, 255, 128))
        );
        assert_eq!(
            parse_ron_color("(-0.0001, 1.0001, 2e-1)"),
            Some(Rgb(0, 255, 51))
        );
    }

    #[test]
    fn reads_mock_cosmic_dir() {
        let temp =
            std::env::temp_dir().join(format!("totaldrop-cosmic-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);

        let mode_dir = temp.join("com.system76.CosmicTheme.Mode/v1");
        let dark_dir = temp.join("com.system76.CosmicTheme.Dark/v1");
        std::fs::create_dir_all(&mode_dir).unwrap();
        std::fs::create_dir_all(&dark_dir).unwrap();

        std::fs::write(mode_dir.join("is_dark"), "true").unwrap();
        std::fs::write(dark_dir.join("accent"), "(red: 0.2, green: 0.6, blue: 0.9)").unwrap();
        std::fs::write(dark_dir.join("corner_radii"), "(radius_s: 6, radius_m: 14)").unwrap();
        std::fs::write(dark_dir.join("is_high_contrast"), "true").unwrap();

        let theme = read_from_dir(&temp);
        assert!(theme.is_dark);
        assert!(theme.is_high_contrast);
        assert_eq!(theme.corner_radii.radius_s, 6);
        assert_eq!(theme.corner_radii.radius_m, 14);
        assert_eq!(theme.accent, Some(Rgb(51, 153, 230)));

        let pal = theme.palette();
        assert!(pal.dark);
        assert!(pal.ink.contrast(pal.background) >= 7.0);

        let _ = std::fs::remove_dir_all(&temp);
    }
}
