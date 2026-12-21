// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! GTK colours, for desktops whose look is GTK's: GNOME, and Hyprland or
//! others without a Qt platform theme.
//!
//! libadwaita draws GNOME with a fixed palette, light or dark, and takes
//! the accent from the portal; a person may override any named colour in
//! `~/.config/gtk-4.0/gtk.css` with `@define-color`. Other desktops pick a
//! GTK theme by name (`gtk-theme`), whose `gtk.css` names its colours the
//! same way (GTK 4) or with the older `theme_*` names (GTK 3). This module
//! turns those into a [`Palette`]; Adwaita stands in for anything missing.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::color::{Palette, Rgb, best_text};

/// The least contrast GTK accepts for text on the accent: libadwaita puts
/// white on its blue (#3584e4) at 4.1:1, as buttons with large text.
pub const ACCENT_TEXT_CONTRAST: f64 = 3.0;

/// Text on `accent`: white, as libadwaita draws it, unless that does not
/// read; then whichever of the palette's colours reads best.
pub fn accent_text(accent: Rgb, p: &Palette) -> Rgb {
    if Rgb::WHITE.contrast(accent) >= ACCENT_TEXT_CONTRAST {
        Rgb::WHITE
    } else {
        best_text(accent, &[p.background, p.ink, Rgb::WHITE, Rgb::BLACK])
    }
}

/// libadwaita's own palette (libadwaita 1.6 and later).
pub fn adwaita(dark: bool) -> Palette {
    let c = |s: &str| Rgb::parse(s).unwrap_or(Rgb::BLACK);
    if dark {
        Palette {
            dark,
            background: c("#222226"),
            raised: c("#343437"),
            ink: c("#ffffff"),
            muted: c("#a6a6a8"),
            rule: c("#3e3e42"),
            accent: c("#3584e4"),
            accent_text: c("#ffffff"),
            success: c("#78e9ab"),
            error: c("#ff938c"),
        }
    } else {
        Palette {
            dark,
            background: c("#fafafb"),
            raised: c("#ffffff"),
            ink: c("#323235"),
            muted: c("#6e6e71"),
            rule: c("#dcdcde"),
            accent: c("#3584e4"),
            accent_text: c("#ffffff"),
            success: c("#1b8553"),
            error: c("#c01c28"),
        }
    }
}

/// A colour as a theme writes it. A translucent one is drawn over what
/// lies under it, which is only known once the whole palette is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    /// The colour itself.
    pub rgb: Rgb,
    /// Its opacity, 0 to 1.
    pub alpha: f64,
}

impl Colour {
    /// The colour as seen over `under`.
    pub fn over(self, under: Rgb) -> Rgb {
        under.mix(self.rgb, self.alpha)
    }
}

/// Named colours from a `gtk.css` for the `dark` or light scheme:
/// `@define-color name value;` at the top level, and the CSS variables
/// libadwaita 1.6 reads from `:root` (`--accent-bg-color: value;`, kept as
/// `accent_bg_color`), including those in a `@media
/// (prefers-color-scheme: …)` block for that scheme. Variables set for one
/// kind of widget are not the palette and are skipped.
///
/// Values are hex (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`), `rgb()` /
/// `rgba()`, `hsl()` / `hsla()`, `oklch()`, GTK functions (`alpha()`,
/// `shade()`, `lighter()`, `darker()`, `mix()`), CSS Color 5 `color-mix()`
/// (`srgb`, `srgb-linear`, `oklab`, `oklch`), or references (`@name`,
/// `var(--name[, fallback])`) resolved across a fixed-point pass. Unknown or
/// non-finite expressions are skipped.
pub fn define_colors(css: &str, dark: bool) -> HashMap<String, Colour> {
    // A last statement may end with the file instead of a `;`.
    let css = strip_comments(css) + ";";
    // The headers of the blocks the current statement is in.
    let mut blocks: Vec<String> = Vec::new();
    let mut start = 0;
    // Braces and semicolons in a quoted string are text.
    let mut quote: Option<char> = None;
    let mut raw_decls: Vec<(String, String)> = Vec::new();

    for (i, ch) in css.char_indices() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => continue,
            (None, '"' | '\'') => quote = Some(ch),
            _ => {}
        }
        if quote.is_some() || !matches!(ch, ';' | '{' | '}') {
            continue;
        }
        let s = css.get(start..i).unwrap_or("").trim();
        start = i.saturating_add(ch.len_utf8());
        match ch {
            '{' => {
                blocks.push(s.to_owned());
                continue;
            }
            '}' if s.is_empty() => {
                blocks.pop();
                continue;
            }
            _ => {}
        }
        if let Some((name, value)) = declaration(s, &blocks, dark) {
            raw_decls.push((name, value.to_string()));
        }
        // A block's last declaration may lack its `;`.
        if ch == '}' {
            blocks.pop();
        }
    }

    // Deduplicate by CSS cascade order (last declaration wins) and resolve
    // references on demand so forward references, arbitrary alias chains, and
    // winning-declaration overrides always converge consistently.
    let mut winning: HashMap<String, String> = HashMap::new();
    for (name, value) in raw_decls {
        winning.insert(name, value);
    }
    let mut cache: HashMap<String, Option<Colour>> = HashMap::new();
    let mut out: HashMap<String, Colour> = HashMap::new();
    let mut steps_left = MAX_EVAL_STEPS;
    for name in winning.keys() {
        if steps_left == 0 {
            break;
        }
        let mut visiting = HashSet::new();
        let mut hit_cycle = false;
        if let Some(c) = resolve_var(
            name,
            &winning,
            &mut cache,
            &mut visiting,
            MAX_EVAL_DEPTH,
            &mut steps_left,
            &mut hit_cycle,
        ) {
            out.insert(name.clone(), c);
        }
    }

    out
}

/// A colour statement `s` inside `blocks`, as its name and value, if it
/// sets the palette for the scheme.
fn declaration<'a>(s: &'a str, blocks: &[String], dark: bool) -> Option<(String, &'a str)> {
    if let Some(rest) = s.strip_prefix("@define-color") {
        if !blocks.is_empty() || !rest.starts_with(char::is_whitespace) {
            return None;
        }
        let mut parts = rest.trim().splitn(2, char::is_whitespace);
        let (name, value) = (parts.next()?, parts.next()?);
        return Some((name.replace('-', "_"), value.trim()));
    }
    let rest = s.strip_prefix("--")?;
    let root = |b: &str| b == ":root" || b == "*";
    let scheme = |b: &str| {
        let b: String = b.chars().filter(|c| !c.is_whitespace()).collect();
        b == "@media(prefers-color-scheme:dark)" && dark
            || b == "@media(prefers-color-scheme:light)" && !dark
    };
    let for_palette = match blocks {
        [r] => root(r),
        [m, r] => scheme(m) && root(r),
        _ => false,
    };
    if !for_palette {
        return None;
    }
    let (name, value) = rest.split_once(':')?;
    Some((name.trim().replace('-', "_"), value.trim()))
}

/// Whether `colors` names an accent of its own.
pub fn defines_accent(colors: &HashMap<String, Colour>) -> bool {
    ACCENT.iter().any(|n| colors.contains_key(*n))
}

fn strip_comments(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = match rest[start + 2..].find("*/") {
            Some(end) => &rest[start + 2 + end + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// One CSS colour value.
#[allow(dead_code)]
pub fn css_colour(value: &str) -> Option<Colour> {
    eval_color(value, &HashMap::new())
}

fn split_func_args(inner: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    for c in inner.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                if depth > 0 {
                    depth -= 1;
                }
                cur.push(c);
            }
            ',' if depth == 0 => {
                args.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        args.push(cur.trim().to_string());
    }
    args
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> Rgb {
    let h = (h % 360.0 + 360.0) % 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);

    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;

    let (r1, g1, b1) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };

    Rgb(
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn rgb_to_hsl(rgb: Rgb) -> (f64, f64, f64) {
    let r = f64::from(rgb.0) / 255.0;
    let g = f64::from(rgb.1) / 255.0;
    let b = f64::from(rgb.2) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let l = (max + min) / 2.0;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) * 60.0
    } else if max == g {
        ((b - r) / d + 2.0) * 60.0
    } else {
        ((r - g) / d + 4.0) * 60.0
    };
    (h, s, l)
}

fn shade_rgb(rgb: Rgb, factor: f64) -> Rgb {
    let (h, s, l) = rgb_to_hsl(rgb);
    hsl_to_rgb(h, s, (l * factor.max(0.0)).clamp(0.0, 1.0))
}

fn parse_angle_deg(s: &str) -> Option<f64> {
    let s = s.trim();
    let v = if let Some(r) = s.strip_suffix("deg") {
        r.trim().parse::<f64>().ok()
    } else if let Some(r) = s.strip_suffix("turn") {
        r.trim().parse::<f64>().ok().map(|v| v * 360.0)
    } else if let Some(r) = s.strip_suffix("rad") {
        r.trim()
            .parse::<f64>()
            .ok()
            .map(|v| v * 180.0 / std::f64::consts::PI)
    } else {
        s.parse::<f64>().ok()
    }?;
    v.is_finite().then_some(v)
}

fn parse_pct_or_num(s: &str, max: f64) -> Option<f64> {
    let s = s.trim();
    let v = if let Some(p) = s.strip_suffix('%') {
        p.trim().parse::<f64>().ok().map(|v| v / 100.0)
    } else {
        s.parse::<f64>().ok().map(|v| v / max)
    }?;
    v.is_finite().then_some(v)
}

fn oklab_to_linear_srgb(l: f64, a: f64, b: f64) -> (f64, f64, f64) {
    let l_ = l + 0.3963377774 * a + 0.2158037573 * b;
    let m_ = l - 0.1055613458 * a - 0.0638541728 * b;
    let s_ = l - 0.0894841775 * a - 1.2914855480 * b;

    let l_lin = l_ * l_ * l_;
    let m_lin = m_ * m_ * m_;
    let s_lin = s_ * s_ * s_;

    let r_lin = 4.0767416621 * l_lin - 3.3077115913 * m_lin + 0.2309699292 * s_lin;
    let g_lin = -1.2684380046 * l_lin + 2.6097574011 * m_lin - 0.3413193965 * s_lin;
    let b_lin = -0.0041960863 * l_lin - 0.7034186147 * m_lin + 1.7076147010 * s_lin;

    (r_lin, g_lin, b_lin)
}

fn linear_to_srgb(c: f64) -> f64 {
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb_to_linear_srgb(rgb: Rgb) -> (f64, f64, f64) {
    (
        srgb_to_linear(f64::from(rgb.0) / 255.0),
        srgb_to_linear(f64::from(rgb.1) / 255.0),
        srgb_to_linear(f64::from(rgb.2) / 255.0),
    )
}

fn linear_srgb_to_oklab(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b;
    let m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b;
    let s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    let lab_l = 0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_;
    let lab_a = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_;
    let lab_b = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_;

    (lab_l, lab_a, lab_b)
}

fn oklch_to_rgb(l: f64, c: f64, h: f64) -> Rgb {
    let h_rad = (h % 360.0 + 360.0) % 360.0 * std::f64::consts::PI / 180.0;
    let a = c * h_rad.cos();
    let b = c * h_rad.sin();
    let (r_lin, g_lin, b_lin) = oklab_to_linear_srgb(l, a, b);
    Rgb(
        (linear_to_srgb(r_lin) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb(g_lin) * 255.0).round().clamp(0.0, 255.0) as u8,
        (linear_to_srgb(b_lin) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn rgb_to_oklch(rgb: Rgb) -> (f64, f64, f64) {
    let (r_lin, g_lin, b_lin) = rgb_to_linear_srgb(rgb);
    let (l, a, b) = linear_srgb_to_oklab(r_lin, g_lin, b_lin);
    let c = (a * a + b * b).sqrt();
    let mut h = b.atan2(a) * 180.0 / std::f64::consts::PI;
    if h < 0.0 {
        h += 360.0;
    }
    (l, c, h)
}

/// Maximum recursive nesting depth for CSS color expressions (`lighter()`,
/// `color-mix()`, `var()` fallbacks, etc.) so malformed untrusted CSS cannot
/// overflow the call stack.
const MAX_EVAL_DEPTH: u8 = 48;
/// Total evaluation steps permitted across all CSS declarations in a file so
/// cyclic `var(--x, var(--x))` fallbacks cannot trigger exponential work.
const MAX_EVAL_STEPS: usize = 8192;

enum Resolver<'a> {
    Known(&'a HashMap<String, Colour>),
    Demand {
        winning: &'a HashMap<String, String>,
        cache: &'a mut HashMap<String, Option<Colour>>,
        visiting: &'a mut HashSet<String>,
        steps_left: &'a mut usize,
        hit_cycle: &'a mut bool,
    },
}

impl Resolver<'_> {
    fn get(&mut self, raw_name: &str, depth: u8) -> Option<Colour> {
        match self {
            Resolver::Known(known) => known.get(&raw_name.trim().replace('-', "_")).copied(),
            Resolver::Demand {
                winning,
                cache,
                visiting,
                steps_left,
                hit_cycle,
            } => resolve_var(
                raw_name, winning, cache, visiting, depth, steps_left, hit_cycle,
            ),
        }
    }
}

fn resolve_var(
    raw_name: &str,
    winning: &HashMap<String, String>,
    cache: &mut HashMap<String, Option<Colour>>,
    visiting: &mut HashSet<String>,
    depth: u8,
    steps_left: &mut usize,
    hit_cycle: &mut bool,
) -> Option<Colour> {
    if depth == 0 || *steps_left == 0 {
        *hit_cycle = true;
        return None;
    }
    *steps_left -= 1;
    let key = raw_name.trim().replace('-', "_");
    if let Some(&cached) = cache.get(&key) {
        return cached;
    }
    if !visiting.insert(key.clone()) {
        *hit_cycle = true;
        return None;
    }
    let mut local_cycle = false;
    let res = winning.get(&key).and_then(|expr| {
        let mut resolver = Resolver::Demand {
            winning,
            cache,
            visiting,
            steps_left,
            hit_cycle: &mut local_cycle,
        };
        eval_color_depth(expr, &mut resolver, depth - 1)
    });
    visiting.remove(&key);
    if local_cycle {
        *hit_cycle = true;
    }
    if !local_cycle || res.is_some() {
        cache.insert(key, res);
    }
    res
}

fn parse_color_and_pct(
    s: &str,
    resolver: &mut Resolver<'_>,
    depth: u8,
) -> Option<(Colour, Option<f64>)> {
    let s = s.trim();
    if let Some((color_part, pct_part)) = s.rsplit_once(char::is_whitespace)
        && pct_part.ends_with('%')
        && let Ok(p) = pct_part.trim_end_matches('%').parse::<f64>()
        && p.is_finite()
        && (0.0..=100.0).contains(&p)
        && let Some(c) = eval_color_depth(color_part, resolver, depth)
    {
        return Some((c, Some(p / 100.0)));
    }
    eval_color_depth(s, resolver, depth).map(|c| (c, None))
}

/// Evaluate a full CSS Color 4 value or reference expression.
pub fn eval_color(value: &str, known: &HashMap<String, Colour>) -> Option<Colour> {
    let mut resolver = Resolver::Known(known);
    eval_color_depth(value, &mut resolver, MAX_EVAL_DEPTH)
}

fn eval_color_depth(value: &str, resolver: &mut Resolver<'_>, depth: u8) -> Option<Colour> {
    if depth == 0 {
        return None;
    }
    if let Resolver::Demand { steps_left, .. } = resolver {
        if **steps_left == 0 {
            return None;
        }
        **steps_left -= 1;
    }
    let next_depth = depth - 1;
    let v = value.trim();

    // Check `@name` theme reference
    if let Some(name) = v.strip_prefix('@') {
        return resolver.get(name, next_depth);
    }
    // Check `var(--name)` or `var(--name, fallback)`
    if let Some(inner) = v.strip_prefix("var(").and_then(|s| s.strip_suffix(')')) {
        let args = split_func_args(inner);
        let name = args.first()?.trim().strip_prefix("--")?;
        if let Some(col) = resolver.get(name, next_depth) {
            return Some(col);
        }
        if let Some(fallback) = args.get(1) {
            return eval_color_depth(fallback, resolver, next_depth);
        }
        return None;
    }

    // CSS Color keywords
    if v.eq_ignore_ascii_case("white") {
        return Some(Colour {
            rgb: Rgb::WHITE,
            alpha: 1.0,
        });
    }
    if v.eq_ignore_ascii_case("black") {
        return Some(Colour {
            rgb: Rgb::BLACK,
            alpha: 1.0,
        });
    }
    if v.eq_ignore_ascii_case("transparent") {
        return Some(Colour {
            rgb: Rgb::BLACK,
            alpha: 0.0,
        });
    }

    // Hex syntax
    if let Some(hex) = v.strip_prefix('#') {
        let full: String = match hex.len() {
            3 | 4 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => hex.to_owned(),
            _ => return None,
        };
        let rgb = Rgb::parse(&format!("#{}", full.get(..6)?))?;
        let alpha = match full.get(6..8) {
            Some(a) => f64::from(u8::from_str_radix(a, 16).ok()?) / 255.0,
            None => 1.0,
        };
        return Some(Colour { rgb, alpha });
    }

    // rgb() / rgba()
    if let Some(inner) = v
        .strip_prefix("rgba(")
        .or_else(|| v.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let (channels, alpha): (Vec<&str>, Option<&str>) = if inner.contains(',') {
            let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
            match parts.as_slice() {
                [r, g, b] => (vec![*r, *g, *b], None),
                [r, g, b, a] => (vec![*r, *g, *b], Some(*a)),
                _ => return None,
            }
        } else {
            let (c, a) = match inner.split_once('/') {
                Some((c, a)) => (c, Some(a.trim())),
                None => (inner, None),
            };
            (c.split_whitespace().collect(), a)
        };
        let channel = |s: &str| -> Option<f64> {
            match s.strip_suffix('%') {
                Some(p) => p
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .map(|p| p / 100.0),
                None => s
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .map(|n| n / 255.0),
            }
        };
        let [r, g, b] = channels.as_slice() else {
            return None;
        };
        let alpha = match alpha {
            Some(a) => match a.strip_suffix('%') {
                Some(p) => p.parse::<f64>().ok().filter(|n| n.is_finite())? / 100.0,
                None => a.parse::<f64>().ok().filter(|n| n.is_finite())?,
            }
            .clamp(0.0, 1.0),
            None => 1.0,
        };
        return Some(Colour {
            rgb: Rgb::from_unit(channel(r)?, channel(g)?, channel(b)?)?,
            alpha,
        });
    }

    // hsl() / hsla()
    if let Some(inner) = v
        .strip_prefix("hsla(")
        .or_else(|| v.strip_prefix("hsl("))
        .and_then(|s| s.strip_suffix(')'))
    {
        let (parts, alpha_str): (Vec<&str>, Option<&str>) = if inner.contains(',') {
            let p: Vec<&str> = inner.split(',').map(str::trim).collect();
            match p.as_slice() {
                [h, s, l] => (vec![*h, *s, *l], None),
                [h, s, l, a] => (vec![*h, *s, *l], Some(*a)),
                _ => return None,
            }
        } else {
            let (c, a) = match inner.split_once('/') {
                Some((c, a)) => (c, Some(a.trim())),
                None => (inner, None),
            };
            (c.split_whitespace().collect(), a)
        };
        let [h_str, s_str, l_str] = parts.as_slice() else {
            return None;
        };
        let h = parse_angle_deg(h_str)?;
        let s = parse_pct_or_num(s_str, 1.0)?;
        let l = parse_pct_or_num(l_str, 1.0)?;
        let alpha = match alpha_str {
            Some(a) => parse_pct_or_num(a, 1.0)?.clamp(0.0, 1.0),
            None => 1.0,
        };
        return Some(Colour {
            rgb: hsl_to_rgb(h, s, l),
            alpha,
        });
    }

    // oklch()
    if let Some(inner) = v.strip_prefix("oklch(").and_then(|s| s.strip_suffix(')')) {
        let (parts, alpha_str): (Vec<&str>, Option<&str>) = if inner.contains(',') {
            let p: Vec<&str> = inner.split(',').map(str::trim).collect();
            match p.as_slice() {
                [l, c, h] => (vec![*l, *c, *h], None),
                [l, c, h, a] => (vec![*l, *c, *h], Some(*a)),
                _ => return None,
            }
        } else {
            let (c, a) = match inner.split_once('/') {
                Some((c, a)) => (c, Some(a.trim())),
                None => (inner, None),
            };
            (c.split_whitespace().collect(), a)
        };
        let [l_str, c_str, h_str] = parts.as_slice() else {
            return None;
        };
        let l = parse_pct_or_num(l_str, 1.0)?;
        let c = if c_str.trim().ends_with('%') {
            parse_pct_or_num(c_str, 1.0)? * 0.4
        } else {
            c_str.trim().parse::<f64>().ok().filter(|n| n.is_finite())?
        }
        .max(0.0);
        let h = parse_angle_deg(h_str)?;
        let alpha = match alpha_str {
            Some(a) => parse_pct_or_num(a, 1.0)?.clamp(0.0, 1.0),
            None => 1.0,
        };
        return Some(Colour {
            rgb: oklch_to_rgb(l, c, h),
            alpha,
        });
    }

    // alpha(color, factor)
    if let Some(inner) = v.strip_prefix("alpha(").and_then(|s| s.strip_suffix(')')) {
        let args = split_func_args(inner);
        if args.len() != 2 {
            return None;
        }
        let col = eval_color_depth(args.first()?, resolver, next_depth)?;
        let factor = parse_pct_or_num(args.get(1)?, 1.0)?;
        return Some(Colour {
            rgb: col.rgb,
            alpha: (col.alpha * factor).clamp(0.0, 1.0),
        });
    }

    // shade(color, factor)
    if let Some(inner) = v.strip_prefix("shade(").and_then(|s| s.strip_suffix(')')) {
        let args = split_func_args(inner);
        if args.len() != 2 {
            return None;
        }
        let col = eval_color_depth(args.first()?, resolver, next_depth)?;
        let factor = args
            .get(1)?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())?;
        return Some(Colour {
            rgb: shade_rgb(col.rgb, factor),
            alpha: col.alpha,
        });
    }

    // lighter(color) -> shade(color, 1.3)
    if let Some(inner) = v.strip_prefix("lighter(").and_then(|s| s.strip_suffix(')')) {
        let col = eval_color_depth(inner, resolver, next_depth)?;
        return Some(Colour {
            rgb: shade_rgb(col.rgb, 1.3),
            alpha: col.alpha,
        });
    }

    // darker(color) -> shade(color, 0.7)
    if let Some(inner) = v.strip_prefix("darker(").and_then(|s| s.strip_suffix(')')) {
        let col = eval_color_depth(inner, resolver, next_depth)?;
        return Some(Colour {
            rgb: shade_rgb(col.rgb, 0.7),
            alpha: col.alpha,
        });
    }

    // mix(c1, c2, factor)
    if let Some(inner) = v.strip_prefix("mix(").and_then(|s| s.strip_suffix(')')) {
        let args = split_func_args(inner);
        if args.len() != 3 {
            return None;
        }
        let c1 = eval_color_depth(args.first()?, resolver, next_depth)?;
        let c2 = eval_color_depth(args.get(1)?, resolver, next_depth)?;
        let factor = parse_pct_or_num(args.get(2)?, 1.0)?.clamp(0.0, 1.0);

        let r = ((1.0 - factor) * f64::from(c1.rgb.0) + factor * f64::from(c2.rgb.0))
            .round()
            .clamp(0.0, 255.0) as u8;
        let g = ((1.0 - factor) * f64::from(c1.rgb.1) + factor * f64::from(c2.rgb.1))
            .round()
            .clamp(0.0, 255.0) as u8;
        let b = ((1.0 - factor) * f64::from(c1.rgb.2) + factor * f64::from(c2.rgb.2))
            .round()
            .clamp(0.0, 255.0) as u8;
        let alpha = (1.0 - factor) * c1.alpha + factor * c2.alpha;

        return Some(Colour {
            rgb: Rgb(r, g, b),
            alpha,
        });
    }

    // color-mix(in srgb|srgb-linear|oklab|oklch, c1 [p1%], c2 [p2%])
    if let Some(inner) = v
        .strip_prefix("color-mix(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let args = split_func_args(inner);
        if args.len() != 3 {
            return None;
        }
        let space = args.first()?.trim().strip_prefix("in ")?.trim();
        let (c1, p1_opt) = parse_color_and_pct(args.get(1)?, resolver, next_depth)?;
        let (c2, p2_opt) = parse_color_and_pct(args.get(2)?, resolver, next_depth)?;

        let (w1, w2, alpha_multiplier) = match (p1_opt, p2_opt) {
            (Some(p1), Some(p2)) => {
                let sum = p1 + p2;
                if sum <= 0.0 {
                    // CSS Color 5 §2.1: both percentages summing to 0% is invalid.
                    return None;
                }
                let mult = if sum < 1.0 { sum } else { 1.0 };
                (p1 / sum, p2 / sum, mult)
            }
            (Some(p1), None) => (p1.clamp(0.0, 1.0), (1.0 - p1).clamp(0.0, 1.0), 1.0),
            (None, Some(p2)) => ((1.0 - p2).clamp(0.0, 1.0), p2.clamp(0.0, 1.0), 1.0),
            (None, None) => (0.5, 0.5, 1.0),
        };

        let unscaled_alpha = w1 * c1.alpha + w2 * c2.alpha;
        let alpha = (unscaled_alpha * alpha_multiplier).clamp(0.0, 1.0);
        let unpre = |val: f64| {
            if unscaled_alpha > 0.0 {
                val / unscaled_alpha
            } else {
                0.0
            }
        };

        let rgb = match space {
            "oklab" => {
                let (r1_lin, g1_lin, b1_lin) = rgb_to_linear_srgb(c1.rgb);
                let (l1, a1, b1) = linear_srgb_to_oklab(r1_lin, g1_lin, b1_lin);
                let (r2_lin, g2_lin, b2_lin) = rgb_to_linear_srgb(c2.rgb);
                let (l2, a2, b2) = linear_srgb_to_oklab(r2_lin, g2_lin, b2_lin);

                let l = unpre(w1 * l1 * c1.alpha + w2 * l2 * c2.alpha);
                let a = unpre(w1 * a1 * c1.alpha + w2 * a2 * c2.alpha);
                let b = unpre(w1 * b1 * c1.alpha + w2 * b2 * c2.alpha);

                let (r_lin, g_lin, b_lin) = oklab_to_linear_srgb(l, a, b);
                Rgb(
                    (linear_to_srgb(r_lin) * 255.0).round().clamp(0.0, 255.0) as u8,
                    (linear_to_srgb(g_lin) * 255.0).round().clamp(0.0, 255.0) as u8,
                    (linear_to_srgb(b_lin) * 255.0).round().clamp(0.0, 255.0) as u8,
                )
            }
            "oklch" | "oklch shorter hue" => {
                let (l1, c1_val, h1) = rgb_to_oklch(c1.rgb);
                let (l2, c2_val, h2) = rgb_to_oklch(c2.rgb);

                let l = unpre(w1 * l1 * c1.alpha + w2 * l2 * c2.alpha);
                let c = unpre(w1 * c1_val * c1.alpha + w2 * c2_val * c2.alpha);

                let p1_powerless = c1_val <= 1e-6;
                let p2_powerless = c2_val <= 1e-6;
                let h = if p1_powerless && p2_powerless {
                    0.0
                } else if p1_powerless {
                    h2
                } else if p2_powerless {
                    h1
                } else {
                    let mut diff = (h2 - h1) % 360.0;
                    if diff > 180.0 {
                        diff -= 360.0;
                    } else if diff < -180.0 {
                        diff += 360.0;
                    }
                    (h1 + w2 * diff + 360.0) % 360.0
                };

                oklch_to_rgb(l, c, h)
            }
            "srgb-linear" => {
                let (r1, g1, b1) = rgb_to_linear_srgb(c1.rgb);
                let (r2, g2, b2) = rgb_to_linear_srgb(c2.rgb);
                Rgb(
                    (linear_to_srgb(unpre(w1 * r1 * c1.alpha + w2 * r2 * c2.alpha)) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8,
                    (linear_to_srgb(unpre(w1 * g1 * c1.alpha + w2 * g2 * c2.alpha)) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8,
                    (linear_to_srgb(unpre(w1 * b1 * c1.alpha + w2 * b2 * c2.alpha)) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8,
                )
            }
            "srgb" => {
                let r = (unpre(
                    w1 * f64::from(c1.rgb.0) / 255.0 * c1.alpha
                        + w2 * f64::from(c2.rgb.0) / 255.0 * c2.alpha,
                ) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let g = (unpre(
                    w1 * f64::from(c1.rgb.1) / 255.0 * c1.alpha
                        + w2 * f64::from(c2.rgb.1) / 255.0 * c2.alpha,
                ) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let b = (unpre(
                    w1 * f64::from(c1.rgb.2) / 255.0 * c1.alpha
                        + w2 * f64::from(c2.rgb.2) / 255.0 * c2.alpha,
                ) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                Rgb(r, g, b)
            }
            _ => return None,
        };

        return Some(Colour { rgb, alpha });
    }

    None
}

const BACKGROUND: &[&str] = &["window_bg_color", "theme_bg_color"];
const INK: &[&str] = &["window_fg_color", "theme_fg_color"];
const CARD: &[&str] = &["card_bg_color", "view_bg_color", "theme_base_color"];
const ACCENT: &[&str] = &["accent_bg_color", "accent_color", "theme_selected_bg_color"];
const ACCENT_TEXT: &[&str] = &["accent_fg_color", "theme_selected_fg_color"];
const SUCCESS: &[&str] = &["success_color", "success_bg_color"];
const ERROR: &[&str] = &["error_color", "destructive_color", "error_bg_color"];

/// Overlay the named colours in `colors` on `base`. Both the GTK 4 names
/// (`window_bg_color`) and the GTK 3 ones (`theme_bg_color`) count. The
/// background is laid over the base's, everything else over the new
/// background.
pub fn apply(base: Palette, colors: &HashMap<String, Colour>) -> Palette {
    let get = |names: &[&str]| names.iter().find_map(|n| colors.get(*n).copied());
    let mut p = base;
    let bg = get(BACKGROUND);
    let ink = get(INK);
    if let Some(bg) = bg {
        p.background = bg.over(base.background);
        p.dark = p.background.is_dark();
    }
    if let Some(ink) = ink {
        p.ink = ink.over(p.background);
    }
    // The roles GTK does not name follow the base colours, and only them.
    let base_changed = bg.is_some() || ink.is_some();
    match get(CARD).map(|c| c.over(p.background)) {
        Some(card) if card != p.background => p.raised = card,
        _ if base_changed => p.raised = p.background.mix(p.ink, 0.06),
        _ => {}
    }
    if let Some(accent) = get(ACCENT) {
        p.accent = accent.over(p.background);
    }
    p.accent_text = match get(ACCENT_TEXT).map(|t| t.over(p.accent)) {
        Some(t) if t.contrast(p.accent) >= ACCENT_TEXT_CONTRAST => t,
        _ => accent_text(p.accent, &p),
    };
    if let Some(s) = get(SUCCESS) {
        p.success = s.over(p.background);
    }
    if let Some(e) = get(ERROR) {
        p.error = e.over(p.background);
    }
    // Derived roles keep their contrast whatever the theme gave.
    if base_changed || p.muted.contrast(p.background) < 4.5 {
        p.muted = p.ink.mix(p.background, 0.35);
        if p.muted.contrast(p.background) < 4.5 {
            p.muted = p.ink.mix(p.background, 0.2);
        }
    }
    if base_changed {
        p.rule = p.background.mix(p.ink, 0.14);
    }
    p
}

/// How deep `@import`s are followed.
const IMPORT_DEPTH: u8 = 3;
/// Total bytes read across a `gtk.css` and all of its `@import`s (#770).
const MAX_CSS_TOTAL: usize = 2 * 1024 * 1024;

/// The text of a `gtk.css`, with the files it imports from its own folder
/// put in place of the `@import`, as many themes keep their colours in
/// `gtk-contained.css`. Imports are resolved from the importing file's
/// lexical parent so symlinked `gtk.css` or `colors.css` files from dotfile
/// managers keep working, while GResources, non-relative targets, repeated
/// files, depth-limited imports, and oversized trees are omitted.
pub fn read_css(path: &Path) -> String {
    let mut visited = HashMap::new();
    let mut remaining = MAX_CSS_TOTAL;
    read_css_at(path, IMPORT_DEPTH, &mut visited, &mut remaining)
}

fn read_css_at(
    path: &Path,
    depth: u8,
    visited: &mut HashMap<PathBuf, u8>,
    remaining: &mut usize,
) -> String {
    let Ok(canon) = std::fs::canonicalize(path) else {
        *remaining = remaining.saturating_sub(64);
        return String::new();
    };
    let prev = visited.get(&canon).copied();
    if prev.is_some_and(|prev_depth| prev_depth >= depth) {
        return String::new();
    }
    let already_emitted = prev.is_some();
    let file_limit =
        (*remaining).min(usize::try_from(super::THEME_FILE_MAX).unwrap_or(usize::MAX)) as u64;
    if file_limit == 0 {
        return String::new();
    }
    let (text, consumed) = super::read_bounded_counted(&canon, file_limit);
    *remaining = remaining.saturating_sub(consumed.max(64));
    let Some(text) = text else {
        visited.insert(canon, u8::MAX);
        return String::new();
    };
    visited.insert(canon, depth);
    let text = strip_comments(&text);
    let mut out = String::new();
    let parent = path.parent();
    for statement in text.split(';') {
        if let Some(rest) = statement.trim().strip_prefix("@import") {
            if depth > 0
                && let Some(t) = import_target(rest)
                && let Some(dir) = parent
            {
                out.push_str(&read_css_at(
                    &dir.join(t),
                    depth.saturating_sub(1),
                    visited,
                    remaining,
                ));
                out.push(';');
            }
            continue;
        }
        if !already_emitted {
            out.push_str(statement);
            out.push(';');
        }
    }
    ancestors.remove(&canon);
    out
}

/// The file an `@import` names, if it is a plain relative path inside the
/// importing file's folder.
fn import_target(rest: &str) -> Option<PathBuf> {
    let r = rest.trim();
    let r = r
        .strip_prefix("url(")
        .and_then(|u| u.strip_suffix(')'))
        .unwrap_or(r)
        .trim()
        .trim_matches(|c| c == '"' || c == '\'');
    if r.is_empty() || r.contains(':') || r.contains('\0') {
        return None;
    }
    let path = PathBuf::from(r);
    path.components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
        .then_some(path)
}

/// `~/.config/gtk-4.0/gtk.css`: the person's own overrides, which
/// libadwaita applies too.
pub fn user_css() -> Option<PathBuf> {
    super::host::config_dir().map(|d| d.join("gtk-4.0/gtk.css"))
}

/// Theme root directories in GTK's search order: the person's own theme
/// folders first, then each absolute entry of `XDG_DATA_DIRS` (which inside
/// Flatpak includes `/usr/share/runtime/share` where Flathub
/// `org.gtk.Gtk3theme.*` extensions mount, #299), with the XDG defaults
/// `/usr/local/share/themes` and `/usr/share/themes` as fallback.
fn theme_roots(
    data_home: Option<PathBuf>,
    home: Option<PathBuf>,
    xdg_data_dirs: Option<&OsStr>,
    nixos_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_unique = |path: PathBuf| {
        if !roots.contains(&path) {
            roots.push(path);
        }
    };
    if let Some(d) = data_home {
        push_unique(d.join("themes"));
    }
    if let Some(h) = home {
        push_unique(h.join(".themes"));
    }
    let mut added_xdg = false;
    if let Some(raw) = xdg_data_dirs {
        for dir in std::env::split_paths(raw).filter(|p| p.is_absolute()) {
            push_unique(dir.join("themes"));
            added_xdg = true;
        }
    }
    if !added_xdg {
        push_unique(PathBuf::from("/usr/local/share/themes"));
    }
    push_unique(PathBuf::from("/usr/share/themes"));
    if let Some(nixos) = nixos_dir
        && nixos.is_dir()
    {
        push_unique(nixos.to_path_buf());
    }
    roots
}

fn theme_css_in(roots: &[PathBuf], name: &str, dark: bool) -> Option<PathBuf> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\0'])
        || name.starts_with("Adwaita")
    {
        return None;
    }

    let files: &[&str] = if dark {
        &[
            "gtk-4.0/gtk-dark.css",
            "gtk-4.0/gtk.css",
            "gtk-3.0/gtk-dark.css",
            "gtk-3.0/gtk.css",
        ]
    } else {
        &["gtk-4.0/gtk.css", "gtk-3.0/gtk.css"]
    };
    roots
        .iter()
        .flat_map(|r| files.iter().map(move |f| r.join(name).join(f)))
        .find(|p| p.is_file())
}

/// The `gtk.css` of the GTK theme called `name`, GTK 4 first, in the
/// places GTK looks (including `XDG_DATA_DIRS/themes` for Flatpak
/// `org.gtk.Gtk3theme.*` extensions, #299).
pub fn theme_css(name: &str, dark: bool) -> Option<PathBuf> {
    let roots = theme_roots(
        super::host::data_dir(),
        super::host::home_dir(),
        super::host::env().xdg_data_dirs.as_deref(),
        Some(Path::new("/run/current-system/sw/share/themes")),
    );
    theme_css_in(&roots, name, dark)
}

/// `~/.config/gtk-4.0` and `~/.config/gtk-3.0`, watched so edits to either
/// `settings.ini` reload the theme.
pub fn settings_dirs() -> Vec<PathBuf> {
    let Some(conf) = super::host::config_dir() else {
        return Vec::new();
    };
    vec![conf.join("gtk-4.0"), conf.join("gtk-3.0")]
}

fn read_settings_theme_file(path: &Path) -> Option<String> {
    let text = super::read_bounded(path, super::THEME_FILE_MAX)?;
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        if k.trim() != "gtk-theme-name" {
            return None;
        }
        let name = v.trim().trim_matches('"').trim();
        (!name.is_empty()).then(|| name.to_owned())
    })
}

/// The GTK theme's name from `gtk-4.0/settings.ini` under `config_dir`,
/// falling back to `gtk-3.0/settings.ini` when GTK 4 omits it.
fn settings_theme_in(config_dir: &Path) -> Option<String> {
    read_settings_theme_file(&config_dir.join("gtk-4.0/settings.ini"))
        .or_else(|| read_settings_theme_file(&config_dir.join("gtk-3.0/settings.ini")))
}

/// The GTK theme's name from [`settings_dirs`], for when the portal does
/// not say.
pub fn settings_theme() -> Option<String> {
    settings_theme_in(&super::host::config_dir()?)
}

/// A GTK palette, and whether its files named an accent: one they name
/// wins over the portal's, as it does in GTK.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gtk {
    /// The colours.
    pub palette: Palette,
    /// The theme or the person's `gtk.css` named an accent.
    pub own_accent: bool,
}

/// The palette: Adwaita in the given scheme, then the GTK theme `theme`
/// (outside GNOME, where libadwaita ignores it), then the person's own
/// overrides.
pub fn palette(dark: bool, theme: Option<&str>, gnome: bool) -> Gtk {
    let theme_file = if gnome {
        None
    } else {
        theme.and_then(|t| theme_css(t, dark))
    };
    palette_from(dark, theme_file.as_deref(), user_css().as_deref())
}

/// [`palette`] from the given files.
pub fn palette_from(dark: bool, theme_file: Option<&Path>, user_file: Option<&Path>) -> Gtk {
    let mut g = Gtk {
        palette: adwaita(dark),
        own_accent: false,
    };
    for file in [theme_file, user_file].into_iter().flatten() {
        let colors = define_colors(&read_css(file), dark);
        g.own_accent |= defines_accent(&colors);
        g.palette = apply(g.palette, &colors);
    }
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder for one test's files.
    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("totaldrop-gtk-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap_or_default();
        d
    }

    fn rgb(c: &HashMap<String, Colour>, name: &str, under: Rgb) -> String {
        c.get(name).map(|c| c.over(under).hex()).unwrap_or_default()
    }

    #[test]
    fn adwaita_meets_contrast() {
        for dark in [false, true] {
            let p = adwaita(dark);
            assert!(p.ink.contrast(p.background) >= 4.5);
            assert!(p.muted.contrast(p.background) >= 4.5);
            assert!(p.accent_text.contrast(p.accent) >= ACCENT_TEXT_CONTRAST);
        }
    }

    #[test]
    fn reads_define_color() {
        let css = "/* a theme */\n@define-color window_bg_color #242424;\n\
                   @define-color window_fg_color rgba(255, 255, 255, 1);\n\
                   @define-color card_bg_color rgba(255,255,255,0.08);\n\
                   @define-color accent_bg_color @blue_3;\n\
                   @define-color blue_3 #3584e4;\n\
                   @define-color headerbar_bg_color shade(#303030, 1.1);\n\
                   @define-color theme_selected_bg_color #f0f;";
        let c = define_colors(css, false);
        let under = Rgb(0x24, 0x24, 0x24);
        assert_eq!(rgb(&c, "window_bg_color", under), "#242424");
        assert_eq!(rgb(&c, "window_fg_color", under), "#ffffff");
        assert_eq!(rgb(&c, "card_bg_color", under), "#363636");
        // Defined later: resolved by 2-pass forward reference resolution.
        assert_eq!(rgb(&c, "accent_bg_color", under), "#3584e4");
        assert_eq!(rgb(&c, "headerbar_bg_color", under), "#353535");
        assert_eq!(rgb(&c, "theme_selected_bg_color", under), "#ff00ff");
    }

    #[test]
    fn css_color_4_engine() {
        let css = r#"
            @define-color test_hsl hsl(120, 100%, 50%);
            @define-color test_hsla hsla(240, 100%, 50%, 0.5);
            @define-color test_oklch oklch(0.6 0.2 140);
            @define-color test_alpha alpha(#ff0000, 0.4);
            @define-color test_shade shade(#102030, 2.0);
            @define-color test_mix mix(#ff0000, #0000ff, 0.5);
            @define-color test_color_mix_srgb color-mix(in srgb, #ff0000 50%, #00ff00 50%);
            @define-color test_color_mix_oklab color-mix(in oklab, #ffffff 50%, #000000 50%);
        "#;
        let c = define_colors(css, false);
        assert_eq!(c["test_hsl"].rgb.hex(), "#00ff00");
        assert_eq!(c["test_hsla"].rgb.hex(), "#0000ff");
        assert_eq!(c["test_hsla"].alpha, 0.5);
        assert!(c.contains_key("test_oklch"));
        assert_eq!(c["test_alpha"].rgb.hex(), "#ff0000");
        assert_eq!(c["test_alpha"].alpha, 0.4);
        assert_eq!(c["test_shade"].rgb.hex(), "#204060");
        assert_eq!(c["test_mix"].rgb.hex(), "#800080");
        assert!(c.contains_key("test_color_mix_srgb"));
        assert!(c.contains_key("test_color_mix_oklab"));
    }

    #[test]
    fn css_color_4_cycles_fallbacks_and_invalid_values() {
        let css = r#"
            @define-color cycle_a @cycle_b;
            @define-color cycle_b @cycle_c;
            @define-color cycle_c @cycle_a;
            @define-color valid_after #123456;
            :root {
                --with-fallback: var(--does-not-exist, #3584e4);
                --zero-mix: color-mix(in srgb, #ff0000 0%, #00ff00 0%);
                --bad-space: color-mix(in bogus, #ff0000 50%, #00ff00 50%);
                --ok-linear: color-mix(in srgb-linear, #ffffff 50%, #000000 50%);
                --nan-hsl: hsl(NaN, 100%, 50%);
                --nan-oklch: oklch(0.6 NaN 140);
                --nan-shade: shade(#102030, NaN);
            }
        "#;
        let c = define_colors(css, false);
        assert!(!c.contains_key("cycle_a"));
        assert!(!c.contains_key("cycle_b"));
        assert!(!c.contains_key("cycle_c"));
        assert_eq!(c["valid_after"].rgb.hex(), "#123456");
        assert_eq!(c["with_fallback"].rgb.hex(), "#3584e4");
        assert!(!c.contains_key("zero_mix"));
        assert!(!c.contains_key("bad_space"));
        assert!(c.contains_key("ok_linear"));
        assert!(!c.contains_key("nan_hsl"));
        assert!(!c.contains_key("nan_oklch"));
        assert!(!c.contains_key("nan_shade"));
    }

    #[test]
    fn comments_and_rules_do_not_hide_colours() {
        let css = "/* @define-color accent_bg_color #f00; */\n\
                   @define-color window_bg_color #101010;\n\
                   window { color: red; }\n\
                   @define-color accent_bg_color #00ff00;";
        let c = define_colors(css, false);
        assert_eq!(rgb(&c, "window_bg_color", Rgb::WHITE), "#101010");
        assert_eq!(rgb(&c, "accent_bg_color", Rgb::WHITE), "#00ff00");
    }

    #[test]
    fn reads_css_variables() {
        let css = ":root { --accent-bg-color: #e01b24; --accent-color: var(--accent-bg-color); }";
        let c = define_colors(css, false);
        assert_eq!(rgb(&c, "accent_bg_color", Rgb::WHITE), "#e01b24");
        assert_eq!(rgb(&c, "accent_color", Rgb::WHITE), "#e01b24");
        assert!(defines_accent(&c));
    }

    #[test]
    fn variables_follow_the_scheme_and_skip_widgets() {
        let css = ":root { --window-bg-color: #fafafa }\n\
                   @media (prefers-color-scheme: dark) { :root { --window-bg-color: #111111; } }\n\
                   .destructive-action { --accent-bg-color: #ff0000; }\n\
                   button { @define-color nested #00ff00; }";
        let light = define_colors(css, false);
        let dark = define_colors(css, true);
        assert_eq!(rgb(&light, "window_bg_color", Rgb::WHITE), "#fafafa");
        assert_eq!(rgb(&dark, "window_bg_color", Rgb::WHITE), "#111111");
        assert!(!defines_accent(&light) && !defines_accent(&dark));
        assert!(!light.contains_key("nested"));
    }

    #[test]
    fn odd_but_harmless_css() {
        let css = ":root { --a: url(\"data:x{y;\"); --window-bg-color: #101010; }\n\
                   @define-color b rgb(0 0 0 / NaN);\n\
                   @define-color accent_bg_color #e01b24";
        let c = define_colors(css, false);
        assert_eq!(rgb(&c, "window_bg_color", Rgb::WHITE), "#101010");
        assert!(!c.contains_key("b"));
        assert_eq!(rgb(&c, "accent_bg_color", Rgb::WHITE), "#e01b24");
    }

    #[test]
    fn reads_modern_colour_syntax() {
        let css = ":root { --window-fg-color: rgb(0 0 6 / 80%); --view-bg-color: #ffffff80; --a: #f008; }";
        let c = define_colors(css, false);
        assert_eq!(c["window_fg_color"].rgb.hex(), "#000006");
        assert!((c["window_fg_color"].alpha - 0.8).abs() < 1e-9);
        assert_eq!(rgb(&c, "view_bg_color", Rgb::BLACK), "#808080");
        assert_eq!(c["a"].rgb.hex(), "#ff0000");
    }

    #[test]
    fn applies_a_gtk3_theme() {
        let css = "@define-color theme_bg_color #2b2e37;\n\
                   @define-color theme_fg_color #d3dae3;\n\
                   @define-color theme_base_color #383c4a;\n\
                   @define-color theme_selected_bg_color #5294e2;";
        let p = apply(adwaita(false), &define_colors(css, false));
        assert!(p.dark);
        assert_eq!(p.background.hex(), "#2b2e37");
        assert_eq!(p.raised.hex(), "#383c4a");
        assert_eq!(p.accent.hex(), "#5294e2");
        assert!(p.muted.contrast(p.background) >= 4.5);
        assert!(p.accent_text.contrast(p.accent) >= ACCENT_TEXT_CONTRAST);
    }

    #[test]
    fn translucent_colours_lie_on_the_files_own_background() {
        // A dark file read for the light scheme (#174 review).
        let css = "@define-color window_bg_color #242424;\n\
                   @define-color window_fg_color #ffffff;\n\
                   @define-color card_bg_color rgba(255, 255, 255, 0.08);";
        let p = apply(adwaita(false), &define_colors(css, false));
        assert_eq!(p.raised.hex(), "#363636");
        assert!(p.ink.contrast(p.raised) >= 4.5);
    }

    #[test]
    fn an_accent_alone_changes_only_the_accent() {
        let css = "@define-color accent_bg_color #e01b24;";
        let p = apply(adwaita(false), &define_colors(css, false));
        let a = adwaita(false);
        assert_eq!(p.accent.hex(), "#e01b24");
        assert_eq!(p.raised, a.raised);
        assert_eq!(p.muted, a.muted);
        assert_eq!(p.rule, a.rule);
    }

    #[test]
    fn success_and_error_are_not_their_text() {
        let css = "@define-color error_bg_color #c01c28;\n\
                   @define-color error_fg_color #ffffff;\n\
                   @define-color success_bg_color #2ec27e;\n\
                   @define-color success_fg_color #ffffff;";
        let p = apply(adwaita(false), &define_colors(css, false));
        assert_eq!(p.error.hex(), "#c01c28");
        assert_eq!(p.success.hex(), "#2ec27e");
    }

    #[test]
    fn nothing_defined_keeps_adwaita() {
        assert_eq!(apply(adwaita(true), &HashMap::new()), adwaita(true));
    }

    #[test]
    fn follows_imports_inside_the_theme_only() {
        let d = scratch("import");
        let write = |name: &str, text: &str| std::fs::write(d.join(name), text).unwrap_or_default();
        write(
            "gtk.css",
            "@import url(\"gtk-contained.css\");\n@import url(\"../outside.css\");\n@import url(\"resource:///org/gtk/x.css\");",
        );
        write("gtk-contained.css", "@define-color theme_bg_color #2b2e37;");
        let colors = define_colors(&read_css(&d.join("gtk.css")), false);
        assert_eq!(rgb(&colors, "theme_bg_color", Rgb::WHITE), "#2b2e37");
        assert_eq!(import_target("url(\"../outside.css\")"), None);
        assert_eq!(import_target("\"/etc/passwd\""), None);
        // A file that imports itself stops.
        write(
            "loop.css",
            "@import \"loop.css\"; @define-color theme_bg_color #000000;",
        );
        let looped = define_colors(&read_css(&d.join("loop.css")), false);
        assert_eq!(rgb(&looped, "theme_bg_color", Rgb::WHITE), "#000000");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_persons_css_comes_after_the_theme() {
        let d = scratch("layers");
        let theme = d.join("theme.css");
        let user = d.join("user.css");
        std::fs::write(
            &theme,
            "@define-color theme_bg_color #2b2e37; @define-color theme_fg_color #d3dae3;",
        )
        .unwrap_or_default();
        std::fs::write(&user, "@define-color accent_bg_color #e01b24;").unwrap_or_default();
        let g = palette_from(false, Some(&theme), Some(&user));
        assert_eq!(g.palette.background.hex(), "#2b2e37");
        assert_eq!(g.palette.accent.hex(), "#e01b24");
        assert!(g.own_accent);
        let plain = palette_from(true, Some(&d.join("missing.css")), None);
        assert_eq!(
            plain,
            Gtk {
                palette: adwaita(true),
                own_accent: false
            }
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn adwaita_named_themes_are_libadwaita() {
        assert_eq!(theme_css("Adwaita", false), None);
        assert_eq!(theme_css("Adwaita-dark", true), None);
        assert_eq!(theme_css("../etc", true), None);
        assert_eq!(theme_css("..", true), None);
        assert_eq!(theme_css(".", true), None);
        assert_eq!(theme_css("a\0b", true), None);
    }

    #[test]
    fn theme_roots_include_xdg_data_dirs_and_flatpak_runtime_extensions() {
        let roots = theme_roots(
            Some(PathBuf::from("/home/deck/.local/share")),
            Some(PathBuf::from("/home/deck")),
            Some(OsStr::new(
                "/app/share:relative/ignored:/usr/share:/usr/share/runtime/share:/usr/share",
            )),
            None,
        );
        assert_eq!(
            roots,
            vec![
                PathBuf::from("/home/deck/.local/share/themes"),
                PathBuf::from("/home/deck/.themes"),
                PathBuf::from("/app/share/themes"),
                PathBuf::from("/usr/share/themes"),
                PathBuf::from("/usr/share/runtime/share/themes"),
            ]
        );

        let fallback = theme_roots(None, None, Some(OsStr::new("relative-only:")), None);
        assert_eq!(
            fallback,
            vec![
                PathBuf::from("/usr/local/share/themes"),
                PathBuf::from("/usr/share/themes"),
            ]
        );

        let nix = scratch("nixos-themes");
        let with_nix = theme_roots(None, None, None, Some(&nix));
        assert!(with_nix.ends_with(std::slice::from_ref(&nix)));
        let _ = std::fs::remove_dir_all(&nix);
    }

    #[test]
    fn flatpak_runtime_gtk3_extension_is_found_and_user_theme_wins() {
        let base = std::env::temp_dir().join(format!("totaldrop-gtk-xdg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let user_data = base.join("user-data");
        let runtime_share = base.join("runtime-share");
        let ext_css = runtime_share.join("themes/adw-gtk3/gtk-3.0/gtk.css");
        let ext_dark = runtime_share.join("themes/adw-gtk3/gtk-3.0/gtk-dark.css");
        std::fs::create_dir_all(ext_css.parent().unwrap()).unwrap();
        std::fs::write(&ext_css, "@define-color window_bg_color #fafafa;").unwrap();
        std::fs::write(&ext_dark, "@define-color window_bg_color #242424;").unwrap();

        let roots = theme_roots(
            Some(user_data.clone()),
            None,
            Some(runtime_share.as_os_str()),
            None,
        );
        assert_eq!(
            theme_css_in(&roots, "adw-gtk3", false),
            Some(ext_css.clone())
        );
        assert_eq!(theme_css_in(&roots, "adw-gtk3", true), Some(ext_dark));

        // A theme in the person's own data dir still takes precedence over
        // runtime extensions.
        let user_css = user_data.join("themes/adw-gtk3/gtk-4.0/gtk.css");
        std::fs::create_dir_all(user_css.parent().unwrap()).unwrap();
        std::fs::write(&user_css, "@define-color window_bg_color #111111;").unwrap();
        assert_eq!(theme_css_in(&roots, "adw-gtk3", false), Some(user_css));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn follows_symlinked_theme_files_drops_bad_imports_and_bounds_css() {
        let base = scratch("security");
        let outside = base.join("outside");
        let theme = base.join("theme");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&theme).unwrap();

        // Dotfile-manager setup: symlinked gtk.css resolves @import from its
        // lexical parent, and a symlinked colors.css pointing outside is read.
        let external_gtk = outside.join("real-gtk.css");
        std::fs::write(&external_gtk, "@import \"colors.css\";").unwrap();
        let external_colors = outside.join("real-colors.css");
        std::fs::write(&external_colors, "@define-color theme_bg_color #123456;").unwrap();
        std::os::unix::fs::symlink(&external_gtk, theme.join("gtk.css")).unwrap();
        std::os::unix::fs::symlink(&external_colors, theme.join("colors.css")).unwrap();
        let colors = define_colors(&read_css(&theme.join("gtk.css")), false);
        assert_eq!(
            colors.get("theme_bg_color").map(|c| c.rgb.hex()),
            Some("#123456".to_owned())
        );

        // Non-relative imports and depth-limited imports are dropped rather
        // than emitted raw.
        let bad_target = outside.join("secret.css");
        std::fs::write(&bad_target, "@define-color leaked #654321;").unwrap();
        std::fs::write(
            theme.join("bad.css"),
            "@import \"../outside/secret.css\"; @import url(\"resource:///org/gtk/theme.css\"); @define-color ok #010203;",
        )
        .unwrap();
        let bad_expanded = read_css(&theme.join("bad.css"));
        assert!(!bad_expanded.contains("@import"));
        assert!(!bad_expanded.contains("#654321"));
        assert!(bad_expanded.contains("#010203"));

        std::fs::write(theme.join("d4.css"), "@define-color deep #999999;").unwrap();
        std::fs::write(theme.join("d3.css"), "@import \"d4.css\";").unwrap();
        let mut visited = HashMap::new();
        let mut remaining = MAX_CSS_TOTAL;
        let depth0 = read_css_at(&theme.join("d3.css"), 0, &mut visited, &mut remaining);
        assert!(!depth0.contains("@import"));
        assert!(!depth0.contains("#999999"));

        // A depth-0 visit to z.css via x -> y -> z must not block expanding
        // z.css's imports when gtk.css later imports z.css directly, and must
        // not emit z.css's own rules twice.
        std::fs::write(theme.join("deep-leaf.css"), "@define-color dl #13579b;").unwrap();
        std::fs::write(
            theme.join("z.css"),
            "@import \"deep-leaf.css\"; @define-color zc #2468ac;",
        )
        .unwrap();
        std::fs::write(theme.join("y.css"), "@import \"z.css\";").unwrap();
        std::fs::write(theme.join("x.css"), "@import \"y.css\";").unwrap();
        std::fs::write(
            theme.join("revisit.css"),
            "@import \"x.css\"; @import \"z.css\";",
        )
        .unwrap();
        let revisited = read_css(&theme.join("revisit.css"));
        assert_eq!(revisited.matches("#13579b").count(), 1);
        assert_eq!(revisited.matches("#2468ac").count(), 1);

        // Repeated/diamond non-cyclic imports preserve import position within budget.
        std::fs::write(theme.join("leaf.css"), "@define-color c1 #abcdef;").unwrap();
        std::fs::write(
            theme.join("mid.css"),
            "@import \"leaf.css\"; @import \"leaf.css\"; @import \"leaf.css\";",
        )
        .unwrap();
        std::fs::write(
            theme.join("diamond.css"),
            "@import \"mid.css\"; @import \"mid.css\"; @import \"leaf.css\";",
        )
        .unwrap();
        let expanded = read_css(&theme.join("diamond.css"));
        assert_eq!(expanded.matches("#abcdef").count(), 7);

        // Single file exceeding THEME_FILE_MAX is rejected.
        let oversized = theme.join("huge.css");
        let big = format!(
            "@define-color theme_bg_color #112233; /* {} */",
            "a".repeat(usize::try_from(super::super::THEME_FILE_MAX).unwrap() + 64)
        );
        std::fs::write(&oversized, big).unwrap();
        assert!(read_css(&oversized).is_empty());

        // Invalid UTF-8 reads and failed canonicalize calls charge the budget.
        let bad_utf8 = theme.join("bad-utf8.css");
        std::fs::write(&bad_utf8, vec![0xffu8; 180]).unwrap();
        let mut visited = HashMap::new();
        let mut remaining = 200usize;
        assert!(read_css_at(&bad_utf8, IMPORT_DEPTH, &mut visited, &mut remaining).is_empty());
        assert_eq!(remaining, 20);
        let missing = theme.join("missing.css");
        assert!(read_css_at(&missing, IMPORT_DEPTH, &mut visited, &mut remaining).is_empty());
        assert_eq!(remaining, 0);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn eval_color_bounds_recursion_depth() {
        let deep_lighter = format!(
            "{}{}{}",
            "lighter(".repeat(5000),
            "#102030",
            ")".repeat(5000)
        );
        assert_eq!(eval_color(&deep_lighter, &HashMap::new()), None);

        let deep_var = format!(
            "{}{}{}",
            "var(--missing, ".repeat(5000),
            "#102030",
            ")".repeat(5000)
        );
        assert_eq!(eval_color(&deep_var, &HashMap::new()), None);

        let shallow = "lighter(lighter(darker(#406080)))";
        assert!(eval_color(shallow, &HashMap::new()).is_some());
    }

    #[test]
    fn strip_comments_handles_slash_star_slash_and_hyphen_define_color_and_deferred_fallback() {
        let css = "/*/ @define-color leak #ff0000; */\n\
                   @define-color accent-bg-color #112233;\n\
                   @define-color accent_copy @accent-bg-color;\n\
                   :root {\n\
                       --forward-with-fallback: var(--defined-later, #111111);\n\
                       --defined-later: #222222;\n\
                       --missing-with-fallback: var(--does-not-exist, #333333);\n\
                       --uses-missing: var(--missing-with-fallback);\n\
                   }";
        let c = define_colors(css, false);
        assert!(!c.contains_key("leak"));
        assert_eq!(c["accent_bg_color"].rgb.hex(), "#112233");
        assert_eq!(c["accent_copy"].rgb.hex(), "#112233");
        assert_eq!(c["forward_with_fallback"].rgb.hex(), "#222222");
        assert_eq!(c["missing_with_fallback"].rgb.hex(), "#333333");
        assert_eq!(c["uses_missing"].rgb.hex(), "#333333");
    }

    #[test]
    fn demand_var_resolution_handles_nested_fallbacks_long_chains_and_winning_decls() {
        let nested = ":root { --accent-bg-color:var(--base,#111); --base:var(--missing,#222); }";
        let c1 = define_colors(nested, false);
        assert_eq!(c1["base"].rgb.hex(), "#222222");
        assert_eq!(c1["accent_bg_color"].rgb.hex(), "#222222");

        let mut chain = String::from(":root {");
        for i in 0..25 {
            chain.push_str(&format!(" --c{i}: var(--c{});", i + 1));
        }
        chain.push_str(" --c25: #445566; }");
        let c2 = define_colors(&chain, false);
        assert_eq!(c2["c0"].rgb.hex(), "#445566");

        let winning = ":root { --base:#fff; --base:var(--later); --accent-bg-color:var(--base); --later:#000; }";
        let c3 = define_colors(winning, false);
        assert_eq!(c3["base"].rgb.hex(), "#000000");
        assert_eq!(c3["accent_bg_color"].rgb.hex(), "#000000");
    }

    #[test]
    fn oklch_pct_chroma_hsl_shade_and_premultiplied_color_mix() {
        let css = ":root {\n\
            --oklch-pct: oklch(60% 25% 140);\n\
            --oklch-num: oklch(60% 0.1 140);\n\
            --shade-red: shade(#ff0000, 1.5);\n\
            --mix-sub100: color-mix(in srgb, white 25%, black 25%);\n\
            --mix-trans: color-mix(in srgb, white, transparent);\n\
            --mix-oklab-trans: color-mix(in oklab, white, transparent);\n\
            --mix-oklch-trans: color-mix(in oklch, white, transparent);\n\
            --mix-linear-trans: color-mix(in srgb-linear, white, transparent);\n\
        }";
        let c = define_colors(css, false);
        assert_eq!(c["oklch_pct"].rgb, c["oklch_num"].rgb);
        assert_eq!(c["shade_red"].rgb.hex(), "#ff8080");
        assert_eq!(c["mix_sub100"].rgb.hex(), "#808080");
        assert!((c["mix_sub100"].alpha - 0.5).abs() < 1e-9);
        for key in [
            "mix_trans",
            "mix_oklab_trans",
            "mix_oklch_trans",
            "mix_linear_trans",
        ] {
            assert_eq!(c[key].rgb.hex(), "#ffffff", "{key}");
            assert!((c[key].alpha - 0.5).abs() < 1e-9, "{key}");
        }
    }

    #[test]
    fn repeated_noncyclic_import_restores_overridden_color() {
        let d = scratch("repeat-import");
        std::fs::write(d.join("base.css"), "@define-color window_bg_color #224466;").unwrap();
        std::fs::write(
            d.join("gtk.css"),
            "@import \"base.css\"; @define-color window_bg_color #111111; @import \"base.css\";",
        )
        .unwrap();
        let colors = define_colors(&read_css(&d.join("gtk.css")), false);
        assert_eq!(colors["window_bg_color"].rgb.hex(), "#224466");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn settings_theme_falls_back_from_gtk4_without_theme_name_to_gtk3() {
        let d = scratch("settings-fallback");
        std::fs::create_dir_all(d.join("gtk-4.0")).unwrap();
        std::fs::create_dir_all(d.join("gtk-3.0")).unwrap();
        std::fs::write(
            d.join("gtk-4.0/settings.ini"),
            "[Settings]\ngtk-font-name=Sans 11\n",
        )
        .unwrap();
        std::fs::write(
            d.join("gtk-3.0/settings.ini"),
            "[Settings]\ngtk-theme-name=Arc-Dark\n",
        )
        .unwrap();
        assert_eq!(settings_theme_in(&d), Some("Arc-Dark".to_owned()));

        std::fs::write(
            d.join("gtk-4.0/settings.ini"),
            "[Settings]\ngtk-theme-name=Breeze\n",
        )
        .unwrap();
        assert_eq!(settings_theme_in(&d), Some("Breeze".to_owned()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn adversarial_cyclic_fallbacks_and_deep_chains_terminate_boundedly() {
        let mut exp_css = String::from(":root {\n");
        for i in 0..40 {
            let next = (i + 1) % 40;
            exp_css.push_str(&format!("  --x{i}: var(--x{next}, var(--x{next}));\n"));
        }
        exp_css.push('}');
        let exp_colors = define_colors(&exp_css, false);
        assert!(exp_colors.is_empty());

        let mut chain_css = String::from(":root {\n");
        for i in 0..600 {
            chain_css.push_str(&format!("  --c{i}: var(--c{});\n", i + 1));
        }
        chain_css.push_str("  --c600: #112233;\n}");
        let _ = define_colors(&chain_css, false);
    }
}
