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
                            '/' => match chars.peek() {
                                Some('/') => {
                                    // Line comment inside slashdash: consume up to
                                    // `\n` without letting braces inside the comment
                                    // alter `brace_depth`.
                                    chars.next();
                                    for lc in chars.by_ref() {
                                        if lc == '\n' {
                                            if brace_depth == 0 {
                                                out.push('\n');
                                            }
                                            break;
                                        }
                                    }
                                    if brace_depth == 0 {
                                        break;
                                    }
                                }
                                Some('*') => {
                                    // Nested KDL block comment inside slashdash:
                                    // consume without altering `brace_depth` or
                                    // terminating on newlines/braces inside it.
                                    chars.next();
                                    let mut depth: usize = 1;
                                    while let Some(bc) = chars.next() {
                                        if bc == '/' && chars.peek() == Some(&'*') {
                                            chars.next();
                                            depth += 1;
                                        } else if bc == '*' && chars.peek() == Some(&'/') {
                                            chars.next();
                                            depth -= 1;
                                            if depth == 0 {
                                                break;
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            },
                            '{' => brace_depth += 1,
                            '}' => {
                                if brace_depth > 0 {
                                    brace_depth -= 1;
                                    if brace_depth == 0 {
                                        out.push(' ');
                                        break;
                                    }
                                } else {
                                    // Closing brace of an enclosing block ends
                                    // an inline slashdash node (e.g.
                                    // `window-rule { /- foo }`).
                                    out.push(' ');
                                    out.push('}');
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

/// KDL tokens needed to track block nesting and extract `geometry-corner-radius`
/// exclusively from top-level `layout { }` blocks.
#[derive(Debug, PartialEq, Eq)]
enum KdlToken<'a> {
    Word(&'a str),
    LBrace,
    RBrace,
    Sep,
}

/// Tokenize comment-stripped KDL text into words (keeping double-quoted strings
/// intact as single tokens), block braces `{` / `}`, and statement separators
/// (`;` / `\n`).
fn tokenize_kdl(clean: &str) -> Vec<KdlToken<'_>> {
    let mut tokens = Vec::new();
    let bytes = clean.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'{' => {
                tokens.push(KdlToken::LBrace);
                i += 1;
            }
            b'}' => {
                tokens.push(KdlToken::RBrace);
                i += 1;
            }
            b';' | b'\n' => {
                tokens.push(KdlToken::Sep);
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(bytes.len());
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i += 1;
                    }
                }
                tokens.push(KdlToken::Word(&clean[start..i]));
            }
            c if c.is_ascii_whitespace() => {
                i += 1;
            }
            _ => {
                let start = i;
                while i < bytes.len() {
                    let ch = bytes[i];
                    if ch.is_ascii_whitespace() || matches!(ch, b'{' | b'}' | b';' | b'\n' | b'"') {
                        break;
                    }
                    i += 1;
                }
                tokens.push(KdlToken::Word(&clean[start..i]));
            }
        }
    }

    tokens
}

fn parse_radius_token(val_token: &str) -> Option<i32> {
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
    let v = stripped.parse::<f64>().ok()?;
    v.is_finite().then_some((v.round() as i32).clamp(0, 64))
}

/// Parse `geometry-corner-radius <number>` strictly from top-level `layout { }`
/// blocks in a Niri KDL configuration string. Per-window `window-rule { }`
/// blocks and nested sub-blocks are ignored so they cannot override the global
/// layout corner radius.
pub fn parse_geometry_corner_radius(kdl: &str) -> Option<i32> {
    let clean = strip_kdl_comments(kdl);
    let tokens = tokenize_kdl(&clean);

    let mut block_stack: Vec<&str> = Vec::new();
    let mut stmt_node: Option<&str> = None;
    let mut last_found = None;

    let mut i = 0;
    while i < tokens.len() {
        match tokens[i] {
            KdlToken::Sep => {
                stmt_node = None;
                i += 1;
            }
            KdlToken::LBrace => {
                let name = stmt_node.take().unwrap_or("");
                block_stack.push(name);
                i += 1;
            }
            KdlToken::RBrace => {
                stmt_node = None;
                block_stack.pop();
                i += 1;
            }
            KdlToken::Word(word) => {
                let is_node_name = stmt_node.is_none();
                if is_node_name {
                    stmt_node = Some(word);
                }
                if is_node_name
                    && block_stack.as_slice() == ["layout"]
                    && word == "geometry-corner-radius"
                    && let Some(KdlToken::Word(val_token)) = tokens.get(i + 1)
                    && let Some(radius) = parse_radius_token(val_token)
                {
                    last_found = Some(radius);
                }
                i += 1;
            }
        }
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
        assert_eq!(parse_geometry_corner_radius(sample), Some(16));

        // Per-window rules and non-layout blocks must not override or supply
        // the global layout corner radius.
        assert_eq!(
            parse_geometry_corner_radius("window-rule { geometry-corner-radius 8.5 }"),
            None
        );
        assert_eq!(
            parse_geometry_corner_radius("geometry-corner-radius 14"),
            None
        );
        assert_eq!(
            parse_geometry_corner_radius("window-rule { layout { geometry-corner-radius 20 } }"),
            None
        );
        assert_eq!(
            parse_geometry_corner_radius(
                "layout { focus-ring { geometry-corner-radius 4 } geometry-corner-radius 12 }"
            ),
            Some(12)
        );

        let commented = "layout {\n  // geometry-corner-radius 20\n  geometry-corner-radius 10\n}";
        assert_eq!(parse_geometry_corner_radius(commented), Some(10));

        let node_commented =
            "layout {\n  /- geometry-corner-radius 24\n  geometry-corner-radius 12\n}";
        assert_eq!(parse_geometry_corner_radius(node_commented), Some(12));

        let block_commented =
            "/- layout {\n  geometry-corner-radius 24\n}\nlayout {\n  geometry-corner-radius 11\n}";
        assert_eq!(parse_geometry_corner_radius(block_commented), Some(11));

        let quoted = r#"layout { geometry-corner-radius "16" }"#;
        assert_eq!(parse_geometry_corner_radius(quoted), Some(16));

        let typed = "layout { geometry-corner-radius (f32)14.0 }";
        assert_eq!(parse_geometry_corner_radius(typed), Some(14));

        let clamped_high = "layout { geometry-corner-radius 128 }";
        assert_eq!(parse_geometry_corner_radius(clamped_high), Some(64));

        let clamped_low = "layout { geometry-corner-radius -10 }";
        assert_eq!(parse_geometry_corner_radius(clamped_low), Some(0));
    }

    #[test]
    fn rejects_non_finite_malformed_and_commented_kdl_inputs() {
        for bad in [
            "layout { geometry-corner-radius NaN }",
            "layout { geometry-corner-radius -NaN }",
            "layout { geometry-corner-radius inf }",
            "layout { geometry-corner-radius -inf }",
            "layout { geometry-corner-radius (f32)NaN }",
            r#"layout { geometry-corner-radius "16 }"#,
            r#"layout { geometry-corner-radius "invalid" }"#,
            "/* unclosed comment layout { geometry-corner-radius 16 }",
            "/*/ layout { geometry-corner-radius 16 }",
            "/* outer /* inner */ layout { geometry-corner-radius 16 } */",
        ] {
            assert_eq!(parse_geometry_corner_radius(bad), None, "{bad:?}");
        }
        assert_eq!(
            parse_geometry_corner_radius("layout { geometry-corner-radius 1000000 }"),
            Some(64)
        );
    }

    #[test]
    fn quoted_urls_and_globs_do_not_corrupt_comment_stripping() {
        let kdl = r#"
            spawn-at-startup "sh" "-c" "echo https://example.com /tmp/* \"escaped\" { }"
            /- ignored-node "brace { inside quote" ; layout { geometry-corner-radius 10 }
            window-rule {
                geometry-corner-radius 22
            }
        "#;
        assert_eq!(parse_geometry_corner_radius(kdl), Some(10));

        let glob_before_radius =
            "spawn-at-startup \"/tmp/*\"\nlayout {\n  geometry-corner-radius 15\n}\n";
        assert_eq!(parse_geometry_corner_radius(glob_before_radius), Some(15));
    }

    #[test]
    fn inline_slashdash_does_not_swallow_enclosing_brace() {
        assert_eq!(
            parse_geometry_corner_radius(
                "window-rule { /- foo } layout { geometry-corner-radius 14 }"
            ),
            Some(14)
        );
        assert_eq!(
            parse_geometry_corner_radius(
                "layout { /- geometry-corner-radius 24 } layout { geometry-corner-radius 10 }"
            ),
            Some(10)
        );
        assert_eq!(
            parse_geometry_corner_radius("layout { /- geometry-corner-radius 24 }"),
            None
        );
        assert_eq!(
            parse_geometry_corner_radius(
                "layout { /- inner { geometry-corner-radius 24 } geometry-corner-radius 12 }"
            ),
            Some(12)
        );
        // Comments nested inside slashdashed nodes must not leak commented-out
        // tokens or swallow subsequent active rules.
        assert_eq!(
            parse_geometry_corner_radius("layout { /- /* } */ geometry-corner-radius 24 }"),
            None
        );
        assert_eq!(
            parse_geometry_corner_radius(
                "layout { /- foo /* multi\nline */ geometry-corner-radius 24 }"
            ),
            None
        );
        assert_eq!(
            parse_geometry_corner_radius(
                "layout {\n  /- foo // open {\n  geometry-corner-radius 12\n}"
            ),
            Some(12)
        );
        assert_eq!(
            parse_geometry_corner_radius(
                "window-rule { /- /* {{ */ foo }\nlayout { geometry-corner-radius 12 }"
            ),
            Some(12)
        );
    }
}
