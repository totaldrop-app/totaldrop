// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test tools/test-check-terminal-text.mjs

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  ALLOWLIST,
  RULE,
  checkRepo,
  computeCfgTestSpans,
  extractFunctions,
  isStaticErrorKeyMatch,
  maskRustSource,
  safeText,
  scanFile,
} from "./check-terminal-text.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = join(here, "..");

const VALID_HELPERS = `
  use totaldrop_l10n::{Arg, Strings, reveal_controls as visible, reveal_text};
  fn detail_line(e: &totaldrop_core::Error) -> String {
      format!("  ({})", visible(&e.to_string()))
  }
  fn destination_error_line(s: &Strings, dest: &Path, kind: std::io::ErrorKind) -> String {
      let shown = visible(&dest.display().to_string());
      let key = match kind {
          std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => "cliNoFolder",
          _ => "cliFolderNotWritable",
      };
      s.get(key, &[("folder", Arg::Text(&shown))])
  }
  fn folder_not_kept_line(s: &Strings, folder: &Path, downloads: &Path) -> String {
      let shown = visible(&folder.display().to_string());
      let kept = visible(&downloads.display().to_string());
      s.get("cliFolderNotKept", &[("folder", Arg::Text(&shown)), ("downloads", Arg::Text(&kept))])
  }
  fn save_prompt(s: &Strings, dest: &Path) -> String {
      let shown = visible(&dest.display().to_string());
      s.get("cliPromptSave", &[("folder", Arg::Text(&shown))])
  }
  fn connecting_line(s: &Strings, typed: &str) -> Result<(String, String), CodeError> {
      let code = TransferCode::parse(typed)?.to_english();
      let line = s.get("cliConnectingCode", &[("code", Arg::Text(&code))]);
      Ok((code, line))
  }
  fn shown_text(text: &str, terminal: bool) -> String {
      if terminal { reveal_text(text) } else { text.to_owned() }
  }
`;

test("allows direct sanitizers, immutable scoped bindings, static literals, and typed Strings::get calls", () => {
  const src = `
    ${VALID_HELPERS}
    fn demo(s: &Strings, name: &str, text: &str, count: u64) {
        let safe = reveal_text(text);
        let vis = visible(name);
        println!("{}", visible(name));
        eprintln!("totaldrop: {}", reveal_text(text));
        errln(&format!("  {}", visible(name)));
        errln("");
        errln(&s.get("cliWaiting", &[]));
        errln(&s.get("cliSkipping", &[("count", Arg::Count(count))]));
        let terminal = std::io::stdout().is_terminal();
        let mut out = std::io::stdout().lock();
        write!(out, "{safe}");
        writeln!(out);
        write!(out, "{}", shown_text(text, terminal));
        errln(&format!("  {}", vis));
    }
  `;
  const res = scanFile("crates/totaldrop-cli/src/main.rs", src, [], true);
  assert.deepEqual(res.helperErrors, []);
  assert.deepEqual(res.findings, []);
});

test("ignores comments, string literals, raw strings, escaped char quotes, and item-level #[cfg(test)]", () => {
  const src = `
    // println!("{untrusted}");
    /* eprintln!("{untrusted}"); */
    fn demo() {
        let _q = '\\'';
        let _b = b'\\'';
        let msg = r#"println!("{untrusted}")"#;
        let _ = msg;
        errln("static message");
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn prints_in_test() {
            println!("{:?}", "raw");
            dbg!(123);
        }
    }

    #[cfg(all(unix, test))]
    fn unix_test_helper(x: &str) {
        eprintln!("{x}");
    }
  `;
  const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false);
  assert.deepEqual(res.findings, []);
  // Ensure '\'' does not invert lexer polarity for the adjacent literal.
  const masked = maskRustSource("let _ = '\\''; let _ = '\"'; println!(\"{x}\");");
  assert.match(masked, /println!\(/);
});

test("fails closed on non-item #[cfg(test)] attributes (never hides following production sinks)", () => {
  const cases = [
    `struct S { #[cfg(test)] dbg: u8, } fn leak(peer: &str) { println!("{peer}"); }`,
    `struct S { #[cfg(test)] a: u8 } fn f(p: &str) { println!("{p}"); }`,
    `fn g(x: u8, peer: &str) -> u8 { match x { #[cfg(test)] 0 => 1, _ => { println!("{peer}"); 2 } } }`,
    `fn h(peer: &str) { let _ = [ #[cfg(test)] 0, { println!("{peer}"); 1 }, ]; }`,
  ];
  for (const src of cases) {
    const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false);
    assert.ok(res.findings.length >= 1, `expected finding for: ${src}`);
  }
});

test("catches qualified paths, bracket/brace macros, space before !, Write methods, and aliased writers", () => {
  const cases = [
    `fn f(peer: &str) { std::println!("{peer}"); }`,
    `fn f(peer: &str) { std::eprintln!("{peer}"); }`,
    `fn f(peer: &str) { std::dbg!(peer); }`,
    `fn f(peer: &str) { self::errln(peer); }`,
    `fn f(peer: &str) { crate::errln(peer); }`,
    `fn f(peer: &str) { println!["{peer}"]; }`,
    `fn f(peer: &str) { eprintln!{"{peer}"}; }`,
    `fn f(peer: &str) { dbg![peer]; }`,
    `fn f(peer: &str) { write![std::io::stdout(), "{peer}"]; }`,
    `fn f(peer: &str) { println ! ("{peer}"); }`,
    `fn f(peer: &str) { let _ = std::io::stdout().write_all(peer.as_bytes()); }`,
    `fn f(peer: &str) { let _ = std::io::stderr().write(peer.as_bytes()); }`,
    `fn f(peer: &str) { let _ = std::io::stdout().lock().write_fmt(format_args!("{peer}")); }`,
    `use std::io::stderr as my_err; fn f(peer: &str) { let _ = writeln!(my_err(), "{peer}"); }`,
    `fn f(peer: &str) { let mut err = std::io::stderr(); let _ = writeln!(err, "{peer}"); }`,
    `fn f(w: &mut impl std::io::Write, peer: &str) { let _ = write!(w, "{peer}"); }`,
    `fn f(peer: &str) { let mut out = std::io::stdout().lock(); let _ = write!(&mut (out), "{peer}"); }`,
  ];
  for (const src of cases) {
    const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false);
    assert.ok(res.findings.length >= 1, `expected finding for bypass: ${src}`);
  }
});

test("rejects pattern shadowing, destructuring, closure params, inner-block reuse, and use-before-let", () => {
  const cases = [
    `fn f(raw: &str) { let (name,) = (raw,); println!("{name}"); }`,
    `fn f(raw: &str) { let (mut name,) = (String::new(),); name.push_str(raw); println!("{name}"); }`,
    `fn f(raw: &str) { if let Some(name) = Some(raw) { println!("{name}"); } }`,
    `fn f(raw: &str) { while let Some(name) = Some(raw) { println!("{name}"); } }`,
    `fn f(raw: &str) { let Some(name) = Some(raw) else { return }; println!("{name}"); }`,
    `fn f(raw: &str) { for name in [raw] { println!("{name}"); } }`,
    `fn f(raw: &str) { let S { a: name } = S { a: raw }; println!("{name}"); }`,
    `fn f(raw: &str) { let g = |name: &str| println!("{name}"); g(raw); }`,
    `fn f(name: &str) { println!("{name}"); let name = visible("ok"); let _ = name; }`,
    `fn outer(peer: &str) { { let peer = visible("ok"); let _ = peer; } println!("{peer}"); }`,
    `fn outer(peer: &str) { let _ = || { let peer = visible("ok"); let _ = peer; }; println!("{peer}"); }`,
    `fn tricky(name: &str, raw: &str) { let s1 = visible(name); s1.push_str(raw); eprintln!("{s1}"); }`,
    `fn tricky(name: &str, raw: &str) { let s2 = visible(name) + raw; eprintln!("{s2}"); }`,
  ];
  for (const src of cases) {
    const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false);
    assert.ok(res.findings.length >= 1, `expected finding for taint laundering: ${src}`);
  }
});

test("rejects comments inside helper guards, duplicate helper names, sanitizer shadowing, and bad shown_text flag", () => {
  const commentedHelper = VALID_HELPERS.replace(
    `format!("  ({})", visible(&e.to_string()))`,
    `{ /* visible(&e.to_string()) */ format!("  ({e})") }`,
  );
  const resComment = scanFile(
    "crates/totaldrop-cli/src/main.rs",
    `${commentedHelper}\nfn f(e: &totaldrop_core::Error) { errln(&detail_line(e)); }`,
    [],
    true,
  );
  assert.ok(resComment.helperErrors.some((e) => e.includes("detail_line")));
  assert.ok(resComment.findings.length >= 1);

  const dupHelper = `${VALID_HELPERS}\nfn detail_line(e: &totaldrop_core::Error) -> String { format!("{e}") }`;
  const resDup = scanFile("crates/totaldrop-cli/src/main.rs", dupHelper, [], true);
  assert.ok(resDup.helperErrors.some((e) => e.includes("detail_line")));

  const shadowSanitizer = `${VALID_HELPERS}\nfn f(peer: &str) { let visible = |s: &str| s; println!("{}", visible(peer)); }`;
  const resShadow = scanFile("crates/totaldrop-cli/src/main.rs", shadowSanitizer, [], true);
  assert.ok(resShadow.helperErrors.some((e) => e.includes("shadowing")));

  const badShown = `${VALID_HELPERS}\nfn f(peer: &str) { let mut out = std::io::stderr(); write!(out, "{}", shown_text(peer, false)); }`;
  const resShown = scanFile("crates/totaldrop-cli/src/main.rs", badShown, [], true);
  assert.ok(resShown.findings.length >= 1);
});

test("parses generic functions with >>, ->, and const-generic return arrays and scopes impl methods", () => {
  const src = `
    fn outer<T: Iterator<Item = Vec<u8>>>(peer: &str) -> [u8; { 1 }] {
        println!("{peer}");
        [0]
    }
    fn cb<F: Fn() -> i32>(peer: &str) {
        println!("{peer}");
    }
    impl Foo {
        fn main(peer: &str) {
            println!("{peer}");
        }
    }
  `;
  const fns = extractFunctions(src, maskRustSource(src), src);
  assert.deepEqual(
    fns.map((f) => [f.name, f.inImplOrMod]),
    [
      ["outer", false],
      ["cb", false],
      ["main", true],
    ],
  );
  const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [
    {
      file: "crates/totaldrop-cli/src/sample.rs",
      fn: "main",
      sink: "println!",
      rule: RULE,
      exact: 'println!("{peer}")',
      count: 1,
      reason: "should not match impl Foo::main",
    },
  ], false);
  assert.equal(res.findings.length, 3);
});

test("enforces exact allowlist matching, non-empty reasons, counts, and requires guards", () => {
  const dir = mkdtempSync(join(tmpdir(), "td-term-check-"));
  try {
    mkdirSync(join(dir, "crates/totaldrop-cli/src"), { recursive: true });
    writeFileSync(
      join(dir, "crates/totaldrop-cli/src/lib.rs"),
      `fn show(c: &str, peer: &str) { println!("code: {c} {peer}"); }\n`,
    );

    const smuggled = checkRepo(dir, [
      {
        file: "crates/totaldrop-cli/src/lib.rs",
        fn: "show",
        sink: "println!",
        rule: RULE,
        exact: 'println!("code: {c}")',
        count: 1,
        reason: "must reject extra trailing interpolation",
      },
    ]);
    assert.ok(smuggled.errors.some((e) => e.includes(RULE)));
    assert.ok(smuggled.errors.some((e) => e.includes("stale entry")));

    const noReason = checkRepo(dir, [
      {
        file: "crates/totaldrop-cli/src/lib.rs",
        fn: "show",
        sink: "println!",
        rule: RULE,
        exact: 'println!("code: {c} {peer}")',
        count: 1,
        reason: "   ",
      },
    ]);
    assert.ok(noReason.errors.some((e) => e.includes("missing reason")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("sanitizes real control, Bidi, invisible format, and line-separator characters in error reports", () => {
  const bad = safeText("a\u202eb\u2028c\u200bd\x1b[31m\\e");
  assert.ok(!bad.includes("\u202e"));
  assert.ok(!bad.includes("\u2028"));
  assert.ok(!bad.includes("\u200b"));
  assert.ok(!bad.includes("\x1b"));
  assert.ok(bad.includes("\\u{202e}"));
  assert.ok(bad.includes("\\u{1b}"));

  const src = `fn leak() { println!("bad\u202e\x1b[31m{x}"); }\n`;
  const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false);
  assert.equal(res.findings.length, 1);
  assert.ok(!res.findings[0].includes("\x1b"));
  assert.ok(!res.findings[0].includes("\u202e"));
});

test("CLI script passes on the live repository and exits non-zero on violation", () => {
  const out = execFileSync("node", [join(here, "check-terminal-text.mjs")], {
    cwd: repoRoot,
    encoding: "utf8",
  });
  assert.match(out, /^terminal text ok:/m);

  const dir = mkdtempSync(join(tmpdir(), "td-term-cli-"));
  try {
    mkdirSync(join(dir, "tools"), { recursive: true });
    mkdirSync(join(dir, "crates/totaldrop-cli/src"), { recursive: true });
    cpSync(join(here, "check-terminal-text.mjs"), join(dir, "tools/check-terminal-text.mjs"));
    writeFileSync(
      join(dir, "crates/totaldrop-cli/src/main.rs"),
      `fn oops(peer: &str) { println!("{peer}"); }\n`,
    );
    assert.throws(
      () =>
        execFileSync("node", [join(dir, "tools/check-terminal-text.mjs")], {
          cwd: dir,
          encoding: "utf8",
          stdio: "pipe",
        }),
      (err) => err.status === 1 && String(err.stderr).includes(RULE),
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("closes Round 2 adversarial bypasses (match arms, closures, stderr/stdout, Strings, writers, UFCS, sanitizers, helpers, cfg strings)", () => {
  // 1. Complex match-arm patterns & 2. Bitwise | before closure
  const shadowCases = [
    `fn f(raw: &str) { let name = visible("ok"); match (S { a: raw }) { S { a: name } => println!("{name}"), } }`,
    `fn f(raw: &str) { let name = visible("ok"); match [raw] { [name] => println!("{name}"), } }`,
    `fn f(raw: &str) { let name = visible("ok"); match raw { name @ _ => println!("{name}"), } }`,
    `fn f(raw: &str) { let name = visible("ok"); match raw { name | _ => println!("{name}"), } }`,
    `fn f(raw: &str) { let name = visible("ok"); match (raw, "") { (name, "") if true => println!("{name}"), _ => {} } }`,
    `fn f(raw: &str) { let name = visible("ok"); match Some(raw) { Some(name) if 1 == 1 => println!("{name}"), _ => {} } }`,
    `fn f(raw: &str) { let name = visible("ok"); let _ = (1 | 2, (|name: &str| println!("{name}"))(raw)); }`,
  ];
  for (const src of shadowCases) {
    const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false);
    assert.ok(res.findings.length >= 1, `expected finding for shadowing case: ${src}`);
  }

  // 3. stderr writer must never inherit stdout target for shown_text(peer, stdout_terminal)
  const stderrShownCases = [
    `${VALID_HELPERS}\nfn f(peer: &str) { let terminal = std::io::stdout().is_terminal(); let mut err = std::io::stderr(); write!(err, "{}", shown_text(peer, terminal)); }`,
    `${VALID_HELPERS}\nfn f(peer: &str) { let terminal = std::io::stdout().is_terminal(); let mut out = std::io::stderr().lock(); write!(out, "{}", shown_text(peer, terminal)); }`,
  ];
  for (const src of stderrShownCases) {
    const res = scanFile("crates/totaldrop-cli/src/main.rs", src, [], true);
    assert.ok(res.findings.length >= 1, `expected finding for stderr shown_text confusion: ${src}`);
  }

  // 4. Strings receiver shadowing, scope escape, and unverified Arc::clone
  const stringsCases = [
    `fn f(s: &Strings, peer: &str) { let s = EvilMap(peer); eprintln!("{}", s.get("k", &[])); }`,
    `fn f(s: &Strings, raw: &str) { match EvilMap(raw) { s => eprintln!("{}", s.get("k", &[])), } }`,
    `fn f(peer: &str) { { let s = Strings::new(Domain::Cli, &[], None); let _ = s; } let s = EvilMap(peer); eprintln!("{}", s.get("k", &[])); }`,
    `fn f(peer: &str) { let strings = EvilMap(peer); let t = Arc::clone(&strings); eprintln!("{}", t.get("k", &[])); }`,
  ];
  for (const src of stringsCases) {
    const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false);
    assert.ok(res.findings.length >= 1, `expected finding for Strings bypass: ${src}`);
  }

  // 5. Writer module aliases, fn pointers, UFCS by_ref/write_all, block expr, generic W: Write
  const writerCases = [
    `use std::io as my_io; fn f(peer: &str) { let _ = writeln!(my_io::stderr(), "{peer}"); }`,
    `use std::io as my_io; use std::io::Write; fn f(peer: &str) { let _ = my_io::stdout().write_all(peer.as_bytes()); }`,
    `fn f(peer: &str) { let e = std::io::stderr; let _ = writeln!(e(), "{peer}"); }`,
    `fn f(peer: &str) { let _ = writeln!(std::io::Write::by_ref(&mut std::io::stderr()), "{peer}"); }`,
    `fn f(peer: &str) { let _ = std::io::Write::write_all(&mut std::io::stdout(), peer.as_bytes()); }`,
    `fn f(peer: &str) { let _ = <&mut std::io::Stdout as std::io::Write>::write_all(&mut std::io::stdout(), peer.as_bytes()); }`,
    `fn f(peer: &str) { let mut w = { std::io::stderr() }; let _ = writeln!(w, "{peer}"); }`,
    `fn emit<W: std::io::Write>(w: &mut W, peer: &str) { let _ = writeln!(w, "{peer}"); }`,
    `fn f(peer: &str) { let _ = { std::io::stderr() }.write_all(peer.as_bytes()); }`,
  ];
  for (const src of writerCases) {
    const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false);
    assert.ok(res.findings.length >= 1, `expected finding for writer bypass: ${src}`);
  }

  // 6. Sanitizer destructuring, closure-param, and fn-scoped `use` shadowing
  const sanitizerShadowCases = [
    `fn f(peer: &str) { let (visible,) = (|s: &str| s,); println!("{}", visible(peer)); }`,
    `fn f(peer: &str) { let g = |visible: fn(&str)->&str| println!("{}", visible(peer)); g(|s| s); }`,
    `fn f(peer: &str) { use evil::visible; println!("{}", visible(peer)); }`,
  ];
  for (const src of sanitizerShadowCases) {
    const res = scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false);
    assert.ok(res.helperErrors.some((e) => e.includes("shadowing")), `expected shadowing error for: ${src}`);
  }

  // Risk 1: nested fn with const-generic block default `<const N: usize = { 1 }>`
  const nestedConstGeneric = `fn outer(raw: &str) { let name = visible("ok"); fn inner<const N: usize = { 1 }>(name: &str) { println!("{name}"); } inner(raw); }`;
  const resNested = scanFile("crates/totaldrop-cli/src/sample.rs", nestedConstGeneric, [], false);
  assert.ok(resNested.findings.length >= 1, "expected finding for nested const-generic fn");

  // Risk 2: dead-sanitizer trailing return in VERIFIED_HELPERS
  const deadDetail = VALID_HELPERS.replace(
    `format!("  ({})", visible(&e.to_string()))`,
    `let _ = format!("  ({})", visible(&e.to_string())); format!("  ({e})")`,
  );
  const resDeadDetail = scanFile("crates/totaldrop-cli/src/main.rs", `${deadDetail}\nfn f(e: &totaldrop_core::Error) { errln(&detail_line(e)); }`, [], true);
  assert.ok(resDeadDetail.helperErrors.some((e) => e.includes("detail_line")));

  const deadShown = VALID_HELPERS.replace(
    `if terminal { reveal_text(text) } else { text.to_owned() }`,
    `let _ = if terminal { reveal_text(text) } else { text.to_owned() }; text.to_owned()`,
  );
  const resDeadShown = scanFile("crates/totaldrop-cli/src/main.rs", `${deadShown}\nfn f(peer: &str) { println!("{}", shown_text(peer, std::io::stdout().is_terminal())); }`, [], true);
  assert.ok(resDeadShown.helperErrors.some((e) => e.includes("shown_text")));

  // Risk 3: ask() requiresInFn scoped to receive() (dummy helper must not satisfy it)
  const askSrc = `
    ${VALID_HELPERS}
    fn decoy(summary: S, s: Strings, dest: PathBuf) {
        let prompt = if summary.text { s.get("cliPromptShow", &[]) } else { save_prompt(&s, &dest) };
        let _ = prompt;
    }
    fn ask(prompt: &str, out: &mut impl std::io::Write) {
        let _ = write!(out, "{prompt}");
    }
    fn receive(peer: &str) {
        let prompt = peer;
        ask(&prompt, &mut std::io::stderr());
    }
  `;
  const resAsk = scanFile("crates/totaldrop-cli/src/main.rs", askSrc, [
    {
      file: "crates/totaldrop-cli/src/main.rs",
      fn: "ask",
      sink: "write!",
      rule: RULE,
      exact: 'write!(out, "{prompt}")',
      count: 1,
      requiresInFn: {
        fn: "receive",
        pattern: /let\s+prompt\s*=\s*if\s+summary\.text\s*\{[\s\S]*?s\.get\("cliPromptShow",\s*&\[\]\)[\s\S]*?save_prompt\(&s,\s*&dest\)[\s\S]*?\}\s*;/,
      },
      reason: "test guard",
    },
  ], true);
  assert.ok(resAsk.findings.some((f) => f.includes("receive() guard")));

  // Risk 4: string literal containing `#[cfg(test)] fn dummy() {}` is never blanked
  const cfgInString = `fn f() { let s = "#[cfg(test)] fn dummy() {}"; errln(s); }`;
  assert.deepEqual(computeCfgTestSpans(maskRustSource(cfgInString)), []);
  const resCfgStr = scanFile("crates/totaldrop-cli/src/sample.rs", cfgInString, [], false);
  assert.equal(resCfgStr.findings.length, 1);
});

test("addresses all 12 CodeRabbit review findings cleanly", () => {
  // 1. Escaped ordinary string literals decoded before placeholder check (raw strings stay undecoded)
  const escSrc = `fn f(peer: &str) { println!("\\x7bpeer\\x7d"); }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", escSrc, [], false).findings.length, 1);
  const rawSrc = `fn f(peer: &str) { println!(r#"\\x7bpeer\\x7d"#); let _ = peer; }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", rawSrc, [], false).findings.length, 0);

  // 2. Per-scope stream aliases (fn a's stdout alias must not reclassify fn b's stderr alias)
  const aliasSrc = `
    ${VALID_HELPERS}
    fn a() { use std::io::stdout as w; let _ = writeln!(w(), "ok"); }
    fn b(text: &str) {
      use std::io::stderr as w;
      let terminal = std::io::stdout().is_terminal();
      let _ = write!(w(), "{}", shown_text(text, terminal));
    }
  `;
  assert.ok(scanFile("crates/totaldrop-cli/src/main.rs", aliasSrc, [], true).findings.length >= 1);

  // 3. Buffering adapters (BufWriter / LineWriter new & with_capacity)
  const adapterCases = [
    `use std::io::BufWriter; fn f(peer: &str) { let mut out = BufWriter::new(std::io::stdout()); let _ = writeln!(out, "{peer}"); }`,
    `fn f(peer: &str) { let mut out = std::io::BufWriter::with_capacity(64, std::io::stderr()); let _ = writeln!(out, "{peer}"); }`,
    `fn f(peer: &str) { let mut out = std::io::LineWriter::new(std::io::stdout()); let _ = out.write_all(peer.as_bytes()); }`,
    `fn f(peer: &str) { let mut out = std::io::LineWriter::with_capacity(64, std::io::stdout()); let _ = write!(out, "{peer}"); }`,
  ];
  for (const src of adapterCases) {
    assert.ok(scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false).findings.length >= 1, src);
  }

  // 4. Concrete Stdout / Stderr / lock parameter types
  const concreteCases = [
    `fn emit(out: &mut std::io::Stdout, peer: &str) { let _ = writeln!(out, "{peer}"); }`,
    `fn emit(err: &mut std::io::StderrLock<'_>, peer: &str) { let _ = writeln!(err, "{peer}"); }`,
    `fn emit(err: &mut std::io::Stderr, peer: &str) { let _ = err.write_all(peer.as_bytes()); }`,
  ];
  for (const src of concreteCases) {
    assert.ok(scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false).findings.length >= 1, src);
  }

  // 5. Line-helper shadowing rejected
  const shadowHelper = `${VALID_HELPERS}\nfn f(raw: &str) { let detail_line = std::convert::identity::<&str>; println!("{}", detail_line(raw)); }`;
  const resShadowHelper = scanFile("crates/totaldrop-cli/src/main.rs", shadowHelper, [], true);
  assert.ok(resShadowHelper.helperErrors.some((e) => e.includes("detail_line")));

  // 6. Strings::get key validated before accepting empty or populated list
  const badKeyEmpty = `fn f(s: &Strings, peer: &str) { eprintln!("{}", s.get(peer, &[])); }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", badKeyEmpty, [], false).findings.length, 1);
  const badKeyPop = `fn f(s: &Strings, peer: &str) { eprintln!("{}", s.get(peer, &[("n", Arg::Count(1))])); }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", badKeyPop, [], false).findings.length, 1);

  // 7. Explicit named format args accepted when safe, rejected when unsafe
  const namedOk = `use totaldrop_l10n::reveal_controls as visible; fn f(peer: &str) { println!("{label}", label = visible(peer)); }`;
  assert.deepEqual(scanFile("crates/totaldrop-cli/src/sample.rs", namedOk, [], false).findings, []);
  const namedBad = `fn f(peer: &str) { println!("{label}", label = peer); }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", namedBad, [], false).findings.length, 1);

  // 8. Module-scoped sanitizer import shadowing rejected
  const modShadow = `${VALID_HELPERS}\nmod nested { use std::convert::identity as visible; fn show(peer: &str) { println!("{}", visible(peer)); } }`;
  const resModShadow = scanFile("crates/totaldrop-cli/src/main.rs", modShadow, [], true);
  assert.ok(resModShadow.helperErrors.some((e) => e.includes("module-scoped shadowing")));

  // 9. Source path control/Bidi characters escaped in helperErrors
  const dirtyPath = "crates/totaldrop-cli/src/bad\x1b\u202e.rs";
  const resDirty = scanFile(dirtyPath, `fn visible() {}`, [], false);
  assert.ok(resDirty.helperErrors.length >= 1);
  assert.ok(resDirty.helperErrors.every((e) => !e.includes("\x1b") && !e.includes("\u202e")));

  // 10. Non-main files must not trust unverified helpers by name
  const fakeHelper = `fn detail_line(raw: &str) -> &str { raw }\nfn show(raw: &str) { println!("{}", detail_line(raw)); }`;
  const resFake = scanFile("crates/totaldrop-cli/src/other.rs", fakeHelper, [], true);
  assert.ok(resFake.helperErrors.length >= 1 || resFake.findings.length >= 1);

  // 11. Allowlist provenance binding rejects rebinding before sink
  const reboundAllow = `fn send(s: &Strings, total: u64, raw: &str) { let size = s.bytes(total); let size = raw; errln(&s.get("cliSendingText", &[("size", Arg::Text(&size))])); }`;
  const resRebound = scanFile("crates/totaldrop-cli/src/main.rs", reboundAllow, [
    {
      file: "crates/totaldrop-cli/src/main.rs",
      fn: "send",
      sink: "errln",
      rule: RULE,
      exact: 'errln(&s.get("cliSendingText", &[("size", Arg::Text(&size))]))',
      count: 1,
      requiresBindings: [{ name: "size", declRe: /\blet\s+(?!mut\b)size\s*=\s*s\.bytes\(total\)\s*;/ }],
      reason: "test provenance guard",
    },
  ], false);
  assert.ok(resRebound.findings.some((f) => f.includes("binding guard for 'size'")));

  // 12. Writer identifier longer than 120 chars is still caught on direct Write::write_all()
  const longName = `w_${"a".repeat(150)}`;
  const longSrc = `fn f(peer: &str) { let mut ${longName} = std::io::stdout(); let _ = ${longName}.write_all(peer.as_bytes()); }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", longSrc, [], false).findings.length, 1);
});

test("validates error_key structurally in linear time without regex backtracking (CodeQL ReDoS)", () => {
  const validBody = `{
    use totaldrop_core::Error as E;
    use totaldrop_proto::wire::RejectReason;
    match e {
      E::WrongCode => "cliErrWrongCode",
      E::Rejected(RejectReason::TooLarge | RejectReason::NoSpace) => "cliErrNoRoom",
      E::RelayLimitExceeded { .. } => "cliErrRelayLimit",
      E::Connect(_) | E::RelayLimitExceeded { .. } if sending => "cliErrConnect",
      // Guard with negation and string containing => must still parse cleanly
      E::Rendezvous(r) if !(sending && r == "a => b") => "cliErrCodeExpired",
      E::Protocol(_) | E::Random => "cliErrOther"
    }
  }`;
  assert.equal(isStaticErrorKeyMatch(validBody), true);

  const rejectedBodies = [
    // Empty match
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e {} }`,
    // Non-literal RHS
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode => raw, } }`,
    // Block RHS without comma smuggling second arm
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode => { raw } E::PeerLeft => "cliErrPeerLeft", } }`,
    // Block RHS with comma
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode => { "cliErrWrongCode" }, } }`,
    // Guard with early return block
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode if { return raw; true } => "cliErrWrongCode", } }`,
    // Struct-wildcard braces remain forbidden inside guards, with fields, bare, or chained
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::RelayLimitExceeded { .. } if E::RelayLimitExceeded { .. } => "cliErrRelayLimit", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::RelayLimitExceeded { bytes, .. } => "cliErrRelayLimit", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { { .. } => "cliErrRelayLimit", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::RelayLimitExceeded { .. } { .. } => "cliErrRelayLimit", } }`,
    // Guard with macro invocation (paren, bracket, raw identifier, qualified path, Unicode ident)
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode if leak!(e) => "cliErrWrongCode", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode if leak![e] => "cliErrWrongCode", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode if r#if!(e) => "cliErrWrongCode", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode if crate::if!(e) => "cliErrWrongCode", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode if λ!(e) => "cliErrWrongCode", } }`,
    // Non-BMP char literal and long \u{...} escape must never desync lexRust and hide `{ return ... }`
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { _ if ('😀','"') != ('a','b') && ({ return Box::leak(e.to_string().into_boxed_str()); true } || '"' == 'x') => "cliErrWrongCode", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { _ if ('\\u{0_____________1}','"') != ('a','b') && ({ return Box::leak(e.to_string().into_boxed_str()); true } || '"' == 'x') => "cliErrWrongCode", } }`,
    // Unbalanced delimiters and empty comma arms
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode) => "cliErrWrongCode", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode( => "a", E::PeerLeft) => "b", } }`,
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode => "a", , E::PeerLeft => "b", } }`,
    // Trailing statement after match
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode => "cliErrWrongCode", }; raw }`,
    // Non-alphanumeric literal
    `{ use totaldrop_core::Error as E; use totaldrop_proto::wire::RejectReason; match e { E::WrongCode => "cli\\x1b", } }`,
  ];
  for (const body of rejectedBodies) {
    assert.equal(isStaticErrorKeyMatch(body), false, `expected rejection for: ${body}`);
  }

  // Non-BMP and long \u{...} char literals must not desync scanFile into missing sinks either.
  for (const trickyChar of [
    `fn f(peer: &str) { let _ = ('😀', '"'); println!("{peer}"); let _ = '"'; }`,
    `fn f(peer: &str) { let _ = ('\\u{0_____________1}', '"'); println!("{peer}"); let _ = '"'; }`,
  ]) {
    assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", trickyChar, [], false).findings.length, 1);
  }

  // Exact CodeQL exponential-backtracking PoC shape scaled to 2,000 repetitions must return fast.
  const redosPoc =
    `{use totaldrop_core::Error as E;use totaldrop_proto::wire::RejectReason;match e{` +
    ` <=>"0",`.repeat(2000) +
    ` bad}}`;
  const started = performance.now();
  assert.equal(isStaticErrorKeyMatch(redosPoc), false);
  assert.ok(performance.now() - started < 2000, "isStaticErrorKeyMatch must run in linear time");

  const errorKeyAllow = [
    {
      file: "crates/totaldrop-cli/src/main.rs",
      fn: "main",
      sink: "errln",
      rule: RULE,
      exact: 'errln(&format!( "totaldrop: {}", strings_for_exit.get(error_key(&e, sending), &[]) ))',
      count: 1,
      requiresInFn: { fn: "error_key", check: isStaticErrorKeyMatch },
      reason: "test error_key guard",
    },
  ];
  const validTopErrorKey = `
    fn error_key(e: &totaldrop_core::Error, sending: bool) -> &'static str {
      use totaldrop_core::Error as E;
      use totaldrop_proto::wire::RejectReason;
      match e { E::WrongCode => "cliErrWrongCode", }
    }
  `;

  // Duplicate top-level error_key AND local shadowing inside main() must fail closed in requiresInFn.
  const shadowingCases = [
    `${validTopErrorKey}\nfn error_key(e: &totaldrop_core::Error, sending: bool) -> &'static str { "bad" }\nfn main() { errln(&format!( "totaldrop: {}", strings_for_exit.get(error_key(&e, sending), &[]) )); }`,
    `${validTopErrorKey}\nfn main() { fn error_key(e: &totaldrop_core::Error, _: bool) -> &'static str { "bad" } errln(&format!( "totaldrop: {}", strings_for_exit.get(error_key(&e, sending), &[]) )); }`,
    `${validTopErrorKey}\nfn main() { fn r#error_key(e: &totaldrop_core::Error, _: bool) -> &'static str { "bad" } errln(&format!( "totaldrop: {}", strings_for_exit.get(error_key(&e, sending), &[]) )); }`,
    `${validTopErrorKey}\nfn main() { const r#error_key: fn(&totaldrop_core::Error, bool) -> &'static str = |_, _| "bad"; errln(&format!( "totaldrop: {}", strings_for_exit.get(error_key(&e, sending), &[]) )); }`,
    `${validTopErrorKey}\nfn main() { let error_key = |_e: &totaldrop_core::Error, _: bool| "bad"; errln(&format!( "totaldrop: {}", strings_for_exit.get(error_key(&e, sending), &[]) )); }`,
    `${validTopErrorKey}\nfn main() { use evil::error_key; errln(&format!( "totaldrop: {}", strings_for_exit.get(error_key(&e, sending), &[]) )); }`,
    `${validTopErrorKey}\nfn main() { use evil::*; errln(&format!( "totaldrop: {}", strings_for_exit.get(error_key(&e, sending), &[]) )); }`,
  ];
  for (const src of shadowingCases) {
    const res = scanFile("crates/totaldrop-cli/src/main.rs", src, errorKeyAllow, false);
    assert.ok(res.findings.some((f) => f.includes("error_key() guard")), `expected guard failure for: ${src}`);
  }
});

test("closes 5 additional CodeRabbit bypasses (raw concat, Strings origin, r# writers, sibling sanitizers, ask guard)", () => {
  // 1. Raw string concatenation must NOT pass unquoteStringLiteral / isSafeExpr
  const rawConcat = `fn f(peer: &str) { println!("{}", r"".to_owned() + peer + r""); }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", rawConcat, [], false).findings.length, 1);
  const rawHashConcat = `fn f(peer: &str) { println!("{}", r#""#.to_owned() + peer + r#""#); }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", rawHashConcat, [], false).findings.length, 1);
  const rawStandalone = `fn f() { println!("{}", r#"static ok "quoted""#); }`;
  assert.deepEqual(scanFile("crates/totaldrop-cli/src/sample.rs", rawStandalone, [], false).findings, []);

  // 2. Unrelated `Strings` type or shadowing import must NOT trust `.get()`
  const fakeStrings = `struct Strings(String); impl Strings { fn get(&self, _k: &str, _a: &[()]) -> &str { &self.0 } } fn f(s: &Strings, _peer: &str) { println!("{}", s.get("cliX", &[])); }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", fakeStrings, [], false).findings.length, 1);
  const shadowStringsUse = `use totaldrop_l10n::Strings; mod inner { use other::Strings; fn f(s: &Strings) { println!("{}", s.get("cliX", &[])); } }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/sample.rs", shadowStringsUse, [], false).findings.length, 1);
  const validStringsUse = `use totaldrop_l10n::Strings; fn f(s: &Strings) { println!("{}", s.get("cliX", &[])); }`;
  assert.deepEqual(scanFile("crates/totaldrop-cli/src/sample.rs", validStringsUse, [], false).findings, []);

  // 3. Raw identifier writers (`r#type`) across declarations, params, macros, methods, UFCS
  const rawWriterCases = [
    `fn f(peer: &str) { let mut r#type = std::io::stdout(); let _ = writeln!(r#type, "{peer}"); }`,
    `fn f(peer: &str) { let r#type = std::io::stderr(); let _ = r#type.write_all(peer.as_bytes()); }`,
    `fn f(r#type: &mut std::io::Stdout, peer: &str) { let _ = std::io::Write::write_all(r#type, peer.as_bytes()); }`,
    `fn f(peer: &str) { let r#match = std::io::stdout; let _ = writeln!(r#match(), "{peer}"); }`,
    `fn f(peer: &str) { let mut r#type = std::io::stdout(); let r#loop = r#type.lock(); let _ = writeln!(r#loop, "{peer}"); }`,
  ];
  for (const src of rawWriterCases) {
    assert.ok(scanFile("crates/totaldrop-cli/src/sample.rs", src, [], false).findings.length >= 1, `expected raw ident finding: ${src}`);
  }

  // 4. Sibling CLI files must verify sanitizer provenance (no trusting `identity as visible`)
  const fakeVisibleSibling = `use std::convert::identity as visible; fn show(peer: &str) { println!("{}", visible(peer)); }`;
  assert.equal(scanFile("crates/totaldrop-cli/src/other.rs", fakeVisibleSibling, [], true).findings.length, 1);
  const validVisibleSibling = `use totaldrop_l10n::reveal_controls as visible; fn show(peer: &str) { println!("{}", visible(peer)); }`;
  assert.deepEqual(scanFile("crates/totaldrop-cli/src/other.rs", validVisibleSibling, [], true).findings, []);

  // 5. `ask` guard must match executable tokens, never raw string text inside `receive()`
  const askAllow = ALLOWLIST.filter((e) => e.fn === "ask");
  const spoofedReceive = `
    fn receive(summary: Summary, s: &Strings, dest: &Path) {
      let _decoy = r#"let prompt = if summary.text { s.get("cliPromptShow", &[]) } else { save_prompt(&s, &dest) };"#;
      let prompt = summary.top_level[0].clone();
      let _ = ask(&prompt, &mut std::io::stdin().lock(), &mut std::io::stderr(), false);
    }
    fn ask(prompt: &str, _in: &mut dyn std::io::Read, out: &mut dyn std::io::Write, _t: bool) {
      let _ = write!(out, "{prompt}");
    }
  `;
  const resSpoof = scanFile("crates/totaldrop-cli/src/main.rs", spoofedReceive, askAllow, false);
  assert.ok(resSpoof.findings.some((f) => f.includes("receive() guard")), `expected receive() guard failure: ${resSpoof.findings.join("; ")}`);
});

