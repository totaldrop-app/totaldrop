// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-stores.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import {
  buildIconMap,
  escapeHtml,
  loadStoreData,
  renderDirectoryBlock,
  renderFeaturedBlock,
  replaceMarkerBlock,
  validateCatalog,
} from "./stores.mjs";

const clone = (v) => JSON.parse(JSON.stringify(v));
const root = new URL("../../", import.meta.url);
const readPage = (rel) => readFileSync(new URL(rel, root), "utf8");

test("validates the repository store catalog with exact 24/8/2/13/9 counts and no web entry", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const homeHtml = readPage("site/public/index.html");
  const downloadHtml = readPage("site/public/download/index.html");
  const errors = validateCatalog(catalog, simpleIcons, customIcons, { homeHtml, downloadHtml });
  assert.deepEqual(errors, []);
  assert.equal(catalog.stores.length, 24);
  assert.equal(catalog.stores.filter((s) => s.featured).length, 8);
  assert.equal(catalog.stores.filter((s) => s.status === "available" || s.status === "beta").length, 2);
  assert.equal(catalog.stores.filter((s) => s.status === "in-preparation").length, 13);
  assert.equal(catalog.stores.filter((s) => s.status === "planned").length, 9);
  assert.equal(catalog.stores.some((s) => s.id === "web"), false);
});

test("rejects unreleased store defining homeHref, downloadHref, or ctaKey", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const bad = clone(catalog);
  const flathub = bad.stores.find((s) => s.id === "flathub");
  flathub.homeHref = "https://flathub.org/";
  flathub.downloadHref = "https://flathub.org/";
  flathub.ctaKey = "stores.cta.github";
  const errors = validateCatalog(bad, simpleIcons, customIcons, {
    homeHtml: "",
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("flathub") && e.includes("homeHref")));
  assert.ok(errors.some((e) => e.includes("flathub") && e.includes("downloadHref")));
  assert.ok(errors.some((e) => e.includes("flathub") && e.includes("ctaKey")));
});

test("rejects active store missing safe href or using javascript:/http: scheme", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const bad = clone(catalog);
  const gh = bad.stores.find((s) => s.id === "github-releases");
  gh.homeHref = "javascript:alert(1)";
  gh.downloadHref = "http://github.com/totaldrop-app/totaldrop/releases";
  const gp = bad.stores.find((s) => s.id === "google-play");
  delete gp.ctaKey;
  const errors = validateCatalog(bad, simpleIcons, customIcons, {
    homeHtml: "",
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("github-releases") && e.includes("homeHref")));
  assert.ok(errors.some((e) => e.includes("github-releases") && e.includes("downloadHref")));
  assert.ok(errors.some((e) => e.includes("google-play") && e.includes("ctaKey")));
});

test("rejects #anchor href whose id does not exist on the target page", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const bad = clone(catalog);
  const gp = bad.stores.find((s) => s.id === "google-play");
  gp.homeHref = "#android";
  const errorsMissingHome = validateCatalog(bad, simpleIcons, customIcons, {
    homeHtml: '<section id="apps"></section>',
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errorsMissingHome.some((e) => e.includes("google-play") && e.includes("#android") && e.includes("index.html")));

  const errorsPresent = validateCatalog(catalog, simpleIcons, customIcons, {
    homeHtml: '<section id="apps"></section>',
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.deepEqual(errorsPresent, []);
});

test("rejects SVG path containing markup, quotes, control chars, or non-path characters", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const badSimple = clone(simpleIcons);
  badSimple.icons.github.path = 'M0 0"><script>alert(1)</script>';
  const badCustom = clone(customIcons);
  badCustom.icons.winget.path = "M0 0 L10 10; fill=#ff0000";
  const errors = validateCatalog(catalog, badSimple, badCustom, {
    homeHtml: "",
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("github") && e.includes("path")));
  assert.ok(errors.some((e) => e.includes("winget") && e.includes("path")));
});

test("rejects icon lookup missing from icons-simple.json or icons-custom.json", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const bad = clone(catalog);
  bad.stores.find((s) => s.id === "scoop").iconKey = "nonexistent-scoop";
  const errors = validateCatalog(bad, simpleIcons, customIcons, {
    homeHtml: "",
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("scoop") && e.includes("nonexistent-scoop")));
});

test("escapes special HTML characters like > and & in rendered platforms/format metadata", () => {
  assert.equal(escapeHtml('A > B & "C" <D> \'E\''), "A &gt; B &amp; &quot;C&quot; &lt;D&gt; &#39;E&#39;");
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const dir = renderDirectoryBlock(catalog, buildIconMap(simpleIcons, customIcons));
  assert.match(dir, /Install &gt; Package/);
  const mod = clone(catalog);
  mod.stores.find((s) => s.id === "winget").meta.format = 'A & B <tag> "x"';
  const dirMod = renderDirectoryBlock(mod, buildIconMap(simpleIcons, customIcons));
  assert.match(dirMod, /A &amp; B &lt;tag&gt; &quot;x&quot;/);
});

test("emits no nested elements inside any data-i18n element and no <a> inside .is-soon", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const iconMap = buildIconMap(simpleIcons, customIcons);
  const blocks = [
    ["featured", renderFeaturedBlock(catalog, iconMap)],
    ["directory", renderDirectoryBlock(catalog, iconMap)],
  ];
  for (const [name, html] of blocks) {
    const matches = [...html.matchAll(/<([a-z0-9]+)\b[^>]*\bdata-i18n="([^"]+)"[^>]*>([\s\S]*?)<\/\1>/g)];
    assert.ok(matches.length > 0, `${name} emits data-i18n elements`);
    for (const m of matches) {
      assert.doesNotMatch(m[3], /<[a-z]/i, `${name} ${m[2]} must contain text only`);
    }
    const soonBlocks = [
      ...html.matchAll(/<(?:article|div)\b[^>]*class="[^"]*\bis-soon\b[^"]*"[^>]*>([\s\S]*?)<\/(?:article|div)>/g),
    ];
    assert.ok(soonBlocks.length > 0, `${name} emits .is-soon items`);
    for (const s of soonBlocks) {
      assert.doesNotMatch(s[1], /<a\b/i, `${name} .is-soon must not contain <a>`);
    }
  }
});

test("every <use href=\"#td-store-...\"> matches a <symbol id=\"td-store-...\"> in the same rendered block", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const iconMap = buildIconMap(simpleIcons, customIcons);
  for (const [name, html, expectedCount] of [
    ["featured", renderFeaturedBlock(catalog, iconMap), 8],
    ["directory", renderDirectoryBlock(catalog, iconMap), 24],
  ]) {
    const symbols = new Set([...html.matchAll(/<symbol id="(td-store-[^"]+)"/g)].map((m) => m[1]));
    const uses = [...html.matchAll(/<use href="#(td-store-[^"]+)"/g)].map((m) => m[1]);
    assert.equal(symbols.size, expectedCount, `${name} symbol count`);
    assert.equal(uses.length, expectedCount, `${name} use count`);
    for (const id of uses) {
      assert.ok(symbols.has(id), `${name} defines symbol ${id}`);
    }
  }
});

test("rendered output includes unique accessible link text on active footer CTAs and attribution note", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const dir = renderDirectoryBlock(catalog, buildIconMap(simpleIcons, customIcons));
  const ctas = [...dir.matchAll(/<footer>\s*<a\b[^>]*>([\s\S]*?)<\/a>\s*<\/footer>/g)].map((m) => m[1].trim());
  assert.equal(ctas.length, 2);
  assert.equal(new Set(ctas).size, 2, "active card CTA labels must be unique");
  assert.match(dir, /not affiliated with Valve, Apple, Google, or Microsoft/);
  assert.match(dir, /id="stores-bsd-cli"/);
  assert.match(dir, /href="#cli"/);
  const replaced = replaceMarkerBlock("a\n<!-- demo:start -->\nold\n<!-- demo:end -->\nb", "demo", "new");
  assert.equal(replaced, "a\n<!-- demo:start -->\nnew\n<!-- demo:end -->\nb");
});

test("rejects malformed SVG path command syntax while accepting all catalog icons", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  for (const badPath of [
    "M0 0 L",
    "L10 10",
    "M0",
    "M0 0 A1 1 0 2 0 1 1",
    "M0 0 Z 10",
    "M0,0, L1 1",
    "M0 0 L1, 2,",
  ]) {
    const badSimple = clone(simpleIcons);
    badSimple.icons.github.path = badPath;
    const errors = validateCatalog(catalog, badSimple, customIcons, {
      homeHtml: "",
      downloadHtml: '<div id="android"></div><div id="cli"></div>',
    });
    assert.ok(
      errors.some((e) => e.includes("github") && e.includes("syntax")),
      `expected syntax error for path ${JSON.stringify(badPath)}, got: ${errors.join("; ")}`,
    );
  }
});

test("rejects misspelled or unverifiable fragments in same-site absolute URLs while allowing external fragments", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const bad = clone(catalog);
  bad.stores.find((s) => s.id === "google-play").homeHref = "https://download.totaldrop.app/#andriod";
  bad.stores.find((s) => s.id === "google-play").downloadHref = "https://totaldrop.app/roadmap/#missing";
  bad.stores.find((s) => s.id === "github-releases").homeHref = "https://download.totaldrop.app/other/#foo";
  bad.stores.find((s) => s.id === "github-releases").downloadHref = "https://github.com/totaldrop-app/totaldrop/releases#latest";
  bad.categories.find((c) => c.id === "bsd-cli").noteHref = "https://download.totaldrop.app/#missing";
  const errors = validateCatalog(bad, simpleIcons, customIcons, {
    homeHtml: '<section id="apps"></section>',
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("google-play") && e.includes("#andriod")));
  assert.ok(errors.some((e) => e.includes("google-play") && e.includes("/roadmap/") && e.includes("unverifiable")));
  assert.ok(errors.some((e) => e.includes("github-releases: homeHref") && e.includes("/other/") && e.includes("unverifiable")));
  assert.ok(errors.some((e) => e.includes("bsd-cli") && e.includes("#missing")));
  assert.ok(!errors.some((e) => e.includes("github-releases: downloadHref")), "external fragment URL must remain allowed");
});

test("localizes descriptive metadata phrases via data-i18n while keeping technical tokens verbatim", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const dir = renderDirectoryBlock(catalog, buildIconMap(simpleIcons, customIcons));
  assert.match(dir, /data-i18n="stores\.plat\.ubuntuFlavors">Ubuntu flavors</);
  assert.match(dir, /data-i18n="stores\.format\.oneClickRpm">One-click RPM</);
  assert.match(dir, /data-i18n="stores\.plat\.rustToolchain">Rust toolchain</);
  assert.match(dir, /<span lang="en">Ubuntu App Center, Kubuntu<\/span>/);
  assert.match(dir, /<span lang="en">Linux, macOS, Windows<\/span>/);
});

test("store CSS references only defined tokens, preserves sticky-header scroll offset, AAA prep pill contrast, and scopes 3-row subgrid", () => {
  const css = readPage("site/public/styles.css");
  const start = css.indexOf("/* Store logos and 24-channel distribution directory (#stores) */");
  assert.ok(start !== -1, "store CSS block exists");
  const block = css.slice(start, css.indexOf("@media (forced-colors: active)", start));
  const defined = new Set([...css.matchAll(/(--[a-z0-9-]+)\s*:/gi)].map((m) => m[1]));
  for (const m of block.matchAll(/var\((--[a-z0-9-]+)\)/gi)) {
    assert.ok(defined.has(m[1]), `store CSS uses undefined custom property ${m[1]}`);
  }
  assert.doesNotMatch(block, /\.store-group\s*\{[^}]*scroll-margin-top:\s*var\(--s24\)/);
  assert.match(css, /\.dl-os-tab\s*\{[^}]*scroll-margin-block-start:\s*5rem/);
  assert.match(block, /\.pill\.is-prep\s*\{[^}]*background:\s*var\(--bg\)/);
  assert.match(block, /\.store-grid:has\(>\s*\.store-card\s*>\s*footer\)\s*>\s*\.store-card/);
  assert.match(block, /\.store-grid:not\(:has\(>\s*\.store-card\s*>\s*footer\)\)\s*>\s*\.store-card/);
});

test("rejects missing or blank store name, meta.platforms, and missing meta.arches/archesNoteKey", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const bad = clone(catalog);
  bad.stores.find((s) => s.id === "winget").name = "   ";
  bad.stores.find((s) => s.id === "scoop").meta.platforms = "";
  const copr = bad.stores.find((s) => s.id === "copr");
  copr.meta.arches = "";
  delete copr.meta.archesNoteKey;
  const errors = validateCatalog(bad, simpleIcons, customIcons, {
    homeHtml: '<section id="apps"></section>',
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("winget") && e.includes("name")));
  assert.ok(errors.some((e) => e.includes("scoop") && e.includes("meta.platforms")));
  assert.ok(errors.some((e) => e.includes("copr") && e.includes("meta.arches")));
});

test("stores.trust.* strings omit internal ADR and threat-model row references in all 35 locales", () => {
  const { catalog, simpleIcons, customIcons } = loadStoreData();
  const dir = renderDirectoryBlock(catalog, buildIconMap(simpleIcons, customIcons));
  assert.doesNotMatch(dir, /\bADR\s+\d{4}\b|\bT15\b/);
  const i18nDir = new URL("site/public/i18n/", root);
  for (const file of readdirSync(i18nDir).filter((f) => f.endsWith(".json")).sort()) {
    const data = JSON.parse(readFileSync(new URL(file, i18nDir), "utf8"));
    for (const [k, v] of Object.entries(data)) {
      if (k.startsWith("stores.trust.")) {
        assert.doesNotMatch(v, /\bADR\s+\d{4}\b|\bT15\b/, `${file}: ${k} leaks internal reference: ${v}`);
      }
    }
  }
});
