#!/usr/bin/env node
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Reject hidden, zero-width, bidirectional-control, and Unicode Tag characters
// in AI coding-agent instruction and governance files (Rules File Backdoor /
// Trojan Source defence, #680).
//
//   node tools/check-agent-instructions.mjs

import { execFileSync } from "node:child_process";
import { readFileSync, realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { checkConflictMarkers } from "./check-conflict-markers.mjs";

const AGENT_FILE_PATTERNS = [
  /(^|\/)(CLAUDE(\.local)?\.md|AGENTS\.md|GEMINI\.md|\.cursorrules|\.clinerules|\.roomodes|\.mcp\.json)$/i,
  /(^|\/)(\.agents|\.claude|\.cursor|\.windsurf\/rules|\.roo\/rules|\.gemini)\//i,
  /^((\.github|docs)\/)?CODEOWNERS$/i,
  /^\.github\/(copilot-instructions\.md|(instructions|prompts)\/)/i,
];

/** Whether a repo-relative path is an agent instruction or governance file. */
export function isAgentInstructionFile(relPath) {
  const normalized = relPath.replaceAll("\\", "/");
  return AGENT_FILE_PATTERNS.some((re) => re.test(normalized));
}

/**
 * Returns a human-readable category if `cp` is a forbidden hidden/BiDi/Tag
 * Unicode code point, or `null` if allowed.
 *
 * A leading UTF-8 BOM (`U+FEFF` at `index === 0`) is permitted; any mid-file
 * `U+FEFF` is flagged. Standard Emoji Variation Selectors (`U+FE00..U+FE0F`)
 * are permitted; Plane-14 Variation Selectors Supplement (`U+E0100..U+E01EF`)
 * are flagged.
 */
export function forbiddenCodePointCategory(cp, index = 1) {
  if (cp === 0x00ad) return "soft hyphen";
  if (cp === 0x034f) return "combining grapheme joiner";
  if (cp === 0x061c) return "arabic letter mark";
  if (cp === 0x180e) return "mongolian vowel separator";
  if (cp >= 0x200b && cp <= 0x200f) return "zero-width or directional mark";
  if (cp >= 0x202a && cp <= 0x202e) return "bidi override";
  if (cp >= 0x2060 && cp <= 0x206f) return "invisible format or bidi isolate";
  if (cp === 0xfeff && index > 0) return "mid-file BOM / zero-width no-break space";
  if (cp >= 0xe0000 && cp <= 0xe007f) return "unicode tag character";
  if (cp >= 0xe0100 && cp <= 0xe01ef) return "variation selector supplement";
  return null;
}

/** Finds every forbidden invisible/BiDi/Tag character in `text`. */
export function findHiddenUnicode(text) {
  const findings = [];
  let line = 1;
  let col = 0;
  let index = 0;
  for (const ch of text) {
    if (ch === "\n") {
      line += 1;
      col = 0;
      index += 1;
      continue;
    }
    col += 1;
    const cp = ch.codePointAt(0);
    const category = forbiddenCodePointCategory(cp, index);
    if (category !== null) {
      findings.push({
        line,
        col,
        codePoint: `U+${cp.toString(16).toUpperCase().padStart(4, "0")}`,
        category,
      });
    }
    index += 1;
  }
  return findings;
}

/** Lists tracked files in the Git repository at `root`. */
export function trackedFiles(root) {
  const raw = execFileSync("git", ["-c", "core.quotePath=false", "ls-files", "-z"], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 << 20,
  });
  return raw.split("\0").filter(Boolean);
}

/** Checks every matching agent instruction file under `root`. */
export function checkFiles(root, files) {
  const matched = files.filter(isAgentInstructionFile).sort();
  const errors = [];
  if (matched.length === 0) {
    errors.push("no agent instruction files matched; check file patterns");
    return { matched, errors };
  }
  for (const rel of matched) {
    const text = readFileSync(join(root, rel), "utf8");
    for (const hit of findHiddenUnicode(text)) {
      errors.push(`${rel}:${hit.line}:${hit.col}: ${hit.codePoint} (${hit.category})`);
    }
  }
  return { matched, errors };
}

function main() {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const files = trackedFiles(root);
  const { matched, errors } = checkFiles(root, files);
  const conflicts = checkConflictMarkers(root, files);
  if (errors.length > 0) {
    console.error("Hidden or bidirectional Unicode found in agent instruction files (#680):");
    for (const e of errors) console.error(`  ${e}`);
  }
  if (conflicts.errors.length > 0) {
    console.error("Git merge conflict markers found in tracked files (#969):");
    for (const e of conflicts.errors) console.error(`  ${e}`);
  }
  if (errors.length > 0 || conflicts.errors.length > 0) {
    process.exit(1);
  }
  console.log(
    `agent instructions ok: ${matched.length} files checked; conflict markers ok: ${conflicts.scanned} text files checked`,
  );
}

if (process.argv[1] && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) {
  main();
}
