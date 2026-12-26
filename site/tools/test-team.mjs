// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Tests for the dynamic, title-free team page (#288), including input
// sanitization, contribution-ranked ordering, zero-commit filtering,
// and helper card rendering:
//   node --test site/tools/test-team.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { clean, website, esc, LOGIN } from "./team.mjs";

test("clean removes control, direction and invisible characters", () => {
  assert.equal(clean("A\u202EB\u2066C\u200BD\u0000E\u2028F", 80), "A B C D E F");
  assert.equal(clean("a\u2060b\u{e0041}c", 80), "a b c");
  assert.equal(clean("  many   spaces\n\tand lines ", 80), "many spaces and lines");
  assert.equal(clean(null, 80), "");
  assert.equal(clean(42, 80), "");
});

test("clean cuts long text by characters, not bytes", () => {
  assert.equal(clean("çğışöü".repeat(10), 5), "çğış…");
  assert.equal(Array.from(clean("😀".repeat(300), 240)).length, 240);
  assert.equal(clean("short", 5), "short");
});

test("clean is idempotent", () => {
  const once = clean("x\u202Ey  z".repeat(50), 80);
  assert.equal(clean(once, 80), once);
});

test("website accepts https and bare host names only", () => {
  assert.equal(website("ozanozdil.com"), "https://ozanozdil.com/");
  assert.equal(website("https://sadikkuzu.com/linktree/"), "https://sadikkuzu.com/linktree/");
  assert.equal(website("http://example.com"), null);
  assert.equal(website("javascript:alert(1)"), null);
  assert.equal(website("https://user:pw@example.com"), null);
  assert.equal(website("https://example.com:8443/"), null);
  assert.equal(website("localhost"), null);
  assert.equal(website(""), null);
  assert.equal(website(null), null);
});

test("esc makes text safe inside elements and quoted attributes", () => {
  assert.equal(esc(`<img src=x onerror="a">&`), "&lt;img src=x onerror=&quot;a&quot;&gt;&amp;");
});

test("login rule matches GitHub's", () => {
  for (const ok of ["ozdil", "sadikkuzu", "a-b", "dependabot[bot]", "x".repeat(39)]) assert.ok(LOGIN.test(ok), ok);
  for (const bad of ["", "-a", "a-", "a--b", "a b", "a/b", "../x", "x".repeat(40), "<x>"]) assert.ok(!LOGIN.test(bad), bad);
});

test("rankedPeople orders by commits descending, keeps listed overrides, and drops unlisted zero-commit profiles", async () => {
  const { rankedPeople } = await import("./team.mjs");
  const c = {
    overrides: { bob: {}, carol: {} },
    helpers: [{ login: "claude", kind: "ai" }, { login: "dependabot[bot]", kind: "bot" }],
  };
  const s = {
    profiles: {
      alice: { name: "Alice", bio: "", website: null, avatar: "alice.jpg" },
      bob: { name: "bob", bio: "", website: null, avatar: "bob.jpg" },
      zero: { name: "Zero User", bio: "", website: null, avatar: "zero.jpg" },
      carol: { name: "Carol", bio: "", website: null, avatar: "carol.jpg" },
      tieB: { name: "Tie B", bio: "", website: null, avatar: "tieB.jpg" },
      tieA: { name: "Tie A", bio: "", website: null, avatar: "tieA.jpg" },
    },
    totals: {
      alice: 45,
      bob: 320,
      tieB: 45,
      tieA: 45,
      claude: 500,
      "dependabot[bot]": 80,
    },
  };
  const ranked = rankedPeople(c, s);
  assert.deepEqual(ranked.map((p) => p.login), ["bob", "alice", "tieA", "tieB", "carol"]);
  assert.equal(ranked[0].name, undefined);
  assert.equal(ranked[0].contributions, 320);
  assert.equal(ranked[4].contributions, 0);
  assert.ok(!ranked.some((p) => p.login === "zero"));
});

test("addContributorCounts and countLogins handle Object.prototype logins like constructor safely (#883)", async () => {
  const { addContributorCounts, countLogins, rankedPeople } = await import("./team.mjs");
  const totals = addContributorCounts(Object.create(null), [
    { login: "constructor", contributions: 5 },
    { login: "toString", contributions: 2 },
    { login: "hasOwnProperty", contributions: 1 },
    { login: "constructor", contributions: 3 },
    { type: "Anonymous", contributions: 4 },
  ]);
  assert.equal(Object.getPrototypeOf(totals), null);
  assert.equal(totals.constructor, 8);
  assert.equal(totals.toString, 2);
  assert.equal(totals.hasOwnProperty, 1);
  assert.equal(totals[""], 4);
  assert.ok(Number.isSafeInteger(totals.constructor));

  const areaCounts = countLogins(["constructor", "toString", "constructor", ""]);
  assert.equal(Object.getPrototypeOf(areaCounts), null);
  assert.equal(areaCounts.constructor, 2);
  assert.equal(areaCounts.toString, 1);
  assert.equal(areaCounts[""], 1);

  const ranked = rankedPeople(
    { overrides: {}, helpers: [] },
    {
      profiles: {
        constructor: { name: "Constructor Dev", bio: "", website: null, avatar: "constructor.jpg" },
      },
      totals,
    },
  );
  assert.equal(ranked.length, 1);
  assert.equal(ranked[0].login, "constructor");
  assert.equal(ranked[0].contributions, 8);
});

test("personCard renders real name + @handle, rank badge, up to 3 area chips, stats band, and single GitHub button; omits rank/stats for 0-commit members (#983)", async () => {
  const { personCard, displayIdentity, cardAreas, activeAreaCount } = await import("./team.mjs");
  const s = {
    profiles: {
      ozdil: { name: "Ozan Özdil", bio: "", website: "https://ozanozdil.com/", avatar: "ozdil.jpg" },
      sadikkuzu: { name: "SADIK KUZU", bio: "", website: "https://sadikkuzu.com/linktree/", avatar: "sadikkuzu.jpg" },
      carol: { name: "Carol", bio: "", website: null, avatar: "carol.jpg" },
      samecase: { name: "SameCase", bio: "", website: null, avatar: "samecase.jpg" },
    },
    totals: { ozdil: 400, sadikkuzu: 50 },
    areas: {
      docs: { ozdil: 140, sadikkuzu: 17 },
      servers: { ozdil: 100, sadikkuzu: 12 },
      android: { ozdil: 70 },
      linux: { ozdil: 50, sadikkuzu: 16 },
      cli: { sadikkuzu: 4 },
      core: { sadikkuzu: 1 },
    },
  };
  const html = personCard({}, s, { login: "ozdil", contributions: 400, profile: s.profiles.ozdil, coffee: "ozdil" }, 1, 500);
  assert.match(html, /<li class="person-slot" data-login="ozdil" data-contributions="400">/);
  assert.match(html, /<article class="person is-top">/);
  assert.match(html, /<hgroup class="person-id">\s*<h3><bdi>Ozan Özdil<\/bdi><\/h3>\s*<p class="person-handle"><bdi dir="ltr">@ozdil<\/bdi><\/p>\s*<\/hgroup>/);
  assert.doesNotMatch(html, /class="role"/, "human contributor cards must not render role titles");
  assert.doesNotMatch(html, /tm\.role\./, "human contributor cards must not reference tm.role.* keys");
  assert.match(html, /<span class="rank-badge">#1<\/span>/);
  assert.match(html, /<div class="stats-band">/);
  assert.match(html, /<dt data-i18n="tm\.col\.changes">Changes<\/dt><dd>400<\/dd>/);
  assert.match(html, /<dt data-i18n="tm\.card\.share">Share<\/dt><dd>80%<\/dd>/);
  assert.match(html, /<dt data-i18n="tm\.card\.areas">Areas<\/dt><dd>4<\/dd>/);
  assert.match(html, /<svg class="contrib-bar"[^>]*><rect class="s-rank-1" x="0" width="80" height="6"\/><\/svg>/);
  assert.equal((html.match(/href="https:\/\/github\.com\/ozdil"/g) || []).length, 1, "card footer must not duplicate the GitHub URL");
  assert.match(html, /class="btn-card-gh" href="https:\/\/github\.com\/ozdil"/);
  assert.match(html, /href="https:\/\/ozanozdil\.com\/"/);
  assert.match(html, /href="https:\/\/buymeacoffee\.com\/ozdil"/);
  assert.deepEqual(cardAreas({}, s, { login: "ozdil" }), ["docs", "servers", "android"]);
  assert.deepEqual(cardAreas({}, s, { login: "sadikkuzu", areas: ["core", "cli", "core"] }), ["core", "cli", "docs"]);
  assert.deepEqual(cardAreas({}, s, { login: "sadikkuzu", areas: ["core", "cli", "linux", "site"] }), ["core", "cli", "linux"]);
  assert.equal(activeAreaCount(s, "ozdil"), 4);
  assert.equal(activeAreaCount(s, "sadikkuzu"), 5);
  assert.equal(activeAreaCount(s, "carol"), 0);

  // Casing override replaces GitHub's all-caps profile name.
  assert.match(displayIdentity({ login: "sadikkuzu", name: "Sadık Kuzu" }, s.profiles.sadikkuzu), /Sadık Kuzu/);
  assert.doesNotMatch(displayIdentity({ login: "sadikkuzu", name: "Sadık Kuzu" }, s.profiles.sadikkuzu), /SADIK KUZU/);
  // When name matches login case-insensitively (or is empty), show @handle once.
  assert.equal(displayIdentity({ login: "samecase" }, s.profiles.samecase), `<div class="person-id"><h3><bdi dir="ltr">@samecase</bdi></h3></div>`);

  const zeroHtml = personCard({}, s, { login: "carol", contributions: 0, profile: s.profiles.carol }, 3, 500);
  assert.match(zeroHtml, /<div class="person-id"><h3><bdi dir="ltr">@carol<\/bdi><\/h3><\/div>/);
  assert.doesNotMatch(zeroHtml, /is-top/);
  assert.doesNotMatch(zeroHtml, /rank-badge/);
  assert.doesNotMatch(zeroHtml, /stats-band/);
  assert.doesNotMatch(zeroHtml, /contrib-bar/);
  assert.doesNotMatch(zeroHtml, /tm\.col\.changes/);
  assert.match(zeroHtml, /href="https:\/\/github\.com\/carol"/);
});

test("bar colours follow dynamic contribution rank and helper kind, not static titles", async () => {
  const { series } = await import("./team.mjs");
  const c = {
    overrides: {},
    helpers: [
      { login: "claude", kind: "ai" },
      { login: "dependabot[bot]", kind: "bot" },
    ],
  };
  const s = {
    profiles: {
      a: { name: "A" },
      b: { name: "B" },
    },
    totals: { a: 250, b: 40, claude: 490, "dependabot[bot]": 70 },
  };
  assert.equal(series(c, s, "a"), "s-rank-1");
  assert.equal(series(c, s, "b"), "s-contributor");
  assert.equal(series(c, s, "claude"), "s-ai");
  assert.equal(series(c, s, "dependabot[bot]"), "s-bot");
  assert.equal(series(c, s, ""), "s-other");
  assert.equal(series(c, s, "someone"), "s-other");
});

test("a team.json bio replaces the GitHub bio, escaped, under its tm.bio key (#408)", async () => {
  const { bioLine } = await import("./team.mjs");
  const own = bioLine({ login: "ozdil", bio: "Leads product, design and releases." }, { bio: "Other projects." });
  assert.equal(own, `<p class="bio" data-i18n="tm.bio.ozdil">Leads product, design and releases.</p>`);
  assert.equal(bioLine({ login: "x" }, { bio: "QA <specialist>" }), `<p class="bio" dir="auto">QA &lt;specialist&gt;</p>`);
  assert.equal(bioLine({ login: "x" }, { bio: "" }), "");
  assert.equal(bioLine({ login: "x", bio: `A <b> & "c"` }, { bio: "" }), `<p class="bio" data-i18n="tm.bio.x">A &lt;b&gt; &amp; &quot;c&quot;</p>`);
});

test("a bio in team.json must be clean, one line and not empty (#408)", async () => {
  const { badBio } = await import("./team.mjs");
  assert.equal(badBio(undefined), false);
  assert.equal(badBio("Leads product, design and releases."), false);
  assert.equal(badBio("x".repeat(240)), false);
  for (const bad of ["", " padded ", "two  spaces", "a\u202Eb", "x".repeat(241), 42, null]) assert.ok(badBio(bad), JSON.stringify(bad));
});

const scratch = (t, files) => {
  const dir = mkdtempSync(join(tmpdir(), "team-i18n-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const [name, text] of Object.entries(files)) writeFileSync(join(dir, name), text);
  return dir;
};

test("a team.json bio needs a translation in every language file (#408)", async (t) => {
  const { readLangs, missingBio, collectErrors } = await import("./team.mjs");
  const dir = scratch(t, { "en.json": JSON.stringify({ "tm.bio.x": "Leads." }), "tr.json": JSON.stringify({ "tm.bio.x": " " }), "pt-BR.json": "{}", "notes.txt": "" });
  assert.deepEqual(collectErrors(() => assert.deepEqual(missingBio(readLangs(dir), "x"), ["pt-BR", "tr"])), []);
  const real = fileURLToPath(new URL("../public/i18n/", import.meta.url));
  assert.deepEqual(collectErrors(() => assert.deepEqual(missingBio(readLangs(real), "ozdil"), [])), []);
});

test("a broken language file is reported by kind, not thrown or called untranslated (#410)", async (t) => {
  const { readLangs, collectErrors } = await import("./team.mjs");
  const dir = scratch(t, { "en.json": "{}", "de.json": "{ not json", "fr.json": "null", "it.json": "[]" });
  mkdirSync(join(dir, "es.json"));
  let langs;
  const errs = collectErrors(() => { langs = readLangs(dir); });
  assert.deepEqual(Object.keys(langs), ["en"]);
  assert.equal(errs.length, 4);
  assert.match(errs[0], /(^|[\\/])de\.json: not valid JSON$/);
  assert.match(errs[1], /(^|[\\/])es\.json: cannot be read \(EISDIR\)$/);
  assert.match(errs[2], /(^|[\\/])fr\.json: not a JSON object$/);
  assert.match(errs[3], /(^|[\\/])it\.json: not a JSON object$/);
});

test("a broken language file is reported once however many people have a bio (#410)", async (t) => {
  const { configErrors } = await import("./team.mjs");
  const orig = JSON.parse(readFileSync(new URL("../team/team.json", import.meta.url), "utf8"));
  const dir = scratch(t, { "en.json": JSON.stringify({ "tm.bio.ozdil": "A.", "tm.bio.sadikkuzu": "B." }), "de.json": "{ not json" });
  const c = structuredClone(orig);
  c.overrides.sadikkuzu.bio = "B.";
  const errs = configErrors(c, dir);
  assert.equal(errs.filter((e) => /not valid JSON/.test(e)).length, 1);
  assert.deepEqual(errs.filter((e) => /not translated/.test(e)), []);
});

test("team.json rejects roles, bad bios, unknown helpers, and preserves governance members", async () => {
  const { configErrors } = await import("./team.mjs");
  const orig = JSON.parse(readFileSync(new URL("../team/team.json", import.meta.url), "utf8"));
  const errs = (edit) => { const c = structuredClone(orig); edit(c); return configErrors(c).join("\n"); };
  assert.equal(errs(() => {}), "");
  assert.equal(Object.hasOwn(orig.overrides || {}, "zaforcan"), false, "zaforcan must not remain in team.json overrides");
  assert.equal((orig.exclude || []).includes("zaforcan"), false, "zaforcan must not be excluded if they later contribute");
  assert.equal((orig.exclude || []).includes("web-flow"), true, "web-flow must be excluded from dynamic contributor discovery");
  assert.match(errs((c) => { c.overrides.ozdil.role = "maintainer"; }), /ozdil: roles are not used/);
  assert.equal(errs((c) => { c.overrides.ozdil.name = "Ozan Özdil"; }), "");
  for (const bad of ["", " padded", "two  spaces", "a\u202Eb", "x".repeat(81), 42, null]) {
    assert.match(errs((c) => { c.overrides.ozdil.name = bad; }), /ozdil: bad name/, JSON.stringify(bad));
  }
  assert.match(errs((c) => { c.overrides.ozdil.bio = " padded"; }), /ozdil: bad bio/);
  assert.match(errs((c) => { c.overrides.sadikkuzu.bio = "Untranslated."; }), /sadikkuzu: tm\.bio\.sadikkuzu is not translated in [a-z]{2,3}(-[A-Za-z0-9]+)*\.json/);
  assert.match(errs((c) => { c.helpers[0].bio = "x"; }), /claude: only people have a bio/);
  assert.match(errs((c) => { c.helpers.push({ login: "unknown-ai", kind: "ai" }); }), /unknown-ai: unknown ai/);
  assert.match(errs((c) => { c.helpers.push({ login: "gemini", kind: "ai" }); }), /gemini: unknown ai/);
  assert.match(errs((c) => { c.helpers.push({ login: null, kind: "ai" }); }), /bad login null/);
  assert.match(errs((c) => { c.helpers.push({ kind: "ai" }); }), /bad login undefined/);
  assert.match(errs((c) => { c.helpers.push({ login: 42, kind: "bot" }); }), /bad login 42/);
  assert.match(errs((c) => { c.helpers[0].kind = "bot"; }), /claude: unknown bot/);
});

test("team.json exclude list lets contributors opt out cleanly (#883)", async () => {
  const { configErrors, rankedPeople, checkSnapshot, collectErrors } = await import("./team.mjs");
  const orig = JSON.parse(readFileSync(new URL("../team/team.json", import.meta.url), "utf8"));
  const errs = (edit) => { const c = structuredClone(orig); edit(c); return configErrors(c).join("\n"); };
  assert.equal(errs((c) => { c.exclude = ["opted-out"]; }), "");
  assert.match(errs((c) => { c.exclude = "opted-out"; }), /exclude must be an array/);
  assert.match(errs((c) => { c.exclude = ["bad login"]; }), /exclude: bad login/);
  assert.match(errs((c) => { c.exclude = ["dup-user", "dup-user"]; }), /dup-user listed twice/);
  assert.match(errs((c) => { c.exclude = ["dup-user", "Dup-User"]; }), /Dup-User listed twice/);
  assert.match(errs((c) => { c.exclude = ["claude"]; }), /claude cannot be both excluded and a helper/);
  assert.match(errs((c) => { c.exclude = ["Claude"]; }), /Claude cannot be both excluded and a helper/);
  assert.match(errs((c) => { c.exclude = ["ozdil"]; }), /ozdil cannot be both excluded and an override/);
  assert.match(errs((c) => { c.exclude = ["Ozdil"]; }), /Ozdil cannot be both excluded and an override/);

  const ranked = rankedPeople(
    { overrides: {}, helpers: [], exclude: ["opted-out"] },
    {
      profiles: {
        alice: { name: "Alice", bio: "", website: null, avatar: "alice.jpg" },
        "Opted-Out": { name: "Opted Out", bio: "", website: null, avatar: "Opted-Out.jpg" },
      },
      totals: { alice: 12, "Opted-Out": 99 },
    },
  );
  assert.deepEqual(ranked.map((p) => p.login), ["alice"]);

  const snapErrs = collectErrors(() => checkSnapshot(
    { overrides: {}, helpers: [], exclude: ["SadikKuzu"], disciplines: [] },
    {
      fetched: "2026-12-26",
      profiles: { sadikkuzu: { name: "Sadık", bio: "", website: null, avatar: "sadikkuzu.jpg", sha256: "" } },
      totals: { sadikkuzu: 5 },
      areas: {},
    },
  ));
  assert.ok(snapErrs.includes("github.json: excluded profile sadikkuzu, run --fetch"), snapErrs.join("\n"));

  const en = JSON.parse(readFileSync(new URL("../public/i18n/en.json", import.meta.url), "utf8"));
  const vi = JSON.parse(readFileSync(new URL("../public/i18n/vi.json", import.meta.url), "utf8"));
  assert.equal(en["tm.others"], "Others not listed above");
  assert.equal(vi["tm.others"], "Những người khác không được liệt kê ở trên");
  assert.match(en["tm.ai.antigravity.d"], /Others not listed above/);
  const page = readFileSync(new URL("../public/team/index.html", import.meta.url), "utf8");
  assert.doesNotMatch(page, /without a linked GitHub account/);
  const coreSection = page.slice(page.indexOf('id="core"'), page.indexOf("</table>", page.indexOf('id="core"')));
  assert.ok(coreSection.indexOf("@sadikkuzu") !== -1 && coreSection.indexOf("tm.others") !== -1);
  assert.ok(coreSection.indexOf("@sadikkuzu") < coreSection.indexOf("tm.others"), "Others not listed above must sort last in area tables");
});

test("team.json rejects a helper whose English text is missing from en.json (#598)", async (t) => {
  const { configErrors } = await import("./team.mjs");
  const orig = JSON.parse(readFileSync(new URL("../team/team.json", import.meta.url), "utf8"));
  const dir = scratch(t, {
    "en.json": JSON.stringify({
      "tm.bio.ozdil": "Leads.",
      "tm.ai.d": "Claude text.",
      "tm.bot.d": "Bot text.",
    }),
  });
  const errs = configErrors(structuredClone(orig), dir);
  assert.ok(errs.some((e) => /antigravity: tm\.ai\.antigravity\.d is missing from en\.json/.test(e)), errs.join("\n"));
  assert.ok(!errs.some((e) => /claude: tm\.ai\.d/.test(e)), errs.join("\n"));
  assert.ok(!errs.some((e) => /dependabot\[bot\]: tm\.bot\.d/.test(e)), errs.join("\n"));
});

test("each AI and automation helper renders its own name, i18n text and optional footer (#598)", async () => {
  const { helperCard } = await import("./team.mjs");
  const c = { helpers: [{ login: "claude", kind: "ai" }, { login: "antigravity", kind: "ai" }, { login: "dependabot[bot]", kind: "bot" }] };
  const s = { totals: { claude: 195, "dependabot[bot]": 9 } };

  const claude = helperCard(c, s, c.helpers[0]);
  assert.match(claude, /<h3>Claude<\/h3>/);
  assert.doesNotMatch(claude, /class="role"|tm\.role\./);
  assert.match(claude, /data-i18n="tm\.ai\.d"/);
  assert.match(claude, /<dd>195<\/dd>/);

  const agy = helperCard(c, s, c.helpers[1]);
  assert.match(agy, /<h3>Antigravity \(Gemini\)<\/h3>/);
  assert.doesNotMatch(agy, /class="role"|tm\.role\./);
  assert.match(agy, /data-i18n="tm\.ai\.antigravity\.d"/);
  assert.doesNotMatch(agy, /person-foot/);

  const bot = helperCard(c, s, c.helpers[2]);
  assert.match(bot, /<h3>Dependabot<\/h3>/);
  assert.doesNotMatch(bot, /class="role"|tm\.role\./);
  assert.match(bot, /data-i18n="tm\.bot\.d"/);
  assert.match(bot, /person-foot/);
  assert.match(bot, /<dd>9<\/dd>/);
  assert.match(bot, /https:\/\/github\.com\/apps\/dependabot/);

  const custom = helperCard(c, s, c.helpers[0], { "tm.ai.d": `A <b> & "c"` });
  assert.match(custom, /<p data-i18n="tm\.ai\.d">A &lt;b&gt; &amp; &quot;c&quot;<\/p>/);

  const page = readFileSync(new URL("../public/team/index.html", import.meta.url), "utf8");
  assert.doesNotMatch(page, /class="role"|tm\.role\./, "team/index.html must contain no role labels");
  assert.match(page, /<th scope="row"><bdi dir="ltr">@ozdil<\/bdi><\/th>/);
  assert.match(page, /<th scope="row"><bdi dir="ltr">@sadikkuzu<\/bdi><\/th>/);
  assert.match(page, /<h3><bdi>Ozan Özdil<\/bdi><\/h3>/);
  assert.match(page, /<h3><bdi>Sadık Kuzu<\/bdi><\/h3>/);
  assert.doesNotMatch(page, /SADIK KUZU/);
});

test("team.json coffee is a page name, and only on a person (#486)", async () => {
  const { configErrors } = await import("./team.mjs");
  const orig = JSON.parse(readFileSync(new URL("../team/team.json", import.meta.url), "utf8"));
  const errs = (edit) => { const c = structuredClone(orig); edit(c); return configErrors(c).join("\n"); };
  assert.equal(errs((c) => { c.overrides.sadikkuzu.coffee = "sadik_kuzu-1"; }), "");
  for (const bad of ["", "a/b", "x?y", "https://buymeacoffee.com/ozdil", "a".repeat(65), true, null, 7, " ozdil", "a\"b", "../x"])
    assert.match(errs((c) => { c.overrides.ozdil.coffee = bad; }), /ozdil: bad coffee page/, JSON.stringify(bad));
  assert.match(errs((c) => { c.helpers[0].coffee = "x"; }), /claude: only people have a coffee page/);
  assert.match(errs((c) => { c.overrides.ozdil.donate = true; }), /ozdil: "donate" is gone/);
});

test("the coffee link is a round icon link to the person's Buy Me a Coffee page, named like the GitHub link (#486)", async () => {
  const { coffeeLink } = await import("./team.mjs");
  const html = coffeeLink("ozdil");
  assert.match(html, /^<li><a class="icon-link" href="https:\/\/buymeacoffee\.com\/ozdil" rel="nofollow">/);
  assert.match(html, /<svg class="icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false"/);
  assert.match(html, /<span class="visually-hidden" lang="en">Buy Me a Coffee: <bdi>ozdil<\/bdi><\/span><\/a><\/li>$/);
});

test("only a person with a coffee page gets the coffee button on their card, last (#486)", async () => {
  const { secondaryCardLinks, coffeeLink } = await import("./team.mjs");
  const pr = { website: null };
  assert.ok(secondaryCardLinks({ login: "a", coffee: "a" }, pr).includes(coffeeLink("a")));
  assert.ok(!secondaryCardLinks({ login: "b" }, pr).some((l) => l.includes("buymeacoffee")));
  assert.equal(secondaryCardLinks({ login: "a", coffee: "a" }, pr).at(-1), coffeeLink("a"));
  assert.equal(secondaryCardLinks({ login: "c", coffee: "c" }, { website: "https://example.com" }).length, 2);
});


test("team page #join section lists all seven open contributor roles outside generated markers (#737)", () => {
  const pub = fileURLToPath(new URL("../public/", import.meta.url));
  const html = readFileSync(join(pub, "team/index.html"), "utf8");
  const css = readFileSync(join(pub, "styles.css"), "utf8");

  // Generated regions must not enclose #join, so team.mjs --write preserves it.
  const stripped = html.replace(/<!-- team:([a-z]+) -->[\s\S]*?<!-- \/team:\1 -->/g, "");
  const sec = /<section class="block" id="join">([\s\S]*?)<\/section>/.exec(stripped);
  assert.ok(sec, "expected <section class=\"block\" id=\"join\"> outside <!-- team:* --> regions");

  const expectedIds = [
    "join-security",
    "join-linux",
    "join-windows",
    "join-macos",
    "join-ios",
    "join-android",
    "join-l10n",
  ];
  const cards = [...sec[1].matchAll(/<article class="open-role" id="([^"]+)">([\s\S]*?)<\/article>/g)];
  assert.deepEqual(cards.map((m) => m[1]), expectedIds, "expected all seven open contributor role cards");

  // Every action link must disambiguate its accessible name via aria-labelledby.
  const seenNames = new Set();
  for (const [, id, body] of cards) {
    const links = [...body.matchAll(/<a\s+[^>]*aria-labelledby="([^"]+)"[^>]*><span\s+id="([^"]+)"/g)];
    assert.equal(links.length, 2, `${id}: expected two action links with aria-labelledby`);
    for (const [, refs, spanId] of links) {
      const ids = refs.trim().split(/\s+/);
      assert.equal(ids[0], spanId, `${id}: accessible name must start with visible label #${spanId}`);
      assert.ok(ids.length >= 2, `${id}: aria-labelledby must append role context`);
      for (const ref of ids) assert.ok(html.includes(`id="${ref}"`), `${id}: missing referenced id #${ref}`);
      assert.ok(!seenNames.has(refs), `duplicate aria-labelledby target set ${refs}`);
      seenNames.add(refs);
    }
  }

  // Every tm.open.* key on the page must be translated in all 35 locales.
  const keys = new Set([...html.matchAll(/\bdata-i18n="(tm\.open\.[^"]+)"/g)].map((m) => m[1]));
  assert.ok(keys.size >= 20, `expected tm.open.* keys, found ${keys.size}`);
  const i18nDir = join(pub, "i18n");
  const files = readdirSync(i18nDir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35, "expected 35 locale catalogs");
  for (const file of files) {
    const data = JSON.parse(readFileSync(join(i18nDir, file), "utf8"));
    for (const k of keys) {
      assert.equal(typeof data[k], "string", `${file}: missing ${k}`);
      assert.ok(data[k].trim().length > 0, `${file}: empty ${k}`);
    }
    // ADR 0009 leaves the iOS/macOS UI toolkit undecided; never claim SwiftUI is settled.
    for (const k of ["tm.open.ios.d", "tm.open.mac.d"]) {
      assert.doesNotMatch(data[k], /SwiftUI/i, `${file}: ${k} must not claim SwiftUI before ADR 0009 UI decision`);
      assert.match(data[k], /ADR 0009/, `${file}: ${k} should reference ADR 0009`);
    }
  }
  assert.doesNotMatch(sec[1], /SwiftUI/i, "#join HTML must not claim SwiftUI before ADR 0009 UI decision");
  assert.doesNotMatch(sec[1], /reproducible/i, "#join HTML must not claim reproducible packages without CI verification");

  // Subgrid cards must declare a same-cascade explicit row-track fallback.
  assert.match(css, /\.open-role\s*\{[^}]*grid-template-rows:\s*auto 1fr auto auto;\s*grid-template-rows:\s*subgrid;/);
});

test("redesigned team cards keep subgrid fallbacks, Mineral tokens, and 35-locale stats labels (#983)", () => {
  const pub = fileURLToPath(new URL("../public/", import.meta.url));
  const css = readFileSync(join(pub, "styles.css"), "utf8");
  assert.match(css, /\.person-slot\s*\{[^}]*grid-template-rows:\s*auto 1fr auto auto;\s*grid-template-rows:\s*subgrid;/);
  assert.doesNotMatch(css, /\.person-slot\s*\{[^}]*container(?:-type)?\s*:/, "layout containment on a subgrid collapses subgrid to none");
  assert.match(css, /\.person\s*\{[^}]*grid-template-rows:\s*auto 1fr auto auto;\s*grid-template-rows:\s*subgrid;/);
  assert.doesNotMatch(css, /\.person\s*\{[^}]*container(?:-type)?\s*:/, "layout containment on a subgrid collapses subgrid to none");
  assert.match(css, /\.person-head\s*\{[^}]*container:\s*person-head \/ inline-size;/);
  assert.match(css, /\.stats-band\s*\{[^}]*container:\s*stats-band \/ inline-size;/);
  assert.match(css, /\.stats-cols\s*>\s*div\s*\{[^}]*justify-content:\s*flex-end;/);
  assert.match(css, /@container stats-band \(inline-size <= 24rem\)\s*\{[^}]*grid-template-columns:\s*repeat\(3,\s*minmax\(0,\s*auto\)\);[^}]*justify-content:\s*space-between;/);
  assert.match(css, /@container person-head \(inline-size <= 20rem\)\s*\{\s*\.avatar:not\(\.avatar-sign\)/);
  assert.match(css, /@media \(forced-colors: active\)[\s\S]*?\.share,\s*\.contrib-bar\s*\{\s*display:\s*none;\s*\}/);

  const defined = new Set([...css.matchAll(/(--[a-z0-9-]+)\s*:/gi)].map((m) => m[1]));
  const cardSlice = css.slice(css.indexOf("/* People: ranked by commit count"), css.indexOf("/* Disciplines:"));
  for (const [, name] of cardSlice.matchAll(/var\((--[a-z0-9-]+)\)/gi)) {
    assert.ok(defined.has(name), `undefined CSS custom property ${name} in team card styles`);
  }

  const i18nDir = join(pub, "i18n");
  const files = readdirSync(i18nDir).filter((f) => f.endsWith(".json")).sort();
  assert.equal(files.length, 35, "expected 35 locale catalogs");
  for (const file of files) {
    const data = JSON.parse(readFileSync(join(i18nDir, file), "utf8"));
    for (const k of ["tm.card.areas", "tm.card.share"]) {
      assert.equal(typeof data[k], "string", `${file}: missing ${k}`);
      assert.ok(data[k].trim().length > 0, `${file}: empty ${k}`);
    }
  }
});
