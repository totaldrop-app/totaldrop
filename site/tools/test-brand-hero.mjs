// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-brand-hero.mjs
//
// Verifies the Monochrome Ink Beam Drop brand identity, social/press kit
// asset coverage, and confirms the retired Phone-to-PC fluid-physics drop
// animation stays removed across markup, scripts, styles, and all 35 locales
// (ADR 0030, #985).
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const root = new URL("../../", import.meta.url).pathname;
const pub = join(root, "site", "public");
const tools = join(root, "site", "tools");
const read = (...parts) => readFileSync(join(...parts), "utf8");

const BEAM_DROP_PATH =
  "M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z";

test("Beam Drop canonical path and Monochrome Ink tokens are consistent across site files", () => {
  const mustContainBeamDrop = [
    join(pub, "favicon.svg"),
    join(pub, "index.html"),
    join(pub, "brand", "index.html"),
    join(pub, "download", "index.html"),
    join(pub, "donate", "index.html"),
    join(pub, "roadmap", "index.html"),
    join(pub, "team", "index.html"),
    join(pub, "r", "index.html"),
    join(pub, "404.html"),
    join(pub, "privacy.html"),
    join(tools, "privacy.mjs"),
    join(tools, "favicons.mjs"),
    join(tools, "brand-files.mjs"),
  ];
  for (const file of mustContainBeamDrop) {
    const text = read(file);
    assert.ok(text.includes(BEAM_DROP_PATH), `${file}: missing canonical Beam Drop path`);
    assert.ok(!text.includes("M55 15H97V57A42"), `${file}: legacy Kose path remains`);
    assert.ok(!text.includes("M56 12C62 21"), `${file}: superseded Flow path remains`);
  }

  const css = read(pub, "styles.css");
  assert.match(css, /--mark:\s*#14161D;/, "styles.css light --mark is Obsidian Ink #14161D");
  assert.match(css, /--mark:\s*#F2F4F8;/, "styles.css dark --mark is Chalk White #F2F4F8");
  assert.doesNotMatch(css, /#6D4AE0|#A68BFF/i, "styles.css removes legacy violet mark tokens");
  assert.match(
    css,
    /\.bk-social-prev img\s*\{[^}]*height:\s*auto;/,
    "styles.css preserves aspect ratio on .bk-social-prev img at 320 px",
  );

  const fav = read(pub, "favicon.svg");
  assert.match(fav, /#14161D/, "favicon.svg uses Obsidian Ink on light");
  assert.match(fav, /#F2F4F8/, "favicon.svg uses Chalk White on dark");
});

test("brand page publishes all 11 Monochrome Ink social/press PNGs plus OpenGraph preview with localized buttons", () => {
  const brandHtml = read(pub, "brand", "index.html");
  const expected = [
    "/brand/files/totaldrop-avatar-dark.png",
    "/brand/files/totaldrop-avatar-light.png",
    "/brand/files/totaldrop-banner-x-dark.png",
    "/brand/files/totaldrop-banner-x-light.png",
    "/brand/files/totaldrop-banner-facebook-dark.png",
    "/brand/files/totaldrop-banner-facebook-light.png",
    "/brand/files/totaldrop-social-square-dark.png",
    "/brand/files/totaldrop-social-portrait-dark.png",
    "/brand/files/totaldrop-social-vertical-dark.png",
    "/brand/files/totaldrop-press-card-dark.png",
    "/brand/files/totaldrop-press-card-light.png",
    "/social-preview.png",
  ];
  for (const rel of expected) {
    assert.ok(existsSync(join(pub, rel.slice(1))), `missing rendered asset: ${rel}`);
    assert.ok(brandHtml.includes(`href="${rel}"`), `brand/index.html missing download link for ${rel}`);
  }
  // Social download Dark/Light labels are localized via bk.col.dark / bk.col.light.
  const socialSection = brandHtml.slice(brandHtml.indexOf('id="social-kit"'));
  assert.doesNotMatch(socialSection, />(?:Dark|Light) · \d+</, "social kit download labels must be localized");
  assert.equal((socialSection.match(/data-i18n="bk\.col\.dark"/g) || []).length, 4);
  assert.equal((socialSection.match(/data-i18n="bk\.col\.light"/g) || []).length, 4);
});

test("retired Phone-to-PC drop animation is absent from pages, JS, CSS, and all 35 locales (#985)", () => {
  const forbidden = /data-drop-sim|data-drop-replay|hero-stage-btn|hero-replay-cue|td-drop|td-ripple|td-halo|hw-body|hw-screen|hw-stand|bk-timeline|id="motion"|href="#motion"/;
  for (const rel of ["index.html", "brand/index.html", "app.js", "styles.css"]) {
    assert.doesNotMatch(read(pub, rel), forbidden, `${rel}: retired drop-sim artifact remains`);
  }
  const indexHtml = read(pub, "index.html");
  assert.match(indexHtml, /<div class="code-card">/, "homepage hero keeps the Mineral v2 transfer-code card");

  const i18nDir = join(pub, "i18n");
  const files = readdirSync(i18nDir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35, "expected 35 locale catalogs");
  for (const file of files) {
    const data = JSON.parse(read(i18nDir, file));
    for (const key of Object.keys(data)) {
      assert.ok(key !== "hero.replay" && !key.startsWith("bk.mo."), `${file}: stale key ${key}`);
    }
  }
});

test("brand specimen grids compact cleanly on phones without shrinking #social-kit banners (#1000)", () => {
  const css = read(pub, "styles.css");
  const grid4 = css.match(/\.bk-grid-4\s*\{\s*grid-template-columns:\s*repeat\(auto-fill,\s*minmax\(min\(100%,\s*([\d.]+)rem\),\s*1fr\)\);/);
  assert.ok(grid4, ".bk-grid-4 uses fluid auto-fill minmax track");
  assert.ok(Number(grid4[1]) >= 12, `.bk-grid-4 desktop minimum (${grid4[1]}rem) must be >= 12rem`);

  const mobileRe = /@media\s*\(max-width:\s*40rem\)\s*\{([^}]*\.bk-stage[\s\S]*?\n)\}/;
  const mobileMatch = css.match(mobileRe);
  assert.ok(mobileMatch, "mobile @media (max-width: 40rem) rule compacts .bk-stage");
  assert.match(mobileMatch[1], /\.bk-stage\s*\{[^}]*min-height:\s*8rem/);
  const mobileGrid4 = mobileMatch[1].match(/\.bk-grid-4\s*\{\s*grid-template-columns:\s*repeat\(auto-fill,\s*minmax\(min\(100%,\s*([\d.]+)rem\),\s*1fr\)\);/);
  assert.ok(mobileGrid4 && Number(mobileGrid4[1]) <= 9, "mobile @media (max-width: 40rem) compacts .bk-grid-4 to <= 9rem");
  assert.match(mobileMatch[1], /\.bk-donts\s+\.bk-stage\s*\{[^}]*min-height:\s*6\.5rem/);
  assert.match(mobileMatch[1], /#files\s+\.bk-files\s*\{/, "#files grid compaction is scoped to #files");
  assert.doesNotMatch(mobileMatch[1], /#social-kit/, "#social-kit banners stay single-column on mobile");

  // Ensure the mobile compaction block follows base .bk-stage / .bk-donts .bk-stage
  // rules and precedes .bk-social-prev so neither is silently overridden.
  const mediaIndex = mobileMatch.index;
  const baseStageIndex = css.indexOf("\n.bk-stage {");
  const baseDontsStageIndex = css.indexOf("\n.bk-donts .bk-stage {");
  const socialPrevIndex = css.indexOf("\n.bk-social-prev {");
  assert.ok(baseStageIndex !== -1 && baseStageIndex < mediaIndex, "mobile media query must follow base .bk-stage");
  assert.ok(baseDontsStageIndex !== -1 && baseDontsStageIndex < mediaIndex, "mobile media query must follow base .bk-donts .bk-stage");
  assert.ok(socialPrevIndex !== -1 && mediaIndex < socialPrevIndex, "mobile media query must precede .bk-social-prev");
  const afterMedia = css.slice(mediaIndex + mobileMatch[0].length);
  assert.doesNotMatch(afterMedia, /(?:^|\n)\s*\.bk-stage\s*\{[^}]*min-height:/, "no later .bk-stage rule resets min-height");
  assert.doesNotMatch(afterMedia, /(?:^|\n)\s*\.bk-donts\s+\.bk-stage\s*\{[^}]*min-height:/, "no later .bk-donts .bk-stage rule resets min-height");
});
