// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Builds the /news/ engineering blog hub, English long-form articles, and
// RFC 4287 Atom feed from Markdown sources in site/news/posts/ (#793):
//   node site/tools/news.mjs           check (CI): posts valid, generated files up to date
//   node site/tools/news.mjs --write   generate site/public/news/index.html,
//                                      site/public/news/<slug>/index.html,
//                                      and site/public/news/feed.xml
//
// Zero external dependencies. Markdown parsing is restricted to a strict,
// HTML-escaped subset so untrusted or accidental raw HTML can never violate
// the site's strict CSP or inject markup into generated pages or XML.
// Tested by: node --test site/tools/test-news.mjs
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { assetRef } from "./asset-versions.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
export const POSTS_DIR = join(root, "site", "news", "posts");
export const PUBLIC_DIR = join(root, "site", "public");
export const NEWS_OUT_DIR = join(PUBLIC_DIR, "news");
export const SITE = "https://totaldrop.app";

export const CATEGORIES = Object.freeze({
  release: { key: "news.cat.release", en: "Release" },
  security: { key: "news.cat.security", en: "Security" },
  engineering: { key: "news.cat.engineering", en: "Engineering" },
});

const SLUG_RE = /^[a-z0-9][a-z0-9-]{2,80}$/;
const I18N_KEY_RE = /^[a-zA-Z][a-zA-Z0-9]{1,40}$/;
const DATE_RE = /^(\d{4})-(\d{2})-(\d{2})$/;
const FORBIDDEN_CHARS = /(?![\t\n\r])[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u;

export function escHtml(value) {
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

export function escXml(value) {
  return escHtml(value).replace(/'/g, "&apos;");
}

export function isValidIsoDate(value) {
  const m = DATE_RE.exec(String(value));
  if (!m) return false;
  const year = Number(m[1]);
  const month = Number(m[2]);
  const day = Number(m[3]);
  const d = new Date(Date.UTC(year, month - 1, day));
  return (
    d.getUTCFullYear() === year &&
    d.getUTCMonth() === month - 1 &&
    d.getUTCDate() === day
  );
}

export function isSafeHref(url) {
  const s = String(url).trim();
  if (!s || /[\s<>"'`]/.test(s)) return false;
  if (s.startsWith("/")) {
    return !s.startsWith("//") && !s.includes("\\");
  }
  try {
    const u = new URL(s);
    return u.protocol === "https:";
  } catch {
    return false;
  }
}

export function parseFrontmatter(raw, filename = "<post>") {
  const text = String(raw).replace(/\r\n/g, "\n");
  if (FORBIDDEN_CHARS.test(text)) {
    throw new Error(`${filename}: contains forbidden control or bidi characters`);
  }
  const match = /^---\n([\s\S]*?)\n---\n([\s\S]*)$/.exec(text);
  if (!match) {
    throw new Error(`${filename}: missing or malformed YAML-style frontmatter`);
  }
  const meta = {};
  for (const rawLine of match[1].split("\n")) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const colon = line.indexOf(":");
    if (colon <= 0) {
      throw new Error(`${filename}: invalid frontmatter line: ${rawLine}`);
    }
    const key = line.slice(0, colon).trim();
    let val = line.slice(colon + 1).trim();
    if ((val.startsWith('"') && val.endsWith('"')) || (val.startsWith("'") && val.endsWith("'"))) {
      val = val.slice(1, -1);
    }
    if (key in meta) {
      throw new Error(`${filename}: duplicate frontmatter key \`${key}\``);
    }
    meta[key] = val;
  }

  for (const required of ["slug", "title", "date", "category", "i18nKey", "summary"]) {
    if (!meta[required] || !meta[required].trim()) {
      throw new Error(`${filename}: missing required frontmatter field \`${required}\``);
    }
  }
  if (!SLUG_RE.test(meta.slug)) {
    throw new Error(`${filename}: invalid slug \`${meta.slug}\``);
  }
  if (filename.endsWith(".md") && basename(filename, ".md") !== meta.slug) {
    throw new Error(`${filename}: slug \`${meta.slug}\` must match filename stem`);
  }
  if (!isValidIsoDate(meta.date)) {
    throw new Error(`${filename}: invalid ISO date \`${meta.date}\``);
  }
  if (!Object.prototype.hasOwnProperty.call(CATEGORIES, meta.category)) {
    throw new Error(`${filename}: unsupported category \`${meta.category}\``);
  }
  if (!I18N_KEY_RE.test(meta.i18nKey)) {
    throw new Error(`${filename}: invalid i18nKey \`${meta.i18nKey}\``);
  }
  if (/<[a-z/!]/i.test(meta.title) || /<[a-z/!]/i.test(meta.summary)) {
    throw new Error(`${filename}: title and summary must be plain text without markup`);
  }

  const issues = [];
  if (meta.issues) {
    for (const part of meta.issues.split(",")) {
      const n = part.trim();
      if (!/^[1-9]\d{0,6}$/.test(n)) {
        throw new Error(`${filename}: invalid issue number \`${n}\``);
      }
      issues.push(Number(n));
    }
  }

  const body = match[2].trim();
  if (!body) {
    throw new Error(`${filename}: article body is empty`);
  }

  return {
    slug: meta.slug,
    title: meta.title,
    date: meta.date,
    category: meta.category,
    i18nKey: meta.i18nKey,
    summary: meta.summary,
    issues,
    body,
    readingMinutes: estimateReadingMinutes(body),
  };
}

export function estimateReadingMinutes(markdown) {
  const plain = String(markdown)
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/[`*_#>-]/g, " ");
  const words = plain.trim().split(/\s+/).filter(Boolean).length;
  return Math.max(1, Math.round(words / 220));
}

export function renderInline(text, filename = "<post>") {
  // Tokenize code spans first so markers inside `...` are never parsed as
  // bold, italic, or links, and every literal segment is HTML-escaped.
  const out = [];
  let i = 0;
  const s = String(text);
  while (i < s.length) {
    if (s[i] === "`") {
      const end = s.indexOf("`", i + 1);
      if (end > i + 1) {
        out.push(`<code>${escHtml(s.slice(i + 1, end))}</code>`);
        i = end + 1;
        continue;
      }
    }
    if (s[i] === "[") {
      const m = /^\[([^\]\n]+)\]\(([^)\n]+)\)/.exec(s.slice(i));
      if (m) {
        const label = m[1];
        const href = m[2].trim();
        if (!isSafeHref(href)) {
          throw new Error(`${filename}: rejected unsafe link URL \`${href}\``);
        }
        out.push(`<a href="${escHtml(href)}">${renderInline(label, filename)}</a>`);
        i += m[0].length;
        continue;
      }
    }
    if (s.startsWith("**", i)) {
      const end = s.indexOf("**", i + 2);
      if (end > i + 2) {
        out.push(`<strong>${renderInline(s.slice(i + 2, end), filename)}</strong>`);
        i = end + 2;
        continue;
      }
    }
    if (s[i] === "*" && s[i + 1] !== "*" && s[i + 1] !== " ") {
      const end = s.indexOf("*", i + 1);
      if (end > i + 1 && s[end - 1] !== " ") {
        out.push(`<em>${renderInline(s.slice(i + 1, end), filename)}</em>`);
        i = end + 1;
        continue;
      }
    }
    out.push(escHtml(s[i]));
    i++;
  }
  return out.join("");
}

export function renderMarkdown(markdown, filename = "<post>") {
  const lines = String(markdown).replace(/\r\n/g, "\n").split("\n");
  const blocks = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }

    if (line.startsWith("```")) {
      const codeLines = [];
      i++;
      let closed = false;
      while (i < lines.length) {
        if (lines[i].startsWith("```")) {
          closed = true;
          i++;
          break;
        }
        codeLines.push(lines[i]);
        i++;
      }
      if (!closed) throw new Error(`${filename}: unclosed fenced code block`);
      blocks.push(`<pre class="post-code"><code>${escHtml(codeLines.join("\n"))}</code></pre>`);
      continue;
    }

    const heading = /^(#{2,3})\s+(.+)$/.exec(line);
    if (heading) {
      const level = heading[1].length;
      blocks.push(`<h${level}>${renderInline(heading[2].trim(), filename)}</h${level}>`);
      i++;
      continue;
    }
    if (/^#\s+/.test(line)) {
      throw new Error(`${filename}: use ## or ### in article body (title already renders <h1>)`);
    }

    if (line.startsWith("> ")) {
      const quoteLines = [];
      while (i < lines.length && lines[i].startsWith("> ")) {
        quoteLines.push(lines[i].slice(2).trim());
        i++;
      }
      blocks.push(`<blockquote><p>${renderInline(quoteLines.join(" "), filename)}</p></blockquote>`);
      continue;
    }

    if (line.startsWith("- ")) {
      const items = [];
      while (i < lines.length && lines[i].startsWith("- ")) {
        items.push(`        <li>${renderInline(lines[i].slice(2).trim(), filename)}</li>`);
        i++;
      }
      blocks.push(`<ul>\n${items.join("\n")}\n      </ul>`);
      continue;
    }

    if (/^\d+\.\s+/.test(line)) {
      const items = [];
      while (i < lines.length && /^\d+\.\s+/.test(lines[i])) {
        items.push(`        <li>${renderInline(lines[i].replace(/^\d+\.\s+/, "").trim(), filename)}</li>`);
        i++;
      }
      blocks.push(`<ol>\n${items.join("\n")}\n      </ol>`);
      continue;
    }

    const para = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !lines[i].startsWith("```") &&
      !/^#{1,3}\s+/.test(lines[i]) &&
      !lines[i].startsWith("> ") &&
      !lines[i].startsWith("- ") &&
      !/^\d+\.\s+/.test(lines[i])
    ) {
      para.push(lines[i].trim());
      i++;
    }
    blocks.push(`<p>${renderInline(para.join(" "), filename)}</p>`);
  }

  return blocks.map((b) => `      ${b}`).join("\n");
}

export function loadPosts(postsDir = POSTS_DIR) {
  if (!existsSync(postsDir)) return [];
  const files = readdirSync(postsDir).filter((f) => f.endsWith(".md")).sort();
  const posts = [];
  const slugs = new Set();
  const keys = new Set();
  for (const file of files) {
    const full = join(postsDir, file);
    const post = parseFrontmatter(readFileSync(full, "utf8"), file);
    if (slugs.has(post.slug)) throw new Error(`duplicate slug: ${post.slug}`);
    if (keys.has(post.i18nKey)) throw new Error(`duplicate i18nKey: ${post.i18nKey}`);
    slugs.add(post.slug);
    keys.add(post.i18nKey);
    posts.push(post);
  }
  posts.sort((a, b) => (b.date !== a.date ? b.date.localeCompare(a.date) : b.slug.localeCompare(a.slug)));
  return posts;
}

const THEME_TOGGLE_EN = '<button type="button" class="theme-toggle"><span class="theme-to-dark"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z"/></svg><span class="visually-hidden">Switch to dark theme</span></span><span class="theme-to-light"><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/></svg><span class="visually-hidden">Switch to light theme</span></span></button>';
const THEME_TOGGLE_I18N = '<button type="button" class="theme-toggle"><span class="theme-to-dark"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z"/></svg><span class="visually-hidden" data-i18n="theme.toDark">Switch to dark theme</span></span><span class="theme-to-light"><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/></svg><span class="visually-hidden" data-i18n="theme.toLight">Switch to light theme</span></span></button>';

export function renderNewsHub(posts) {
  const cards = posts.map((post) => {
    const cat = CATEGORIES[post.category];
    return `        <article class="news-card">
          <header class="news-card-head">
            <span class="news-cat is-${post.category}" data-i18n="${cat.key}">${escHtml(cat.en)}</span>
            <time datetime="${post.date}">${post.date}</time>
          </header>
          <h3><a class="news-card-link" href="/news/${post.slug}/" data-i18n="news.post.${post.i18nKey}.title">${escHtml(post.title)}</a></h3>
          <p data-i18n="news.post.${post.i18nKey}.summary">${escHtml(post.summary)}</p>
          <footer class="news-card-foot">
            <span class="news-read"><span data-i18n="news.read">Read article</span><svg class="news-arrow" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6"/></svg></span>
            <span class="news-mins"><span>${post.readingMinutes}</span> <span data-i18n="news.minRead">min read</span></span>
          </footer>
        </article>`;
  }).join("\n");

  return `<!doctype html>
<!-- Generated by site/tools/news.mjs from site/news/posts/; edit those, then run it with --write. -->
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>News and engineering notes — TotalDrop</title>
  <meta name="description" content="Release highlights, protocol milestones, Tamarin formal verification updates, and engineering notes from the TotalDrop repository.">
  <meta name="color-scheme" content="light dark">
  <meta name="text-scale" content="scale">
  <meta name="theme-color" content="#F7F7F5" media="(prefers-color-scheme: light)">
  <meta name="theme-color" content="#0F1116" media="(prefers-color-scheme: dark)">
  <link rel="canonical" href="${SITE}/news/">
  <meta property="og:title" content="News and engineering notes — TotalDrop">
  <meta property="og:description" content="Release highlights, protocol milestones, Tamarin formal verification updates, and engineering notes from the TotalDrop repository.">
  <meta property="og:url" content="${SITE}/news/">
  <meta property="og:type" content="website">
  <meta property="og:image" content="${SITE}/social-preview.png">
  <meta property="og:image:type" content="image/png">
  <meta property="og:image:width" content="1280">
  <meta property="og:image:height" content="640">
  <meta name="twitter:card" content="summary_large_image">
  <link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48">
  <link rel="icon" href="/favicon.svg" type="image/svg+xml">
  <link rel="apple-touch-icon" href="/apple-touch-icon.png">
  <link rel="alternate" type="application/atom+xml" title="TotalDrop News" href="${SITE}/news/feed.xml">
  <link rel="preload" href="/fonts/bricolage-grotesque-latin-800-normal.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="preload" href="/fonts/atkinson-hyperlegible-latin-400-normal.woff2" as="font" type="font/woff2" fetchpriority="low" crossorigin>
  <link rel="stylesheet" href="${assetRef("styles.css")}">
  <script src="${assetRef("lang.js")}" data-redirect></script>
</head>
<body data-page="news">
  <a class="skip" href="#main" data-i18n="skip">Skip to content</a>

  <header class="top">
    <a class="brand" href="${SITE}/" aria-label="TotalDrop home" data-i18n-label="nav.home">
      <svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="M55 15H97V57A42 42 0 1 1 55 15Z"/></svg>
      <span>TotalDrop</span>
    </a>
    <nav class="top-nav" aria-label="Main" data-i18n-label="nav.label">
      <a href="${SITE}/#why" data-i18n="nav.why">Why TotalDrop</a>
      <a href="${SITE}/#how" data-i18n="nav.how">How it works</a>
      <a href="/security/" data-i18n="nav.security">Security</a>
      <a href="/news/" aria-current="page" data-i18n="nav.news">News</a>
      <a class="nav-dl" href="https://download.totaldrop.app/"><svg class="nav-dl-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v11M7 10l5 5 5-5M5 20h14"/></svg><span data-i18n="nav.download">Download</span></a>
      ${THEME_TOGGLE_I18N}
      <a class="lang-jump" href="#languages" data-i18n="lang.label">Language</a>
      <select class="lang" id="lang-select" aria-label="Language" data-i18n-label="lang.label" hidden></select>
    </nav>
  </header>

  <main id="main">
    <section class="dl-hero" aria-labelledby="news-title">
      <p class="eyebrow" data-i18n="news.eyebrow">Engineering log · Releases · Security</p>
      <h1 id="news-title" data-i18n="news.title">News and engineering notes</h1>
      <p class="lede" data-i18n="news.lede">Release highlights, protocol milestones, formal verification updates, and design notes straight from the repository.</p>
      <div class="actions">
        <a class="btn btn-quiet" href="/news/feed.xml" data-i18n="news.feed">Subscribe via Atom feed</a>
        <a class="btn btn-quiet" href="https://github.com/totaldrop-app/totaldrop/releases" data-i18n="news.releases">GitHub releases</a>
      </div>
      <div class="callout is-quiet">
        <p data-i18n="news.englishNote">Full articles are published in English to match the repository and decision records. Summaries on this page and the site navigation are available in 35 languages.</p>
      </div>
    </section>

    <section class="block" id="posts" aria-labelledby="posts-title">
      <h2 id="posts-title" data-i18n="news.latest">Latest updates</h2>
      <div class="news-grid">
${cards}
      </div>
    </section>
  </main>

  <footer class="foot">
    <p data-i18n="foot.line">TotalDrop is open source and built in the open.</p>
    <p class="foot-links">
      <a href="${SITE}/">totaldrop.app</a>
      <a href="https://github.com/totaldrop-app">GitHub</a>
      <a href="https://x.com/totaldropapp" rel="me" aria-label="X: @totaldropapp">X</a>
      <a href="https://www.instagram.com/totaldropapp/" rel="me" aria-label="Instagram: @totaldropapp">Instagram</a>
      <a href="https://www.threads.com/@totaldropapp" rel="me" aria-label="Threads: @totaldropapp">Threads</a>
      <a href="https://www.bestpractices.dev/projects/16332">OpenSSF Best Practices</a>
      <a href="/news/" data-i18n="foot.news">News</a>
      <a href="/news/feed.xml" data-i18n="foot.newsRss">News feed</a>
      <a href="https://github.com/totaldrop-app/totaldrop/releases.atom" data-i18n="foot.rss">RSS</a>
      <a href="/roadmap/" data-i18n="foot.roadmap">Roadmap</a>
      <a href="/team/" data-i18n="foot.team">Team</a>
      <a href="/donate/" data-i18n="foot.donate">Donate</a>
      <a href="/brand/" data-i18n="foot.brand">Brand</a>
      <a href="/privacy" data-i18n="foot.privacy">Privacy</a>
      <a href="mailto:hello@totaldrop.app">hello@totaldrop.app</a>
    </p>
  </footer>

  <script src="${assetRef("app.js")}" defer></script>
</body>
</html>
`;
}

export function renderNewsPost(post, prevPost = null, nextPost = null) {
  const cat = CATEGORIES[post.category];
  const url = `${SITE}/news/${post.slug}/`;
  const bodyHtml = renderMarkdown(post.body, `${post.slug}.md`);
  const issuesHtml = post.issues.length
    ? `\n        <p class="post-issues">Related GitHub issues: ${post.issues.map((n) => `<a href="https://github.com/totaldrop-app/totaldrop/issues/${n}">#${n}</a>`).join(" · ")}</p>`
    : "";

  const navItems = [];
  if (nextPost) {
    navItems.push(`      <a class="post-nav-link" href="/news/${nextPost.slug}/"><span class="post-nav-label">Newer article</span><span class="post-nav-title">${escHtml(nextPost.title)}</span></a>`);
  }
  if (prevPost) {
    navItems.push(`      <a class="post-nav-link" href="/news/${prevPost.slug}/"><span class="post-nav-label">Older article</span><span class="post-nav-title">${escHtml(prevPost.title)}</span></a>`);
  }
  const postNav = navItems.length
    ? `\n    <nav class="post-nav" aria-label="More articles">\n${navItems.join("\n")}\n    </nav>\n`
    : "\n";

  return `<!doctype html>
<!-- Generated by site/tools/news.mjs from site/news/posts/${post.slug}.md; edit that file, then run it with --write. -->
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${escHtml(post.title)} — TotalDrop News</title>
  <meta name="description" content="${escHtml(post.summary)}">
  <meta name="color-scheme" content="light dark">
  <meta name="text-scale" content="scale">
  <meta name="theme-color" content="#F7F7F5" media="(prefers-color-scheme: light)">
  <meta name="theme-color" content="#0F1116" media="(prefers-color-scheme: dark)">
  <link rel="canonical" href="${url}">
  <meta property="og:title" content="${escHtml(post.title)} — TotalDrop News">
  <meta property="og:description" content="${escHtml(post.summary)}">
  <meta property="og:url" content="${url}">
  <meta property="og:type" content="article">
  <meta property="article:published_time" content="${post.date}T00:00:00Z">
  <meta property="og:image" content="${SITE}/social-preview.png">
  <meta property="og:image:type" content="image/png">
  <meta property="og:image:width" content="1280">
  <meta property="og:image:height" content="640">
  <meta name="twitter:card" content="summary_large_image">
  <link rel="icon" href="/favicon.ico" sizes="16x16 32x32 48x48">
  <link rel="icon" href="/favicon.svg" type="image/svg+xml">
  <link rel="apple-touch-icon" href="/apple-touch-icon.png">
  <link rel="alternate" type="application/atom+xml" title="TotalDrop News" href="${SITE}/news/feed.xml">
  <link rel="preload" href="/fonts/bricolage-grotesque-latin-800-normal.woff2" as="font" type="font/woff2" crossorigin>
  <link rel="preload" href="/fonts/atkinson-hyperlegible-latin-400-normal.woff2" as="font" type="font/woff2" fetchpriority="low" crossorigin>
  <link rel="stylesheet" href="${assetRef("styles.css")}">
  <script src="${assetRef("lang.js")}"></script>
</head>
<body data-page="news-post">
  <a class="skip" href="#main">Skip to content</a>

  <header class="top">
    <a class="brand" href="${SITE}/" aria-label="TotalDrop home">
      <svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="M55 15H97V57A42 42 0 1 1 55 15Z"/></svg>
      <span>TotalDrop</span>
    </a>
    <nav class="top-nav" aria-label="Main">
      <a href="${SITE}/#why">Why TotalDrop</a>
      <a href="${SITE}/security/">Security</a>
      <a href="/news/" aria-current="page">News</a>
      <a class="nav-dl" href="https://download.totaldrop.app/"><svg class="nav-dl-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v11M7 10l5 5 5-5M5 20h14"/></svg><span>Download</span></a>
      ${THEME_TOGGLE_EN}
    </nav>
  </header>

  <main id="main" class="prose">
    <nav class="post-crumb" aria-label="Breadcrumb">
      <a href="/news/">← Back to all news</a>
    </nav>

    <article class="news-article">
      <header class="post-head">
        <div class="post-meta">
          <span class="news-cat is-${post.category}">${escHtml(cat.en)}</span>
          <time datetime="${post.date}">${post.date}</time>
          <span class="post-reading">${post.readingMinutes} min read</span>
        </div>
        <h1>${escHtml(post.title)}</h1>
        <p class="lead">${escHtml(post.summary)}</p>${issuesHtml}
      </header>
${bodyHtml}
    </article>
${postNav}
    <p class="post-feed-note">Follow updates without trackers via the <a href="/news/feed.xml">TotalDrop News Atom feed</a> or browse the <a href="https://github.com/totaldrop-app/totaldrop">source repository</a>.</p>
  </main>

  <footer class="foot">
    <p>TotalDrop is open source and built in the open.</p>
    <p class="foot-links">
      <a href="${SITE}/">totaldrop.app</a>
      <a href="/news/">News</a>
      <a href="/news/feed.xml">News feed</a>
      <a href="/security/">Security</a>
      <a href="/privacy">Privacy</a>
      <a href="https://github.com/totaldrop-app/totaldrop">GitHub</a>
    </p>
  </footer>
</body>
</html>
`;
}

export function renderAtomFeed(posts) {
  const updated = posts.length ? `${posts[0].date}T00:00:00Z` : "2026-01-01T00:00:00Z";
  const entries = posts.map((post) => {
    const url = `${SITE}/news/${post.slug}/`;
    const ts = `${post.date}T00:00:00Z`;
    return `  <entry>
    <id>${escXml(url)}</id>
    <title>${escXml(post.title)}</title>
    <link href="${escXml(url)}" rel="alternate" type="text/html"/>
    <updated>${ts}</updated>
    <published>${ts}</published>
    <category term="${escXml(post.category)}" label="${escXml(CATEGORIES[post.category].en)}"/>
    <summary type="text">${escXml(post.summary)}</summary>
  </entry>`;
  }).join("\n");

  return `<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xml:lang="en">
  <id>${SITE}/news/</id>
  <title>TotalDrop News</title>
  <subtitle>Release highlights, protocol milestones, formal verification updates, and engineering notes from TotalDrop.</subtitle>
  <link href="${SITE}/news/feed.xml" rel="self" type="application/atom+xml"/>
  <link href="${SITE}/news/" rel="alternate" type="text/html"/>
  <updated>${updated}</updated>
  <author>
    <name>TotalDrop Contributors</name>
    <uri>${SITE}/team/</uri>
  </author>
  <rights>GPL-3.0-or-later — The TotalDrop Contributors</rights>
${entries}
</feed>
`;
}

function main() {
  const write = process.argv.includes("--write");
  const errors = [];
  let posts = [];
  try {
    posts = loadPosts(POSTS_DIR);
  } catch (e) {
    console.error(e.message);
    process.exit(1);
  }
  if (posts.length === 0) {
    console.error("site/news/posts/: expected at least one article");
    process.exit(1);
  }

  const expectedFiles = new Map();
  expectedFiles.set(join(NEWS_OUT_DIR, "index.html"), renderNewsHub(posts));
  expectedFiles.set(join(NEWS_OUT_DIR, "feed.xml"), renderAtomFeed(posts));
  for (let i = 0; i < posts.length; i++) {
    const post = posts[i];
    const nextPost = i > 0 ? posts[i - 1] : null;
    const prevPost = i + 1 < posts.length ? posts[i + 1] : null;
    expectedFiles.set(join(NEWS_OUT_DIR, post.slug, "index.html"), renderNewsPost(post, prevPost, nextPost));
  }

  const validSlugs = new Set(posts.map((p) => p.slug));
  if (write) {
    mkdirSync(NEWS_OUT_DIR, { recursive: true });
    for (const entry of readdirSync(NEWS_OUT_DIR, { withFileTypes: true })) {
      if (entry.isDirectory() && !validSlugs.has(entry.name)) {
        rmSync(join(NEWS_OUT_DIR, entry.name), { recursive: true, force: true });
      }
    }
    for (const [filePath, content] of expectedFiles) {
      mkdirSync(dirname(filePath), { recursive: true });
      writeFileSync(filePath, content);
    }
  } else {
    const stale = [];
    for (const [filePath, content] of expectedFiles) {
      if (!existsSync(filePath) || readFileSync(filePath, "utf8") !== content) {
        stale.push(filePath.slice(root.length + 1));
      }
    }
    if (existsSync(NEWS_OUT_DIR)) {
      for (const entry of readdirSync(NEWS_OUT_DIR, { withFileTypes: true })) {
        if (entry.isDirectory() && !validSlugs.has(entry.name)) {
          errors.push(`site/public/news/${entry.name}/: orphan article directory with no source in site/news/posts/`);
        }
      }
    }
    if (stale.length) {
      errors.push(`out of date, run node site/tools/news.mjs --write: ${stale.join(" ")}`);
    }
  }

  const sitemap = readFileSync(join(PUBLIC_DIR, "sitemap.xml"), "utf8");
  if (!sitemap.includes(`<loc>${SITE}/news/</loc>`)) {
    errors.push(`sitemap.xml: ${SITE}/news/ missing`);
  }
  for (const post of posts) {
    const loc = `${SITE}/news/${post.slug}/`;
    if (!sitemap.includes(`<loc>${loc}</loc>`)) {
      errors.push(`sitemap.xml: ${loc} missing`);
    }
  }
  for (const m of sitemap.matchAll(/<loc>https:\/\/totaldrop\.app\/news\/([^</]+)\/<\/loc>/g)) {
    if (!validSlugs.has(m[1])) {
      errors.push(`sitemap.xml: /news/${m[1]}/ has no source post`);
    }
  }

  if (errors.length) {
    console.error(errors.join("\n"));
    process.exit(1);
  }
  console.log(`news ${write ? "written" : "ok"}: ${posts.length} articles + feed.xml`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main();
}
