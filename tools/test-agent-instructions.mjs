// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test tools/test-agent-instructions.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  checkFiles,
  findHiddenUnicode,
  isAgentInstructionFile,
  trackedFiles,
} from "./check-agent-instructions.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..");

test("matches agent instruction and governance files only", () => {
  for (const ok of [
    "CLAUDE.md",
    "CLAUDE.local.md",
    "AGENTS.md",
    "GEMINI.md",
    "sub/CLAUDE.md",
    ".agents/skills/sec/SKILL.md",
    "sub/.agents/rules.md",
    ".claude/skills/foo/SKILL.md",
    ".claude/settings.json",
    "CODEOWNERS",
    "docs/CODEOWNERS",
    "docs\\CODEOWNERS",
    ".github/copilot-instructions.md",
    ".github/CODEOWNERS",
    ".github/instructions/rust.instructions.md",
    ".github/prompts/review.prompt.md",
    ".cursor/rules/sec.mdc",
    ".cursorrules",
    ".clinerules",
    ".roomodes",
    ".mcp.json",
    ".windsurf/rules/sec.md",
    ".roo/rules/sec.md",
    ".gemini/styleguide.md",
  ]) {
    assert.equal(isAgentInstructionFile(ok), true, ok);
  }
  for (const skip of [
    "README.md",
    "docs/ARCHITECTURE.md",
    "sub/CODEOWNERS",
    "docs/sub/CODEOWNERS",
    "docs/CODEOWNERS.md",
    ".agents.md",
    "foo/.agents_backup/rule.md",
    "crates/totaldrop-core/src/lib.rs",
    "site/tools/test-team.mjs",
    "l10n/ar/messages.ftl",
  ]) {
    assert.equal(isAgentInstructionFile(skip), false, skip);
  }
});

test("flags BiDi overrides, zero-width chars, mid-file BOM, Tags, and Plane-14 variation selectors", () => {
  const rlo = findHiddenUnicode("normal\nkeep \u202Ehidden\n");
  assert.deepEqual(rlo, [{ line: 2, col: 6, codePoint: "U+202E", category: "bidi override" }]);

  const zwsp = findHiddenUnicode("a\u200Bb");
  assert.deepEqual(zwsp, [{ line: 1, col: 2, codePoint: "U+200B", category: "zero-width or directional mark" }]);

  const isolate = findHiddenUnicode("x\u2066y");
  assert.deepEqual(isolate, [{ line: 1, col: 2, codePoint: "U+2066", category: "invisible format or bidi isolate" }]);

  const tag = findHiddenUnicode("ok\u{E0041}end");
  assert.deepEqual(tag, [{ line: 1, col: 3, codePoint: "U+E0041", category: "unicode tag character" }]);

  const vsSupp = findHiddenUnicode("ok\u{E0100}end");
  assert.deepEqual(vsSupp, [{ line: 1, col: 3, codePoint: "U+E0100", category: "variation selector supplement" }]);

  const midBom = findHiddenUnicode("start\uFEFFmid");
  assert.deepEqual(midBom, [{ line: 1, col: 6, codePoint: "U+FEFF", category: "mid-file BOM / zero-width no-break space" }]);

  const softHyphen = findHiddenUnicode("soft\u00ADhyphen");
  assert.deepEqual(softHyphen, [{ line: 1, col: 5, codePoint: "U+00AD", category: "soft hyphen" }]);
});

test("allows normal UTF-8 prose, leading UTF-8 BOM, and standard emoji variation selectors", () => {
  assert.deepEqual(findHiddenUnicode("\uFEFF# Rules\n\nTurkish: çğışöü — note \u26A0\uFE0F\n"), []);
});

test("checkFiles fails closed when zero files match and reports poisoned files", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "agent-check-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));

  const empty = checkFiles(dir, ["README.md"]);
  assert.equal(empty.matched.length, 0);
  assert.equal(empty.errors.length, 1);

  mkdirSync(join(dir, ".claude", "skills", "demo"), { recursive: true });
  writeFileSync(join(dir, "CLAUDE.md"), "# Clean rules\n");
  writeFileSync(join(dir, ".claude", "skills", "demo", "SKILL.md"), "Line 1\nHidden\u{E0061}rule\n");

  const res = checkFiles(dir, ["CLAUDE.md", ".claude/skills/demo/SKILL.md", "README.md"]);
  assert.deepEqual(res.matched, [".claude/skills/demo/SKILL.md", "CLAUDE.md"]);
  assert.deepEqual(res.errors, [
    ".claude/skills/demo/SKILL.md:2:7: U+E0061 (unicode tag character)",
  ]);

  mkdirSync(join(dir, ".agents", "skills", "demo"), { recursive: true });
  mkdirSync(join(dir, "docs"), { recursive: true });
  writeFileSync(join(dir, ".agents", "skills", "demo", "SKILL.md"), "rule\u200B\n");
  writeFileSync(join(dir, "CODEOWNERS"), "* @ozdil\u202E\n");
  writeFileSync(join(dir, "docs", "CODEOWNERS"), "* @sadikkuzu\u2066\n");

  const extended = checkFiles(dir, [
    ".agents/skills/demo/SKILL.md",
    "CODEOWNERS",
    "docs/CODEOWNERS",
    "sub/CODEOWNERS",
  ]);
  assert.deepEqual(extended.matched, [
    ".agents/skills/demo/SKILL.md",
    "CODEOWNERS",
    "docs/CODEOWNERS",
  ]);
  assert.deepEqual(extended.errors, [
    ".agents/skills/demo/SKILL.md:1:5: U+200B (zero-width or directional mark)",
    "CODEOWNERS:1:9: U+202E (bidi override)",
    "docs/CODEOWNERS:1:13: U+2066 (invisible format or bidi isolate)",
  ]);
});

test("the repository's own tracked agent instruction files are clean", () => {
  const res = checkFiles(root, trackedFiles(root));
  assert.ok(res.matched.length >= 1, "expected tracked agent instruction files");
  assert.deepEqual(res.errors, []);
});
