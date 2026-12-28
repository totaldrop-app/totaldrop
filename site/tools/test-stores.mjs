// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-stores.mjs
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import {
  CUSTOM_ICON_FILE,
  EXPECTED_SIMPLE_LICENSES,
  SIMPLE_ICON_FILES,
  buildIconMap,
  escapeHtml,
  loadStoreData,
  renderDirectoryBlock,
  renderFeaturedBlock,
  replaceMarkerBlock,
  validateCatalog,
  validateIconReuse,
} from "./stores.mjs";

const clone = (v) => JSON.parse(JSON.stringify(v));
const root = new URL("../../", import.meta.url);
const readPage = (rel) => readFileSync(new URL(rel, root), "utf8");
const findSimple = (simpleCatalogs, key) =>
  simpleCatalogs.find((c) => Object.prototype.hasOwnProperty.call(c.data.icons || {}, key));

test("validates the repository store catalog with exact 24/8/2/13/9 counts and no web entry", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const homeHtml = readPage("site/public/index.html");
  const downloadHtml = readPage("site/public/download/index.html");
  const errors = validateCatalog(catalog, simpleCatalogs, customIcons, { homeHtml, downloadHtml });
  assert.deepEqual(errors, []);
  assert.equal(catalog.stores.length, 24);
  assert.equal(catalog.stores.filter((s) => s.featured).length, 8);
  assert.equal(catalog.stores.filter((s) => s.status === "available" || s.status === "beta").length, 2);
  assert.equal(catalog.stores.filter((s) => s.status === "in-preparation").length, 13);
  assert.equal(catalog.stores.filter((s) => s.status === "planned").length, 9);
  assert.equal(catalog.stores.some((s) => s.id === "web"), false);
});

test("split icon catalogs match REUSE.toml, LICENSES/, and exact upstream licenses", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  assert.equal(existsSync(new URL("site/stores/icons-simple.json", root)), false);
  assert.equal(simpleCatalogs.length, SIMPLE_ICON_FILES.length);
  assert.deepEqual(validateIconReuse(simpleCatalogs, customIcons), []);

  const cc0 = simpleCatalogs.find((c) => c.path === "site/stores/icons-simple-cc0.json");
  assert.ok(cc0, "CC0 icon file exists");
  assert.equal(cc0.data.license, "CC0-1.0");
  for (const key of [...Object.keys(EXPECTED_SIMPLE_LICENSES), "fedora", "apple", "appstore"]) {
    assert.equal(key in cc0.data.icons, false, `${key} must not be declared CC0-1.0`);
  }
  for (const [key, expected] of Object.entries(EXPECTED_SIMPLE_LICENSES)) {
    const entry = findSimple(simpleCatalogs, key);
    assert.ok(entry, `${key} exists in a split file`);
    assert.equal(entry.data.license, expected);
    assert.equal(entry.data.icons[key].license, expected);
    assert.ok(entry.data.icons[key].copyright, `${key} records copyright`);
    assert.match(entry.data.icons[key].source, /^https:\/\//);
  }
  for (const forbidden of ["fedora", "apple", "appstore"]) {
    assert.equal(findSimple(simpleCatalogs, forbidden), undefined);
  }
  for (const [storeId, iconKey] of [
    ["copr", "fedora-copr"],
    ["app-store", "app-store"],
    ["mac-app-store", "mac-app-store"],
  ]) {
    const store = catalog.stores.find((s) => s.id === storeId);
    assert.equal(store.iconSource, "custom");
    assert.equal(store.iconKey, iconKey);
    assert.equal(customIcons.icons[iconKey].license, "GPL-3.0-or-later");
  }
  assert.equal(customIcons.license, "GPL-3.0-or-later");
  assert.ok(CUSTOM_ICON_FILE.endsWith("icons-custom.json"));
});

test("rejects wrong per-icon licenses, missing copyright/source, duplicate keys, and restricted marks", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const bad = clone(simpleCatalogs);
  const rustFile = findSimple(bad, "rust");
  rustFile.data.icons.rust.license = "CC0-1.0";
  const fdroidFile = findSimple(bad, "fdroid");
  delete fdroidFile.data.icons.fdroid.copyright;
  const cc0File = bad.find((c) => c.path === "site/stores/icons-simple-cc0.json");
  delete cc0File.data.icons.github.source;
  cc0File.data.icons.omarchy = clone(findSimple(bad, "omarchy").data.icons.omarchy);
  cc0File.data.icons.fedora = {
    title: "Fedora",
    viewBox: "0 0 24 24",
    path: "M0 0 L1 1",
    license: "CC0-1.0",
    source: "https://docs.fedoraproject.org/en-US/project/brand/",
  };
  cc0File.data.icons.apple = {
    title: "Apple",
    viewBox: "0 0 24 24",
    path: "M0 0 L1 1",
    license: "CC0-1.0",
    source: "https://www.apple.com",
  };
  cc0File.data.icons.appstore = {
    title: "App Store",
    viewBox: "0 0 24 24",
    path: "M0 0 L1 1",
    license: "CC0-1.0",
    source: "https://developer.apple.com/app-store",
  };
  const errors = validateCatalog(catalog, bad, customIcons, {
    homeHtml: "",
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("rust") && e.includes("license")));
  assert.ok(errors.some((e) => e.includes("fdroid") && e.includes("copyright")));
  assert.ok(errors.some((e) => e.includes("github") && e.includes("source")));
  assert.ok(errors.some((e) => e.includes("omarchy") && e.includes("duplicate")));
  assert.ok(errors.some((e) => e.includes("fedora") && e.includes("custom:fedora-copr")));
  assert.ok(errors.some((e) => e.includes("apple") && e.includes("custom:app-store")));
  assert.ok(errors.some((e) => e.includes("appstore") && e.includes("custom:mac-app-store")));
});

test("rejects unreleased store defining homeHref, downloadHref, or ctaKey", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const bad = clone(catalog);
  const flathub = bad.stores.find((s) => s.id === "flathub");
  flathub.homeHref = "https://flathub.org/";
  flathub.downloadHref = "https://flathub.org/";
  flathub.ctaKey = "stores.cta.github";
  const errors = validateCatalog(bad, simpleCatalogs, customIcons, {
    homeHtml: "",
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("flathub") && e.includes("homeHref")));
  assert.ok(errors.some((e) => e.includes("flathub") && e.includes("downloadHref")));
  assert.ok(errors.some((e) => e.includes("flathub") && e.includes("ctaKey")));
});

test("rejects active store missing safe href or using javascript:/http: scheme", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const bad = clone(catalog);
  const gh = bad.stores.find((s) => s.id === "github-releases");
  gh.homeHref = "javascript:alert(1)";
  gh.downloadHref = "http://github.com/totaldrop-app/totaldrop/releases";
  const gp = bad.stores.find((s) => s.id === "google-play");
  delete gp.ctaKey;
  const errors = validateCatalog(bad, simpleCatalogs, customIcons, {
    homeHtml: "",
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("github-releases") && e.includes("homeHref")));
  assert.ok(errors.some((e) => e.includes("github-releases") && e.includes("downloadHref")));
  assert.ok(errors.some((e) => e.includes("google-play") && e.includes("ctaKey")));
});

test("rejects #anchor href whose id does not exist on the target page", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const bad = clone(catalog);
  const gp = bad.stores.find((s) => s.id === "google-play");
  gp.homeHref = "#android";
  const errorsMissingHome = validateCatalog(bad, simpleCatalogs, customIcons, {
    homeHtml: '<section id="apps"></section>',
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errorsMissingHome.some((e) => e.includes("google-play") && e.includes("#android") && e.includes("index.html")));

  const errorsPresent = validateCatalog(catalog, simpleCatalogs, customIcons, {
    homeHtml: '<section id="apps"></section>',
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.deepEqual(errorsPresent, []);
});

test("rejects SVG path containing markup, quotes, control chars, or non-path characters", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const badSimple = clone(simpleCatalogs);
  findSimple(badSimple, "github").data.icons.github.path = 'M0 0"><script>alert(1)</script>';
  const badCustom = clone(customIcons);
  badCustom.icons.winget.path = "M0 0 L10 10; fill=#ff0000";
  const errors = validateCatalog(catalog, badSimple, badCustom, {
    homeHtml: "",
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("github") && e.includes("path")));
  assert.ok(errors.some((e) => e.includes("winget") && e.includes("path")));
});

test("rejects icon lookup missing from split icon catalogs or icons-custom.json", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const bad = clone(catalog);
  bad.stores.find((s) => s.id === "scoop").iconKey = "nonexistent-scoop";
  const errors = validateCatalog(bad, simpleCatalogs, customIcons, {
    homeHtml: "",
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("scoop") && e.includes("nonexistent-scoop")));
});

test("escapes special HTML characters like > and & in rendered platforms/format metadata", () => {
  assert.equal(escapeHtml('A > B & "C" <D> \'E\''), "A &gt; B &amp; &quot;C&quot; &lt;D&gt; &#39;E&#39;");
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const dir = renderDirectoryBlock(catalog, buildIconMap(simpleCatalogs, customIcons));
  assert.match(dir, /Install &gt; Package/);
  const mod = clone(catalog);
  mod.stores.find((s) => s.id === "winget").meta.format = 'A & B <tag> "x"';
  const dirMod = renderDirectoryBlock(mod, buildIconMap(simpleCatalogs, customIcons));
  assert.match(dirMod, /A &amp; B &lt;tag&gt; &quot;x&quot;/);
});

test("emits no nested elements inside any data-i18n element and no <a> inside .is-soon", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const iconMap = buildIconMap(simpleCatalogs, customIcons);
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
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const iconMap = buildIconMap(simpleCatalogs, customIcons);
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

test("rendered output includes unique active CTAs, visible icon credits, and homepage credits link", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const iconMap = buildIconMap(simpleCatalogs, customIcons);
  const featured = renderFeaturedBlock(catalog, iconMap);
  const dir = renderDirectoryBlock(catalog, iconMap);
  const ctas = [...dir.matchAll(/<footer>\s*<a\b[^>]*>([\s\S]*?)<\/a>\s*<\/footer>/g)].map((m) => m[1].trim());
  assert.equal(ctas.length, 2);
  assert.equal(new Set(ctas).size, 2, "active card CTA labels must be unique");
  assert.match(dir, /not affiliated with Valve, Apple, Google, or Microsoft/);
  assert.match(dir, /id="stores-credits"/);
  assert.match(dir, /F-Droid/);
  assert.match(dir, /Snapcraft/);
  assert.match(dir, /Canonical Ltd\./);
  assert.match(dir, /The Rust Foundation/);
  assert.match(dir, /NixOS Contributors/);
  assert.match(dir, /Copyright \(c\) David Heinemeier Hansson/);
  assert.match(dir, /https:\/\/creativecommons\.org\/licenses\/by-sa\/3\.0\//);
  assert.match(dir, /https:\/\/creativecommons\.org\/licenses\/by-sa\/4\.0\//);
  assert.match(dir, /https:\/\/creativecommons\.org\/licenses\/by\/4\.0\//);
  assert.match(dir, /https:\/\/github\.com\/omacom\/omarchy\/blob\/HEAD\/LICENSE/);
  assert.doesNotMatch(dir, /https:\/\/opensource\.org\/license\/mit/);
  assert.match(featured, /href="https:\/\/download\.totaldrop\.app\/#stores-credits" data-i18n="stores\.icons\.creditsLink"/);
  assert.match(dir, /id="stores-bsd-cli"/);
  assert.match(dir, /href="#cli"/);
  const replaced = replaceMarkerBlock("a\n<!-- demo:start -->\nold\n<!-- demo:end -->\nb", "demo", "new");
  assert.equal(replaced, "a\n<!-- demo:start -->\nnew\n<!-- demo:end -->\nb");
});

test("rejects malformed SVG path command syntax while accepting all catalog icons", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  for (const badPath of [
    "M0 0 L",
    "L10 10",
    "M0",
    "M0 0 A1 1 0 2 0 1 1",
    "M0 0 Z 10",
    "M0,0, L1 1",
    "M0 0 L1, 2,",
  ]) {
    const badSimple = clone(simpleCatalogs);
    findSimple(badSimple, "github").data.icons.github.path = badPath;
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
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const bad = clone(catalog);
  bad.stores.find((s) => s.id === "google-play").homeHref = "https://download.totaldrop.app/#andriod";
  bad.stores.find((s) => s.id === "google-play").downloadHref = "https://totaldrop.app/roadmap/#missing";
  bad.stores.find((s) => s.id === "github-releases").homeHref = "https://download.totaldrop.app/other/#foo";
  bad.stores.find((s) => s.id === "github-releases").downloadHref = "https://github.com/totaldrop-app/totaldrop/releases#latest";
  bad.categories.find((c) => c.id === "bsd-cli").noteHref = "https://download.totaldrop.app/#missing";
  const errors = validateCatalog(bad, simpleCatalogs, customIcons, {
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
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const dir = renderDirectoryBlock(catalog, buildIconMap(simpleCatalogs, customIcons));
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
  assert.match(block, /\.store-grid:has\(>\s*\.store-card\s*>\s*footer\)\s*>\s*\.store-card\s*\{[^}]*align-self:\s*start/);
  assert.doesNotMatch(block, /\.store-grid:has\(>\s*\.store-card\s*>\s*footer\)\s*>\s*\.store-card\s*\{[^}]*grid-row:\s*span\s*3/);
  assert.match(block, /\.store-grid:not\(:has\(>\s*\.store-card\s*>\s*footer\)\)\s*>\s*\.store-card/);
});

test("rejects missing or blank store name, meta.platforms, and missing meta.arches/archesNoteKey", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const bad = clone(catalog);
  bad.stores.find((s) => s.id === "winget").name = "   ";
  bad.stores.find((s) => s.id === "scoop").meta.platforms = "";
  const copr = bad.stores.find((s) => s.id === "copr");
  copr.meta.arches = "";
  delete copr.meta.archesNoteKey;
  const errors = validateCatalog(bad, simpleCatalogs, customIcons, {
    homeHtml: '<section id="apps"></section>',
    downloadHtml: '<div id="android"></div><div id="cli"></div>',
  });
  assert.ok(errors.some((e) => e.includes("winget") && e.includes("name")));
  assert.ok(errors.some((e) => e.includes("scoop") && e.includes("meta.platforms")));
  assert.ok(errors.some((e) => e.includes("copr") && e.includes("meta.arches")));
});

test("stores.trust.* strings omit internal ADR and threat-model row references in all 35 locales", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const dir = renderDirectoryBlock(catalog, buildIconMap(simpleCatalogs, customIcons));
  assert.doesNotMatch(dir, /\bADR\s+\d{4}\b|\bT15\b/);
  const i18nDir = new URL("site/public/i18n/", root);
  const files = readdirSync(i18nDir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35);
  for (const file of files) {
    const data = JSON.parse(readFileSync(new URL(file, i18nDir), "utf8"));
    assert.ok(data["stores.icons.credits"], `${file}: missing stores.icons.credits`);
    assert.ok(data["stores.icons.creditsLink"], `${file}: missing stores.icons.creditsLink`);
    for (const [k, v] of Object.entries(data)) {
      if (k.startsWith("stores.trust.")) {
        assert.doesNotMatch(v, /\bADR\s+\d{4}\b|\bT15\b/, `${file}: ${k} leaks internal reference: ${v}`);
      }
    }
  }
});

test("unreleased store cards collapse metadata behind accessible details.store-more while live cards stay open (#1000)", () => {
  const { catalog, simpleCatalogs, customIcons } = loadStoreData();
  const dir = renderDirectoryBlock(catalog, buildIconMap(simpleCatalogs, customIcons));
  const cards = [...dir.matchAll(/<article class="store-card (is-live|is-soon)" data-store="([^"]+)"[^>]*>([\s\S]*?)<\/article>/g)];
  assert.equal(cards.length, 24);
  let liveCount = 0;
  let soonCount = 0;
  for (const [, kind, id, body] of cards) {
    if (kind === "is-live") {
      liveCount++;
      assert.doesNotMatch(body, /<details\b/i, `live store ${id} must stay open without <details>`);
    } else {
      soonCount++;
      const nameId = `store-${id}-name`;
      assert.ok(body.includes(`<h4 lang="en" id="${nameId}">`), `unreleased store ${id} defines h4 id ${nameId}`);
      assert.ok(body.includes('<details class="store-more">'), `unreleased store ${id} wraps metadata in details.store-more`);
      assert.ok(
        body.includes(`<summary aria-describedby="${nameId}" data-i18n="stores.details">Details</summary>`),
        `unreleased store ${id} summary references ${nameId} and translates stores.details`,
      );
      assert.doesNotMatch(body, /<a\b/i, `unreleased store ${id} must not contain links`);
    }
  }
  assert.equal(liveCount, 2);
  assert.equal(soonCount, 22);

  const i18nDir = new URL("site/public/i18n/", root);
  const files = readdirSync(i18nDir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35);
  for (const file of files) {
    const data = JSON.parse(readFileSync(new URL(file, i18nDir), "utf8"));
    assert.equal(typeof data["stores.details"], "string", `${file}: missing stores.details`);
    assert.ok(data["stores.details"].trim().length > 0, `${file}: empty stores.details`);
  }
});
