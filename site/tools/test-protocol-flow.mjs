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

test("homepage preserves Beam Drop mark geometry and adds Protocol v0 spec badge + 4-stage interactive flow", () => {
  const html = read("site/public/index.html");
  assert.match(html, /d="M56\.00 13\.00L77\.39 34\.39L28\.12 83\.66A35\.00 35\.00 0 0 1 31\.25 37\.75ZM83\.88 41\.34A35\.00 35\.00 0 0 1 34\.84 90\.38Z"/);
  const badge = html.match(/<p class="proto-badge">([\s\S]*?)<\/p>/);
  assert.ok(badge, "homepage keeps the protocol badge");
  // Each token is its own span, so the badge wraps only at the separators.
  const tokens = ["Protocol v0", "CPace", "Noise XXpsk3 + ML-KEM-768", "QUIC"];
  assert.deepEqual([...badge[1].matchAll(/<span>([^<]*)<\/span>/g)].map((m) => m[1]), tokens);
  assert.equal(badge[1], tokens.map((t) => `<span>${t}</span>`).join(" · "));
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

test("homepage #security proof strip matches actual formal/ models, lemmas, mutants, and fuzz/ targets", () => {
  const html = read("site/public/index.html");
  const en = JSON.parse(read("site/public/i18n/en.json"));
  const modelFiles = readdirSync(join(root, "formal")).filter((f) => f.endsWith(".spthy"));
  const fuzzTargets = readdirSync(join(root, "fuzz", "fuzz_targets")).filter((f) => f.endsWith(".rs"));
  let lemmaCount = 0;
  for (const file of modelFiles) {
    const content = read(`formal/${file}`);
    lemmaCount += content.split(/\r?\n/).filter((line) => /^\s*lemma\s+/.test(line)).length;
  }
  const mutantCount = (read("formal/mutants.py").match(/"name"\s*:/g) || []).length;
  const expectedSummary = `${lemmaCount} lemmas · ${mutantCount} mutants`;

  assert.ok(modelFiles.length > 0, "expected at least one Tamarin model");
  assert.ok(fuzzTargets.length > 0, "expected at least one fuzz target");
  assert.match(html, new RegExp(`<dt data-i18n="sec\\.spec\\.models">Tamarin models</dt>\\s*<dd>${modelFiles.length}</dd>`));
  assert.match(html, new RegExp(`<dt data-i18n="sec\\.spec\\.fuzz">Fuzz targets</dt>\\s*<dd>${fuzzTargets.length}</dd>`));
  assert.ok(html.includes(expectedSummary), `homepage must display "${expectedSummary}"`);
  // The security strip is the single place for these counts; the untranslated
  // hero spec band that repeated them was removed (#1000).
  assert.doesNotMatch(html, /hero-spec-band|Tamarin Lemmas/);
  assert.equal(en["sec.spec.lemmas"], expectedSummary);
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

test("home CLI card offers the shared copy button for its install command (#1000)", () => {
  const html = read("site/public/index.html");
  const cmd = html.match(/<code class="app-cli-cmd"[^>]*>([^<]+)<\/code>/);
  assert.ok(cmd, "home CLI card shows the install command");
  assert.ok(
    html.includes(`<button class="copy" type="button" data-copy="${cmd[1]}" data-i18n="dl.copy">Copy command</button>`),
    "home CLI copy button copies exactly the visible command",
  );
});

test("narrow tables never collapse columns to one letter on phones (#1000)", () => {
  const css = read("site/public/styles.css");
  const rule = css.match(/\.req\.narrow th, \.req\.narrow td \{([^}]*)\}/);
  assert.ok(rule, "narrow table cell rule exists");
  assert.match(rule[1], /overflow-wrap: break-word/);
  assert.doesNotMatch(rule[1], /overflow-wrap: anywhere/);
});

test("home version pills stay left-to-right in RTL languages and keep lowercase SemVer (#1000)", () => {
  const html = read("site/public/index.html");
  const css = read("site/public/styles.css");
  const pills = [...html.matchAll(/<span class="pill [^"]+"[^>]*>(\d+\.\d+\.\d+-[^<]+)<\/span>/g)];
  assert.ok(pills.length >= 3, "home shows the Android, Linux and CLI versions");
  for (const [tag, version] of pills) {
    assert.match(tag, /\sdir="ltr"/, `${version} pill must be dir="ltr" so Arabic does not render it as beta.7-0.3.0`);
    assert.match(tag, /\bis-version\b/, `${version} pill must carry is-version so SemVer stays lowercase`);
  }
  assert.match(css, /\.pill\.is-version\s*\{[^}]*text-transform:\s*none/);
});

test("homepage #roadmap teaser renders 3 current milestones and removed road.* keys are absent from all 35 catalogs (#1000)", () => {
  const html = read("site/public/index.html");
  const section = html.match(/<section class="block" id="roadmap"[^>]*>([\s\S]*?)<\/section>/);
  assert.ok(section, "homepage contains #roadmap section");
  const keys = [...section[1].matchAll(/<h3 data-i18n="(road\.[^"]+)">/g)].map((m) => m[1]);
  assert.deepEqual(keys, ["road.p1", "road.p2", "road.p3"]);
  assert.match(section[1], /<a href="\/roadmap\/" data-i18n="road\.more">The full roadmap<\/a>/);

  const removed = ["road.p0", "road.p4", "road.p5", "road.later"];
  const dir = join(root, "site", "public", "i18n");
  const files = readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35);
  for (const file of files) {
    const dict = JSON.parse(readFileSync(join(dir, file), "utf8"));
    for (const key of removed) {
      assert.equal(key in dict, false, `${file} must not retain removed key ${key}`);
    }
  }
});

test("protocol flow tab and route labels use sentence case in English and non-German cased locales (#1000)", () => {
  const html = read("site/public/index.html");
  assert.ok(html.includes('data-i18n="pf.s3.tab">03 · 4-word SAS</button>'));
  assert.ok(html.includes('data-i18n="pf.s4.tab">04 · Direct QUIC / relay</button>'));
  assert.equal((html.match(/data-i18n="pf\.route\.relay">Privacy mode \(blind relay\)</g) || []).length, 2);

  const en = JSON.parse(read("site/public/i18n/en.json"));
  assert.equal(en["pf.s3.tab"], "03 · 4-word SAS");
  assert.equal(en["pf.s4.tab"], "04 · Direct QUIC / relay");
  assert.equal(en["pf.route.relay"], "Privacy mode (blind relay)");

  const casedNonGerman = [
    "cs", "da", "el", "en", "es", "fi", "fr", "hu", "id", "it", "ms",
    "nb", "nl", "pl", "pt-BR", "pt-PT", "ro", "ru", "sv", "sw", "tr", "uk", "vi",
  ];
  for (const tag of casedNonGerman) {
    const dict = JSON.parse(read(`site/public/i18n/${tag}.json`));
    const afterSlash = dict["pf.s4.tab"].match(/\/\s+(\p{L})/u);
    assert.ok(afterSlash, `${tag} pf.s4.tab includes slash separator`);
    assert.equal(afterSlash[1], afterSlash[1].toLocaleLowerCase(tag), `${tag} pf.s4.tab noun after / should be lowercase`);
    const afterParen = dict["pf.route.relay"].match(/\(\s*(\p{L})/u);
    assert.ok(afterParen, `${tag} pf.route.relay includes parenthetical description`);
    assert.equal(afterParen[1], afterParen[1].toLocaleLowerCase(tag), `${tag} pf.route.relay noun after ( should be lowercase`);
  }
  for (const [tag, expected] of [
    ["id", "03 · SAS 4 kata"],
    ["ms", "03 · SAS 4 perkataan"],
    ["tr", "03 · 4 sözcük SAS"],
  ]) {
    assert.equal(JSON.parse(read(`site/public/i18n/${tag}.json`))["pf.s3.tab"], expected);
  }
  const de = JSON.parse(read("site/public/i18n/de.json"));
  assert.equal(de["pf.s4.tab"], "04 · Direktes QUIC / Relay");
  assert.equal(de["pf.route.relay"], "Datenschutzmodus (Blindes Relay)");
});
