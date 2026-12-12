// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Niri scrollable tiling Wayland compositor theme support.
//!
//! Reads geometry corner radius from `~/.config/niri/config.kdl`.

use std::path::{Path, PathBuf};

use crate::theme::host;

/// Standard corner radius used by Niri when none is configured.
pub const DEFAULT_NIRI_RADIUS: i32 = 12;

/// Whether Niri is the active compositor in this session.
pub fn running() -> bool {
    let env = host::env();
    env.niri_socket.is_some()
        || env
            .xdg_current_desktop
            .split(':')
            .any(|d| d.eq_ignore_ascii_case("niri"))
}

/// The path to Niri's configuration file (`~/.config/niri/config.kdl`).
pub fn config_path() -> Option<PathBuf> {
    host::config_dir().map(|d| d.join("niri/config.kdl"))
}

/// Strip KDL comments (`//...`, nested `/*...*/`, and `/-` node/block comments)
/// from the configuration text while preserving double-quoted strings (so URLs
/// such as `"https://..."` and globs like `"/tmp/*"` are not treated as comments).
fn strip_kdl_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            out.push(c);
            while let Some(sc) = chars.next() {
                out.push(sc);
                if sc == '\\' {
                    if let Some(escaped) = chars.next() {
                        out.push(escaped);
                    }
                } else if sc == '"' {
                    break;
                }
            }
        } else if c == '/' {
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
                    // Nested KDL block comment
                    chars.next();
                    let mut depth: usize = 1;
                    while let Some(next_c) = chars.next() {
                        if next_c == '/' && chars.peek() == Some(&'*') {
                            chars.next();
                            depth += 1;
                        } else if next_c == '*' && chars.peek() == Some(&'/') {
                            chars.next();
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                    }
                    out.push(' ');
                }
                Some('-') => {
                    // KDL slashdash node/block comment `/-`
                    chars.next();
                    while let Some(&ws) = chars.peek() {
                        if ws.is_whitespace() {
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    let mut brace_depth: usize = 0;
                    while let Some(next_c) = chars.next() {
                        match next_c {
                            '"' => {
                                while let Some(sc) = chars.next() {
                                    if sc == '\\' {
                                        let _ = chars.next();
                                    } else if sc == '"' {
                                        break;
                                    }
                                }
                            }
                            '{' => brace_depth += 1,
                            '}' if brace_depth > 0 => {
                                brace_depth -= 1;
                                if brace_depth == 0 {
                                    break;
                                }
                            }
                            ';' | '\n' if brace_depth == 0 => {
                                out.push(next_c);
                                break;
                            }
                            _ => {}
                        }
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

/// Parse `geometry-corner-radius <number>` from a KDL string.
pub fn parse_geometry_corner_radius(kdl: &str) -> Option<i32> {
    let clean = strip_kdl_comments(kdl);
    let mut last_found = None;

    // Split on whitespace or delimiters like `{`, `}`, `;`
    let tokens: Vec<&str> = clean
        .split(|c: char| c.is_whitespace() || c == ';' || c == '{' || c == '}')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    let mut i = 0;
    while i < tokens.len() {
        if tokens[i] == "geometry-corner-radius" {
            // Next token should be the number or type tag e.g. (f32)12 or "16".
            if let Some(&val_token) = tokens.get(i + 1) {
                let unquoted = if let Some(inner) = val_token
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                {
                    inner
                } else if let Some(inner) = val_token
                    .strip_prefix('\'')
                    .and_then(|s| s.strip_suffix('\''))
                {
                    inner
                } else {
                    val_token
                };
                let stripped = unquoted
                    .strip_prefix('(')
                    .and_then(|s| s.split_once(')'))
                    .map(|(_, rest)| rest)
                    .unwrap_or(unquoted);
                if let Ok(v) = stripped.parse::<f64>()
                    && v.is_finite()
                {
                    last_found = Some((v.round() as i32).clamp(0, 64));
                }
            }
        }
        i += 1;
    }

    last_found
}

/// Read Niri's `geometry-corner-radius` from `~/.config/niri/config.kdl`.
pub fn read_rounding() -> Option<i32> {
    let path = config_path()?;
    read_rounding_from(&path).or(Some(DEFAULT_NIRI_RADIUS))
}

/// Read rounding from a specific file path.
pub fn read_rounding_from(path: &Path) -> Option<i32> {
    let text = super::read_bounded(path, super::THEME_FILE_MAX)?;
    parse_geometry_corner_radius(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kdl_corner_radius() {
        let sample = r#"
            // Global settings
            prefer-no-csd

            layout {
                geometry-corner-radius 16
                clip-to-geometry true
            }

            window-rule {
                geometry-corner-radius 8.5
            }
        "#;
        assert_eq!(parse_geometry_corner_radius(sample), Some(9));

        let top_level = "geometry-corner-radius 14";
        assert_eq!(parse_geometry_corner_radius(top_level), Some(14));

        let commented = "// geometry-corner-radius 20\ngeometry-corner-radius 10";
        assert_eq!(parse_geometry_corner_radius(commented), Some(10));

        let node_commented = "/- geometry-corner-radius 24\ngeometry-corner-radius 12";
        assert_eq!(parse_geometry_corner_radius(node_commented), Some(12));

        let block_commented =
            "/- window-rule {\n  geometry-corner-radius 24\n}\ngeometry-corner-radius 11";
        assert_eq!(parse_geometry_corner_radius(block_commented), Some(11));

        let quoted = r#"geometry-corner-radius "16""#;
        assert_eq!(parse_geometry_corner_radius(quoted), Some(16));

        let typed = "geometry-corner-radius (f32)14.0";
        assert_eq!(parse_geometry_corner_radius(typed), Some(14));

        let clamped_high = "geometry-corner-radius 128";
        assert_eq!(parse_geometry_corner_radius(clamped_high), Some(64));

        let clamped_low = "geometry-corner-radius -10";
        assert_eq!(parse_geometry_corner_radius(clamped_low), Some(0));
    }

    #[test]
    fn rejects_non_finite_malformed_and_commented_kdl_inputs() {
        for bad in [
            "geometry-corner-radius NaN",
            "geometry-corner-radius -NaN",
            "geometry-corner-radius inf",
            "geometry-corner-radius -inf",
            "geometry-corner-radius (f32)NaN",
            r#"geometry-corner-radius "16"#,
            r#"geometry-corner-radius "invalid"#,
            "/* unclosed comment geometry-corner-radius 16",
            "/*/ geometry-corner-radius 16",
            "/* outer /* inner */ geometry-corner-radius 16 */",
        ] {
            assert_eq!(parse_geometry_corner_radius(bad), None, "{bad:?}");
        }
        assert_eq!(
            parse_geometry_corner_radius("geometry-corner-radius 1000000"),
            Some(64)
        );
    }

    #[test]
    fn quoted_urls_and_globs_do_not_corrupt_comment_stripping() {
        let kdl = r#"
            spawn-at-startup "sh" "-c" "echo https://example.com /tmp/* \"escaped\""
            /- ignored-node "brace { inside quote" ; geometry-corner-radius 10
            window-rule {
                geometry-corner-radius 10
            }
        "#;
        assert_eq!(parse_geometry_corner_radius(kdl), Some(10));

        let glob_before_radius = "spawn-at-startup \"/tmp/*\"\ngeometry-corner-radius 15\n";
        assert_eq!(parse_geometry_corner_radius(glob_before_radius), Some(15));
    }
}
