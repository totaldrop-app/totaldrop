// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Builds the /news/ engineering blog hub, English long-form articles,
// homepage #news preview strip, and RFC 4287 Atom feed from Markdown sources
// in site/news/posts/ (#793):
//   node site/tools/news.mjs           check (CI): posts valid, generated files up to date
//   node site/tools/news.mjs --write   generate site/public/news/index.html,
//                                      site/public/news/<slug>/index.html,
//                                      site/public/news/feed.xml, and sync
//                                      <!-- news:latest --> in site/public/index.html
//
// Zero external dependencies. Markdown parsing is restricted to a strict,
// HTML-escaped subset so untrusted or accidental raw HTML can never violate
// the site's strict CSP or inject markup into generated pages or XML.
// Tested by: node --test site/tools/test-news.mjs
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, isAbsolute, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { assetRef } from "./asset-versions.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
export const POSTS_DIR = join(root, "site", "news", "posts");
export const PUBLIC_DIR = join(root, "site", "public");
export const NEWS_OUT_DIR = join(PUBLIC_DIR, "news");
export const SITE = "https://totaldrop.app";
export const MAX_POST_BYTES = 256 * 1024;
export const BEAM_DROP_PATH =
  "M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z";

export const CATEGORIES = Object.freeze({
  release: { key: "news.cat.release", en: "Release" },
  security: { key: "news.cat.security", en: "Security" },
  engineering: { key: "news.cat.engineering", en: "Engineering" },
});

export const FRONTMATTER_KEY_ORDER = Object.freeze(["slug", "title", "date", "category", "i18nKey", "issues", "summary"]);
export const TITLE_MIN_LEN = 15;
export const TITLE_MAX_LEN = 90;
export const SUMMARY_MIN_LEN = 60;
export const SUMMARY_MAX_LEN = 260;
export const MIN_H2_SECTIONS = 3;
export const MAX_H2_SECTIONS = 6;
export const CLOSING_HEADING = "Verify and read more";
export const CLOSING_MIN_LINKS = 2;
export const CLOSING_MAX_LINKS = 4;

const ALLOWED_KEYS = new Set(FRONTMATTER_KEY_ORDER);
const SLUG_RE = /^[a-z0-9][a-z0-9-]{2,80}$/;
const SLUG_SUFFIX_RE = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;
const I18N_KEY_RE = /^[a-z][a-zA-Z0-9]{1,40}$/;
const DATE_RE = /^(\d{4})-(\d{2})-(\d{2})$/;
const FORBIDDEN_CHARS = /(?![\t\n])[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u;
const EMOJI_RE = /\p{Extended_Pictographic}/u;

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
  if (!s || /[\s<>"'`]/.test(s) || FORBIDDEN_CHARS.test(s)) return false;
  if (s.startsWith("/")) {
    if (s.startsWith("//") || s.includes("\\")) return false;
    const pathOnly = s.split(/[?#]/, 1)[0];
    if (pathOnly.split("/").some((seg) => seg === "." || seg === "..")) return false;
    return true;
  }
  try {
    const u = new URL(s);
    return u.protocol === "https:" && !u.username && !u.password;
  } catch {
    return false;
  }
}

export function parseFrontmatter(raw, filename = "<post>") {
  const byteLen = Buffer.byteLength(String(raw), "utf8");
  if (byteLen > MAX_POST_BYTES) {
    throw new Error(`${filename}: exceeds maximum post size (${byteLen} > ${MAX_POST_BYTES} bytes)`);
  }
  const text = String(raw).replace(/\r\n/g, "\n");
  if (FORBIDDEN_CHARS.test(text)) {
    throw new Error(`${filename}: contains forbidden control or bidi characters`);
  }
  const match = /^---\n([\s\S]*?)\n---\n([\s\S]*)$/.exec(text);
  if (!match) {
    throw new Error(`${filename}: missing or malformed YAML-style frontmatter`);
  }
  const meta = {};
  let prevKeyRank = -1;
  for (const rawLine of match[1].split("\n")) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const colon = line.indexOf(":");
    if (colon <= 0) {
      throw new Error(`${filename}: invalid frontmatter line: ${rawLine}`);
    }
    const key = line.slice(0, colon).trim();
    if (!ALLOWED_KEYS.has(key)) {
      throw new Error(`${filename}: unsupported frontmatter key \`${key}\``);
    }
    if (key in meta) {
      throw new Error(`${filename}: duplicate frontmatter key \`${key}\``);
    }
    const rank = FRONTMATTER_KEY_ORDER.indexOf(key);
    if (rank < prevKeyRank) {
      throw new Error(
        `${filename}: frontmatter key \`${key}\` is out of canonical order (${FRONTMATTER_KEY_ORDER.join(", ")})`,
      );
    }
    prevKeyRank = rank;
    let val = line.slice(colon + 1).trim();
    if (val.length >= 2 && val.startsWith('"') && val.endsWith('"') && !val.slice(1, -1).includes('"')) {
      val = val.slice(1, -1).trim();
    } else if (val.length >= 2 && val.startsWith("'") && val.endsWith("'") && !val.slice(1, -1).includes("'")) {
      val = val.slice(1, -1).trim();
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
  if (!meta.slug.startsWith(`${meta.date}-`)) {
    throw new Error(`${filename}: slug \`${meta.slug}\` must start with date prefix \`${meta.date}-\``);
  }
  const slugSuffix = meta.slug.slice(meta.date.length + 1);
  if (!SLUG_SUFFIX_RE.test(slugSuffix)) {
    throw new Error(`${filename}: invalid slug suffix \`${slugSuffix}\` (use lowercase kebab-case segments)`);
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
  if (EMOJI_RE.test(meta.title) || EMOJI_RE.test(meta.summary)) {
    throw new Error(`${filename}: title and summary must not contain emoji`);
  }
  if (meta.title.length < TITLE_MIN_LEN || meta.title.length > TITLE_MAX_LEN) {
    throw new Error(`${filename}: title length must be ${TITLE_MIN_LEN}-${TITLE_MAX_LEN} characters (got ${meta.title.length})`);
  }
  if (meta.title.endsWith(".")) {
    throw new Error(`${filename}: title must not end with a period`);
  }
  if (meta.summary.length < SUMMARY_MIN_LEN || meta.summary.length > SUMMARY_MAX_LEN) {
    throw new Error(`${filename}: summary length must be ${SUMMARY_MIN_LEN}-${SUMMARY_MAX_LEN} characters (got ${meta.summary.length})`);
  }
  if (!meta.summary.endsWith(".")) {
    throw new Error(`${filename}: summary must end with a period`);
  }

  const issues = [];
  if ("issues" in meta) {
    if (!meta.issues) {
      throw new Error(`${filename}: empty \`issues\` field (omit the key when there are no related issues)`);
    }
    for (const part of meta.issues.split(",")) {
      const n = part.trim();
      if (!/^[1-9]\d{0,6}$/.test(n)) {
        throw new Error(`${filename}: invalid issue number \`${n}\``);
      }
      const num = Number(n);
      if (issues.length > 0 && num <= issues[issues.length - 1]) {
        throw new Error(`${filename}: issues must be strictly ascending without duplicates`);
      }
      issues.push(num);
    }
  }

  const body = match[2].trim();
  if (!body) {
    throw new Error(`${filename}: article body is empty`);
  }
  validateArticleStructure(body, filename);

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

function findClosingEmphasis(s, marker, from) {
  let j = from;
  while (j < s.length) {
    if (s[j] === "`") {
      const codeEnd = s.indexOf("`", j + 1);
      if (codeEnd > j + 1) {
        j = codeEnd + 1;
        continue;
      }
    }
    if (s.startsWith(marker, j)) {
      if (marker === "*") {
        if (s[j - 1] !== " " && s[j + 1] !== "*" && (j + 1 >= s.length || !/[A-Za-z0-9_]/.test(s[j + 1]))) {
          return j;
        }
      } else {
        return j;
      }
    }
    j++;
  }
  return -1;
}

function parseInlineLink(s, start) {
  if (s[start] !== "[") return null;
  const closeBracket = s.indexOf("]", start + 1);
  if (closeBracket <= start + 1 || s.slice(start + 1, closeBracket).includes("\n")) return null;
  if (s[closeBracket + 1] !== "(") return null;
  let depth = 1;
  let j = closeBracket + 2;
  while (j < s.length) {
    const ch = s[j];
    if (ch === "\n") return null;
    if (ch === "(") depth++;
    else if (ch === ")") {
      depth--;
      if (depth === 0) {
        const href = s.slice(closeBracket + 2, j).trim();
        if (!href) return null;
        return {
          label: s.slice(start + 1, closeBracket),
          href,
          nextIndex: j + 1,
        };
      }
    }
    j++;
  }
  return null;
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
      const link = parseInlineLink(s, i);
      if (link) {
        if (!isSafeHref(link.href)) {
          throw new Error(`${filename}: rejected unsafe link URL \`${link.href}\``);
        }
        out.push(`<a href="${escHtml(link.href)}">${renderInline(link.label, filename)}</a>`);
        i = link.nextIndex;
        continue;
      }
    }
    if (s.startsWith("***", i)) {
      const end = findClosingEmphasis(s, "***", i + 3);
      if (end > i + 3) {
        out.push(`<strong><em>${renderInline(s.slice(i + 3, end), filename)}</em></strong>`);
        i = end + 3;
        continue;
      }
    }
    if (s.startsWith("**", i)) {
      const end = findClosingEmphasis(s, "**", i + 2);
      if (end > i + 2) {
        out.push(`<strong>${renderInline(s.slice(i + 2, end), filename)}</strong>`);
        i = end + 2;
        continue;
      }
    }
    if (
      s[i] === "*" &&
      (i === 0 || !/[A-Za-z0-9_/]/.test(s[i - 1])) &&
      s[i + 1] !== "*" &&
      s[i + 1] !== " "
    ) {
      const end = findClosingEmphasis(s, "*", i + 1);
      if (end > i + 1) {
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

function isBlockStart(line) {
  return (
    line.startsWith("```") ||
    /^#+(?:[ \t]|$)/.test(line) ||
    /^>(?:[ \t]|$)/.test(line) ||
    /^-(?:[ \t]|$)/.test(line) ||
    /^\d+\.(?:[ \t]|$)/.test(line)
  );
}

export function parseMarkdownBlocks(markdown, filename = "<post>") {
  const normalized = String(markdown).replace(/\r\n/g, "\n");
  if (FORBIDDEN_CHARS.test(normalized)) {
    throw new Error(`${filename}: contains forbidden control or bidi characters`);
  }
  const lines = normalized.split("\n");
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
      blocks.push({ type: "code", text: codeLines.join("\n") });
      continue;
    }

    const heading = /^(#+)(?:[ \t]+([\s\S]*))?$/.exec(line);
    if (heading) {
      const level = heading[1].length;
      const text = (heading[2] || "").trim();
      if (level === 1) {
        throw new Error(`${filename}: use ## or ### in article body (title already renders <h1>)`);
      }
      if (level >= 4) {
        throw new Error(`${filename}: headings deeper than ### are not supported`);
      }
      if (!text) {
        throw new Error(`${filename}: empty heading is not allowed`);
      }
      if (text.endsWith(".")) {
        throw new Error(`${filename}: heading \`${text}\` must not end with a period`);
      }
      if (EMOJI_RE.test(text)) {
        throw new Error(`${filename}: heading \`${text}\` must not contain emoji`);
      }
      blocks.push({ type: "heading", level, text });
      i++;
      continue;
    }

    if (/^>(?:[ \t]|$)/.test(line)) {
      const quoteLines = [];
      while (i < lines.length && /^>(?:[ \t]|$)/.test(lines[i])) {
        const text = lines[i].slice(1).trim();
        if (!text) throw new Error(`${filename}: empty blockquote line is not allowed`);
        quoteLines.push(text);
        i++;
      }
      blocks.push({ type: "blockquote", text: quoteLines.join(" ") });
      continue;
    }

    if (/^-(?:[ \t]|$)/.test(line)) {
      const items = [];
      while (i < lines.length && /^-(?:[ \t]|$)/.test(lines[i])) {
        const text = lines[i].slice(1).trim();
        if (!text) throw new Error(`${filename}: empty bullet list item is not allowed`);
        items.push(text);
        i++;
      }
      blocks.push({ type: "ul", items });
      continue;
    }

    if (/^\d+\.(?:[ \t]|$)/.test(line)) {
      const items = [];
      while (i < lines.length && /^\d+\.(?:[ \t]|$)/.test(lines[i])) {
        const text = lines[i].replace(/^\d+\./, "").trim();
        if (!text) throw new Error(`${filename}: empty numbered list item is not allowed`);
        items.push(text);
        i++;
      }
      blocks.push({ type: "ol", items });
      continue;
    }

    const para = [];
    while (i < lines.length && lines[i].trim() && !isBlockStart(lines[i])) {
      para.push(lines[i].trim());
      i++;
    }
    if (para.length === 0) {
      throw new Error(`${filename}: unexpected markdown syntax at line ${i + 1}`);
    }
    blocks.push({ type: "p", text: para.join(" ") });
  }

  return blocks;
}

export function validateArticleStructure(markdown, filename = "<post>") {
  const blocks = parseMarkdownBlocks(markdown, filename);
  if (blocks.length < 3 || blocks[0].type !== "p") {
    throw new Error(`${filename}: article must open with a single context paragraph before the first ## heading`);
  }
  if (blocks[1].type === "heading" && blocks[1].level === 3) {
    throw new Error(`${filename}: ### heading \`${blocks[1].text}\` must appear inside a ## section`);
  }
  if (blocks[1].type !== "heading" || blocks[1].level !== 2) {
    throw new Error(`${filename}: place exactly one opening context paragraph before the first ## heading`);
  }

  const h2Indices = [];
  for (let idx = 0; idx < blocks.length; idx++) {
    const block = blocks[idx];
    if (block.type === "heading") {
      if (block.level === 2) h2Indices.push(idx);
      const next = blocks[idx + 1];
      if (!next || next.type === "heading") {
        throw new Error(`${filename}: heading \`${block.text}\` must be followed by body content`);
      }
    }
  }

  if (h2Indices.length < MIN_H2_SECTIONS || h2Indices.length > MAX_H2_SECTIONS) {
    throw new Error(
      `${filename}: article must contain ${MIN_H2_SECTIONS}-${MAX_H2_SECTIONS} ## sections including \`${CLOSING_HEADING}\` (got ${h2Indices.length})`,
    );
  }

  const lastH2Idx = h2Indices[h2Indices.length - 1];
  const closingHeading = blocks[lastH2Idx];
  if (closingHeading.text !== CLOSING_HEADING) {
    throw new Error(`${filename}: final ## section must be titled \`${CLOSING_HEADING}\` (got \`${closingHeading.text}\`)`);
  }
  if (blocks.length !== lastH2Idx + 2 || blocks[lastH2Idx + 1].type !== "ul") {
    throw new Error(`${filename}: \`## ${CLOSING_HEADING}\` must contain only a single bullet list of links`);
  }
  const closingItems = blocks[lastH2Idx + 1].items;
  if (closingItems.length < CLOSING_MIN_LINKS || closingItems.length > CLOSING_MAX_LINKS) {
    throw new Error(
      `${filename}: \`## ${CLOSING_HEADING}\` must contain ${CLOSING_MIN_LINKS}-${CLOSING_MAX_LINKS} bullet links (got ${closingItems.length})`,
    );
  }
  for (const item of closingItems) {
    const rendered = renderInline(item, filename);
    if (!/<a href="/.test(rendered)) {
      throw new Error(`${filename}: every bullet in \`## ${CLOSING_HEADING}\` must include a Markdown link`);
    }
  }
  return blocks;
}

export function renderMarkdown(markdown, filename = "<post>") {
  const blocks = parseMarkdownBlocks(markdown, filename);
  const rendered = blocks.map((block) => {
    if (block.type === "code") {
      return `<pre class="post-code" tabindex="0"><code>${escHtml(block.text)}</code></pre>`;
    }
    if (block.type === "heading") {
      return `<h${block.level}>${renderInline(block.text, filename)}</h${block.level}>`;
    }
    if (block.type === "blockquote") {
      return `<blockquote><p>${renderInline(block.text, filename)}</p></blockquote>`;
    }
    if (block.type === "ul") {
      const items = block.items.map((item) => `        <li>${renderInline(item, filename)}</li>`);
      return `<ul>\n${items.join("\n")}\n      </ul>`;
    }
    if (block.type === "ol") {
      const items = block.items.map((item) => `        <li>${renderInline(item, filename)}</li>`);
      return `<ol>\n${items.join("\n")}\n      </ol>`;
    }
    return `<p>${renderInline(block.text, filename)}</p>`;
  });

  return rendered.map((b) => `      ${b}`).join("\n");
}

export function loadPosts(postsDir = POSTS_DIR) {
  if (!existsSync(postsDir)) return [];
  const files = readdirSync(postsDir).filter((f) => f.endsWith(".md")).sort();
  const posts = [];
  const slugs = new Set();
  const keys = new Set();
  for (const file of files) {
    const full = join(postsDir, file);
    const st = lstatSync(full);
    if (!st.isFile()) {
      throw new Error(`${file}: post must be a regular file`);
    }
    if (st.size > MAX_POST_BYTES) {
      throw new Error(`${file}: exceeds maximum post size (${st.size} > ${MAX_POST_BYTES} bytes)`);
    }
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

const MARK_SVG = `<svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="${BEAM_DROP_PATH}"/></svg>`;
const THEME_TOGGLE_EN = '<button type="button" class="theme-toggle"><span class="theme-to-dark"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z"/></svg><span class="visually-hidden">Switch to dark theme</span></span><span class="theme-to-light"><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/></svg><span class="visually-hidden">Switch to light theme</span></span></button>';
const THEME_TOGGLE_I18N = '<button type="button" class="theme-toggle"><span class="theme-to-dark"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8Z"/></svg><span class="visually-hidden" data-i18n="theme.toDark">Switch to dark theme</span></span><span class="theme-to-light"><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/></svg><span class="visually-hidden" data-i18n="theme.toLight">Switch to light theme</span></span></button>';

// Static data-i18n elements in build.mjs substitute plain text without ICU
// placeholders, so readingMinutes is emitted beside the localized unit span.
export function renderNewsCards(posts) {
  return posts.map((post) => {
    const cat = CATEGORIES[post.category];
    return `        <article class="news-card">
          <header class="news-card-head">
            <span class="news-cat is-${post.category}" data-i18n="${cat.key}">${escHtml(cat.en)}</span>
            <time datetime="${post.date}">${post.date}</time>
          </header>
          <h3><a class="news-card-link" href="/news/${post.slug}/" hreflang="en" aria-describedby="news-read-${post.slug}" data-i18n="news.post.${post.i18nKey}.title">${escHtml(post.title)}</a></h3>
          <p data-i18n="news.post.${post.i18nKey}.summary">${escHtml(post.summary)}</p>
          <footer class="news-card-foot">
            <span class="news-read"><span id="news-read-${post.slug}" data-i18n="news.read">Read article</span><svg class="news-arrow" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6"/></svg></span>
            <span class="news-mins"><span>${post.readingMinutes}</span> <span data-i18n="news.minRead">min read</span></span>
          </footer>
        </article>`;
  }).join("\n");
}

export function renderNewsHub(posts) {
  const cards = renderNewsCards(posts);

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
      ${MARK_SVG}
      <span>TotalDrop</span>
    </a>
    <nav class="top-nav" aria-label="Main" data-i18n-label="nav.label">
      <div class="top-links">
        <a href="${SITE}/#security" data-i18n="nav.security">Security</a>
        <a href="/news/" aria-current="page" data-i18n="nav.news">News</a>
        <a href="${SITE}/roadmap/" data-i18n="foot.roadmap">Roadmap</a>
        <a href="${SITE}/team/" data-i18n="foot.team">Team</a>
        <a href="${SITE}/donate/" data-i18n="foot.donate">Donate</a>
        <a href="${SITE}/brand/" data-i18n="foot.brand">Brand</a>
      </div>
      <a class="nav-dl" href="https://download.totaldrop.app/"><svg class="nav-dl-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v11M7 10l5 5 5-5M5 20h14"/></svg><span data-i18n="nav.download">Download</span></a>
      ${THEME_TOGGLE_I18N}
      <a class="lang-jump" href="#languages" data-i18n="lang.label">Language</a>
      <select class="lang" id="lang-select" aria-label="Language" data-i18n-label="lang.label" hidden></select>
      <details class="nav-menu">
        <summary class="nav-menu-btn" aria-label="Main" data-i18n-label="nav.label"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16"/></svg></summary>
        <div class="nav-menu-panel">
          <a href="${SITE}/#security" data-i18n="nav.security">Security</a>
          <a href="/news/" aria-current="page" data-i18n="nav.news">News</a>
          <a href="${SITE}/roadmap/" data-i18n="foot.roadmap">Roadmap</a>
          <a href="${SITE}/team/" data-i18n="foot.team">Team</a>
          <a href="${SITE}/donate/" data-i18n="foot.donate">Donate</a>
          <a href="${SITE}/brand/" data-i18n="foot.brand">Brand</a>
          <a class="nav-menu-dl" href="https://download.totaldrop.app/" data-i18n="nav.download">Download</a>
        </div>
      </details>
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
    <div class="foot-grid">
      <div class="foot-brand">
        <a class="brand" href="${SITE}/" aria-label="TotalDrop home" data-i18n-label="nav.home">
          <svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z"/></svg>
          <span>TotalDrop</span>
        </a>
        <p data-i18n="foot.line">TotalDrop is open source and built in the open.</p>
      </div>
      <ul class="foot-col" role="list">
        <li><a href="https://download.totaldrop.app/" data-i18n="nav.download">Download</a></li>
        <li><a href="${SITE}/#security" data-i18n="nav.security">Security</a></li>
        <li><a href="/news/" data-i18n="foot.news" aria-current="page">News</a></li>
        <li><a href="/news/feed.xml" data-i18n="foot.newsRss">News feed</a></li>
        <li><a href="/roadmap/" data-i18n="foot.roadmap">Roadmap</a></li>
        <li><a href="https://github.com/totaldrop-app/totaldrop/releases.atom" data-i18n="foot.rss">RSS</a></li>
      </ul>
      <ul class="foot-col" role="list">
        <li><a href="/team/" data-i18n="foot.team">Team</a></li>
        <li><a href="/brand/" data-i18n="foot.brand">Brand</a></li>
        <li><a href="/donate/" data-i18n="foot.donate">Donate</a></li>
        <li><a href="https://www.bestpractices.dev/projects/16332">OpenSSF Best Practices</a></li>
      </ul>
      <ul class="foot-col" role="list">
        <li><a href="/privacy" data-i18n="foot.privacy">Privacy</a></li>
        <li><a href="https://github.com/totaldrop-app">GitHub</a></li>
        <li><a href="https://x.com/totaldropapp" rel="me" aria-label="X: @totaldropapp">X</a></li>
        <li><a href="https://www.instagram.com/totaldropapp/" rel="me" aria-label="Instagram: @totaldropapp">Instagram</a></li>
        <li><a href="https://www.threads.com/@totaldropapp" rel="me" aria-label="Threads: @totaldropapp">Threads</a></li>
        <li><a href="mailto:hello@totaldrop.app">hello@totaldrop.app</a></li>
      </ul>
    </div>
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
      ${MARK_SVG}
      <span>TotalDrop</span>
    </a>
    <nav class="top-nav" aria-label="Main">
      <div class="top-links">
        <a href="${SITE}/#security">Security</a>
        <a href="/news/">News</a>
        <a href="${SITE}/roadmap/">Roadmap</a>
        <a href="${SITE}/team/">Team</a>
        <a href="${SITE}/donate/">Donate</a>
        <a href="${SITE}/brand/">Brand</a>
      </div>
      <a class="nav-dl" href="https://download.totaldrop.app/"><svg class="nav-dl-icon" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v11M7 10l5 5 5-5M5 20h14"/></svg><span>Download</span></a>
      ${THEME_TOGGLE_EN}
      <details class="nav-menu">
        <summary class="nav-menu-btn" aria-label="Main"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16"/></svg></summary>
        <div class="nav-menu-panel">
          <a href="${SITE}/#security">Security</a>
          <a href="/news/">News</a>
          <a href="${SITE}/roadmap/">Roadmap</a>
          <a href="${SITE}/team/">Team</a>
          <a href="${SITE}/donate/">Donate</a>
          <a href="${SITE}/brand/">Brand</a>
          <a class="nav-menu-dl" href="https://download.totaldrop.app/">Download</a>
        </div>
      </details>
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
    <div class="foot-grid">
      <div class="foot-brand">
        <a class="brand" href="${SITE}/" aria-label="TotalDrop home" data-i18n-label="nav.home">
          <svg class="mark" viewBox="0 0 112 112" aria-hidden="true"><path class="mk" d="M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z"/></svg>
          <span>TotalDrop</span>
        </a>
        <p data-i18n="foot.line">TotalDrop is open source and built in the open.</p>
      </div>
      <ul class="foot-col" role="list">
        <li><a href="https://download.totaldrop.app/" data-i18n="nav.download">Download</a></li>
        <li><a href="${SITE}/#security" data-i18n="nav.security">Security</a></li>
        <li><a href="/news/" data-i18n="foot.news">News</a></li>
        <li><a href="/news/feed.xml" data-i18n="foot.newsRss">News feed</a></li>
        <li><a href="/roadmap/" data-i18n="foot.roadmap">Roadmap</a></li>
        <li><a href="https://github.com/totaldrop-app/totaldrop/releases.atom" data-i18n="foot.rss">RSS</a></li>
      </ul>
      <ul class="foot-col" role="list">
        <li><a href="/team/" data-i18n="foot.team">Team</a></li>
        <li><a href="/brand/" data-i18n="foot.brand">Brand</a></li>
        <li><a href="/donate/" data-i18n="foot.donate">Donate</a></li>
        <li><a href="https://www.bestpractices.dev/projects/16332">OpenSSF Best Practices</a></li>
      </ul>
      <ul class="foot-col" role="list">
        <li><a href="/privacy" data-i18n="foot.privacy">Privacy</a></li>
        <li><a href="https://github.com/totaldrop-app">GitHub</a></li>
        <li><a href="https://x.com/totaldropapp" rel="me" aria-label="X: @totaldropapp">X</a></li>
        <li><a href="https://www.instagram.com/totaldropapp/" rel="me" aria-label="Instagram: @totaldropapp">Instagram</a></li>
        <li><a href="https://www.threads.com/@totaldropapp" rel="me" aria-label="Threads: @totaldropapp">Threads</a></li>
        <li><a href="mailto:hello@totaldrop.app">hello@totaldrop.app</a></li>
      </ul>
    </div>
  </footer>
</body>
</html>
`;
}

export function renderAtomFeed(posts) {
  const latestDate = posts.reduce((max, p) => (p.date > max ? p.date : max), "");
  const updated = latestDate ? `${latestDate}T00:00:00Z` : "2026-01-01T00:00:00Z";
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

export function syncHomepageLatest(homeHtml, posts) {
  const re = /(<!-- news:latest -->)[\s\S]*?(<!-- \/news:latest -->)/;
  if (!re.test(homeHtml)) {
    throw new Error("site/public/index.html: missing <!-- news:latest --> markers");
  }
  const latest = renderNewsCards(posts.slice(0, 3));
  return homeHtml.replace(re, (_, open, close) => `${open}\n${latest}\n        ${close}`);
}

function isFileWithinPublic(candidate, publicDir = PUBLIC_DIR) {
  const base = resolve(publicDir);
  const full = resolve(candidate);
  const rel = relative(base, full);
  if (rel.startsWith("..") || isAbsolute(rel)) return false;
  return existsSync(full) && statSync(full).isFile();
}

const SITE_ORIGIN = new URL(SITE).origin;

export function checkInternalLinks(postHtml, slug, validSlugs, publicDir = PUBLIC_DIR) {
  const missing = [];
  for (const m of postHtml.matchAll(/\bhref="([^"]+)"/g)) {
    const href = m[1];
    let raw = null;
    if (href.startsWith("/")) {
      raw = href.split(/[?#]/, 1)[0];
    } else if (/^https?:/i.test(href)) {
      let parsed;
      try {
        parsed = new URL(href);
      } catch {
        continue;
      }
      if (parsed.origin !== SITE_ORIGIN) continue;
      raw = parsed.pathname || "/";
    } else {
      continue;
    }
    if (raw === "/") continue;
    if (raw.startsWith("//") || raw.includes("\\") || raw.split("/").some((seg) => seg === "." || seg === "..")) {
      missing.push(`site/news/posts/${slug}.md: invalid internal link ${raw}`);
      continue;
    }
    if (raw === "/news/feed.xml") continue;
    const rel = raw.slice(1).replace(/\/$/, "");
    if (!rel) continue;
    if (rel === "news") continue;
    if (rel.startsWith("news/")) {
      if (validSlugs.has(rel.slice("news/".length))) continue;
      missing.push(`site/news/posts/${slug}.md: broken internal link ${raw}`);
      continue;
    }
    if (
      isFileWithinPublic(join(publicDir, rel), publicDir) ||
      isFileWithinPublic(join(publicDir, rel, "index.html"), publicDir) ||
      isFileWithinPublic(join(publicDir, `${rel}.html`), publicDir)
    ) {
      continue;
    }
    missing.push(`site/news/posts/${slug}.md: broken internal link ${raw}`);
  }
  return missing;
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

  const validSlugs = new Set(posts.map((p) => p.slug));
  const expectedFiles = new Map();
  expectedFiles.set(join(NEWS_OUT_DIR, "index.html"), renderNewsHub(posts));
  expectedFiles.set(join(NEWS_OUT_DIR, "feed.xml"), renderAtomFeed(posts));
  for (let i = 0; i < posts.length; i++) {
    const post = posts[i];
    const nextPost = i > 0 ? posts[i - 1] : null;
    const prevPost = i + 1 < posts.length ? posts[i + 1] : null;
    const postHtml = renderNewsPost(post, prevPost, nextPost);
    errors.push(...checkInternalLinks(postHtml, post.slug, validSlugs));
    expectedFiles.set(join(NEWS_OUT_DIR, post.slug, "index.html"), postHtml);
  }

  const homePath = join(PUBLIC_DIR, "index.html");
  const homeHtml = readFileSync(homePath, "utf8");
  let expectedHome;
  try {
    expectedHome = syncHomepageLatest(homeHtml, posts);
  } catch (e) {
    errors.push(e.message);
  }

  if (write && errors.length === 0) {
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
    if (expectedHome !== undefined && expectedHome !== homeHtml) {
      writeFileSync(homePath, expectedHome);
    }
  } else if (!write) {
    const stale = [];
    for (const [filePath, content] of expectedFiles) {
      if (!existsSync(filePath) || readFileSync(filePath, "utf8") !== content) {
        stale.push(filePath.slice(root.length + 1));
      }
    }
    if (expectedHome !== undefined && expectedHome !== homeHtml) {
      stale.push("site/public/index.html");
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

if (
  process.argv[1] &&
  existsSync(process.argv[1]) &&
  realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))
) {
  main();
}
