// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Regression tests for the 35-language /security/ architecture and formal
// verification page (#792).
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (p) => readFileSync(join(root, p), "utf8");

test("/security/ lists every Tamarin formal model and every cargo-fuzz target in the repo", () => {
  const html = read("site/public/security/index.html");
  assert.match(html, /<body data-page="security">/);
  assert.match(html, /class="sec-diagram"/);
  assert.doesNotMatch(html, /<style\b/i, "CSP style-src 'self' forbids inline <style> tags");

  const models = readdirSync(join(root, "formal")).filter((f) => f.endsWith(".spthy")).sort();
  assert.equal(models.length, 7);
  for (const model of models) {
    assert.ok(html.includes(model), `/security/ must list formal/${model}`);
  }

  const targets = readdirSync(join(root, "fuzz", "fuzz_targets")).filter((f) => f.endsWith(".rs")).sort();
  assert.equal(targets.length, 8);
  for (const target of targets) {
    assert.ok(html.includes(target), `/security/ must list fuzz/fuzz_targets/${target}`);
  }

  assert.match(html, /\/\.well-known\/security\.txt/);
  assert.match(html, /SECURITY\.md/);
  assert.match(html, /unsafe_code = "forbid"/);
});

test("all 35 locales translate meta.security.*, sec.more, and every secp.* key", () => {
  const dir = join(root, "site", "public", "i18n");
  const en = JSON.parse(read("site/public/i18n/en.json"));
  const keys = Object.keys(en).filter((k) => k.startsWith("secp.") || k === "sec.more" || k === "meta.security.title" || k === "meta.security.desc");
  assert.ok(keys.length >= 40);
  const files = readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35);
  for (const file of files) {
    const dict = JSON.parse(readFileSync(join(dir, file), "utf8"));
    for (const key of keys) {
      assert.equal(typeof dict[key], "string", `${file} missing ${key}`);
      assert.ok(dict[key].trim().length > 0, `${file} empty ${key}`);
    }
  }
});
