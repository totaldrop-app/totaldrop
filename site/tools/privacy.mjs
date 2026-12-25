// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Builds the privacy policy pages, one per site language (#207):
//   node site/tools/privacy.mjs           check (CI): pages up to date, translations in shape
//   node site/tools/privacy.mjs --write   rewrite site/public/privacy.html and privacy/<tag>.html
//
// The text of each language is site/privacy/<tag>.html, the inside of its
// <article>. English is the authoritative text and is served at /privacy;
// every other language at /privacy/<tag>, saying that the English version
// applies (and, until a native speaker has reviewed it, that it is a
// draft). The header, footer and those notes come from i18n/<tag>.json.
// The pages this writes are committed, and the check fails when they are
// out of date (the build, build.mjs, copies them as they are).
//
// Each translation must have the same shape as English: the same headings,
// paragraphs and list items in the same order, the same links, the same
// <code> text, every number of the English text (versions, durations,
// dates) and the same Linux paths. A translation that drops a paragraph or a server name, or
// keeps last version's numbers, fails.
//
// Each translation starts with <!-- Translated from en.html <hash>. -->,
// the first 12 hex digits of the SHA-256 of site/privacy/en.html. When the
// English text changes, the hash no longer matches and every translation
// fails until it is brought up to date and its hash renewed: a change that
// keeps the shape (a reworded sentence) cannot leave a translation behind.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync, mkdirSync, readdirSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import vm from "node:vm";
import { assetRef } from "./asset-versions.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const pub = join(root, "site", "public");
const src = join(root, "site", "privacy");
const SITE = "https://totaldrop.app";

const langbox = { Intl };
vm.runInNewContext(readFileSync(join(pub, "lang.js"), "utf8"), langbox);
const { LANGUAGES, REVIEWED } = langbox.TDLang;
const tags = LANGUAGES.map((l) => l[0]);
export const TAGS = tags;
const nameOf = Object.fromEntries(LANGUAGES);
const RTL_SCRIPTS = ["Arab", "Hebr", "Thaa", "Syrc", "Nkoo", "Adlm", "Rohg", "Mand", "Samr"];
export const isRtl = (tag) => RTL_SCRIPTS.includes(new Intl.Locale(tag).maximize().script);

const path = (tag) => (tag === "en" ? "/privacy" : "/privacy/" + tag);
export const file = (tag) => (tag === "en" ? join(pub, "privacy.html") : join(pub, "privacy", tag + ".html"));
const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

const en = JSON.parse(readFileSync(join(pub, "i18n", "en.json"), "utf8"));
const KEYS = ["skip", "nav.home", "nav.label", "nav.why", "nav.security", "nav.news", "nav.download", "lang.label", "lang.draft",
  "theme.toDark", "theme.toLight",
  "foot.line", "foot.news", "foot.newsRss", "foot.roadmap", "foot.team", "foot.donate", "foot.brand", "foot.rss", "foot.privacy",
  "meta.privacy.title", "meta.privacy.desc", "privacy.langs", "privacy.official", "privacy.english"];

// Version numbers ("0.3.0-beta.2") and code examples ("7-harbor-rocket"):
// checked by shape() and kept left-to-right on right-to-left pages.
const VERSION = /\d+\.\d+\.\d+(?:-[a-z]+\.\d+)?/g;
const LTR_RUN = /\d+\.\d+\.\d+(?:-[a-z]+\.\d+)?|\d+-[a-z]+-[a-z]+/g;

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

const ALLOWED_HREF = /^href="(mailto:(hello|privacy|security)@totaldrop\.app|https:\/\/www\.cloudflare\.com\/privacypolicy\/)"$/;

export function lint(tag, html) {
  const out = [];
  // Only the markup the English text uses, written plainly.
  for (const m of html.matchAll(/<\/?([a-zA-Z0-9]+)([^>]*)>/g)) {
    const [, elem, rawAttrs] = m;
    const closing = m[0].startsWith("</");
    if (!["h1", "h2", "p", "ul", "li", "a", "code", "em"].includes(elem)) out.push(`site/privacy/${tag}.html: <${elem}> is not allowed`);
    const attrs = rawAttrs.trim();
    if (closing) {
      if (attrs) out.push(`site/privacy/${tag}.html: attribute ${attrs} is not allowed`);
    } else if (elem === "a") {
      if (!ALLOWED_HREF.test(attrs)) out.push(`site/privacy/${tag}.html: attribute ${attrs || "(missing href)"} is not allowed`);
    } else if (attrs && !(elem === "p" && /^class="(eyebrow|lead)"$/.test(attrs))) {
      out.push(`site/privacy/${tag}.html: attribute ${attrs} is not allowed`);
    }
  }
  const mailtoOpens = (html.match(/<a href="mailto:/g) ?? []).length;
  let mailtoPairs = 0;
  for (const m of html.matchAll(/<a href="mailto:([^"]+)">([^<]*)<\/a>/g)) {
    mailtoPairs += 1;
    if (m[2] !== m[1]) out.push(`site/privacy/${tag}.html: mailto:${m[1]} link text must be ${m[1]}`);
  }
  if (mailtoPairs !== mailtoOpens) out.push(`site/privacy/${tag}.html: unclosed or nested mailto link`);
  if (/<script|on[a-z]+=|javascript:/i.test(html)) out.push(`site/privacy/${tag}.html: script`);
  if (/[\u200e\u200f\u061c\u202a-\u202e\u2066-\u2069]/.test(html)) out.push(`site/privacy/${tag}.html: invisible direction characters`);
  if (/&(?!amp;|lt;|gt;|quot;|nbsp;)/.test(html)) out.push(`site/privacy/${tag}.html: unescaped &`);
  return out;
}

export function page(tag, body, d) {
  // A string missing from this language shows in English, marked as such.
  const has = (k) => typeof d[k] === "string" && d[k] !== "";
  const s = (k) => (has(k) ? d[k] : en[k]);
  const text = (k) => (has(k) || tag === "en" ? esc(d[k] || en[k]) : `<span lang="en" dir="ltr">${esc(en[k])}</span>`);
  const dir = isRtl(tag) ? "rtl" : "ltr";
  const url = SITE + path(tag);
  const alternates = tags.map((t) => `  <link rel="alternate" hreflang="${t}" href="${SITE + path(t)}">`).join("\n");
  const others = tags.map((t) => {
    const cur = t === tag ? ' aria-current="page"' : "";
    const tdir = isRtl(t) === isRtl(tag) ? "" : ` dir="${isRtl(t) ? "rtl" : "ltr"}"`;
    return `        <li><a href="${path(t)}" lang="${t}" hreflang="${t}"${tdir}${cur}>${esc(nameOf[t])}</a></li>`;
  }).join("\n");
  let note = "";
  if (tag !== "en") {
    const draft = REVIEWED.includes(tag) ? "" : text("lang.draft") + " ";
    note = `      <p class="lang-note" role="note">${draft}${text("privacy.official")} <a href="/privacy" hreflang="en">${text("privacy.english")}</a></p>\n`;
  }
  // In right-to-left text the bidi algorithm reorders the pieces of a Latin
  // version number or code ("0.3.0-beta.2" shows as "beta.2-0.3.0") and merges
  // adjacent mailto links across neutral commas, so they and the file paths in
  // <em> are isolated as left-to-right runs. <code> is isolated by styles.css.
  if (dir === "rtl") {
    body = body
      .replace(/<em>/g, '<em dir="ltr">')
      .replace(/<a href="mailto:/g, '<a dir="ltr" href="mailto:')
      .replace(/>([^<]*)</g, (_, t) => ">" + t.replace(LTR_RUN, '<bdi dir="ltr">$&</bdi>') + "<");
  }
  const indented = body.trim().split("\n").map((l) => (l ? "      " + l.replace(/^ {6}/, "") : l)).join("\n");
  const newsHref = tag === "en" ? `${SITE}/news/` : `${SITE}/${tag}/news/`;
  return `<!doctype html>
<!-- Generated by site/tools/privacy.mjs from site/privacy/${tag}.html; edit those, then run it with --write. -->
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
  <link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48">
  <link rel="icon" href="/favicon.svg" type="image/svg+xml">
  <link rel="apple-touch-icon" href="/apple-touch-icon.png">
  <link rel="alternate" type="application/atom+xml" title="TotalDrop News" href="${SITE}/news/feed.xml">
  <link rel="preload" href="/fonts/bricolage-grotesque-latin-800-normal.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="preload" href="/fonts/atkinson-hyperlegible-latin-400-normal.woff2" as="font" type="font/woff2" fetchpriority="low" crossorigin>
  <link rel="stylesheet" href="${assetRef("styles.css")}">
  <script src="${assetRef("lang.js")}"></script>
</head>
<body>
  <a class="skip" href="#main">${text("skip")}</a>

  <header class="top">
    <a class="brand" href="${SITE}/" aria-label="${esc(s("nav.home"))}">
      <svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z"/></svg>
      <span>TotalDrop</span>
    </a>
    <nav class="top-nav top-nav-links" aria-label="${esc(s("nav.label"))}">
      <div class="top-links">
        <a href="${SITE}/#security">${text("nav.security")}</a>
        <a href="${newsHref}">${text("nav.news")}</a>
        <a href="${SITE}/roadmap/">${text("foot.roadmap")}</a>
        <a href="${SITE}/team/">${text("foot.team")}</a>
        <a href="${SITE}/donate/">${text("foot.donate")}</a>
        <a href="${SITE}/brand/">${text("foot.brand")}</a>
      </div>
      <a class="nav-dl" href="https://download.totaldrop.app/"><svg class="nav-dl-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v11M7 10l5 5 5-5M5 20h14"/></svg><span>${text("nav.download")}</span></a>
      <button type="button" class="theme-toggle"><span class="theme-to-dark"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z"/></svg><span class="visually-hidden">${text("theme.toDark")}</span></span><span class="theme-to-light"><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/></svg><span class="visually-hidden">${text("theme.toLight")}</span></span></button>
      <details class="nav-menu">
        <summary class="nav-menu-btn" aria-label="${esc(s("nav.label"))}"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16"/></svg></summary>
        <div class="nav-menu-panel">
          <a href="${SITE}/#security">${text("nav.security")}</a>
          <a href="${newsHref}">${text("nav.news")}</a>
          <a href="${SITE}/roadmap/">${text("foot.roadmap")}</a>
          <a href="${SITE}/team/">${text("foot.team")}</a>
          <a href="${SITE}/donate/">${text("foot.donate")}</a>
          <a href="${SITE}/brand/">${text("foot.brand")}</a>
          <a class="nav-menu-dl" href="https://download.totaldrop.app/">${text("nav.download")}</a>
        </div>
      </details>
    </nav>
    <nav class="top-nav top-nav-keep" aria-label="${esc(s("lang.label"))}">
      <a class="lang-jump" href="#languages">${text("lang.label")}</a>
    </nav>
  </header>

  <main id="main" class="prose">
    <article lang="${tag}">
${note}${indented}
    </article>

    <nav class="lang-list" id="languages" aria-labelledby="languages-title">
      <div class="lang-bar-head">
        <h2 id="languages-title">${text("privacy.langs")}</h2>
      </div>
      <details class="lang-disclosure">
        <summary class="lang-summary"><span class="lang-current" lang="${tag}">${esc(nameOf[tag])}</span> <span class="pill" dir="ltr">${tags.length}</span></summary>
        <ul>
${others}
        </ul>
      </details>
    </nav>
  </main>

  <footer class="foot">
    <div class="foot-grid">
      <div class="foot-brand">
        <a class="brand" href="${SITE}/" aria-label="${esc(s("nav.home"))}">
          <svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z"/></svg>
          <span>TotalDrop</span>
        </a>
        <p>${text("foot.line")}</p>
      </div>
      <ul class="foot-col" role="list">
        <li><a href="https://download.totaldrop.app/">${text("nav.download")}</a></li>
        <li><a href="${SITE}/#security">${text("nav.security")}</a></li>
        <li><a href="${newsHref}">${text("foot.news")}</a></li>
        <li><a href="${SITE}/news/feed.xml">${text("foot.newsRss")}</a></li>
        <li><a href="${SITE}/roadmap/">${text("foot.roadmap")}</a></li>
        <li><a href="https://github.com/totaldrop-app/totaldrop/releases.atom">${text("foot.rss")}</a></li>
      </ul>
      <ul class="foot-col" role="list">
        <li><a href="${SITE}/team/">${text("foot.team")}</a></li>
        <li><a href="${SITE}/brand/">${text("foot.brand")}</a></li>
        <li><a href="${SITE}/donate/">${text("foot.donate")}</a></li>
        <li><a href="https://www.bestpractices.dev/projects/16332">OpenSSF Best Practices</a></li>
      </ul>
      <ul class="foot-col" role="list">
        <li><a href="${SITE}/privacy" aria-current="page">${text("foot.privacy")}</a></li>
        <li><a href="https://github.com/totaldrop-app">GitHub</a></li>
        <li><a href="https://x.com/totaldropapp" rel="me" aria-label="X: @totaldropapp">X</a></li>
        <li><a href="https://www.instagram.com/totaldropapp/" rel="me" aria-label="Instagram: @totaldropapp">Instagram</a></li>
        <li><a href="https://www.threads.com/@totaldropapp" rel="me" aria-label="Threads: @totaldropapp">Threads</a></li>
      </ul>
    </div>
    <p class="foot-links"><a href="${SITE}/">totaldrop.app</a> <a${dir === "rtl" ? ' dir="ltr"' : ""} href="mailto:privacy@totaldrop.app">privacy@totaldrop.app</a></p>
  </footer>
</body>
</html>
`;
}

function main() {
  const write = process.argv.includes("--write");
  const errors = [];
  for (const k of KEYS) if (typeof en[k] !== "string" || !en[k]) errors.push(`en.json: \`${k}\` is missing`);

  const sources = existsSync(src) ? readdirSync(src).filter((f) => f.endsWith(".html")).map((f) => f.replace(/\.html$/, "")).sort() : [];
  if (JSON.stringify(sources) !== JSON.stringify([...tags].sort())) errors.push(`site/privacy/ has ${sources.join(" ")}; lang.js lists ${[...tags].sort().join(" ")}`);

  const enBody = existsSync(join(src, "en.html")) ? readFileSync(join(src, "en.html"), "utf8") : "";
  const want = shape(enBody);
  const enHash = createHash("sha256").update(enBody).digest("hex").slice(0, 12);
  const MARKER = /^<!-- Translated from en\.html ([0-9a-f]{12})\. -->\n/;
  const stale = [];
  for (const tag of tags) {
    const p = join(src, tag + ".html");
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
    const lost = want.numbers.filter((n) => { const i = left.indexOf(n); if (i < 0) return true; left.splice(i, 1); return false; });
    if (lost.length) errors.push(`site/privacy/${tag}.html: numbers of the English text missing: ${lost.join(" ")}`);
    for (const k of Object.keys(want)) {
      if (k === "numbers") continue;
      if (JSON.stringify(got[k]) !== JSON.stringify(want[k])) errors.push(`site/privacy/${tag}.html: ${k} differ from English\n  en: ${want[k].join(" | ")}\n  ${tag}: ${got[k].join(" | ")}`);
    }
    let d = {};
    try { d = JSON.parse(readFileSync(join(pub, "i18n", tag + ".json"), "utf8")); } catch (e) { errors.push(`${tag}.json: ${e.message}`); }
    const html = page(tag, body, d);
    const out = file(tag);
    if (write) {
      mkdirSync(dirname(out), { recursive: true });
      writeFileSync(out, html);
    } else if (!existsSync(out) || readFileSync(out, "utf8") !== html) stale.push(out.slice(root.length + 1));
  }
  // Nothing else in public/privacy/: a page left behind by a removed language.
  if (existsSync(join(pub, "privacy"))) {
    for (const f of readdirSync(join(pub, "privacy"))) if (!tags.includes(f.replace(/\.html$/, ""))) errors.push(`site/public/privacy/${f}: no such language`);
  }
  if (stale.length) errors.push(`out of date, run node site/tools/privacy.mjs --write: ${stale.join(" ")}`);
  // Every page is in the sitemap.
  const sitemap = readFileSync(join(pub, "sitemap.xml"), "utf8");
  for (const tag of tags) if (!sitemap.includes(`<loc>${SITE + path(tag)}</loc>`)) errors.push(`sitemap.xml: ${SITE + path(tag)} missing`);
  // ...and no page that is gone.
  for (const m of sitemap.matchAll(/<loc>https:\/\/totaldrop\.app\/privacy\/([^<]*)<\/loc>/g)) if (!tags.includes(m[1])) errors.push(`sitemap.xml: /privacy/${m[1]} is no such language`);

  if (errors.length) {
    console.error(errors.join("\n"));
    process.exit(1);
  }
  console.log(`privacy policy ${write ? "written" : "ok"}: ${tags.length} languages`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
