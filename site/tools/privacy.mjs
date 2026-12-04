// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Validates and renders the privacy policy pages, one per site language (#207, #513):
//   node site/tools/privacy.mjs   check (CI): sources, hashes, shape, i18n keys, rendered HTML
//
// The text of each language is site/privacy/<tag>.html, the inside of its
// <article>. English is the authoritative text and is served at /privacy;
// every other language at /privacy/<tag>, saying that the English version
// applies (and, until a native speaker has reviewed it, that it is a
// draft). The header, footer and those notes come from i18n/<tag>.json.
// site/tools/build.mjs renders these pages into site/dist/ (and stamps
// /styles.css?v=<hash> onto them) so generated HTML is not committed to git.
//
// Each translation must have the same shape as English: the same headings,
// paragraphs and list items in the same order, the same links, the same
// <code> text, every number of the English text (versions, durations,
// dates) and the same Linux paths. A translation that drops a paragraph or
// a server name, or keeps last version's numbers, fails.
//
// Each translation starts with <!-- Translated from en.html <hash>. -->,
// the first 12 hex digits of the SHA-256 of site/privacy/en.html. When the
// English text changes, the hash no longer matches and every translation
// fails until it is brought up to date and its hash renewed: a change that
// keeps the shape (a reworded sentence) cannot leave a translation behind.
// Tested by: node --test site/tools/test-privacy.mjs
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, existsSync, realpathSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const pub = join(root, "site", "public");
const src = join(root, "site", "privacy");

export const SITE = "https://totaldrop.app";
export const KEYS = [
  "skip",
  "nav.home",
  "nav.label",
  "nav.why",
  "nav.security",
  "nav.download",
  "lang.label",
  "lang.draft",
  "foot.line",
  "meta.privacy.title",
  "meta.privacy.desc",
  "privacy.langs",
  "privacy.official",
  "privacy.english",
];
export const MARKER = /^<!-- Translated from en\.html ([0-9a-f]{12})\. -->\n/;

const RTL_SCRIPTS = ["Arab", "Hebr", "Thaa", "Syrc", "Nkoo", "Adlm", "Rohg", "Mand", "Samr"];
const isRtl = (tag) => RTL_SCRIPTS.includes(new Intl.Locale(tag).maximize().script);
const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

// Version numbers ("0.3.0-beta.2") and code examples ("7-harbor-rocket"):
// checked by shape() and kept left-to-right on right-to-left pages.
const VERSION = /\d+\.\d+\.\d+(?:-[a-z]+\.\d+)?/g;
const LTR_RUN = /\d+\.\d+\.\d+(?:-[a-z]+\.\d+)?|\d+-[a-z]+-[a-z]+/g;

function loadLangMeta(publicDir = pub) {
  const langbox = { Intl };
  vm.runInNewContext(readFileSync(join(publicDir, "lang.js"), "utf8"), langbox);
  const { LANGUAGES, REVIEWED } = langbox.TDLang;
  // Convert vm-realm arrays to main-realm arrays so node:test deepEqual works cleanly.
  const languages = Array.from(LANGUAGES, (entry) => Array.from(entry));
  const reviewed = Array.from(REVIEWED);
  const tags = languages.map((l) => l[0]);
  const nameOf = Object.fromEntries(languages);
  return { LANGUAGES: languages, REVIEWED: reviewed, tags, nameOf };
}

let cachedDefaultLangs = null;
function defaultLangs() {
  if (!cachedDefaultLangs) cachedDefaultLangs = loadLangMeta(pub);
  return cachedDefaultLangs;
}

export const privacyPath = (tag) => (tag === "en" ? "/privacy" : `/privacy/${tag}`);
export const privacyRelFile = (tag) => (tag === "en" ? "privacy.html" : `privacy/${tag}.html`);
export const privacyUrl = (tag) => SITE + privacyPath(tag);

// Deterministic sitemap order: English /privacy first, then the remaining 34
// languages in lang.js LANGUAGES order.
export function privacyAddresses(tags = defaultLangs().tags) {
  return [privacyUrl("en"), ...tags.filter((t) => t !== "en").map((t) => privacyUrl(t))];
}

// Shape of an article: its block elements in order, its links, its code,
// its version numbers, every number in it, and its Linux paths.
export function shape(html) {
  const text = html.replace(/<[^>]*>/g, " ");
  return {
    blocks: [...html.matchAll(/<(h1|h2|p|ul|li)\b[^>]*>/g)].map((m) => m[1]),
    classes: [...html.matchAll(/<(?:h1|h2|p|ul|li)\b[^>]*class="([^"]+)"/g)].map((m) => m[1]),
    links: [...html.matchAll(/href="([^"]*)"/g)].map((m) => m[1]),
    em: [String((html.match(/<em>/g) || []).length)],
    code: [...html.matchAll(/<code>([^<]*)<\/code>/g)].map((m) => m[1]),
    versions: [...html.matchAll(VERSION)].map((m) => m[0]),
    numbers: [...text.replace(VERSION, " ").matchAll(/\d+/g)].map((m) => m[0]).sort(),
    paths: [...html.matchAll(/<em>(~\/[^<]*)<\/em>/g)].map((m) => m[1]),
  };
}

export function lint(tag, html) {
  const errors = [];
  // Only the markup the English text uses, written plainly.
  for (const m of html.matchAll(/<\/?([a-zA-Z0-9]+)([^>]*)>/g)) {
    if (!["h1", "h2", "p", "ul", "li", "a", "code", "em"].includes(m[1])) {
      errors.push(`site/privacy/${tag}.html: <${m[1]}> is not allowed`);
    }
    const attrs = m[2].trim();
    if (attrs && !/^(class="(eyebrow|lead)"|href="(mailto:privacy@totaldrop\.app|https:\/\/www\.cloudflare\.com\/privacypolicy\/)")$/.test(attrs)) {
      errors.push(`site/privacy/${tag}.html: attribute ${attrs} is not allowed`);
    }
  }
  if (/<script|on[a-z]+=|javascript:/i.test(html)) errors.push(`site/privacy/${tag}.html: script`);
  if (/[\u200e\u200f\u061c\u202a-\u202e\u2066-\u2069]/.test(html)) errors.push(`site/privacy/${tag}.html: invisible direction characters`);
  if (/&(?!amp;|lt;|gt;|quot;|nbsp;)/.test(html)) errors.push(`site/privacy/${tag}.html: unescaped &`);
  return errors;
}

export function renderPrivacyPage(tag, body, dict, enDict, langMeta = defaultLangs()) {
  const { tags, nameOf, REVIEWED } = langMeta;
  const d = dict || {};
  const en = enDict || {};
  // A string missing from this language shows in English, marked as such.
  const has = (k) => typeof d[k] === "string" && d[k] !== "";
  const s = (k) => (has(k) ? d[k] : en[k]);
  const text = (k) => (has(k) || tag === "en" ? esc(d[k] || en[k]) : `<span lang="en" dir="ltr">${esc(en[k])}</span>`);
  const dir = isRtl(tag) ? "rtl" : "ltr";
  const url = privacyUrl(tag);
  const alternates = tags.map((t) => `  <link rel="alternate" hreflang="${t}" href="${privacyUrl(t)}">`).join("\n");
  const others = tags.map((t) => {
    const cur = t === tag ? ' aria-current="page"' : "";
    const tdir = isRtl(t) === isRtl(tag) ? "" : ` dir="${isRtl(t) ? "rtl" : "ltr"}"`;
    return `        <li><a href="${privacyPath(t)}" lang="${t}" hreflang="${t}"${tdir}${cur}>${esc(nameOf[t])}</a></li>`;
  }).join("\n");
  let note = "";
  if (tag !== "en") {
    const draft = REVIEWED.includes(tag) ? "" : text("lang.draft") + " ";
    note = `      <p class="lang-note" role="note">${draft}${text("privacy.official")} <a href="/privacy" hreflang="en">${text("privacy.english")}</a></p>\n`;
  }
  // In right-to-left text the bidi algorithm reorders the pieces of a Latin
  // version number or code ("0.3.0-beta.2" shows as "beta.2-0.3.0"), so they
  // and the file paths in <em> are isolated as left-to-right runs. <code> is
  // isolated by styles.css. Only text between tags is touched.
  let content = body;
  if (dir === "rtl") {
    content = content
      .replace(/<em>/g, '<em dir="ltr">')
      .replace(/>([^<]*)</g, (_, t) => ">" + t.replace(LTR_RUN, '<bdi dir="ltr">$&</bdi>') + "<");
  }
  const indented = content.trim().split("\n").map((l) => (l ? "      " + l.replace(/^ {6}/, "") : l)).join("\n");
  return `<!doctype html>
<!-- Generated by site/tools/build.mjs from site/privacy/${tag}.html; edit site/privacy/ instead. -->
<html lang="${tag}" dir="${dir}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${esc(s("meta.privacy.title"))}</title>
  <meta name="description" content="${esc(s("meta.privacy.desc"))}">
  <meta name="color-scheme" content="light dark">
  <meta name="text-scale" content="scale">
  <meta name="theme-color" content="#F7F7F5" media="(prefers-color-scheme: light)">
  <meta name="theme-color" content="#0F1116" media="(prefers-color-scheme: dark)">
  <link rel="canonical" href="${url}">
${alternates}
  <link rel="alternate" hreflang="x-default" href="${SITE}/privacy">
  <meta property="og:title" content="${esc(s("meta.privacy.title"))}">
  <meta property="og:description" content="${esc(s("meta.privacy.desc"))}">
  <meta property="og:url" content="${url}">
  <meta property="og:type" content="website">
  <meta property="og:image" content="${SITE}/social-preview.png">
  <meta property="og:image:type" content="image/png">
  <meta property="og:image:width" content="1280">
  <meta property="og:image:height" content="640">
  <meta name="twitter:card" content="summary_large_image">
  <link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48">
  <link rel="icon" href="/favicon.svg" type="image/svg+xml">
  <link rel="apple-touch-icon" href="/apple-touch-icon.png">
  <link rel="preload" href="/fonts/bricolage-grotesque-latin-800-normal.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="preload" href="/fonts/atkinson-hyperlegible-latin-400-normal.woff2" as="font" type="font/woff2" fetchpriority="low" crossorigin>
  <link rel="stylesheet" href="/styles.css">
</head>
<body>
  <a class="skip" href="#main">${text("skip")}</a>

  <header class="top">
    <a class="brand" href="${SITE}/" aria-label="${esc(s("nav.home"))}">
      <svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="M55 15H97V57A42 42 0 1 1 55 15Z"/></svg>
      <span>TotalDrop</span>
    </a>
    <nav class="top-nav top-nav-links" aria-label="${esc(s("nav.label"))}">
      <a href="${SITE}/#why">${text("nav.why")}</a>
      <a href="${SITE}/#security">${text("nav.security")}</a>
      <a class="nav-dl" href="https://download.totaldrop.app/"><svg class="nav-dl-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v11M7 10l5 5 5-5M5 20h14"/></svg><span>${text("nav.download")}</span></a>
    </nav>
    <nav class="top-nav top-nav-keep" aria-label="${esc(s("lang.label"))}">
      <a href="#languages">${text("lang.label")}</a>
    </nav>
  </header>

  <main id="main" class="prose">
    <article lang="${tag}">
${note}${indented}
    </article>

    <nav class="lang-list" id="languages" aria-labelledby="languages-title">
      <h2 id="languages-title">${text("privacy.langs")}</h2>
      <ul>
${others}
      </ul>
    </nav>
  </main>

  <footer class="foot">
    <p>${text("foot.line")}</p>
    <p class="foot-links"><a href="${SITE}/">totaldrop.app</a> <a href="mailto:privacy@totaldrop.app">privacy@totaldrop.app</a></p>
  </footer>
</body>
</html>
`;
}

export function checkPrivacy({
  publicDir = pub,
  privacyDir = src,
  checkNoCommitted = true,
  checkSitemap = true,
} = {}) {
  const errors = [];
  const pages = [];
  const langMeta = publicDir === pub ? defaultLangs() : loadLangMeta(publicDir);
  const { tags } = langMeta;

  let enDict = {};
  try {
    enDict = JSON.parse(readFileSync(join(publicDir, "i18n", "en.json"), "utf8"));
  } catch (e) {
    errors.push(`en.json: ${e.message}`);
  }
  for (const k of KEYS) {
    if (typeof enDict[k] !== "string" || !enDict[k]) errors.push(`en.json: \`${k}\` is missing`);
  }

  const sources = existsSync(privacyDir)
    ? readdirSync(privacyDir).filter((f) => f.endsWith(".html")).map((f) => f.replace(/\.html$/, "")).sort()
    : [];
  if (JSON.stringify(sources) !== JSON.stringify([...tags].sort())) {
    errors.push(`site/privacy/ has ${sources.join(" ")}; lang.js lists ${[...tags].sort().join(" ")}`);
  }

  const enPath = join(privacyDir, "en.html");
  const enBody = existsSync(enPath) ? readFileSync(enPath, "utf8") : "";
  const want = shape(enBody);
  const enHash = createHash("sha256").update(enBody).digest("hex").slice(0, 12);

  for (const tag of tags) {
    const p = join(privacyDir, `${tag}.html`);
    if (!existsSync(p)) continue;
    let body = readFileSync(p, "utf8");
    if (tag !== "en") {
      const m = MARKER.exec(body);
      if (!m) errors.push(`site/privacy/${tag}.html: first line must be <!-- Translated from en.html ${enHash}. -->`);
      else if (m[1] !== enHash) errors.push(`site/privacy/${tag}.html: translated from en.html ${m[1]}, but en.html is now ${enHash}; update the translation, then its hash`);
      body = body.replace(MARKER, "");
    }
    errors.push(...lint(tag, body));
    const got = shape(body);
    // Every number of the English text must be there (as often): a language
    // may add some, writing "November" as 11 or "third" as 3, but not lose or
    // change one.
    const left = [...got.numbers];
    const lost = want.numbers.filter((n) => {
      const i = left.indexOf(n);
      if (i < 0) return true;
      left.splice(i, 1);
      return false;
    });
    if (lost.length) errors.push(`site/privacy/${tag}.html: numbers of the English text missing: ${lost.join(" ")}`);
    for (const k of Object.keys(want)) {
      if (k === "numbers") continue;
      if (JSON.stringify(got[k]) !== JSON.stringify(want[k])) {
        errors.push(`site/privacy/${tag}.html: ${k} differ from English\n  en: ${want[k].join(" | ")}\n  ${tag}: ${got[k].join(" | ")}`);
      }
    }
    let d = {};
    try {
      d = JSON.parse(readFileSync(join(publicDir, "i18n", `${tag}.json`), "utf8"));
    } catch (e) {
      errors.push(`${tag}.json: ${e.message}`);
    }
    const url = privacyUrl(tag);
    const relFile = privacyRelFile(tag);
    const html = renderPrivacyPage(tag, body, d, enDict, langMeta);
    if (!html.includes(`<link rel="canonical" href="${url}">`)) errors.push(`${relFile}: missing canonical ${url}`);
    for (const meta of [
      `<meta property="og:image" content="${SITE}/social-preview.png">`,
      '<meta property="og:image:type" content="image/png">',
      '<meta property="og:image:width" content="1280">',
      '<meta property="og:image:height" content="640">',
      '<meta name="twitter:card" content="summary_large_image">',
    ]) {
      if (!html.includes(meta)) errors.push(`${relFile}: missing ${meta}`);
    }
    if (html.includes('property="og:image:alt"')) errors.push(`${relFile}: must not declare untranslated og:image:alt`);
    if (!html.includes('<link rel="stylesheet" href="/styles.css">')) errors.push(`${relFile}: must declare bare /styles.css`);
    if (/<script\b/i.test(html)) errors.push(`${relFile}: must not contain <script> tags`);
    if (isRtl(tag)) {
      if (want.versions.length > 0 && !html.includes('<bdi dir="ltr">')) errors.push(`${relFile}: RTL page missing <bdi dir="ltr"> isolation`);
      if (want.paths.length > 0 && !html.includes('<em dir="ltr">')) errors.push(`${relFile}: RTL page missing <em dir="ltr"> isolation`);
    }
    pages.push({ tag, relFile, url, html });
  }

  if (checkNoCommitted) {
    if (existsSync(join(publicDir, "privacy.html"))) {
      errors.push("site/public/privacy.html must not be committed; site/tools/build.mjs generates privacy pages into site/dist/");
    }
    if (existsSync(join(publicDir, "privacy"))) {
      errors.push("site/public/privacy/ must not be committed; site/tools/build.mjs generates privacy pages into site/dist/");
    }
  }

  if (checkSitemap) {
    const sitemapPath = join(publicDir, "sitemap.xml");
    if (!existsSync(sitemapPath)) {
      errors.push("site/public/sitemap.xml is missing");
    } else {
      const sitemap = readFileSync(sitemapPath, "utf8");
      for (const m of sitemap.matchAll(/<loc>(https:\/\/totaldrop\.app\/privacy(?:\/[^<]*)?)<\/loc>/g)) {
        errors.push(`site/public/sitemap.xml: ${m[1]} must not be committed; site/tools/build.mjs adds privacy URLs to site/dist/sitemap.xml`);
      }
    }
  }

  return { pages, errors, tags, enHash };
}

export function renderPrivacyPages(options = {}) {
  const { pages, errors } = checkPrivacy(options);
  if (errors.length) throw new Error(errors.join("\n"));
  return pages;
}

function main(argv = process.argv.slice(2)) {
  if (argv.includes("--write")) {
    console.error("privacy.mjs no longer writes files into site/public/ (ADR 0021, #513); run node site/tools/build.mjs to build site/dist/ instead.");
    process.exit(1);
  }
  if (argv.length > 0) {
    console.error(`usage: node site/tools/privacy.mjs (unexpected argument: ${argv[0]})`);
    process.exit(1);
  }
  const { errors, tags } = checkPrivacy();
  if (errors.length) {
    console.error(errors.join("\n"));
    process.exit(1);
  }
  console.log(`privacy policy ok: ${tags.length} languages`);
}

if (
  process.argv[1] &&
  existsSync(process.argv[1]) &&
  realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))
) {
  main();
}
