// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Regression tests for the homepage interactive Protocol Flow and verified
// engineering proof strip (#791).
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (p) => readFileSync(join(root, p), "utf8");

test("homepage preserves Kose mark geometry and adds Protocol v0 spec badge + 4-stage interactive flow", () => {
  const html = read("site/public/index.html");
  assert.match(html, /d="M55 15H97V57A42 42 0 1 1 55 15Z"/);
  assert.match(html, /class="proto-badge">Protocol v0 · CPace · Noise XXpsk3 \+ ML-KEM-768 · QUIC<\/p>/);
  assert.match(html, /id="protocol-flow"/);
  for (const i of [1, 2, 3, 4]) {
    assert.match(html, new RegExp(`role="tab"[^>]+id="pf-tab-${i}"`));
    assert.match(html, new RegExp(`role="tabpanel"[^>]+aria-labelledby="pf-tab-${i}"`));
  }
  assert.doesNotMatch(html, /role="tab"[^>]+aria-controls=/);
  assert.match(html, /role="radiogroup"\s+data-pf-route/);
  assert.match(html, /data-route="direct"/);
  assert.match(html, /data-route="relay"/);
  assert.match(html, /never run in a web browser/, "honest disclaimer matching #30/#221");
  assert.match(html, /0\.3\.0-beta\.7/);
});

test("homepage #security proof strip matches actual formal/ models and fuzz/ targets", () => {
  const html = read("site/public/index.html");
  const models = readdirSync(join(root, "formal")).filter((f) => f.endsWith(".spthy"));
  const fuzzTargets = readdirSync(join(root, "fuzz", "fuzz_targets")).filter((f) => f.endsWith(".rs"));
  assert.equal(models.length, 8);
  assert.equal(fuzzTargets.length, 9);
  assert.match(html, /100 lemmas · 44 mutants/);
  assert.match(html, /unsafe_code = "forbid"/);
});

test("all 35 locales translate every pf.* and sec.spec.* key", () => {
  const dir = join(root, "site", "public", "i18n");
  const en = JSON.parse(read("site/public/i18n/en.json"));
  const keys = Object.keys(en).filter((k) => k.startsWith("pf.") || k.startsWith("sec.spec."));
  assert.ok(keys.length >= 25);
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
