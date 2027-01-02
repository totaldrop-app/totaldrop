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
import { translate } from "./build.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const read = (p) => readFileSync(join(root, p), "utf8");

const escapeRegExp = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

test("/security/ preserves Beam Drop mark, translates SVG <text>, and matches formal/ and fuzz/ counts", () => {
  const html = read("site/public/security/index.html");
  const en = JSON.parse(read("site/public/i18n/en.json"));
  assert.match(html, /<body data-page="security">/);
  assert.match(html, /d="M56\.00 13\.00L77\.39 34\.39L28\.12 83\.66A35\.00 35\.00 0 0 1 31\.25 37\.75ZM83\.88 41\.34A35\.00 35\.00 0 0 1 34\.84 90\.38Z"/);
  assert.match(html, /class="sec-diagram"/);
  assert.doesNotMatch(html, /<style\b/i, "CSP style-src 'self' forbids inline <style> tags");

  const svgTextTags = [...html.matchAll(/<text\b([^>]*)>/g)];
  assert.equal(svgTextTags.length, 14, "trust-boundary diagram must expose 14 <text> labels");
  for (const [, attrs] of svgTextTags) {
    assert.match(attrs, /\bdata-i18n="secp\.sd\.[^"]+"/, `SVG <text> missing data-i18n: ${attrs}`);
  }

  const models = readdirSync(join(root, "formal")).filter((f) => f.endsWith(".spthy")).sort();
  assert.equal(models.length, 8);
  let lemmaCount = 0;
  for (const model of models) {
    assert.ok(html.includes(model), `/security/ must list formal/${model}`);
    const perModel = read(`formal/${model}`).split(/\r?\n/).filter((line) => /^\s*lemma\s+/.test(line)).length;
    assert.match(
      html,
      new RegExp(`<code>${escapeRegExp(model)}</code></a></td>\\s*<td>${perModel}</td>`),
      `/security/ lemma count mismatch for formal/${model}`
    );
    lemmaCount += perModel;
  }
  const mutantCount = (read("formal/mutants.py").match(/"name"\s*:/g) || []).length;

  const targets = readdirSync(join(root, "fuzz", "fuzz_targets")).filter((f) => f.endsWith(".rs")).sort();
  for (const target of targets) {
    assert.ok(html.includes(target), `/security/ must list fuzz/fuzz_targets/${target}`);
  }

  const expectedSummary = `${lemmaCount} lemmas · ${mutantCount} mutants`;
  assert.match(html, new RegExp(`<dt data-i18n="sec\\.spec\\.models">Tamarin models</dt>\\s*<dd>${models.length}</dd>`));
  assert.match(html, new RegExp(`<dt data-i18n="sec\\.spec\\.fuzz">Fuzz targets</dt>\\s*<dd>${targets.length}</dd>`));
  assert.ok(html.includes(expectedSummary), `/security/ must display "${expectedSummary}"`);
  assert.ok(html.includes(`${lemmaCount} lemmas, and ${mutantCount} mutation tests`), "/security/ heading must match formal counts");
  const numberWords = { 12: "twelve", 13: "thirteen", 14: "fourteen", 15: "fifteen" };
  const fuzzWord = numberWords[targets.length] || String(targets.length);
  const descRe = new RegExp(`eight Tamarin formal models, ${fuzzWord} cargo-fuzz targets`);
  assert.match(en["meta.security.desc"], descRe);
  assert.match(html, new RegExp(`<meta name="description" content="[^"]*${descRe.source}`));
  assert.match(html, new RegExp(`<meta property="og:description" content="[^"]*${descRe.source}`));
  assert.match(html, /\/\.well-known\/security\.txt/);
  assert.match(html, /SECURITY\.md/);
  assert.match(html, /unsafe_code = "forbid"/);

  const indexHtml = read("site/public/index.html");
  assert.equal((indexHtml.match(/href="\/security\/"/g) || []).length, 4, "index.html must link to /security/ in header, menu, note, and footer");
  assert.match(indexHtml, /data-i18n="sec\.more"/, "index.html must render sec.more");
  for (const sub of ["404.html", "brand/index.html", "donate/index.html", "download/index.html", "r/index.html", "roadmap/index.html", "team/index.html"]) {
    const subHtml = read(`site/public/${sub}`);
    assert.equal(
      (subHtml.match(/href="https:\/\/totaldrop\.app\/security\/"/g) || []).length,
      3,
      `${sub} must link to /security/ in header, menu, and footer`
    );
  }
});

test("all 35 locales translate meta.security.*, sec.more, and every secp.* key (incl. SVG labels)", () => {
  const dir = join(root, "site", "public", "i18n");
  const en = JSON.parse(read("site/public/i18n/en.json"));
  const keys = Object.keys(en).filter((k) => k.startsWith("secp.") || k === "sec.more" || k === "meta.security.title" || k === "meta.security.desc");
  assert.ok(keys.length >= 80);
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

test("RTL /security/ pages isolate crates/* and unsafe_code = \"forbid\" with <bdi dir=\"ltr\">", () => {
  const src = read("site/public/security/index.html");
  for (const tag of ["ar", "fa", "he", "ur"]) {
    const dict = JSON.parse(read(`site/public/i18n/${tag}.json`));
    const built = translate(src, tag, dict);
    assert.ok(built.includes('<bdi dir="ltr">crates/*</bdi>'), `${tag}: crates/* must be isolated`);
    assert.ok(built.includes('<bdi dir="ltr">unsafe_code = "forbid"</bdi>'), `${tag}: unsafe_code = "forbid" must be isolated`);
    for (const m of built.matchAll(/<text\b[^>]*>([\s\S]*?)<\/text>/g)) {
      assert.doesNotMatch(m[1], /<bdi\b/, `${tag}: SVG <text> must not contain HTML <bdi>: ${m[0]}`);
    }
  }
});

test("escapeRegExp escapes backslashes and all RegExp metacharacters", () => {
  const literal = "a\\b.c+d*e?f^g$h(i)j[k]l{m}n|o";
  const re = new RegExp(`^${escapeRegExp(literal)}$`);
  assert.match(literal, re);
  assert.doesNotMatch("a\\bXc+d*e?f^g$h(i)j[k]l{m}n|o", re);
  assert.doesNotMatch("ab.c+d*e?f^g$h(i)j[k]l{m}n|o", re);
});
