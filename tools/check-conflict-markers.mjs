#!/usr/bin/env node
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Reject committed Git merge conflict markers in tracked text files (#969).
// Flags:
//   - lines starting with `<<<<<<<` (optionally followed by space/tab + label),
//   - diff3 base lines starting with `|||||||` (optionally followed by space/tab + label),
//   - lines starting with `>>>>>>>` (optionally followed by space/tab + label),
//   - `=======` separator lines that appear inside an open `<<<<<<<` block.
// Standalone `=======` lines (such as TLA+ module footers, Markdown setext
// headings, or license banners) are intentionally allowed.
//
//   node tools/check-conflict-markers.mjs

import { execFileSync } from "node:child_process";
import { closeSync, existsSync, lstatSync, openSync, readFileSync, readSync, realpathSync } from "node:fs";
import { dirname, isAbsolute, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const OPEN_RE = /^<{7}(?:[ \t].*)?$/;
const DIFF3_RE = /^\|{7}(?:[ \t].*)?$/;
const SEP_RE = /^={7}[ \t]*$/;
const CLOSE_RE = /^>{7}(?:[ \t].*)?$/;
const BINARY_PEEK_BYTES = 8192;
const MAX_TEXT_FILE_BYTES = 16 * 1024 * 1024;

/** Decodes a UTF-8 or BOM-marked UTF-16LE/BE buffer, returning null for binary files. */
export function decodeTextBuffer(buf) {
  if (buf.length >= 2 && buf[0] === 0xff && buf[1] === 0xfe) {
    // UTF-16LE (note: check it is not UTF-32LE 0xFF 0xFE 0x00 0x00)
    if (buf.length >= 4 && buf[2] === 0x00 && buf[3] === 0x00) {
      return null;
    }
    return new TextDecoder("utf-16le").decode(buf.subarray(2));
  }
  if (buf.length >= 2 && buf[0] === 0xfe && buf[1] === 0xff) {
    return new TextDecoder("utf-16be").decode(buf.subarray(2));
  }
  const peek = buf.subarray(0, BINARY_PEEK_BYTES);
  if (peek.includes(0)) {
    return null;
  }
  const text = buf.toString("utf8");
  return text.startsWith("\uFEFF") ? text.slice(1) : text;
}

/** Finds Git merge conflict markers in UTF-8 text content. */
export function findConflictMarkers(text) {
  const findings = [];
  const normalizedText = text.startsWith("\uFEFF") ? text.slice(1) : text;
  const lines = normalizedText.split(/\r\n|\r|\n/);
  let conflictDepth = 0;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    const lineNo = i + 1;
    if (OPEN_RE.test(line)) {
      conflictDepth += 1;
      findings.push({ line: lineNo, kind: "conflict-start" });
    } else if (DIFF3_RE.test(line)) {
      findings.push({ line: lineNo, kind: "conflict-base" });
    } else if (SEP_RE.test(line) && conflictDepth > 0) {
      findings.push({ line: lineNo, kind: "conflict-separator" });
    } else if (CLOSE_RE.test(line)) {
      if (conflictDepth > 0) conflictDepth -= 1;
      findings.push({ line: lineNo, kind: "conflict-end" });
    }
  }
  return findings;
}

/** Lists deduplicated tracked files in the Git repository at `root`. */
export function trackedFiles(root) {
  const raw = execFileSync("git", ["-c", "core.quotePath=false", "ls-files", "-z"], {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 << 20,
  });
  return [...new Set(raw.split("\0").filter(Boolean))];
}

/** Validates that a repo-relative path cannot escape `root`. */
function isSafeRelPath(rel) {
  if (!rel || typeof rel !== "string" || isAbsolute(rel)) return false;
  const norm = normalize(rel).replaceAll("\\", "/");
  return norm !== ".." && !norm.startsWith("../") && !isAbsolute(norm);
}

/** Scans tracked regular text files under `root` for Git merge conflict markers. */
export function checkConflictMarkers(root, files) {
  const errors = [];
  let scanned = 0;
  const seen = new Set();
  for (const rel of files) {
    if (seen.has(rel)) continue;
    seen.add(rel);
    if (!isSafeRelPath(rel)) {
      errors.push(`${rel}: unsafe path outside repository root`);
      continue;
    }
    const full = join(root, rel);
    let st;
    try {
      st = lstatSync(full);
    } catch (err) {
      if (err && err.code === "ENOENT") continue;
      throw err;
    }
    if (!st.isFile()) continue;
    if (st.size > MAX_TEXT_FILE_BYTES) {
      errors.push(`${rel}: exceeds ${MAX_TEXT_FILE_BYTES} bytes scan limit`);
      continue;
    }
    // Peek first 8 KiB before reading full file so large binaries are skipped cheaply.
    const peekBuf = Buffer.allocUnsafe(Math.min(BINARY_PEEK_BYTES, st.size));
    if (peekBuf.length > 0) {
      const fd = openSync(full, "r");
      try {
        readSync(fd, peekBuf, 0, peekBuf.length, 0);
      } finally {
        closeSync(fd);
      }
      const isUtf16 =
        peekBuf.length >= 2 &&
        ((peekBuf[0] === 0xff && peekBuf[1] === 0xfe) ||
          (peekBuf[0] === 0xfe && peekBuf[1] === 0xff));
      if (!isUtf16 && peekBuf.includes(0)) continue;
    }
    const buf = readFileSync(full);
    const text = decodeTextBuffer(buf);
    if (text === null) continue;
    scanned += 1;
    for (const hit of findConflictMarkers(text)) {
      errors.push(`${rel}:${hit.line}: ${hit.kind}`);
    }
  }
  return { scanned, errors };
}

function main() {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const { scanned, errors } = checkConflictMarkers(root, trackedFiles(root));
  if (errors.length > 0) {
    console.error("Git merge conflict markers found in tracked files (#969):");
    for (const e of errors) console.error(`  ${e}`);
    process.exit(1);
  }
  console.log(`conflict markers ok: ${scanned} text files checked`);
}

if (
  process.argv[1] &&
  existsSync(process.argv[1]) &&
  realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))
) {
  main();
}
