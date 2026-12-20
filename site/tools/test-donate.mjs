// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-donate.mjs
//
// The /donate/ page sets no funding goal or yearly budget target (#636):
// donations are spent only as funds arrive, in priority order. These checks
// guard the no-goal structure, keyboard-accessible table wrappers, and
// 35-language completeness of every key on the page.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const pub = new URL("../public/", import.meta.url).pathname;
const html = readFileSync(join(pub, "donate/index.html"), "utf8");
const css = readFileSync(join(pub, "styles.css"), "utf8");

test("donate page has no funding progress bar, yearly total row, or dead .goal styles (#636)", () => {
  assert.doesNotMatch(html, /<progress\b/i, "donate page must not render a goal progress bar");
  assert.doesNotMatch(html, /<tfoot\b/i, "donate cost table must not sum items into a yearly total");
  assert.doesNotMatch(css, /\.goal\b/, "unused .goal progress styles should stay removed");
});

test("donate summary shows the two-card raised/spent grid and no third goal card (#636)", () => {
  const m = /<dl class="costs costs-2">([\s\S]*?)<\/dl>/.exec(html);
  assert.ok(m, "expected a two-column <dl class=\"costs costs-2\"> summary");
  const cards = [...m[1].matchAll(/<div>\s*<dt\b/g)];
  assert.equal(cards.length, 2, "summary should contain only raised and spent cards");
  assert.match(css, /\.costs\.costs-2\s*\{[^}]*repeat\(2,/);
});

test("every scrollable table wrapper on /donate/ is a keyboard-focusable named region (#636)", () => {
  const wrappers = [...html.matchAll(/<div class="compare-wrap"([^>]*)>/g)];
  assert.equal(wrappers.length, 3, "expected ledger, priority costs, and relay tables");
  for (const [, attrs] of wrappers) {
    assert.match(attrs, /\btabindex="0"/, `missing tabindex="0" on ${attrs}`);
    assert.match(attrs, /\brole="region"/, `missing role="region" on ${attrs}`);
    const ref = /\baria-labelledby="([^"]+)"/.exec(attrs);
    assert.ok(ref, `missing aria-labelledby on ${attrs}`);
    assert.ok(html.includes(`id="${ref[1]}"`), `aria-labelledby target #${ref[1]} not found`);
  }
});

test("every donate page key is translated in all 35 locales and removed goal keys stay absent (#636)", () => {
  const keys = new Set(["meta.donate.title", "meta.donate.desc"]);
  for (const [, k] of html.matchAll(/\bdata-i18n="([^"]+)"/g)) keys.add(k);
  for (const [, k] of html.matchAll(/\bdata-i18n-label="([^"]+)"/g)) keys.add(k);

  const removed = [
    "don.raised.t3",
    "don.raised.d3",
    "don.raised.goal",
    "don.col.year",
    "don.m.1420",
    "don.total",
    "don.total.c",
  ];
  const i18nDir = join(pub, "i18n");
  const files = readdirSync(i18nDir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35, "expected 35 locale catalogs");
  for (const file of files) {
    const data = JSON.parse(readFileSync(join(i18nDir, file), "utf8"));
    for (const k of keys) {
      assert.equal(typeof data[k], "string", `${file}: missing ${k}`);
      assert.ok(data[k].trim().length > 0, `${file}: empty ${k}`);
    }
    for (const old of removed) {
      assert.equal(old in data, false, `${file}: stale goal key ${old} must be removed`);
    }
  }
});

test("monthly donation ledger includes November 2026 in sync with docs/bagis-dokumu.md (#738)", () => {
  const repoLedger = readFileSync(new URL("../../docs/bagis-dokumu.md", import.meta.url), "utf8");
  const novDesc =
    "No donations received and no shared infrastructure charges; maintainers personally covered top-tier Google AI Ultra (Gemini) and Claude subscriptions";
  assert.ok(
    html.includes(
      `<th scope="row" data-i18n="don.ledger.m2">November 2026</th><td data-i18n="don.free">0 USD</td><td data-i18n="don.free">0 USD</td><td data-i18n="don.ledger.m2.w">${novDesc}</td>`,
    ),
    "donate/index.html November 2026 row must match docs/bagis-dokumu.md",
  );
  assert.match(html, /data-i18n="don\.ledger\.m1">October 2026<\/th>/);
  assert.ok(
    repoLedger.includes(`| November 2026 | 0 USD | 0 USD | ${novDesc} |`),
    "docs/bagis-dokumu.md November 2026 row must match donate/index.html",
  );
  assert.match(repoLedger, /\|\s*October 2026\s*\|\s*0 USD\s*\|\s*39\.20 USD\s*\|/);
});

test("donate priority table includes price-free test and development hardware row", () => {
  assert.ok(
    html.includes(
      '<th scope="row" data-i18n="don.b10">Test and development hardware</th><td data-i18n="don.b10.f">Physical computers, phones, tablets, watches and handhelds (Mac, iPhone, iPad, Windows, Steam Deck and Wear OS) used to build and test native apps on real devices. Bought only as donations allow, or contributed directly as test hardware.</td><td class="when" data-i18n="don.b9.w">As donations allow</td><td class="cost" data-i18n="don.flex">No fixed amount</td>',
    ),
    "expected don.b10 hardware row reusing don.b9.w and don.flex with no fixed amount",
  );
});

test("funding.json mirrors price-free test and development hardware plan in priority order (#912)", () => {
  const manifest = JSON.parse(readFileSync(join(pub, "funding.json"), "utf8"));
  const plans = manifest.funding?.plans;
  assert.ok(Array.isArray(plans), "expected funding.plans array in site/public/funding.json");

  const aiIdx = plans.findIndex((p) => p.guid === "ai-development-tools");
  const hwIdx = plans.findIndex((p) => p.guid === "test-development-hardware");
  const auditIdx = plans.findIndex((p) => p.guid === "independent-security-audit");

  assert.notEqual(aiIdx, -1, "expected ai-development-tools plan in funding.json");
  assert.notEqual(hwIdx, -1, "expected test-development-hardware plan in funding.json");
  assert.notEqual(auditIdx, -1, "expected independent-security-audit plan in funding.json");
  assert.equal(hwIdx, aiIdx + 1, "test-development-hardware should immediately follow ai-development-tools");
  assert.ok(hwIdx < auditIdx, "test-development-hardware should precede independent-security-audit");

  const hw = plans[hwIdx];
  assert.equal(hw.status, "active");
  assert.equal(hw.amount, 0);
  assert.equal(hw.currency, "USD");
  assert.equal(hw.frequency, "one-time");
});

