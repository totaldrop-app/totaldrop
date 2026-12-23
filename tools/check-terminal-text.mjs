#!/usr/bin/env node
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node tools/check-terminal-text.mjs
//
// Automated check for the untrusted terminal output rule recorded in
// docs/surec.md (#329, #398, #399): every non-test CLI output sink in
// crates/totaldrop-cli/src/ must pass external/untrusted text through the
// control-character and Bidi sanitizer (`visible` / `reveal_controls` or
// `reveal_text`, imported from `totaldrop_l10n` and unshadowed), use a
// verified sanitizer-backed helper (`detail_line`, `destination_error_line`,
// `folder_not_kept_line`, `save_prompt`, `connecting_line`, or `shown_text`
// gated on `stdout().is_terminal()`), emit only static localized messages /
// counts, or match an exact, reasoned entry in `ALLOWLIST` below.
//
// Security design:
// - `stripCommentsOnly` strips `//` and nested `/* */` comments while keeping
//   string literals intact, so comments can never satisfy any guard.
// - `stripCfgTestItems` only strips items with an explicit item keyword after
//   `#[cfg(...test...)]` (balanced parens), failing closed on struct fields,
//   enum variants, match arms, or array elements.
// - `ALLOWLIST` entries match normalized call expressions **verbatim** (`exact`),
//   never via substring `.includes()`, and scope functions by module/impl path.
// - Sanitized local variables are tracked lexically (must be declared before
//   use, inside the enclosing block, with no shadowing/pattern rebinding,
//   reassignment, `&mut` borrow, or mutating method call in the enclosing block).

import { existsSync, readFileSync, readdirSync, realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export const RULE = "unsanitized-terminal-output";
export const TARGET_DIR = "crates/totaldrop-cli/src";

export const DIRECT_SANITIZERS = new Set([
  "visible",
  "reveal_controls",
  "reveal_text",
]);

/** Required sanitizer import check on crates/totaldrop-cli/src/main.rs. */
export const REQUIRED_SANITIZER_IMPORTS = [
  /use\s+totaldrop_l10n::\{[^}]*\breveal_controls\s+as\s+visible\b[^}]*\breveal_text\b[^}]*\}\s*;/,
];

/** Line-formatting helpers whose single top-level definitions are verified
 * (with comments stripped) to sanitize every untrusted input and return it. */
export const VERIFIED_HELPERS = [
  {
    name: "detail_line",
    checks: [
      {
        pattern: /^\{\s*format!\s*\(\s*"  \(\{\}\)"\s*,\s*visible\s*\(\s*&e\.to_string\(\)\s*\)\s*\)\s*\}\s*$/,
        desc: "body must solely return format!(\"  ({})\", visible(&e.to_string()))",
      },
    ],
  },
  {
    name: "destination_error_line",
    checks: [
      {
        pattern: /^\{\s*let\s+shown\s*=\s*visible\s*\(\s*&dest\.display\(\)\.to_string\(\)\s*\)\s*;\s*let\s+key\s*=\s*match\s+kind\s*\{\s*std::io::ErrorKind::NotFound\s*\|\s*std::io::ErrorKind::NotADirectory\s*=>\s*"cliNoFolder"\s*,\s*_\s*=>\s*"cliFolderNotWritable"\s*,?\s*\}\s*;\s*s\.get\(\s*key\s*,\s*&\[\s*\(\s*"folder"\s*,\s*Arg::Text\(&shown\)\s*\)\s*,?\s*\]\s*,?\s*\)\s*\}\s*$/,
        desc: "body must bind shown = visible(&dest.display().to_string()), select cliNoFolder/cliFolderNotWritable, and return s.get(key, ...)",
      },
    ],
  },
  {
    name: "folder_not_kept_line",
    checks: [
      {
        pattern: /^\{\s*let\s+shown\s*=\s*visible\s*\(\s*&folder\.display\(\)\.to_string\(\)\s*\)\s*;\s*let\s+kept\s*=\s*visible\s*\(\s*&downloads\.display\(\)\.to_string\(\)\s*\)\s*;\s*s\.get\(\s*"cliFolderNotKept"\s*,\s*&\[\s*\(\s*"folder"\s*,\s*Arg::Text\(&shown\)\s*\)\s*,\s*\(\s*"downloads"\s*,\s*Arg::Text\(&kept\)\s*\)\s*,?\s*\]\s*,?\s*\)\s*\}\s*$/,
        desc: "body must bind shown/kept via visible() and return s.get(\"cliFolderNotKept\", ...)",
      },
    ],
  },
  {
    name: "save_prompt",
    checks: [
      {
        pattern: /^\{\s*let\s+shown\s*=\s*visible\s*\(\s*&dest\.display\(\)\.to_string\(\)\s*\)\s*;\s*s\.get\s*\(\s*"cliPromptSave"\s*,\s*&\[\(\s*"folder"\s*,\s*Arg::Text\(&shown\)\s*\)\]\s*\)\s*\}\s*$/,
        desc: "body must bind shown = visible(&dest.display().to_string()) and return s.get(\"cliPromptSave\", ...)",
      },
    ],
  },
  {
    name: "connecting_line",
    checks: [
      {
        pattern: /^\{\s*let\s+code\s*=\s*TransferCode::parse\(typed\)\?\.to_english\(\)\s*;\s*let\s+line\s*=\s*s\.get\s*\(\s*"cliConnectingCode"\s*,\s*&\[\(\s*"code"\s*,\s*Arg::Text\(&code\)\s*\)\]\s*\)\s*;\s*Ok\(\(\s*code\s*,\s*line\s*\)\)\s*\}\s*$/,
        desc: "body must normalize typed code via TransferCode::parse(typed)?.to_english() and return Ok((code, line))",
      },
    ],
  },
  {
    name: "shown_text",
    checks: [
      {
        pattern: /^\{\s*if\s+terminal\s*\{\s*reveal_text\(text\)\s*\}\s*else\s*\{\s*text\.to_owned\(\)\s*\}\s*\}\s*$/,
        desc: "body must solely return if terminal { reveal_text(text) } else { text.to_owned() }",
      },
    ],
  },
];

// `shown_text` is verified separately because its second argument must be stdout().is_terminal().
const LINE_HELPER_NAMES = new Set(
  VERIFIED_HELPERS.map((h) => h.name).filter((name) => name !== "shown_text"),
);

/** Exact allowlist for non-sanitizer terminal output sites in crates/totaldrop-cli/src.
 * Matches normalized call expression verbatim (`exact`) and checks optional
 * `requires` guards against comment-stripped code. */
export const ALLOWLIST = [
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "errln",
    sink: "writeln!",
    rule: RULE,
    exact: "writeln!(std::io::stderr(), \"{msg}\")",
    count: 1,
    reason: "Low-level stderr sink wrapper; every caller of errln() is audited individually by this script.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "printer",
    sink: "errln",
    rule: RULE,
    exact: "errln(&s.get(\"cliVerification\", &[(\"words\", Arg::Text(&words))]))",
    count: 1,
    requires: /Event::Connected\s*\{\s*words\s*\}\s*=>\s*\{[\s\S]*?let\s+words\s*=\s*words\.join\(" "\);/,
    requiresBindings: [
      { name: "words", declRe: /\blet\s+(?!mut\b)words\s*=\s*words\.join\(" "\)\s*;/ },
    ],
    reason: "Verification words come strictly from Event::Connected (built-in ASCII English BIP39 wordlist).",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "printer",
    sink: "write!",
    rule: RULE,
    exact: "write!(std::io::stderr(), \"\\r{line}{clear}\")",
    count: 1,
    requiresBindings: [
      { name: "done_s", declRe: /\blet\s*\(\s*done_s\s*,\s*total_s\s*\)\s*=\s*\(\s*s\.bytes\(done\)\s*,\s*s\.bytes\(total\)\s*\)\s*;/ },
      { name: "total_s", declRe: /\blet\s*\(\s*done_s\s*,\s*total_s\s*\)\s*=\s*\(\s*s\.bytes\(done\)\s*,\s*s\.bytes\(total\)\s*\)\s*;/ },
      {
        name: "line",
        declRe: /\blet\s+(?!mut\b)line\s*=\s*s\.get\(\s*"cliProgress"\s*,\s*&\[\s*\("percent",\s*Arg::Count\(pct\)\)\s*,\s*\("done",\s*Arg::Text\(&done_s\)\)\s*,\s*\("total",\s*Arg::Text\(&total_s\)\)\s*,?\s*\]\s*,?\s*\)\s*;/,
      },
      {
        name: "clear",
        declRe: /\blet\s+(?!mut\b)clear\s*=\s*if\s+std::io::stderr\(\)\.is_terminal\(\)\s*\{\s*"\\x1b\[K"\s*\}\s*else\s*\{\s*""\s*\}\s*;/,
      },
    ],
    reason: "Progress bar formats localized cliProgress with u64 percent and locale-formatted byte counts; ANSI \\x1b[K clear is emitted only when stderr is a terminal.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "run_then_release",
    sink: "errln",
    rule: RULE,
    exact: "errln(&format!(\"totaldrop: {e}\"))",
    count: 1,
    requires: /match\s+e\.try_into_panic\(\)\s*\{[\s\S]*?Err\(e\)\s*=>\s*\{\s*errln\(&format!\("totaldrop: \{e\}"\)\);/,
    reason: "e is the non-panic Err(JoinError) arm of try_into_panic() (internal Tokio task cancellation/join failure), never peer or filesystem text.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "too_long",
    sink: "eprintln!",
    rule: RULE,
    exact: "eprintln!( \"totaldrop: {}\", s.get(\"cliTextTooLong\", &[(\"size\", Arg::Text(&size))]) )",
    count: 1,
    requiresBindings: [
      { name: "size", declRe: /\blet\s+(?!mut\b)size\s*=\s*s\.bytes\(totaldrop_core::MAX_TEXT\)\s*;/ },
    ],
    reason: "size is produced by Strings::bytes(totaldrop_core::MAX_TEXT), a trusted numeric formatting helper.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "send",
    sink: "errln",
    rule: RULE,
    exact: "errln(&s.get(\"cliSendingText\", &[(\"size\", Arg::Text(&size))]))",
    count: 1,
    requiresBindings: [
      { name: "size", declRe: /\blet\s+(?!mut\b)size\s*=\s*s\.bytes\(total\)\s*;/ },
    ],
    reason: "size is produced by Strings::bytes(total), a trusted numeric formatting helper.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "send",
    sink: "errln",
    rule: RULE,
    exact: "errln(&s.get( \"cliSending\", &[(\"count\", Arg::Count(entries)), (\"size\", Arg::Text(&size))], ))",
    count: 1,
    requiresBindings: [
      { name: "size", declRe: /\blet\s+(?!mut\b)size\s*=\s*s\.bytes\(total\)\s*;/ },
    ],
    reason: "size is produced by Strings::bytes(total), a trusted numeric formatting helper.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "send",
    sink: "writeln!",
    rule: RULE,
    exact: "writeln!(std::io::stdout(), \"totaldrop receive {}\", prepared.code())",
    count: 1,
    reason: "TransferCode Display emits to_english() (digits plus ASCII English BIP39 wordlist).",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "receive",
    sink: "errln",
    rule: RULE,
    exact: "errln(&line)",
    count: 1,
    requiresBindings: [
      {
        name: "line",
        declRe: /\blet\s*\(\s*code\s*,\s*line\s*\)\s*=\s*connecting_line\(&s,\s*&code\)\s*\.map_err\(totaldrop_core::Error::Code\)\?\s*;/,
      },
    ],
    reason: "line comes strictly from the verified connecting_line helper (normalized ASCII TransferCode).",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "receive",
    sink: "errln",
    rule: RULE,
    exact: "errln(&s.get(\"cliVerification\", &[(\"words\", Arg::Text(&words))]))",
    count: 1,
    requiresBindings: [
      { name: "words", declRe: /\blet\s+(?!mut\b)words\s*=\s*offer\.words\(\)\.join\(" "\)\s*;/ },
    ],
    reason: "Verification words come strictly from the built-in ASCII English BIP39 wordlist (offer.words()).",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "receive",
    sink: "errln",
    rule: RULE,
    exact: "errln(&s.get(\"cliOfferedText\", &[(\"size\", Arg::Text(&size))]))",
    count: 1,
    requiresBindings: [
      { name: "size", declRe: /\blet\s+(?!mut\b)size\s*=\s*s\.bytes\(summary\.total_size\)\s*;/ },
    ],
    reason: "size is produced by Strings::bytes(summary.total_size), a trusted numeric formatting helper.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "receive",
    sink: "errln",
    rule: RULE,
    exact: "errln(&s.get( \"cliOffered\", &[ (\"files\", count(summary.files)), (\"dirs\", count(summary.dirs)), (\"size\", Arg::Text(&size)), ], ))",
    count: 1,
    requiresBindings: [
      { name: "size", declRe: /\blet\s+(?!mut\b)size\s*=\s*s\.bytes\(summary\.total_size\)\s*;/ },
      { name: "count", declRe: /\blet\s+(?!mut\b)count\s*=\s*\|n:\s*usize\|\s*Arg::Count\(u64::try_from\(n\)\.unwrap_or\(u64::MAX\)\)\s*;/ },
    ],
    reason: "size is produced by Strings::bytes(summary.total_size), a trusted numeric formatting helper.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "receive",
    sink: "errln",
    rule: RULE,
    exact: "errln(&format!( \" {}\", s.get(\"cliAndMore\", &[(\"count\", count(more))]) ))",
    count: 1,
    requiresBindings: [
      { name: "count", declRe: /\blet\s+(?!mut\b)count\s*=\s*\|n:\s*usize\|\s*Arg::Count\(u64::try_from\(n\)\.unwrap_or\(u64::MAX\)\)\s*;/ },
    ],
    reason: "count() wraps summary.top_level.len() as Arg::Count(u64); no untrusted text is passed.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "ask",
    sink: "write!",
    rule: RULE,
    exact: "write!(out, \"{prompt}\")",
    count: 1,
    requiresInFn: {
      fn: "receive",
      check: isVerifiedReceivePrompt,
    },
    reason: "prompt is strictly constructed from localized cliPromptShow or the verified save_prompt helper (which sanitizes dest with visible()), and receive is the sole caller of ask().",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "main",
    sink: "println!",
    rule: RULE,
    exact: "println!(\"code: {c}\")",
    count: 1,
    requires: /match\s+TransferCode::parse\(&code\)\s*\{\s*Ok\(c\)\s*=>\s*\{\s*println!\("code:\s+\{c\}"\);/,
    reason: "TransferCode Display emits to_english() (digits plus ASCII English BIP39 wordlist).",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "main",
    sink: "println!",
    rule: RULE,
    exact: "println!(\"canonical: {}\", c.canonical())",
    count: 1,
    requires: /match\s+TransferCode::parse\(&code\)\s*\{\s*Ok\(c\)\s*=>\s*\{[\s\S]*?println!\("canonical:\s+\{\}",\s*c\.canonical\(\)\);/,
    reason: "TransferCode::canonical() emits digits plus ASCII English BIP39 wordlist.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "main",
    sink: "errln",
    rule: RULE,
    exact: "errln(&format!(\"totaldrop: invalid code: {e}\"))",
    count: 1,
    requires: /match\s+TransferCode::parse\(&code\)\s*\{[\s\S]*?Err\(e\)\s*=>\s*\{\s*errln\(&format!\("totaldrop: invalid code: \{e\}"\)\);/,
    reason: "CodeError::Display returns static messages and formats UnknownWord(w) with {w:?} (Rust Debug escapes control and Bidi characters).",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "what_to_send",
    sink: "eprintln!",
    rule: RULE,
    exact: "eprintln!(\"{}\", s.get(key, &[]))",
    count: 1,
    requiresBindings: [
      {
        name: "key",
        declRe: /\blet\s+(?!mut\b)key\s*=\s*if\s+cfg!\(windows\)\s*\{\s*"cliTypeTextWindows"\s*\}\s*else\s*\{\s*"cliTypeText"\s*\}\s*;/,
      },
    ],
    reason: "key is strictly chosen between the hardcoded static literals cliTypeTextWindows and cliTypeText.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "main",
    sink: "errln",
    rule: RULE,
    exact: "errln(&format!( \"totaldrop: {}\", strings_for_exit.get(error_key(&e, sending), &[]) ))",
    count: 1,
    requiresInFn: {
      fn: "error_key",
      check: isStaticErrorKeyMatch,
    },
    reason: "error_key(&e, sending) returns strictly hardcoded &'static str localization keys from a closed match.",
  },
  {
    file: "crates/totaldrop-cli/src/main.rs",
    fn: "main",
    sink: "errln",
    rule: RULE,
    exact: "errln(&format!( \" {}\", strings_for_exit.get(&format!(\"cause{cause}\"), &[]) ))",
    count: 1,
    requiresBindings: [
      { name: "cause", declRe: /\blet\s+(?!mut\b)cause\s*=\s*e\.cause\(\)\.as_str\(\)\s*;/ },
    ],
    reason: "e.cause().as_str() returns strictly hardcoded &'static str enum identifiers.",
  },
];

/** Strip control, Bidi, invisible format, line/paragraph separators,
 * noncharacters, and backslashes before printing untrusted text. */
export function safeText(text) {
  let out = "";
  for (const ch of String(text)) {
    const cp = ch.codePointAt(0);
    if (
      cp === 0x5c ||
      cp < 0x20 ||
      (cp >= 0x7f && cp <= 0x9f) ||
      cp === 0x061c ||
      (cp >= 0x200b && cp <= 0x200f) ||
      (cp >= 0x2028 && cp <= 0x202e) ||
      (cp >= 0x2060 && cp <= 0x206f) ||
      cp === 0xfeff ||
      (cp >= 0xfdd0 && cp <= 0xfdef) ||
      (cp & 0xfffe) === 0xfffe
    ) {
      out += `\\u{${cp.toString(16)}}`;
    } else {
      out += ch;
    }
  }
  return out;
}

/** Lex Rust source: when `keepStrings` is true, strips only comments (preserving
 * string literals and exact offsets); otherwise masks comments and string/char
 * interiors with spaces too. Handles nested block comments, raw strings, byte
 * strings, escaped quotes (`'\''`, `b'\''`), and lifetimes (`'a`). */
function lexRust(src, keepStrings) {
  const out = new Array(src.length).fill(" ");
  let i = 0;
  const n = src.length;

  while (i < n) {
    const ch = src[i];
    const next = i + 1 < n ? src[i + 1] : "";

    // Line comment
    if (ch === "/" && next === "/") {
      while (i < n && src[i] !== "\n") i += 1;
      continue;
    }
    // Nested block comment
    if (ch === "/" && next === "*") {
      let depth = 1;
      i += 2;
      while (i < n && depth > 0) {
        if (src[i] === "/" && src[i + 1] === "*") {
          depth += 1;
          i += 2;
        } else if (src[i] === "*" && src[i + 1] === "/") {
          depth -= 1;
          i += 2;
        } else {
          if (src[i] === "\n") out[i] = "\n";
          i += 1;
        }
      }
      continue;
    }
    // Raw string / raw byte string: r#"..."# or br#"..."#
    if (
      (ch === "r" && (next === '"' || next === "#")) ||
      (ch === "b" && next === "r" && (src[i + 2] === '"' || src[i + 2] === "#"))
    ) {
      const start = i;
      i += ch === "b" ? 2 : 1;
      let hashes = 0;
      while (i < n && src[i] === "#") {
        hashes += 1;
        i += 1;
      }
      if (src[i] === '"') {
        const closing = `"${"#".repeat(hashes)}`;
        const contentStart = i;
        i += 1;
        let endIdx = n;
        while (i < n) {
          if (src.startsWith(closing, i)) {
            endIdx = i + closing.length;
            break;
          }
          i += 1;
        }
        if (keepStrings) {
          for (let k = start; k < endIdx; k += 1) out[k] = src[k];
        } else {
          out[start] = '"';
          for (let k = contentStart + 1; k < Math.min(endIdx, n); k += 1) {
            if (src[k] === "\n") out[k] = "\n";
          }
          if (endIdx <= n && endIdx - closing.length >= contentStart) {
            out[endIdx - closing.length] = '"';
          }
        }
        i = endIdx;
        continue;
      }
      i = start;
    }
    // Normal / byte string literal
    if (ch === '"' || (ch === "b" && next === '"')) {
      const start = i;
      const quoteIdx = ch === "b" ? i + 1 : i;
      i = quoteIdx + 1;
      while (i < n) {
        if (src[i] === "\\") {
          i += 2;
          continue;
        }
        if (src[i] === '"') {
          i += 1;
          break;
        }
        i += 1;
      }
      if (keepStrings) {
        for (let k = start; k < i; k += 1) out[k] = src[k];
      } else {
        out[quoteIdx] = '"';
        for (let k = quoteIdx + 1; k < i - 1; k += 1) {
          if (src[k] === "\n") out[k] = "\n";
        }
        if (i - 1 > quoteIdx) out[i - 1] = '"';
      }
      continue;
    }
    // Char / byte literal (skip lifetimes like 'a or 'static; handle '\'' / '\\' / '\u{...}' / non-BMP chars)
    if (ch === "'" || (ch === "b" && next === "'")) {
      const start = i;
      const isByte = ch === "b";
      const q = isByte ? i + 1 : i;
      if (src[q + 1] === "\\") {
        // Advance past the escaped character/sequence cleanly: '\'' or '\\' or '\xHH' or '\u{...}'
        let j = q + 2;
        if (!isByte && src[j] === "u" && src[j + 1] === "{") {
          j += 2;
          const hexStart = j;
          while (j < n && /[0-9a-fA-F_]/.test(src[j])) j += 1;
          if (j > hexStart && src[j] === "}") j += 1;
          else j = n;
        } else if (src[j] === "x") {
          j += 3;
        } else if (j < n) {
          j += 1;
        }
        if (j < n && src[j] === "'") {
          if (keepStrings) {
            for (let k = start; k <= j; k += 1) out[k] = src[k];
          } else {
            out[q] = "'";
            out[j] = "'";
          }
          i = j + 1;
          continue;
        }
      } else if (q + 1 < n && src[q + 1] !== "'" && src[q + 1] !== "\n") {
        const cp = src.codePointAt(q + 1);
        const charLen = !isByte && cp !== undefined && cp > 0xffff ? 2 : 1;
        const closeIdx = q + 1 + charLen;
        if (closeIdx < n && src[closeIdx] === "'") {
          if (keepStrings) {
            for (let k = start; k <= closeIdx; k += 1) out[k] = src[k];
          } else {
            out[q] = "'";
            out[closeIdx] = "'";
          }
          i = closeIdx + 1;
          continue;
        }
      }
    }

    out[i] = ch;
    i += 1;
  }
  return out.join("");
}

export function maskRustSource(src) {
  return lexRust(src, false);
}

export function stripCommentsOnly(src) {
  return lexRust(src, true);
}

function lineNumberAt(src, offset) {
  let line = 1;
  for (let i = 0; i < offset && i < src.length; i += 1) {
    if (src[i] === "\n") line += 1;
  }
  return line;
}

function findMatchingDelim(text, openIdx, openCh, closeCh) {
  let depth = 0;
  for (let i = openIdx; i < text.length; i += 1) {
    const ch = text[i];
    if (ch === openCh) depth += 1;
    else if (ch === closeCh) {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

/** True if a balanced `#[cfg(...)]` condition activates test-only compilation
 * (`test` or `all(..., test, ...)` — never `not(test)`). */
function isTestOnlyCfg(condMasked) {
  const t = condMasked.trim();
  if (t === "test") return true;
  if (/^all\s*\([\s\S]*\)$/.test(t)) {
    const open = t.indexOf("(");
    const close = findMatchingDelim(t, open, "(", ")");
    if (close === t.length - 1) {
      return splitTopLevelSimple(t.slice(open + 1, close)).some((part) => isTestOnlyCfg(part));
    }
  }
  return false;
}

function splitTopLevelSimple(text) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (ch === "(" || ch === "[" || ch === "{") depth += 1;
    else if (ch === ")" || ch === "]" || ch === "}") depth = Math.max(0, depth - 1);
    else if (ch === "," && depth === 0) {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(text.slice(start));
  return parts;
}

const ITEM_START_RE =
  /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:async\s+|const\s+|unsafe\s+|extern(?:\s+"")?\s+)*(?:mod|fn|struct|enum|trait|impl|type|use|static|const)\b/;

/** Compute `[start, end]` spans of `#[cfg(test)]` / `#[cfg(all(..., test, ...))]`
 * annotated items strictly from masked Rust source (so strings never trigger stripping). */
export function computeCfgTestSpans(masked) {
  const spans = [];
  const attrRe = /#\s*\[\s*cfg\s*\(/g;
  let m;
  while ((m = attrRe.exec(masked)) !== null) {
    const parenOpen = masked.indexOf("(", m.index);
    const parenClose = findMatchingDelim(masked, parenOpen, "(", ")");
    if (parenClose === -1) continue;
    const cond = masked.slice(parenOpen + 1, parenClose);
    if (!isTestOnlyCfg(cond)) continue;

    let i = parenClose + 1;
    while (i < masked.length && /\s/.test(masked[i])) i += 1;
    if (masked[i] !== "]") continue;
    i += 1;

    // Skip additional attributes stacked before the item.
    while (i < masked.length) {
      while (i < masked.length && /\s/.test(masked[i])) i += 1;
      if (masked[i] === "#") {
        const nextOpen = masked.indexOf("[", i);
        const nextClose = nextOpen !== -1 ? findMatchingDelim(masked, nextOpen, "[", "]") : -1;
        if (nextClose !== -1) {
          i = nextClose + 1;
          continue;
        }
      }
      break;
    }

    // Fail closed unless the attribute unambiguously precedes an item declaration.
    if (!ITEM_START_RE.test(masked.slice(i, i + 80))) continue;

    // Advance past header to the item's top-level `{` or `;` (skipping `(...)`/`[...]`/`<...>`).
    let end = -1;
    let dParen = 0;
    let dBracket = 0;
    let dAngle = 0;
    let k = i;
    while (k < masked.length) {
      const ch = masked[k];
      if (ch === "(") dParen += 1;
      else if (ch === ")") dParen = Math.max(0, dParen - 1);
      else if (ch === "[") dBracket += 1;
      else if (ch === "]") dBracket = Math.max(0, dBracket - 1);
      else if (ch === "<") dAngle += 1;
      else if (ch === ">" && masked[k - 1] !== "-") dAngle = Math.max(0, dAngle - 1);
      else if (dParen === 0 && dBracket === 0 && dAngle === 0) {
        if (ch === ";") {
          end = k;
          break;
        }
        if (ch === "{") {
          end = findMatchingDelim(masked, k, "{", "}");
          break;
        }
      }
      k += 1;
    }
    if (end !== -1) spans.push([m.index, end]);
  }
  return spans;
}

/** Blank out `[start, end]` spans in `text` while preserving newlines and offsets. */
export function applyBlankSpans(text, spans) {
  if (spans.length === 0) return text;
  const arr = text.split("");
  for (const [start, end] of spans) {
    for (let p = start; p <= end && p < arr.length; p += 1) {
      if (arr[p] !== "\n") arr[p] = " ";
    }
  }
  return arr.join("");
}

/** Blank out `#[cfg(test)]` / `#[cfg(all(..., test, ...))]` annotated items ONLY.
 * Fails closed (leaves code untouched) for non-item positions such as struct
 * fields, enum variants, match arms, or array/tuple elements. */
export function stripCfgTestItems(src, masked) {
  void src;
  return applyBlankSpans(masked, computeCfgTestSpans(masked));
}

/** Skip balanced generic angle brackets `<...>` starting at `<`, handling `>>`,
 * `->`, and const-generic block defaults such as `<const N: usize = { 1 }>`. */
function skipGenerics(masked, startIdx) {
  let depth = 0;
  let dBrace = 0;
  let dParen = 0;
  let dBracket = 0;
  for (let i = startIdx; i < masked.length; i += 1) {
    const ch = masked[i];
    if (dBrace > 0) {
      if (ch === "{") dBrace += 1;
      else if (ch === "}") dBrace -= 1;
      continue;
    }
    if (ch === "{") {
      if (depth > 0) dBrace = 1;
      else return -1;
    } else if (ch === "(") {
      dParen += 1;
    } else if (ch === ")") {
      dParen = Math.max(0, dParen - 1);
    } else if (ch === "[") {
      dBracket += 1;
    } else if (ch === "]") {
      dBracket = Math.max(0, dBracket - 1);
    } else if (ch === "<" && dParen === 0 && dBracket === 0) {
      depth += 1;
    } else if (ch === ">" && dParen === 0 && dBracket === 0) {
      if (i > startIdx && masked[i - 1] === "-") continue;
      depth -= 1;
      if (depth === 0) return i + 1;
    } else if (ch === ";" && dParen === 0 && dBracket === 0) {
      return -1;
    }
  }
  return -1;
}

/** Collect `{ start, end, scopeName }` for `impl` / `mod` blocks so helpers and
 * allowlist entries cannot collide with methods or dead nested items. */
function collectContainers(masked) {
  const containers = [];
  const re = /\b(impl|mod)\b/g;
  let m;
  while ((m = re.exec(masked)) !== null) {
    const kind = m[1];
    let i = m.index + kind.length;
    while (i < masked.length && /\s/.test(masked[i])) i += 1;
    if (kind === "impl" && masked[i] === "<") {
      const after = skipGenerics(masked, i);
      if (after === -1) continue;
      i = after;
    }
    let headerEnd = i;
    while (headerEnd < masked.length && masked[headerEnd] !== "{" && masked[headerEnd] !== ";") {
      headerEnd += 1;
    }
    if (masked[headerEnd] !== "{") continue;
    const bodyEnd = findMatchingDelim(masked, headerEnd, "{", "}");
    if (bodyEnd === -1) continue;
    containers.push({ kind, bodyStart: headerEnd, bodyEnd });
  }
  return containers;
}

/** Extract all function definitions cleanly, handling arbitrary generics (`>>`, `Fn() -> i32`,
 * `<const N: usize = { 1 }>`) and const-generic return types (`-> [u8; { 1 }]`). */
export function extractFunctions(src, masked, codeNoComments = src) {
  const containers = collectContainers(masked);
  const fns = [];
  const fnRe = /\bfn\s+([A-Za-z_][A-Za-z0-9_]*)/g;
  let m;
  while ((m = fnRe.exec(masked)) !== null) {
    const name = m[1];
    let i = m.index + m[0].length;
    while (i < masked.length && /\s/.test(masked[i])) i += 1;
    if (masked[i] === "<") {
      const after = skipGenerics(masked, i);
      if (after === -1) continue;
      i = after;
      while (i < masked.length && /\s/.test(masked[i])) i += 1;
    }
    if (masked[i] !== "(") continue;
    const parenClose = findMatchingDelim(masked, i, "(", ")");
    if (parenClose === -1) continue;
    const paramsSrc = codeNoComments.slice(i + 1, parenClose);
    const paramsMasked = masked.slice(i + 1, parenClose);

    // Advance past return type / where clause until top-level `{` or `;`.
    let j = parenClose + 1;
    let dParen = 0;
    let dBracket = 0;
    let dAngle = 0;
    while (j < masked.length) {
      const ch = masked[j];
      if (ch === "(") dParen += 1;
      else if (ch === ")") dParen = Math.max(0, dParen - 1);
      else if (ch === "[") dBracket += 1;
      else if (ch === "]") dBracket = Math.max(0, dBracket - 1);
      else if (ch === "<") dAngle += 1;
      else if (ch === ">" && masked[j - 1] !== "-") dAngle = Math.max(0, dAngle - 1);
      else if (dParen === 0 && dBracket === 0 && dAngle === 0) {
        if (ch === "{" || ch === ";") break;
      }
      j += 1;
    }
    if (masked[j] !== "{") continue;
    const bodyEnd = findMatchingDelim(masked, j, "{", "}");
    if (bodyEnd === -1) continue;

    const inImplOrMod = containers.some((c) => m.index > c.bodyStart && m.index < c.bodyEnd);
    fns.push({
      name,
      start: m.index,
      bodyStart: j,
      bodyEnd,
      inImplOrMod,
      headerMasked: masked.slice(m.index, j),
      paramsSrc,
      paramsMasked,
      bodySrc: codeNoComments.slice(j, bodyEnd + 1),
      bodyMasked: masked.slice(j, bodyEnd + 1),
    });
  }
  for (const fn of fns) {
    const nested = fns.filter((other) => other !== fn && other.start > fn.bodyStart && other.bodyEnd < fn.bodyEnd);
    const spans = nested.map((other) => [other.start - fn.bodyStart, other.bodyEnd - fn.bodyStart]);
    fn.ownBodyMasked = spans.length > 0 ? applyBlankSpans(fn.bodyMasked, spans) : fn.bodyMasked;
    fn.isTopLevel =
      !fn.inImplOrMod &&
      !fns.some((other) => other !== fn && fn.start > other.bodyStart && fn.start < other.bodyEnd);
  }
  return fns;
}

function enclosingFunction(fns, offset) {
  let best = null;
  for (const fn of fns) {
    if (offset >= fn.bodyStart && offset <= fn.bodyEnd) {
      if (!best || fn.bodyEnd - fn.bodyStart < best.bodyEnd - best.bodyStart) {
        best = fn;
      }
    }
  }
  return best;
}

/** Find the innermost `{ ... }` block enclosing `relOffset` inside `bodyMasked`. */
function enclosingBlockSpan(bodyMasked, relOffset) {
  const stack = [0];
  const pairs = [];
  for (let i = 0; i < bodyMasked.length; i += 1) {
    const ch = bodyMasked[i];
    if (ch === "{") stack.push(i);
    else if (ch === "}") {
      const start = stack.pop();
      if (start !== undefined) pairs.push({ start, end: i });
    }
  }
  let best = { start: 0, end: bodyMasked.length - 1 };
  for (const p of pairs) {
    if (relOffset > p.start && relOffset < p.end && p.end - p.start < best.end - best.start) {
      best = p;
    }
  }
  return best;
}

export function splitTopLevelArgs(raw) {
  const args = [];
  let depthParen = 0;
  let depthBracket = 0;
  let depthBrace = 0;
  let start = 0;
  const masked = maskRustSource(raw);
  for (let i = 0; i < masked.length; i += 1) {
    const ch = masked[i];
    if (ch === "(") depthParen += 1;
    else if (ch === ")") depthParen = Math.max(0, depthParen - 1);
    else if (ch === "[") depthBracket += 1;
    else if (ch === "]") depthBracket = Math.max(0, depthBracket - 1);
    else if (ch === "{") depthBrace += 1;
    else if (ch === "}") depthBrace = Math.max(0, depthBrace - 1);
    else if (ch === "," && depthParen === 0 && depthBracket === 0 && depthBrace === 0) {
      const piece = raw.slice(start, i).trim();
      if (piece) args.push(piece);
      start = i + 1;
    }
  }
  const tail = raw.slice(start).trim();
  if (tail) args.push(tail);
  return args;
}

function decodeRustStringBody(raw) {
  let out = "";
  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (ch !== "\\") {
      out += ch;
      continue;
    }
    if (i + 1 >= raw.length) return null;
    const next = raw[i + 1];
    if (next === "n") {
      out += "\n";
      i += 1;
    } else if (next === "r") {
      out += "\r";
      i += 1;
    } else if (next === "t") {
      out += "\t";
      i += 1;
    } else if (next === "0") {
      out += "\0";
      i += 1;
    } else if (next === "\\" || next === '"' || next === "'") {
      out += next;
      i += 1;
    } else if (next === "x") {
      const hex = raw.slice(i + 2, i + 4);
      if (!/^[0-9a-fA-F]{2}$/.test(hex)) return null;
      const code = Number.parseInt(hex, 16);
      if (code > 0x7f) return null;
      out += String.fromCharCode(code);
      i += 3;
    } else if (next === "u" && raw[i + 2] === "{") {
      const close = raw.indexOf("}", i + 3);
      if (close === -1) return null;
      const hex = raw.slice(i + 3, close).replace(/_/g, "");
      if (!/^[0-9a-fA-F]{1,6}$/.test(hex)) return null;
      const cp = Number.parseInt(hex, 16);
      if (cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) return null;
      out += String.fromCodePoint(cp);
      i = close;
    } else if (next === "\n" || (next === "\r" && raw[i + 2] === "\n")) {
      let j = next === "\r" ? i + 3 : i + 2;
      while (j < raw.length && (raw[j] === " " || raw[j] === "\t" || raw[j] === "\n" || raw[j] === "\r")) {
        j += 1;
      }
      i = j - 1;
    } else {
      return null;
    }
  }
  return out;
}

function unquoteStringLiteral(expr) {
  const t = expr.trim();
  if (/^"(?:\\.|[^"\\])*"$/s.test(t)) return decodeRustStringBody(t.slice(1, -1));
  const open = /^r(#*)"/.exec(t);
  if (!open) return null;
  const closeDelim = `"${open[1]}`;
  const closeIdx = t.indexOf(closeDelim, open[0].length);
  if (closeIdx === -1 || closeIdx + closeDelim.length !== t.length) return null;
  return t.slice(open[0].length, closeIdx);
}

function isStringLiteral(expr) {
  return unquoteStringLiteral(expr) !== null;
}

function extractFormatPlaceholders(fmt) {
  const stripped = fmt.replace(/\{\{|\}\}/g, "");
  const names = [];
  let positional = 0;
  const re = /\{([^{}]*)\}/g;
  let m;
  while ((m = re.exec(stripped)) !== null) {
    const inner = m[1].trim();
    const ident = inner.split(":")[0].trim();
    if (!ident || /^\d+$/.test(ident)) positional += 1;
    else names.push(ident);
  }
  return { names, positional };
}

function isExactCall(expr, allowedNames) {
  const t = expr.trim().replace(/^&(?:mut\s+)?/, "").trim();
  const m = /^([A-Za-z_][A-Za-z0-9_]*)\s*\(/.exec(t);
  if (!m || !allowedNames.has(m[1])) return false;
  const masked = maskRustSource(t);
  const openIdx = masked.indexOf("(");
  const closeIdx = findMatchingDelim(masked, openIdx, "(", ")");
  return closeIdx === t.length - 1;
}

/** Extract the pattern slice before every `=>` in `scopeMasked`, stopping backward
 * at top-level `,`, `{`, or `;` and stripping any top-level `if <guard>` suffix. */
function matchArmPatterns(scopeMasked) {
  const pats = [];
  for (let i = 0; i < scopeMasked.length - 1; i += 1) {
    if (scopeMasked[i] !== "=" || scopeMasked[i + 1] !== ">") continue;
    let dParen = 0;
    let dBracket = 0;
    let dBrace = 0;
    let start = 0;
    for (let j = i - 1; j >= 0; j -= 1) {
      const ch = scopeMasked[j];
      if (ch === ")") dParen += 1;
      else if (ch === "]") dBracket += 1;
      else if (ch === "}") {
        if (dParen === 0 && dBracket === 0 && dBrace === 0) {
          // If this `}` closes a previous block match arm (`... => { ... }`), stop here.
          let b = 1;
          let openPos = -1;
          for (let k = j - 1; k >= 0; k -= 1) {
            if (scopeMasked[k] === "}") b += 1;
            else if (scopeMasked[k] === "{") {
              b -= 1;
              if (b === 0) {
                openPos = k;
                break;
              }
            }
          }
          if (openPos > 0) {
            let p = openPos - 1;
            while (p >= 0 && /\s/.test(scopeMasked[p])) p -= 1;
            if (p >= 1 && scopeMasked[p - 1] === "=" && scopeMasked[p] === ">") {
              start = j + 1;
              break;
            }
          }
        }
        dBrace += 1;
      } else if (ch === "(") {
        if (dParen === 0) {
          start = j + 1;
          break;
        }
        dParen -= 1;
      } else if (ch === "[") {
        if (dBracket === 0) {
          start = j + 1;
          break;
        }
        dBracket -= 1;
      } else if (ch === "{") {
        if (dBrace === 0) {
          start = j + 1;
          break;
        }
        dBrace -= 1;
      } else if (dParen === 0 && dBracket === 0 && dBrace === 0 && (ch === "," || ch === ";")) {
        start = j + 1;
        break;
      }
    }
    let pat = scopeMasked.slice(start, i);
    // Strip trailing top-level match guard `if ...`.
    let fp = 0;
    let fb = 0;
    let fc = 0;
    for (let k = 0; k < pat.length; k += 1) {
      const ch = pat[k];
      if (ch === "(") fp += 1;
      else if (ch === ")") fp = Math.max(0, fp - 1);
      else if (ch === "[") fb += 1;
      else if (ch === "]") fb = Math.max(0, fb - 1);
      else if (ch === "{") fc += 1;
      else if (ch === "}") fc = Math.max(0, fc - 1);
      else if (
        fp === 0 &&
        fb === 0 &&
        fc === 0 &&
        pat.startsWith("if", k) &&
        (k === 0 || !/[A-Za-z0-9_]/.test(pat[k - 1])) &&
        (k + 2 >= pat.length || !/[A-Za-z0-9_]/.test(pat[k + 2]))
      ) {
        pat = pat.slice(0, k);
        break;
      }
    }
    pats.push(pat);
  }
  return pats;
}

/** Extract every consecutive `|...|` slice (without `{`, `}`, `;`) so a bitwise
 * `|` before a closure never desyncs closure parameter detection. */
function closureParamSlices(scopeMasked) {
  const bars = [];
  for (let i = 0; i < scopeMasked.length; i += 1) {
    if (scopeMasked[i] === "|") bars.push(i);
  }
  const slices = [];
  for (let k = 0; k < bars.length - 1; k += 1) {
    const inner = scopeMasked.slice(bars[k] + 1, bars[k + 1]);
    if (inner && !/[{};]/.test(inner)) slices.push(inner);
  }
  return slices;
}

/** True when `name` appears in any pattern binding inside `scopeMasked`
 * (`let`, `for`, `if/while let`, closure `|...|`, or `match` arm `... =>`). */
function hasPatternBinding(scopeMasked, name, options = {}) {
  const esc = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const identRe = new RegExp(`(^|[^A-Za-z0-9_.])${esc}([^A-Za-z0-9_]|$)`);
  const letRe = /\blet\s+([^=;]+?)\s*(?::[^=;]+)?=/g;
  let letHits = 0;
  let lm;
  while ((lm = letRe.exec(scopeMasked)) !== null) {
    if (identRe.test(lm[1])) {
      letHits += 1;
      if (options.allowLetDeclStart === undefined || lm.index !== options.allowLetDeclStart) {
        return true;
      }
    }
  }
  if (options.requireSingleLet && letHits !== 1) return true;

  const patContexts = [
    /\bfor\s+([^\{]+?)\s+in\b/g,
    /\b(?:if|while)\s+let\s+([^=]+?)=/g,
  ];
  for (const re of patContexts) {
    let pm;
    while ((pm = re.exec(scopeMasked)) !== null) {
      if (identRe.test(pm[1])) return true;
    }
  }
  for (const slice of closureParamSlices(scopeMasked)) {
    if (identRe.test(slice)) return true;
  }
  for (const pat of matchArmPatterns(scopeMasked)) {
    if (identRe.test(pat)) return true;
  }
  return false;
}

/** True when `name` is bound by any non-target pattern, param, closure, or shadowing
 * declaration inside `scope` (or function params), or mutated/reassigned anywhere
 * inside `scope`. */
function hasOtherBindingOrMutation(fn, name, declStart, eqAfterDecl, scope, isParam = false, allowLetDeclStart = undefined) {
  const esc = escapeRegExp(name);
  const body = fn.ownBodyMasked ?? fn.bodyMasked;
  const scopeMasked = body.slice(scope.start, scope.end + 1);
  const relDeclStart = allowLetDeclStart !== undefined ? allowLetDeclStart - scope.start : (isParam ? undefined : declStart - scope.start);
  const relEqAfterDecl = isParam ? -1 : eqAfterDecl - scope.start;

  // Parameter shadowing in function signature.
  const paramMatches = fn.paramsMasked.match(new RegExp(`(^|[^A-Za-z0-9_])${esc}\\s*:`, "g")) ?? [];
  if (isParam ? paramMatches.length > 1 : paramMatches.length > 0) return true;

  if (
    hasPatternBinding(scopeMasked, name, {
      allowLetDeclStart: relDeclStart,
      requireSingleLet: !isParam,
    })
  ) {
    return true;
  }

  // Any reassignment outside the single `let <name> =` declaration.
  const assignRe = new RegExp(`(^|[^=!<>A-Za-z0-9_])${esc}\\s*(?:[+\\-*/%&|^]|<<|>>)?=[^=]`, "g");
  let am;
  while ((am = assignRe.exec(scopeMasked)) !== null) {
    const eqPos = scopeMasked.indexOf("=", am.index + am[1].length + name.length);
    if (eqPos !== relEqAfterDecl) return true;
  }

  // Any `&mut <name>` borrow or known mutating String method call.
  if (new RegExp(`&\\s*mut\\s+${esc}\\b`).test(scopeMasked)) return true;
  if (
    new RegExp(
      `\\b${esc}\\s*\\.\\s*(?:push|push_str|clear|truncate|replace_range|insert|insert_str|pop|remove|retain|drain|extend|make_ascii_lowercase|make_ascii_uppercase|split_off)\\s*\\(`,
    ).test(scopeMasked)
  ) {
    return true;
  }
  return false;
}

/** Find a unique `let (..., name, ...) = (..., Arc::clone(&?name), ...);` self-clone
 * for an already-typed `Strings` parameter (e.g. `Signal::install`). */
function findUniqueTupleSelfClone(fn, name) {
  const esc = escapeRegExp(name);
  const body = fn.ownBodyMasked ?? fn.bodyMasked;
  const re = /\blet\s*\(([^()]+)\)\s*=\s*\(([^;]+)\)\s*;/g;
  let found = null;
  let m;
  while ((m = re.exec(body)) !== null) {
    const lhs = splitTopLevelArgs(m[1]);
    const idx = lhs.findIndex((p) => p.trim() === name);
    if (idx === -1) continue;
    if (found !== null) return null;
    const rhs = splitTopLevelArgs(fn.bodySrc.slice(m.index + m[0].indexOf("(", m[0].indexOf("=")) + 1, m.index + m[0].lastIndexOf(")")));
    if (lhs.length !== rhs.length) return null;
    if (!new RegExp(`^Arc::clone\\s*\\(\\s*&?\\s*${esc}\\s*\\)$`).test(rhs[idx].trim())) return null;
    found = m.index;
  }
  return found;
}

/** Collect lexically scoped immutable `let <ident> = <sanitizer>(...);` bindings. */
export function collectSanitizedVars(fn) {
  const bindings = [];
  const letRe = /\blet\s+(?!mut\b)([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=;]+)?=\s*/g;
  let m;
  while ((m = letRe.exec(fn.bodyMasked)) !== null) {
    const name = m[1];
    const end = fn.bodyMasked.indexOf(";", m.index + m[0].length);
    if (end === -1) continue;
    const rhs = fn.bodySrc.slice(m.index + m[0].length, end).trim();
    if (!isExactCall(rhs, DIRECT_SANITIZERS)) continue;
    const eqAfterDecl = fn.bodyMasked.indexOf("=", m.index + name.length);
    const scope = enclosingBlockSpan(fn.bodyMasked, m.index);
    if (hasOtherBindingOrMutation(fn, name, m.index, eqAfterDecl, scope)) continue;
    bindings.push({
      name,
      declEnd: end + 1,
      scopeStart: scope.start,
      scopeEnd: scope.end,
    });
  }
  return bindings;
}

/** Return the set of sanitized variable names active at `relOffset` inside `fn`. */
function activeSanitizedVars(bindings, relOffset) {
  const set = new Set();
  for (const b of bindings) {
    if (relOffset >= b.declEnd && relOffset > b.scopeStart && relOffset < b.scopeEnd) {
      set.add(b.name);
    }
  }
  return set;
}

/** Detect local `terminal` booleans strictly initialized from `std::io::stdout().is_terminal()`. */
function collectStdoutTerminalFlags(fn) {
  const flags = new Set();
  const re = /\blet\s+(?!mut\b)([A-Za-z_][A-Za-z0-9_]*)\s*(?::\s*bool)?\s*=\s*std::io::stdout\(\)\.is_terminal\(\)\s*;/g;
  let m;
  while ((m = re.exec(fn.bodyMasked)) !== null) {
    const name = m[1];
    const eqPos = fn.bodyMasked.indexOf("=", m.index + name.length);
    const scope = enclosingBlockSpan(fn.bodyMasked, m.index);
    if (hasOtherBindingOrMutation(fn, name, m.index, eqPos, scope)) continue;
    flags.add({ name, declEnd: m.index + m[0].length, scopeStart: scope.start, scopeEnd: scope.end });
  }
  return flags;
}

function normIdent(name) {
  return name.startsWith("r#") ? name.slice(2) : name;
}

/** Parse Rust `use ...;` statements from comment-stripped text (with inner scopes
 * pre-blanked) into `{ bound, path }` entries. Linear-time, supports nested `{}`. */
function parseUseBindings(text) {
  const entries = [];
  const useRe = /\buse\s+/g;
  let m;
  while ((m = useRe.exec(text)) !== null) {
    const start = m.index + m[0].length;
    let depth = 0;
    let end = -1;
    for (let i = start; i < text.length; i += 1) {
      const ch = text[i];
      if (ch === "{") depth += 1;
      else if (ch === "}") depth -= 1;
      else if (ch === ";" && depth === 0) {
        end = i;
        break;
      }
    }
    if (end === -1) continue;
    collectUseTree("", text.slice(start, end).trim(), entries);
  }
  return entries;
}

function collectUseTree(prefix, tree, entries) {
  let depth = 0;
  let start = 0;
  const parts = [];
  for (let i = 0; i < tree.length; i += 1) {
    const ch = tree[i];
    if (ch === "{") depth += 1;
    else if (ch === "}") depth -= 1;
    else if (ch === "," && depth === 0) {
      parts.push(tree.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(tree.slice(start));
  for (const rawPart of parts) {
    const part = rawPart.trim();
    if (!part) continue;
    const braceIdx = part.indexOf("{");
    if (braceIdx !== -1 && part.endsWith("}")) {
      const subPrefix = part.slice(0, braceIdx).trim().replace(/::$/, "");
      const combined = prefix ? (subPrefix ? `${prefix}::${subPrefix}` : prefix) : subPrefix;
      collectUseTree(combined, part.slice(braceIdx + 1, -1), entries);
      continue;
    }
    const asMatch = /^([\s\S]+?)\s+as\s+((?:r#)?[A-Za-z_][A-Za-z0-9_]*)$/.exec(part);
    const pathPart = (asMatch ? asMatch[1] : part).trim().replace(/^::/, "").replace(/\s+/g, "");
    if (!pathPart) continue;
    const fullPath = prefix
      ? (pathPart === "self" ? prefix : `${prefix}::${pathPart}`)
      : pathPart;
    const segs = fullPath.split("::");
    const last = segs[segs.length - 1];
    if (last === "*") {
      entries.push({ bound: "*", path: fullPath });
      continue;
    }
    const boundRaw = asMatch ? asMatch[2] : last;
    if (boundRaw === "_") continue;
    entries.push({ bound: normIdent(boundRaw), path: fullPath });
  }
}

function scopeTextWithoutInnerBodies(codeNoComments, containers, fns, targetFn) {
  const fnModSpans = [];
  for (const c of containers) {
    if (c.kind === "mod") fnModSpans.push([c.bodyStart, c.bodyEnd]);
  }
  for (const f of fns) fnModSpans.push([f.bodyStart, f.bodyEnd]);
  const rootText = applyBlankSpans(codeNoComments, fnModSpans);
  const scopes = [rootText];
  if (targetFn) {
    const enclosingMods = containers
      .filter((c) => c.kind === "mod" && targetFn.start > c.bodyStart && targetFn.bodyEnd < c.bodyEnd)
      .sort((a, b) => a.bodyStart - b.bodyStart);
    for (const mod of enclosingMods) {
      const innerSpans = [];
      for (const c of containers) {
        if (c !== mod && c.kind === "mod" && c.bodyStart > mod.bodyStart && c.bodyEnd < mod.bodyEnd) {
          innerSpans.push([c.bodyStart - mod.bodyStart, c.bodyEnd - mod.bodyStart]);
        }
      }
      for (const f of fns) {
        if (f.bodyStart > mod.bodyStart && f.bodyEnd < mod.bodyEnd) {
          innerSpans.push([f.bodyStart - mod.bodyStart, f.bodyEnd - mod.bodyStart]);
        }
      }
      const modBody = codeNoComments.slice(mod.bodyStart, mod.bodyEnd + 1);
      scopes.push(applyBlankSpans(modBody, innerSpans));
    }
    const innerFnSpans = [];
    for (const f of fns) {
      if (f !== targetFn && f.bodyStart > targetFn.bodyStart && f.bodyEnd < targetFn.bodyEnd) {
        innerFnSpans.push([f.bodyStart - targetFn.bodyStart, f.bodyEnd - targetFn.bodyStart]);
      }
    }
    scopes.push(applyBlankSpans(targetFn.bodySrc, innerFnSpans));
  }
  return scopes;
}

/** Verify `Strings` resolves uniquely to `totaldrop_l10n::Strings` in the function's lexical scope. */
function isTrustedStringsInScope(codeNoComments, containers, fns, fn) {
  const scopes = scopeTextWithoutInnerBodies(codeNoComments, containers, fns, fn);
  let trusted = false;
  for (const text of scopes) {
    const masked = maskRustSource(text);
    if (/\b(?:struct|enum|type|trait|union)\s+(?:r#)?Strings\b/.test(masked)) {
      trusted = false;
      continue;
    }
    for (const entry of parseUseBindings(masked)) {
      if (entry.bound === "*") {
        if (!entry.path.startsWith("totaldrop_l10n::")) {
          trusted = false;
        }
        continue;
      }
      if (entry.bound !== "Strings") continue;
      const canon = entry.path.replace(/r#/g, "");
      trusted = canon === "totaldrop_l10n::Strings";
    }
  }
  return trusted;
}

/** Return the set of direct sanitizer names (`visible`, `reveal_controls`, `reveal_text`)
 * verified to resolve to `totaldrop_l10n` in the given scope without conflicting imports/bindings. */
function resolveTrustedSanitizers(codeNoComments, containers, fns, fn) {
  const TRUSTED_PATHS = new Set([
    "totaldrop_l10n::reveal_controls",
    "totaldrop_l10n::reveal_text",
  ]);
  const scopes = scopeTextWithoutInnerBodies(codeNoComments, containers, fns, fn);
  const trusted = new Set();
  for (const text of scopes) {
    const masked = maskRustSource(text);
    for (const name of DIRECT_SANITIZERS) {
      const esc = escapeRegExp(name);
      if (new RegExp(`\\b(?:fn|const|static(?:\\s+mut)?|struct|enum|type)\\s+(?:r#)?${esc}\\b`).test(masked)) {
        trusted.delete(name);
      }
    }
    for (const entry of parseUseBindings(masked)) {
      if (entry.bound === "*") {
        if (!entry.path.startsWith("totaldrop_l10n::")) {
          trusted.clear();
        }
        continue;
      }
      if (!DIRECT_SANITIZERS.has(entry.bound)) continue;
      const canon = entry.path.replace(/r#/g, "");
      if (TRUSTED_PATHS.has(canon)) {
        trusted.add(entry.bound);
      } else {
        trusted.delete(entry.bound);
      }
    }
  }
  return trusted;
}

/** Collect lexically scoped, unshadowed `Strings` receivers (including verified `Arc::clone`). */
function collectStringsVarBindings(fn, trustedStrings = false) {
  if (!trustedStrings) return { params: new Set(), locals: [] };
  const params = new Set();
  const fullScope = { start: 0, end: fn.bodyMasked.length - 1 };
  const paramRe = /\b([A-Za-z_][A-Za-z0-9_]*)\s*:\s*(?:&\s*Arc<Strings>|Arc<Strings>|&\s*Strings|Strings)(?![A-Za-z0-9_])/g;
  let m;
  while ((m = paramRe.exec(fn.paramsMasked)) !== null) {
    const name = m[1];
    const selfCloneIdx = findUniqueTupleSelfClone(fn, name);
    if (!hasOtherBindingOrMutation(fn, name, -1, -1, fullScope, true, selfCloneIdx ?? undefined)) {
      params.add(name);
    }
  }

  const locals = [];
  const directRe = /\blet\s+(?!mut\b)([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=;]+)?=\s*(?:Arc::new\s*\(\s*Strings::|Strings::)/g;
  while ((m = directRe.exec(fn.bodyMasked)) !== null) {
    const name = m[1];
    const end = fn.bodyMasked.indexOf(";", m.index + m[0].length);
    if (end === -1) continue;
    const eqPos = fn.bodyMasked.indexOf("=", m.index + name.length);
    const scope = enclosingBlockSpan(fn.bodyMasked, m.index);
    if (hasOtherBindingOrMutation(fn, name, m.index, eqPos, scope)) continue;
    locals.push({ name, declEnd: end + 1, scopeStart: scope.start, scopeEnd: scope.end });
  }

  const cloneRe = /\blet\s+(?!mut\b)([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=;]+)?=\s*Arc::clone\s*\(\s*&?\s*([A-Za-z_][A-Za-z0-9_]*)\s*\)\s*;/g;
  const cloneCandidates = [];
  while ((m = cloneRe.exec(fn.bodyMasked)) !== null) {
    cloneCandidates.push({
      name: m[1],
      src: m[2],
      declStart: m.index,
      declEnd: m.index + m[0].length,
      eqPos: fn.bodyMasked.indexOf("=", m.index + m[1].length),
      scope: enclosingBlockSpan(fn.bodyMasked, m.index),
    });
  }

  let changed = true;
  const added = new Set();
  while (changed) {
    changed = false;
    for (let i = 0; i < cloneCandidates.length; i += 1) {
      if (added.has(i)) continue;
      const c = cloneCandidates[i];
      const active = activeStringsVars({ params, locals }, c.declStart);
      if (!active.has(c.src)) continue;
      if (hasOtherBindingOrMutation(fn, c.name, c.declStart, c.eqPos, c.scope)) continue;
      locals.push({ name: c.name, declEnd: c.declEnd, scopeStart: c.scope.start, scopeEnd: c.scope.end });
      added.add(i);
      changed = true;
    }
  }

  return { params, locals };
}

function activeStringsVars(info, relOffset) {
  const set = new Set(info.params);
  for (const b of info.locals) {
    if (relOffset >= b.declEnd && relOffset > b.scopeStart && relOffset < b.scopeEnd) {
      set.add(b.name);
    }
  }
  return set;
}

function escapeRegExp(s) {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function setStreamAlias(map, alias, kind) {
  if (!map.has(alias)) {
    map.set(alias, kind);
    return true;
  }
  const prev = map.get(alias);
  if (prev !== kind && prev !== "unknown") {
    map.set(alias, "unknown");
    return true;
  }
  return false;
}

function collectAliasesFromText(text, modAliases, fnAliases) {
  let changed = true;
  while (changed) {
    changed = false;
    const modUseRe = /\buse\s+std::(?:\{([^}]+)\}|io\s+as\s+([A-Za-z_][A-Za-z0-9_]*))\s*;/g;
    let m;
    while ((m = modUseRe.exec(text)) !== null) {
      if (m[1]) {
        for (const part of m[1].split(",")) {
          const am = /\bio\s+as\s+([A-Za-z_][A-Za-z0-9_]*)\b/.exec(part);
          if (am && !modAliases.has(am[1])) {
            modAliases.add(am[1]);
            changed = true;
          }
        }
      } else if (m[2] && !modAliases.has(m[2])) {
        modAliases.add(m[2]);
        changed = true;
      }
    }

    const modAlt = [...modAliases].map(escapeRegExp).join("|");
    const useRe = new RegExp(
      `\\buse\\s+(?:${modAlt})::(?:\\{([^}]+)\\}|([A-Za-z_][A-Za-z0-9_]*)(?:\\s+as\\s+([A-Za-z_][A-Za-z0-9_]*))?)\\s*;`,
      "g",
    );
    while ((m = useRe.exec(text)) !== null) {
      if (m[1]) {
        for (const part of m[1].split(",")) {
          const am = /\b(stdout|stderr)\s+as\s+([A-Za-z_][A-Za-z0-9_]*)\b/.exec(part);
          if (am && setStreamAlias(fnAliases, am[2], am[1])) changed = true;
        }
      } else if ((m[2] === "stdout" || m[2] === "stderr") && m[3]) {
        if (setStreamAlias(fnAliases, m[3], m[2])) changed = true;
      }
    }
  }
}

/** Collect top-level `std::io` module and `stdout`/`stderr` imports (excluding fn/mod bodies
 * so one function's alias cannot reclassify another function's stream). */
function collectIoAliases(codeNoComments, containers = [], fns = []) {
  const modAliases = new Set(["std::io", "io"]);
  const fnAliases = new Map([
    ["stdout", "stdout"],
    ["stderr", "stderr"],
  ]);
  const excludeSpans = [
    ...containers.filter((c) => c.kind === "mod").map((c) => [c.bodyStart, c.bodyEnd]),
    ...fns.map((f) => [f.bodyStart, f.bodyEnd]),
  ];
  const rootOnly = excludeSpans.length > 0 ? applyBlankSpans(codeNoComments, excludeSpans) : codeNoComments;
  collectAliasesFromText(rootOnly, modAliases, fnAliases);
  return { modAliases, fnAliases };
}

/** Resolve stream aliases visible inside `fn` (root + enclosing `mod` blocks + `fn` body,
 * failing closed to `"unknown"` on conflicting aliases within the same function/module). */
function collectIoAliasesForFn(baseAliases, codeNoComments, containers, fn, fns = []) {
  const modAliases = new Set(baseAliases.modAliases);
  const fnAliases = new Map(baseAliases.fnAliases);
  const fnSpans = fns.map((f) => [f.bodyStart, f.bodyEnd]);
  const codeNoFnBodies = fnSpans.length > 0 ? applyBlankSpans(codeNoComments, fnSpans) : codeNoComments;
  const enclosingMods = containers
    .filter((c) => c.kind === "mod" && fn.start > c.bodyStart && fn.start < c.bodyEnd)
    .sort((a, b) => (b.bodyEnd - b.bodyStart) - (a.bodyEnd - a.bodyStart));
  for (const mod of enclosingMods) {
    collectAliasesFromText(codeNoFnBodies.slice(mod.bodyStart, mod.bodyEnd + 1), modAliases, fnAliases);
  }
  collectAliasesFromText(fn.bodySrc, modAliases, fnAliases);
  return { modAliases, fnAliases };
}

function mergeWriterKind(existing, incoming) {
  if (!existing) return incoming;
  return existing === incoming ? existing : "unknown";
}

/** Find index of the next `;` at brace depth 0 starting at `from`. */
function findStatementEnd(masked, from) {
  let dBrace = 0;
  let dParen = 0;
  let dBracket = 0;
  for (let i = from; i < masked.length; i += 1) {
    const ch = masked[i];
    if (ch === "{") dBrace += 1;
    else if (ch === "}") dBrace = Math.max(0, dBrace - 1);
    else if (ch === "(") dParen += 1;
    else if (ch === ")") dParen = Math.max(0, dParen - 1);
    else if (ch === "[") dBracket += 1;
    else if (ch === "]") dBracket = Math.max(0, dBracket - 1);
    else if (ch === ";" && dBrace === 0 && dParen === 0 && dBracket === 0) return i;
  }
  return -1;
}

/** Classify a Rust expression as `"stdout"`, `"stderr"`, `"unknown"` (generic `Write`),
 * or `null` (not a known terminal writer). */
function classifyTerminalExpr(expr, ioAliases, writerVars, fnVarAliases, depth = 0) {
  if (depth > 8) return null;
  let t = expr.trim();
  while (t.startsWith("&")) t = t.replace(/^&(?:mut\s+)?/, "").trim();
  t = t.replace(/\s+as\s+[\s\S]*$/, "").trim();

  // Strip balanced outer `(...)` or `{ ... }`.
  while (t.length >= 2) {
    if (t.startsWith("(") && findMatchingDelim(t, 0, "(", ")") === t.length - 1) {
      t = t.slice(1, -1).trim();
    } else if (t.startsWith("{") && findMatchingDelim(t, 0, "{", "}") === t.length - 1) {
      t = t.slice(1, -1).trim();
    } else {
      break;
    }
    while (t.startsWith("&")) t = t.replace(/^&(?:mut\s+)?/, "").trim();
  }

  // Strip trailing `.lock()` / `.by_ref()` method calls.
  const trail = /\.\s*(?:lock|by_ref)\s*\(\s*\)$/.exec(t);
  if (trail) {
    return classifyTerminalExpr(t.slice(0, trail.index), ioAliases, writerVars, fnVarAliases, depth + 1);
  }

  // Unwrap UFCS `<path>::Write::by_ref(<inner>)` / `Write::by_ref(<inner>)`.
  const byRefMatch = /^(?:[A-Za-z_][A-Za-z0-9_]*::)*Write::by_ref\s*\(/.exec(t);
  if (byRefMatch) {
    const open = t.indexOf("(");
    const close = findMatchingDelim(t, open, "(", ")");
    if (close === t.length - 1) {
      const innerArgs = splitTopLevelArgs(t.slice(open + 1, close));
      if (innerArgs.length === 1) {
        return classifyTerminalExpr(innerArgs[0], ioAliases, writerVars, fnVarAliases, depth + 1);
      }
    }
  }

  const modAlt = [...ioAliases.modAliases].map(escapeRegExp).join("|");

  // Unwrap buffering adapters: `BufWriter::new(inner)`, `BufWriter::with_capacity(cap, inner)`,
  // `LineWriter::new(inner)`, `LineWriter::with_capacity(cap, inner)`.
  const adapterMatch = new RegExp(
    `^(?:(?:${modAlt})::)?(?:BufWriter|LineWriter)::(new|with_capacity)\\s*\\(`,
  ).exec(t);
  if (adapterMatch) {
    const open = t.indexOf("(");
    const close = findMatchingDelim(t, open, "(", ")");
    if (close === t.length - 1) {
      const innerArgs = splitTopLevelArgs(t.slice(open + 1, close));
      const innerIdx = adapterMatch[1] === "with_capacity" ? 1 : 0;
      if (innerArgs.length > innerIdx) {
        return classifyTerminalExpr(innerArgs[innerIdx], ioAliases, writerVars, fnVarAliases, depth + 1);
      }
    }
  }

  // Direct calls to `stdout()` / `stderr()` (including module/fn aliases).
  for (const [alias, kind] of ioAliases.fnAliases.entries()) {
    const esc = escapeRegExp(alias);
    if (new RegExp(`^(?:(?:${modAlt})::)?${esc}\\s*\\(`).test(t)) return kind;
  }

  // Local function-pointer aliases: `let e = std::io::stderr; e()`.
  for (const [alias, kind] of fnVarAliases.entries()) {
    const esc = escapeRegExp(alias);
    if (new RegExp(`^(?:r#)?${esc}\\s*\\(\\s*\\)$`).test(t)) return kind;
  }

  const baseIdent = /^((?:r#)?[A-Za-z_][A-Za-z0-9_]*)$/.exec(t);
  if (baseIdent) {
    const norm = normIdent(baseIdent[1]);
    if (writerVars.has(norm)) return writerVars.get(norm);
  }
  const leadingIdent = /^((?:r#)?[A-Za-z_][A-Za-z0-9_]*)\b/.exec(t);
  if (leadingIdent && !t.slice(leadingIdent[0].length).trim()) {
    const norm = normIdent(leadingIdent[1]);
    if (writerVars.has(norm)) return writerVars.get(norm);
  }
  return null;
}

/** Collect local variables and parameters holding a terminal writer and their kind
 * (`"stdout" | "stderr" | "unknown"`), plus local `stdout`/`stderr` fn-pointer aliases. */
function collectWriterVars(fn, ioAliases) {
  const writers = new Map();
  const fnVarAliases = new Map();
  const modAlt = [...ioAliases.modAliases].map(escapeRegExp).join("|");

  // 1a. `impl Write` / `dyn Write` parameters.
  const writeTraitRe = new RegExp(
    `\\b((?:r#)?[A-Za-z_][A-Za-z0-9_]*)\\s*:\\s*(?:&\\s*mut\\s+)?(?:impl|dyn)\\s+(?:(?:${modAlt})::)?Write\\b`,
    "g",
  );
  let m;
  while ((m = writeTraitRe.exec(fn.paramsMasked)) !== null) {
    writers.set(normIdent(m[1]), "unknown");
  }

  // 1b. Concrete `Stdout`, `StdoutLock`, `Stderr`, `StderrLock` parameters.
  const concreteRe = new RegExp(
    `\\b((?:r#)?[A-Za-z_][A-Za-z0-9_]*)\\s*:\\s*(?:&\\s*(?:mut\\s+)?)?(?:(?:${modAlt})::)?(Stdout(?:Lock)?|Stderr(?:Lock)?)(?:\\s*<[^>]*>)?(?![A-Za-z0-9_])`,
    "g",
  );
  while ((m = concreteRe.exec(fn.paramsMasked)) !== null) {
    writers.set(normIdent(m[1]), m[2].startsWith("Stdout") ? "stdout" : "stderr");
  }

  // 2. Generic type parameters bounded by `Write` in `<...>` or `where ...`.
  const writeTypeParams = new Set();
  const headerBoundRe = new RegExp(
    `\\b((?:r#)?[A-Za-z_][A-Za-z0-9_]*)\\s*:\\s*[^,>{};]*\\b(?:(?:${modAlt})::)?Write\\b`,
    "g",
  );
  const headerNoParams = fn.headerMasked.replace(fn.paramsMasked, "");
  while ((m = headerBoundRe.exec(headerNoParams)) !== null) {
    writeTypeParams.add(normIdent(m[1]));
  }
  if (writeTypeParams.size > 0) {
    const tpAlt = [...writeTypeParams].map(escapeRegExp).join("|");
    const tpParamRe = new RegExp(`\\b((?:r#)?[A-Za-z_][A-Za-z0-9_]*)\\s*:\\s*(?:&\\s*mut\\s+)?(?:r#)?(?:${tpAlt})(?![A-Za-z0-9_])`, "g");
    while ((m = tpParamRe.exec(fn.paramsMasked)) !== null) {
      writers.set(normIdent(m[1]), "unknown");
    }
  }

  // 3. Collect local `let` bindings for fn-pointer aliases and terminal writers.
  const fnAlt = [...ioAliases.fnAliases.keys()].map(escapeRegExp).join("|");
  const fnPtrRe = new RegExp(
    `\\blet\\s+(?:mut\\s+)?((?:r#)?[A-Za-z_][A-Za-z0-9_]*)\\s*(?::[^=;]+)?=\\s*(?:(?:${modAlt})::)?(?:r#)?(${fnAlt})\\s*;`,
    "g",
  );
  while ((m = fnPtrRe.exec(fn.bodyMasked)) !== null) {
    const name = normIdent(m[1]);
    const kind = ioAliases.fnAliases.get(m[2]);
    if (kind) fnVarAliases.set(name, fnVarAliases.has(name) && fnVarAliases.get(name) !== kind ? "unknown" : kind);
  }

  const localDecls = [];
  const letRe = /\blet\s+(?:mut\s+)?((?:r#)?[A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=;]+)?=\s*/g;
  while ((m = letRe.exec(fn.bodyMasked)) !== null) {
    const rhsStart = m.index + m[0].length;
    const end = findStatementEnd(fn.bodyMasked, rhsStart);
    if (end === -1) continue;
    localDecls.push({ name: normIdent(m[1]), rhs: fn.bodySrc.slice(rhsStart, end).trim() });
  }

  let changed = true;
  while (changed) {
    changed = false;
    for (const d of localDecls) {
      const kind = classifyTerminalExpr(d.rhs, ioAliases, writers, fnVarAliases);
      if (kind === null) continue;
      const merged = mergeWriterKind(writers.get(d.name), kind);
      if (writers.get(d.name) !== merged) {
        writers.set(d.name, merged);
        changed = true;
      }
    }
  }

  // If a writer variable or fn-pointer alias is ever reassigned outside a `let` declaration, fail closed.
  for (const name of [...writers.keys()]) {
    const esc = escapeRegExp(name);
    const declCount = localDecls.filter((d) => d.name === name).length;
    const assignMatches = fn.bodyMasked.match(new RegExp(`(^|[^=!<>A-Za-z0-9_])(?:r#)?${esc}\\s*=[^=]`, "g")) ?? [];
    if (assignMatches.length > declCount) {
      writers.set(name, "unknown");
    }
  }
  for (const name of [...fnVarAliases.keys()]) {
    const esc = escapeRegExp(name);
    const declCount = localDecls.filter((d) => d.name === name).length;
    const assignMatches = fn.bodyMasked.match(new RegExp(`(^|[^=!<>A-Za-z0-9_])(?:r#)?${esc}\\s*=[^=]`, "g")) ?? [];
    if (assignMatches.length > declCount) {
      fnVarAliases.set(name, "unknown");
    }
  }

  return { writers, fnVarAliases };
}

function isTerminalTarget(target, ioAliases, writerVars, fnVarAliases = new Map()) {
  return classifyTerminalExpr(target, ioAliases, writerVars, fnVarAliases) !== null;
}

function isSafeShownTextCall(expr, okHelpers, isStdoutTarget, terminalFlags, relOffset) {
  if (!okHelpers.has("shown_text") || !isStdoutTarget) return false;
  const t = expr.trim().replace(/^&(?:mut\s+)?/, "").trim();
  if (!/^shown_text\s*\(/.test(t)) return false;
  const masked = maskRustSource(t);
  const open = masked.indexOf("(");
  const close = findMatchingDelim(masked, open, "(", ")");
  if (close !== t.length - 1) return false;
  const args = splitTopLevelArgs(t.slice(open + 1, close));
  if (args.length !== 2) return false;
  const flag = args[1].trim();
  if (/^std::io::stdout\(\)\.is_terminal\(\)$/.test(flag)) return true;
  for (const tf of terminalFlags) {
    if (flag === tf.name && relOffset >= tf.declEnd && relOffset < tf.scopeEnd) return true;
  }
  return false;
}

/** True when `expr` is proven safe to emit directly to the terminal. */
function isSafeExpr(expr, ctx, depth = 0) {
  if (depth > 4) return false;
  const t = expr.trim().replace(/^&(?:mut\s+)?/, "").trim();
  if (!t) return true;
  if (isStringLiteral(t)) {
    const unq = unquoteStringLiteral(t);
    if (unq === null) return false;
    const ph = extractFormatPlaceholders(unq);
    return ph.names.length === 0 && ph.positional === 0;
  }
  if (/^[A-Za-z_][A-Za-z0-9_]*$/.test(t) && ctx.sanitizedVars.has(t)) return true;
  if (isExactCall(t, ctx.trustedSanitizers ?? new Set())) return true;
  if (isExactCall(t, ctx.lineHelpers)) return true;
  if (isSafeShownTextCall(t, ctx.okHelpers, ctx.isStdoutTarget, ctx.terminalFlags, ctx.relOffset)) {
    return true;
  }

  // Safe `format!(fmt, args...)`
  if (/^format!\s*\(/.test(t)) {
    const masked = maskRustSource(t);
    const open = masked.indexOf("(");
    const close = findMatchingDelim(masked, open, "(", ")");
    if (close === t.length - 1) {
      return isSafeFormatArgs(splitTopLevelArgs(t.slice(open + 1, close)), ctx, depth + 1);
    }
  }

  // Safe `<Strings>.get("key", &[...])` (verified receiver type and key)
  const getMatch = /^([A-Za-z_][A-Za-z0-9_]*)\.get\s*\(/.exec(t);
  if (getMatch && ctx.stringsVars.has(getMatch[1])) {
    const masked = maskRustSource(t);
    const open = masked.indexOf("(");
    const close = findMatchingDelim(masked, open, "(", ")");
    if (close === t.length - 1) {
      const args = splitTopLevelArgs(t.slice(open + 1, close));
      if (args.length === 2 && isSafeExpr(args[0], ctx, depth + 1)) {
        const list = args[1].trim().replace(/^&\s*/, "");
        if (list === "[]") return true;
        if (list.startsWith("[") && list.endsWith("]")) {
          const items = splitTopLevelArgs(list.slice(1, -1));
          return items.every((item) => {
            const pair = /^\(\s*"[^"]*"\s*,\s*([\s\S]+)\)$/.exec(item.trim());
            if (!pair) return false;
            const val = pair[1].trim();
            if (/^Arg::Count\s*\([\s\S]*\)$/.test(val)) return true;
            const textMatch = /^Arg::Text\s*\(([\s\S]*)\)$/.exec(val);
            if (!textMatch) return false;
            return isSafeExpr(textMatch[1], ctx, depth + 1);
          });
        }
      }
    }
  }

  return false;
}

function isSafeFormatArgs(args, ctx, depth = 0) {
  if (args.length === 0) return true;
  const fmt = unquoteStringLiteral(args[0]);
  if (fmt === null) return false;
  const ph = extractFormatPlaceholders(fmt);
  const rest = args.slice(1);
  if (rest.length < ph.positional) return false;
  const namedArgs = new Map();
  for (const arg of rest) {
    const namedMatch = /^([A-Za-z_][A-Za-z0-9_]*)\s*=\s*([\s\S]+)$/.exec(arg.trim());
    const valueExpr = namedMatch ? namedMatch[2] : arg;
    if (!isSafeExpr(valueExpr, ctx, depth + 1)) return false;
    if (namedMatch) namedArgs.set(namedMatch[1], valueExpr);
  }
  for (const name of ph.names) {
    if (namedArgs.has(name)) continue;
    if (!ctx.sanitizedVars.has(name)) return false;
  }
  return true;
}

/** Verify required sanitizer imports and reject local/module shadowing of sanitizer
 * and verified-helper names. */
function verifySanitizerBindings(fileRel, codeNoComments, fns, containers = []) {
  const safeFile = safeText(fileRel);
  const errors = [];
  if (fileRel === "crates/totaldrop-cli/src/main.rs") {
    for (const re of REQUIRED_SANITIZER_IMPORTS) {
      if (!re.test(codeNoComments)) {
        errors.push(`${safeFile}: missing required sanitizer import from totaldrop_l10n`);
      }
    }
  }
  const helperNames = new Set(VERIFIED_HELPERS.map((h) => h.name));
  const protectedNames = [...DIRECT_SANITIZERS, ...helperNames];
  const mods = containers.filter((c) => c.kind === "mod");
  const fnSpans = fns.map((f) => [f.bodyStart, f.bodyEnd]);
  const codeNoFnBodies = fnSpans.length > 0 ? applyBlankSpans(codeNoComments, fnSpans) : codeNoComments;

  for (const name of protectedNames) {
    const esc = escapeRegExp(name);
    const paramRe = new RegExp(`(^|[^A-Za-z0-9_])${esc}\\s*:`);
    const localUseRe = new RegExp(`\\buse\\s+[^;]*\\b${esc}\\b`);
    const isAllowedTopLevelHelper = fileRel === "crates/totaldrop-cli/src/main.rs" && helperNames.has(name);
    for (const mod of mods) {
      const modText = codeNoFnBodies.slice(mod.bodyStart, mod.bodyEnd + 1);
      if (localUseRe.test(modText)) {
        errors.push(`${safeFile}: module-scoped shadowing of '${name}' is forbidden`);
      }
    }
    for (const fn of fns) {
      if (hasPatternBinding(fn.bodyMasked, name) || paramRe.test(fn.paramsMasked) || localUseRe.test(fn.bodyMasked)) {
        errors.push(`${safeFile}: ${safeText(fn.name)}: local shadowing of sanitizer '${name}' is forbidden`);
      }
      if (fn.name === name && !(isAllowedTopLevelHelper && fn.isTopLevel)) {
        errors.push(`${safeFile}: unexpected function shadowing sanitizer '${name}'`);
      }
    }
  }
  return errors;
}

/** Verify a provenance-dependent allowlist binding is declared before the sink,
 * stays in its enclosing block scope, has no shadowing before the sink, and is
 * never rebound, reassigned, or mutated anywhere in its enclosing scope. */
function verifyProvenanceBinding(fn, relOffset, spec) {
  const m = spec.declRe.exec(fn.bodySrc);
  if (!m) return false;
  const declStart = m.index;
  const declEnd = m.index + m[0].length;
  if (declEnd > relOffset) return false;
  const scope = enclosingBlockSpan(fn.bodyMasked, declStart);
  if (!(relOffset > scope.start && relOffset < scope.end)) return false;
  const isTuple = /^\blet\s*\(/.test(m[0]);
  const eqAfterDecl = isTuple ? -1 : fn.bodyMasked.indexOf("=", declStart + m[0].indexOf(spec.name));
  const esc = escapeRegExp(spec.name);
  const body = fn.ownBodyMasked ?? fn.bodyMasked;
  const prefixMasked = body.slice(scope.start, relOffset);
  const relDeclStart = declStart - scope.start;
  if (new RegExp(`(^|[^A-Za-z0-9_])${esc}\\s*:`).test(fn.paramsMasked)) return false;
  if (hasPatternBinding(prefixMasked, spec.name, { allowLetDeclStart: relDeclStart, requireSingleLet: true })) {
    return false;
  }
  const scopeMasked = body.slice(scope.start, scope.end + 1);
  const relEqAfterDecl = isTuple ? -1 : eqAfterDecl - scope.start;
  const assignRe = new RegExp(`(^|[^=!<>A-Za-z0-9_])${esc}\\s*(?:[+\\-*/%&|^]|<<|>>)?=[^=]`, "g");
  let am;
  while ((am = assignRe.exec(scopeMasked)) !== null) {
    const absPos = scope.start + am.index + am[1].length;
    const eqPos = scopeMasked.indexOf("=", am.index + am[1].length + spec.name.length);
    if (eqPos === relEqAfterDecl) continue;
    if (absPos > relOffset && /\blet\s+(?:mut\s+)?$/.test(scopeMasked.slice(Math.max(0, am.index + am[1].length - 16), am.index + am[1].length))) {
      continue;
    }
    return false;
  }
  if (new RegExp(`&\\s*mut\\s+${esc}\\b`).test(scopeMasked)) return false;
  if (
    new RegExp(
      `\\b${esc}\\s*\\.\\s*(?:push|push_str|clear|truncate|replace_range|insert|insert_str|pop|remove|retain|drain|extend|make_ascii_lowercase|make_ascii_uppercase|split_off)\\s*\\(`,
    ).test(scopeMasked)
  ) {
    return false;
  }
  return true;
}

/** Verify each sanitizer-backed helper has exactly one top-level definition and
 * satisfies all checks against comment-stripped code. */
export function verifyHelpers(fns) {
  const okHelpers = new Set();
  const errors = [];
  for (const spec of VERIFIED_HELPERS) {
    const matches = fns.filter((f) => f.name === spec.name && f.isTopLevel);
    if (matches.length !== 1) {
      errors.push(`verified helper ${spec.name}: expected 1 top-level definition, found ${matches.length}`);
      continue;
    }
    const fn = matches[0];
    let ok = true;
    for (const check of spec.checks) {
      if (!check.pattern.test(fn.bodySrc)) {
        errors.push(`helper ${spec.name}: ${check.desc}`);
        ok = false;
      }
    }
    if (ok) okHelpers.add(spec.name);
  }
  return { okHelpers, errors };
}

function normalizeSnippet(raw) {
  return raw.replace(/\s+/g, " ").trim();
}

function openClosePair(openCh) {
  if (openCh === "(") return ")";
  if (openCh === "[") return "]";
  return "}";
}

/** Extract the receiver expression immediately preceding `.write*(` (including balanced `{ ... }`). */
function extractMethodReceiver(textBeforeDot) {
  const trimmed = textBeforeDot.trimEnd();
  if (!trimmed) return "";
  const last = trimmed[trimmed.length - 1];
  if (last === "}" || last === ")") {
    const openCh = last === "}" ? "{" : "(";
    let depth = 0;
    for (let i = trimmed.length - 1; i >= 0; i -= 1) {
      if (trimmed[i] === last) depth += 1;
      else if (trimmed[i] === openCh) {
        depth -= 1;
        if (depth === 0) {
          if (last === "}") return trimmed.slice(i);
          const beforeParen = trimmed.slice(0, i);
          const lead = /([A-Za-z0-9_:&().#]*)$/.exec(beforeParen);
          return (lead ? lead[1] : "") + trimmed.slice(i);
        }
      }
    }
  }
  const recvMatch = /([A-Za-z0-9_:().&#]+(?:\s*\(\s*\))?)$/.exec(trimmed);
  return recvMatch ? recvMatch[1] : trimmed;
}

/** Verify `error_key`'s body is a single closed `match e { ... }` whose every
 * arm returns strictly a hardcoded alphanumeric string literal (O(n), zero
 * regex backtracking). */
export function isStaticErrorKeyMatch(bodySrc) {
  const clean = stripCommentsOnly(bodySrc);
  const prefixRe =
    /^\{\s*use\s+totaldrop_core::Error\s+as\s+E;\s*use\s+totaldrop_proto::wire::RejectReason;\s*match\s+e\s*\{/;
  const prefix = prefixRe.exec(clean);
  if (!prefix) return false;
  const masked = maskRustSource(clean);
  const matchOpen = prefix[0].length - 1;
  const matchClose = findMatchingDelim(masked, matchOpen, "{", "}");
  if (matchClose === -1) return false;
  if (!/^\s*\}\s*$/.test(masked.slice(matchClose + 1))) return false;

  const innerSrc = clean.slice(matchOpen + 1, matchClose);
  const innerMasked = masked.slice(matchOpen + 1, matchClose);
  const arms = [];
  let dParen = 0;
  let dBracket = 0;
  let dBrace = 0;
  let armStart = 0;
  for (let i = 0; i < innerMasked.length; i += 1) {
    const ch = innerMasked[i];
    if (ch === "(") dParen += 1;
    else if (ch === ")") {
      dParen -= 1;
      if (dParen < 0) return false;
    } else if (ch === "[") dBracket += 1;
    else if (ch === "]") {
      dBracket -= 1;
      if (dBracket < 0) return false;
    } else if (ch === "{") dBrace += 1;
    else if (ch === "}") {
      dBrace -= 1;
      if (dBrace < 0) return false;
    } else if (ch === "," && dParen === 0 && dBracket === 0 && dBrace === 0) {
      const piece = innerSrc.slice(armStart, i);
      const pieceMasked = innerMasked.slice(armStart, i);
      if (!piece.trim()) return false;
      arms.push({ src: piece, masked: pieceMasked });
      armStart = i + 1;
    }
  }
  if (dParen !== 0 || dBracket !== 0 || dBrace !== 0) return false;
  const tail = innerSrc.slice(armStart);
  const tailMasked = innerMasked.slice(armStart);
  if (tail.trim()) arms.push({ src: tail, masked: tailMasked });
  if (arms.length === 0) return false;

  for (const arm of arms) {
    const armMasked = arm.masked;
    let arrowIdx = -1;
    let pDepth = 0;
    let bDepth = 0;
    let cDepth = 0;
    for (let i = 0; i < armMasked.length; i += 1) {
      const ch = armMasked[i];
      if (ch === "(") pDepth += 1;
      else if (ch === ")") {
        pDepth -= 1;
        if (pDepth < 0) return false;
      } else if (ch === "[") bDepth += 1;
      else if (ch === "]") {
        bDepth -= 1;
        if (bDepth < 0) return false;
      } else if (ch === "{") cDepth += 1;
      else if (ch === "}") {
        cDepth -= 1;
        if (cDepth < 0) return false;
      } else if (
        pDepth === 0 &&
        bDepth === 0 &&
        cDepth === 0 &&
        ch === "=" &&
        armMasked[i + 1] === ">"
      ) {
        if (arrowIdx !== -1) return false;
        arrowIdx = i;
        i += 1;
      }
    }
    if (arrowIdx === -1 || pDepth !== 0 || bDepth !== 0 || cDepth !== 0) return false;
    const lhsMasked = armMasked.slice(0, arrowIdx).trim();
    if (!lhsMasked || /[;]|\breturn\b|=>/.test(lhsMasked)) return false;
    // Permit strictly `{ .. }` struct-wildcard patterns attached to a variant
    // name before any `if` guard (e.g. `E::RelayLimitExceeded { .. }`), while
    // rejecting all braces inside guards and any non-wildcard brace pattern.
    const guardMatch = /\bif\b/.exec(lhsMasked);
    const patternPart = guardMatch ? lhsMasked.slice(0, guardMatch.index) : lhsMasked;
    const guardPart = guardMatch ? lhsMasked.slice(guardMatch.index) : "";
    const patternWithoutWildcards = patternPart.replace(
      /([\p{ID_Continue}])\s*\{\s*\.\.\s*\}/gu,
      "$1",
    );
    if (/[{}]/.test(patternWithoutWildcards) || /[{}]/.test(guardPart)) return false;
    // Reject macro invocations (including UAX #31 Unicode identifiers) inside match guards,
    // while still permitting ordinary `if !(cond)` negation.
    const macroGuardRe = /(?<![\p{ID_Continue}])([\p{ID_Continue}]+)\s*!\s*[(\[{]/gu;
    let mg;
    while ((mg = macroGuardRe.exec(lhsMasked)) !== null) {
      const prevTwo = mg.index >= 2 ? lhsMasked.slice(mg.index - 2, mg.index) : "";
      if (mg[1] !== "if" || prevTwo === "r#" || prevTwo === "::") return false;
    }
    const rhs = arm.src.slice(arrowIdx + 2).trim();
    if (!/^"[A-Za-z0-9]+"$/.test(rhs)) return false;
  }
  return true;
}

/** Find all terminal output sink calls in a single Rust source file. */
/** Verify `receive()` constructs its immutable `prompt` strictly from localized
 * `cliPromptShow` or `save_prompt(&s, &dest)` using executable tokens (`bodyMasked`),
 * and passes that exact binding to `ask(&prompt, ...)`. */
export function isVerifiedReceivePrompt(bodySrc, bodyMasked = maskRustSource(bodySrc)) {
  const declRe = /\blet\s+(?!mut\b)prompt\s*=\s*if\s+summary\.text\s*\{/g;
  const m = declRe.exec(bodyMasked);
  if (!m) return false;
  if (declRe.exec(bodyMasked) !== null) return false;
  const thenOpen = m.index + m[0].length - 1;
  const thenClose = findMatchingDelim(bodyMasked, thenOpen, "{", "}");
  if (thenClose === -1) return false;
  const afterThen = bodyMasked.slice(thenClose + 1);
  const elseMatch = /^\s*else\s*\{/.exec(afterThen);
  if (!elseMatch) return false;
  const elseOpen = thenClose + 1 + elseMatch[0].length - 1;
  const elseClose = findMatchingDelim(bodyMasked, elseOpen, "{", "}");
  if (elseClose === -1) return false;
  const tail = bodyMasked.slice(elseClose + 1);
  if (!/^\s*;/.test(tail)) return false;

  const thenMasked = bodyMasked.slice(thenOpen + 1, thenClose);
  const thenGetRe = /\bs\.get\s*\(\s*("[^"]*")\s*,\s*&\s*\[\s*\]\s*\)\s*$/;
  const thenGet = thenGetRe.exec(thenMasked);
  if (!thenGet) return false;
  const litStart = thenOpen + 1 + thenGet.index + thenGet[0].indexOf(thenGet[1]);
  const litEnd = litStart + thenGet[1].length;
  if (unquoteStringLiteral(bodySrc.slice(litStart, litEnd)) !== "cliPromptShow") return false;

  const elseMasked = bodyMasked.slice(elseOpen + 1, elseClose);
  if (!/\bsave_prompt\s*\(\s*&\s*s\s*,\s*&\s*dest\s*\)\s*$/.test(elseMasked)) return false;

  const declEnd = elseClose + 1 + tail.indexOf(";") + 1;
  const scope = enclosingBlockSpan(bodyMasked, m.index);
  const eqPos = bodyMasked.indexOf("=", m.index + "let".length);
  const fakeFn = { paramsMasked: "", bodyMasked };
  if (hasOtherBindingOrMutation(fakeFn, "prompt", m.index, eqPos, scope)) return false;
  const afterDecl = bodyMasked.slice(declEnd, scope.end + 1);
  if (!/\bask\s*\(\s*&\s*prompt\s*,/.test(afterDecl)) return false;
  return true;
}

export function scanFile(fileRel, src, allowlist = ALLOWLIST, requireHelpers = true) {
  const codeNoCommentsRaw = stripCommentsOnly(src);
  const maskedRaw = maskRustSource(src);
  const testSpans = computeCfgTestSpans(maskedRaw);
  const masked = applyBlankSpans(maskedRaw, testSpans);
  const codeNoComments = applyBlankSpans(codeNoCommentsRaw, testSpans);
  const containers = collectContainers(masked);
  const fns = extractFunctions(src, masked, codeNoComments);
  const fileIoAliases = collectIoAliases(codeNoComments, containers, fns);

  const fileTrustedSanitizers = resolveTrustedSanitizers(codeNoComments, containers, fns, null);
  const sanitizedByFn = new Map();
  const stringsByFn = new Map();
  const trustedSanitizersByFn = new Map();
  const ioAliasesByFn = new Map();
  const writersByFn = new Map();
  const termFlagsByFn = new Map();
  for (const fn of fns) {
    const fnIoAliases = collectIoAliasesForFn(fileIoAliases, codeNoComments, containers, fn, fns);
    ioAliasesByFn.set(fn, fnIoAliases);
    sanitizedByFn.set(fn, collectSanitizedVars(fn));
    const trustedStrings = isTrustedStringsInScope(codeNoComments, containers, fns, fn);
    stringsByFn.set(fn, collectStringsVarBindings(fn, trustedStrings));
    trustedSanitizersByFn.set(fn, resolveTrustedSanitizers(codeNoComments, containers, fns, fn));
    writersByFn.set(fn, collectWriterVars(fn, fnIoAliases));
    termFlagsByFn.set(fn, collectStdoutTerminalFlags(fn));
  }

  let okHelpers = new Set();
  const helperErrors = verifySanitizerBindings(fileRel, codeNoComments, fns, containers);
  if (requireHelpers && fileRel === "crates/totaldrop-cli/src/main.rs") {
    const res = verifyHelpers(fns);
    okHelpers = res.okHelpers;
    for (const e of res.errors) helperErrors.push(`${safeText(fileRel)}: ${safeText(e)}`);
  }
  const lineHelpers = new Set([...okHelpers].filter((h) => LINE_HELPER_NAMES.has(h)));

  const findings = [];
  const usedCounts = new Map();

  // 1. Macros & errln wrapper (accept optional path prefix, whitespace before `!`,
  //    and all 3 Rust macro delimiters `(`, `[`, `{`).
  const macroRe = /(?:^|[^A-Za-z0-9_])((?:[A-Za-z_][A-Za-z0-9_]*::)*(?:eprintln|println|eprint|print|dbg|writeln|write)\s*!|(?:[A-Za-z_][A-Za-z0-9_]*::)*errln)\s*([(\[{])/g;
  let m;
  while ((m = macroRe.exec(masked)) !== null) {
    const rawCallee = m[1].replace(/\s+/g, "");
    const sink = rawCallee.includes("::") ? rawCallee.split("::").pop() : rawCallee;
    // Re-locate callee start accurately so `fn errln(` and `.print(` are skipped cleanly.
    const calleeStart = masked.indexOf(m[1], m.index);
    if (calleeStart > 0 && masked[calleeStart - 1] === ".") continue;
    if (sink === "errln" && /\bfn\s+$/.test(masked.slice(Math.max(0, calleeStart - 16), calleeStart))) {
      continue;
    }

    const openCh = m[2];
    const openIdx = m.index + m[0].length - 1;
    const closeIdx = findMatchingDelim(masked, openIdx, openCh, openClosePair(openCh));
    if (closeIdx === -1) continue;

    const rawArgs = codeNoComments.slice(openIdx + 1, closeIdx);
    const args = splitTopLevelArgs(rawArgs);
    const fn = enclosingFunction(fns, calleeStart);
    const fnName = fn ? (fn.inImplOrMod ? `impl_or_mod::${fn.name}` : fn.name) : "<module>";
    const fnIoAliases = fn ? (ioAliasesByFn.get(fn) ?? fileIoAliases) : fileIoAliases;
    const writerInfo = fn ? (writersByFn.get(fn) ?? { writers: new Map(), fnVarAliases: new Map() }) : { writers: new Map(), fnVarAliases: new Map() };

    let isStdoutTarget = sink === "println!" || sink === "print!";
    if (sink === "write!" || sink === "writeln!") {
      if (args.length === 0) continue;
      const targetKind = classifyTerminalExpr(args[0], fnIoAliases, writerInfo.writers, writerInfo.fnVarAliases);
      if (targetKind === null) continue;
      isStdoutTarget = targetKind === "stdout";
    }

    const relOffset = fn ? calleeStart - fn.bodyStart : calleeStart;
    const ctx = {
      sanitizedVars: fn ? activeSanitizedVars(sanitizedByFn.get(fn) ?? [], relOffset) : new Set(),
      stringsVars: fn ? activeStringsVars(stringsByFn.get(fn) ?? { params: new Set(), locals: [] }, relOffset) : new Set(),
      terminalFlags: fn ? (termFlagsByFn.get(fn) ?? new Set()) : new Set(),
      trustedSanitizers: fn ? (trustedSanitizersByFn.get(fn) ?? fileTrustedSanitizers) : fileTrustedSanitizers,
      okHelpers,
      lineHelpers,
      isStdoutTarget,
      relOffset,
    };

    let safe = false;
    if (sink === "errln") {
      safe = args.length === 1 && isSafeExpr(args[0], ctx);
    } else if (sink === "dbg!") {
      safe = false;
    } else if (sink === "write!" || sink === "writeln!") {
      safe = isSafeFormatArgs(args.slice(1), ctx);
    } else {
      safe = isSafeFormatArgs(args, ctx);
    }

    if (safe) continue;

    const callSnippet = normalizeSnippet(codeNoComments.slice(calleeStart, closeIdx + 1));
    const entry = allowlist.find(
      (a) =>
        a.file === fileRel &&
        a.fn === fnName &&
        a.sink === sink &&
        a.rule === RULE &&
        callSnippet === a.exact,
    );
    if (entry) {
      usedCounts.set(entry, (usedCounts.get(entry) ?? 0) + 1);
      if (entry.requires && (!fn || !entry.requires.test(fn.bodySrc))) {
        findings.push(
          `${safeText(fileRel)}:${lineNumberAt(src, calleeStart)}: ${safeText(fnName)}: allowlisted ${sink} failed guard (${safeText(entry.reason)})`,
        );
      }
      if (entry.requiresBindings) {
        for (const spec of entry.requiresBindings) {
          if (!fn || !verifyProvenanceBinding(fn, relOffset, spec)) {
            findings.push(
              `${safeText(fileRel)}:${lineNumberAt(src, calleeStart)}: ${safeText(fnName)}: allowlisted ${sink} failed binding guard for '${safeText(spec.name)}' (${safeText(entry.reason)})`,
            );
          }
        }
      }
      if (entry.requiresInFn) {
        const targetName = entry.requiresInFn.fn;
        const escTarget = escapeRegExp(targetName);
        const matches = fns.filter((f) => f.name === targetName && f.isTopLevel);
        const targetFn = matches.length === 1 ? matches[0] : null;
        const shadowedLocally =
          fn !== null &&
          (fns.some(
            (other) =>
              other !== fn &&
              other.name === targetName &&
              other.start > fn.bodyStart &&
              other.start < fn.bodyEnd,
          ) ||
            hasPatternBinding(fn.bodyMasked, targetName) ||
            new RegExp(`(^|[^A-Za-z0-9_])${escTarget}\\s*:`).test(fn.paramsMasked) ||
            new RegExp(`\\b(?:fn|const|static(?:\\s+mut)?)\\s+(?:r#)?${escTarget}\\b`).test(fn.bodyMasked) ||
            new RegExp(`\\buse\\s+[^;]*\\b${escTarget}\\b`).test(fn.bodyMasked) ||
            /\buse\s+[^;]*::\s*\*\s*;/.test(fn.bodyMasked));
        const ok =
          targetFn !== null &&
          !shadowedLocally &&
          (typeof entry.requiresInFn.check === "function"
            ? entry.requiresInFn.check(targetFn.bodySrc, targetFn.bodyMasked)
            : entry.requiresInFn.pattern.test(targetFn.bodySrc));
        if (!ok) {
          findings.push(
            `${safeText(fileRel)}:${lineNumberAt(src, calleeStart)}: ${safeText(fnName)}: allowlisted ${sink} failed ${safeText(targetName)}() guard (${safeText(entry.reason)})`,
          );
        }
      }
      if (entry.requiresFile && !entry.requiresFile.test(codeNoComments)) {
        findings.push(
          `${safeText(fileRel)}:${lineNumberAt(src, calleeStart)}: ${safeText(fnName)}: allowlisted ${sink} failed file guard (${safeText(entry.reason)})`,
        );
      }
      continue;
    }

    findings.push(
      `${safeText(fileRel)}:${lineNumberAt(src, calleeStart)}: ${safeText(fnName)}: ${RULE}: ${sink} may emit unsanitized text: ${safeText(callSnippet.slice(0, 140))}`,
    );
  }

  // 2a. Direct `Write` trait method calls on terminal writers (`stdout().write_all(...)`, etc.).
  const writeMethodRe = /\.\s*(write_all|write_fmt|write_vectored|write)\s*\(/g;
  while ((m = writeMethodRe.exec(masked)) !== null) {
    const fn = enclosingFunction(fns, m.index);
    const fnName = fn ? (fn.inImplOrMod ? `impl_or_mod::${fn.name}` : fn.name) : "<module>";
    const fnIoAliases = fn ? (ioAliasesByFn.get(fn) ?? fileIoAliases) : fileIoAliases;
    const writerInfo = fn ? (writersByFn.get(fn) ?? { writers: new Map(), fnVarAliases: new Map() }) : { writers: new Map(), fnVarAliases: new Map() };
    const prefix = codeNoComments.slice(0, m.index);
    const recv = extractMethodReceiver(prefix);
    if (!isTerminalTarget(recv, fnIoAliases, writerInfo.writers, writerInfo.fnVarAliases)) continue;
    findings.push(
      `${safeText(fileRel)}:${lineNumberAt(src, m.index)}: ${safeText(fnName)}: ${RULE}: direct terminal Write::${m[1]}() bypasses sanitizer check`,
    );
  }

  // 2b. UFCS `Write::write*(&mut target, ...)` and `<T as Write>::write*(&mut target, ...)` calls.
  const ufcsWriteRe = /(?:^|[^A-Za-z0-9_])(?:[A-Za-z_][A-Za-z0-9_]*::)*Write\s*>?::(write_all|write_fmt|write_vectored|write)\s*\(/g;
  while ((m = ufcsWriteRe.exec(masked)) !== null) {
    const openIdx = m.index + m[0].length - 1;
    const closeIdx = findMatchingDelim(masked, openIdx, "(", ")");
    if (closeIdx === -1) continue;
    const args = splitTopLevelArgs(codeNoComments.slice(openIdx + 1, closeIdx));
    if (args.length === 0) continue;
    const fn = enclosingFunction(fns, m.index);
    const fnName = fn ? (fn.inImplOrMod ? `impl_or_mod::${fn.name}` : fn.name) : "<module>";
    const fnIoAliases = fn ? (ioAliasesByFn.get(fn) ?? fileIoAliases) : fileIoAliases;
    const writerInfo = fn ? (writersByFn.get(fn) ?? { writers: new Map(), fnVarAliases: new Map() }) : { writers: new Map(), fnVarAliases: new Map() };
    if (!isTerminalTarget(args[0], fnIoAliases, writerInfo.writers, writerInfo.fnVarAliases)) continue;
    findings.push(
      `${safeText(fileRel)}:${lineNumberAt(src, m.index)}: ${safeText(fnName)}: ${RULE}: UFCS terminal Write::${m[1]}() bypasses sanitizer check`,
    );
  }

  // 3. Guard `ask(...)` callers in main.rs so untrusted peer text can never be passed as prompt.
  if (fileRel === "crates/totaldrop-cli/src/main.rs") {
    const askRe = /\bask\s*\(/g;
    while ((m = askRe.exec(masked)) !== null) {
      if (/\bfn\s+$/.test(masked.slice(Math.max(0, m.index - 16), m.index))) continue;
      const openIdx = masked.indexOf("(", m.index);
      const closeIdx = findMatchingDelim(masked, openIdx, "(", ")");
      if (closeIdx === -1) continue;
      const args = splitTopLevelArgs(codeNoComments.slice(openIdx + 1, closeIdx));
      const first = (args[0] ?? "").trim();
      const fn = enclosingFunction(fns, m.index);
      const fnName = fn ? fn.name : "<module>";
      if (first === "&prompt" && fn && fn.name === "receive" && fn.isTopLevel) {
        const declMatch = /\blet\s+(?!mut\b)prompt\s*(?::[^=;]+)?=\s*/.exec(fn.bodyMasked);
        const eqPos = declMatch ? fn.bodyMasked.indexOf("=", declMatch.index + "let prompt".length - 1) : -1;
        const fullScope = { start: 0, end: fn.bodyMasked.length - 1 };
        if (declMatch && !hasOtherBindingOrMutation(fn, "prompt", declMatch.index, eqPos, fullScope)) {
          continue;
        }
      }
      findings.push(
        `${safeText(fileRel)}:${lineNumberAt(src, m.index)}: ${fnName}: ${RULE}: unexpected ask() prompt argument: ${safeText(first)}`,
      );
    }
  }

  return { findings, helperErrors, usedCounts };
}

function listRsFiles(rootDir, relDir) {
  const fullDir = join(rootDir, relDir);
  if (!existsSync(fullDir)) return [];
  const results = [];
  const entries = readdirSync(fullDir, { withFileTypes: true }).sort((a, b) =>
    a.name.localeCompare(b.name),
  );
  for (const entry of entries) {
    const rel = `${relDir}/${entry.name}`;
    if (entry.isDirectory()) {
      results.push(...listRsFiles(rootDir, rel));
    } else if (entry.isFile() && entry.name.endsWith(".rs")) {
      results.push(rel);
    }
  }
  return results;
}

export function checkRepo(rootDir, allowlist = ALLOWLIST) {
  const files = listRsFiles(rootDir, TARGET_DIR);
  const errors = [];
  const totalUsed = new Map();

  for (const entry of allowlist) {
    if (!entry.reason || !entry.reason.trim()) {
      errors.push(`allowlist: ${safeText(entry.file)} (${safeText(entry.fn)} ${entry.sink}): missing reason`);
    }
  }

  for (const fileRel of files) {
    const src = readFileSync(join(rootDir, fileRel), "utf8");
    const { findings, helperErrors, usedCounts } = scanFile(fileRel, src, allowlist, true);
    errors.push(...helperErrors, ...findings);
    for (const [entry, count] of usedCounts.entries()) {
      totalUsed.set(entry, (totalUsed.get(entry) ?? 0) + count);
    }
  }

  for (const entry of allowlist) {
    const expected = entry.count ?? 1;
    const actual = totalUsed.get(entry) ?? 0;
    if (actual !== expected) {
      errors.push(
        `allowlist: ${safeText(entry.file)} (${safeText(entry.fn)} ${entry.sink} ${safeText(entry.exact)}): stale entry (allowlisted ${expected}, found ${actual}); remove or update it in tools/check-terminal-text.mjs`,
      );
    }
  }

  return { filesScanned: files.length, allowlistCount: allowlist.length, errors };
}

function main() {
  const here = dirname(fileURLToPath(import.meta.url));
  const rootDir = join(here, "..");
  const { filesScanned, allowlistCount, errors } = checkRepo(rootDir, ALLOWLIST);
  if (errors.length > 0) {
    for (const err of errors) {
      console.error(err);
    }
    process.exit(1);
  }
  console.log(
    `terminal text ok: ${filesScanned} CLI source file(s), ${allowlistCount} reasoned allowlist entries`,
  );
}

const isMain =
  process.argv[1] &&
  realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url));
if (isMain) main();
