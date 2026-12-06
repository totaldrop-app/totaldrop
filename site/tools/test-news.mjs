// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-news.mjs
//
// Verifies the /news/ engineering blog generator, strict Markdown/HTML/XML
// escaping, frontmatter validation, Atom 1.0 feed output, homepage Latest News
// alignment, CSP hygiene, and 35-language parity (#793).
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import {
  CATEGORIES,
  NEWS_OUT_DIR,
  POSTS_DIR,
  PUBLIC_DIR,
  estimateReadingMinutes,
  isSafeHref,
  isValidIsoDate,
  loadPosts,
  parseFrontmatter,
  renderAtomFeed,
  renderMarkdown,
  renderNewsHub,
  renderNewsPost,
} from "./news.mjs";
import { TAGS } from "./build.mjs";

const root = join(PUBLIC_DIR, "..", "..");
const read = (...parts) => readFileSync(join(...parts), "utf8");

test("parseFrontmatter rejects malformed frontmatter, invalid dates, slugs, categories, markup, and control chars", () => {
  const base = [
    "---",
    "slug: 2026-12-06-valid-post",
    "title: Valid title",
    "date: 2026-12-06",
    "category: security",
    "i18nKey: validPost",
    "issues: 41, 793",
    "summary: Plain summary text.",
    "---",
    "",
    "Body text.",
  ].join("\n");

  const ok = parseFrontmatter(base, "2026-12-06-valid-post.md");
  assert.equal(ok.slug, "2026-12-06-valid-post");
  assert.deepEqual(ok.issues, [41, 793]);
  assert.equal(ok.readingMinutes, 1);

  assert.throws(() => parseFrontmatter("no frontmatter"), /frontmatter/);
  assert.throws(() => parseFrontmatter(base.replace("date: 2026-12-06", "date: 2026-02-30"), "2026-12-06-valid-post.md"), /invalid ISO date/);
  assert.throws(() => parseFrontmatter(base, "wrong-name.md"), /must match filename stem/);
  assert.throws(() => parseFrontmatter(base.replace("security", "marketing"), "2026-12-06-valid-post.md"), /unsupported category/);
  assert.throws(() => parseFrontmatter(base.replace("Valid title", "<b>XSS</b>"), "2026-12-06-valid-post.md"), /plain text/);
  assert.throws(() => parseFrontmatter(base.replace("41, 793", "abc"), "2026-12-06-valid-post.md"), /invalid issue number/);
  assert.throws(() => parseFrontmatter(base + "\u202e", "2026-12-06-valid-post.md"), /forbidden control or bidi/);
  assert.throws(() => parseFrontmatter(base.replace("Body text.", ""), "2026-12-06-valid-post.md"), /body is empty/);
  assert.equal(isValidIsoDate("2024-02-29"), true);
  assert.equal(isValidIsoDate("2026-02-29"), false);
});

test("renderMarkdown escapes raw HTML/XSS and rejects unsafe link schemes", () => {
  const safe = renderMarkdown([
    "## Section & <script>alert(1)</script>",
    "",
    "Text with `<code>` and **bold** and *italic* and [TotalDrop](https://totaldrop.app/security/).",
    "",
    "- Item <img src=x onerror=alert(1)>",
    "",
    "1. First step",
    "2. Second step",
    "",
    "> Quote with & sign",
    "",
    "```sh",
    "echo \"<tag>\"",
    "```",
  ].join("\n"), "test.md");

  assert.doesNotMatch(safe, /<script\b/i);
  assert.doesNotMatch(safe, /<img\b/i);
  assert.doesNotMatch(safe, /<[^>]+\son[a-z]+=/i);
  assert.ok(safe.includes("&lt;script&gt;alert(1)&lt;/script&gt;"));
  assert.ok(safe.includes("&lt;img src=x onerror=alert(1)&gt;"));
  assert.ok(safe.includes('href="https://totaldrop.app/security/"'));
  assert.ok(safe.includes("<ol>"));
  assert.ok(safe.includes("<ul>"));
  assert.ok(safe.includes("<blockquote>"));
  assert.ok(safe.includes('<pre class="post-code"><code>echo &quot;&lt;tag&gt;&quot;</code></pre>'));

  assert.equal(isSafeHref("https://totaldrop.app/news/"), true);
  assert.equal(isSafeHref("/security/"), true);
  assert.equal(isSafeHref("javascript:alert(1)"), false);
  assert.equal(isSafeHref("data:text/html,hi"), false);
  assert.equal(isSafeHref("http://example.com/"), false);
  assert.equal(isSafeHref("//evil.example/"), false);

  assert.throws(() => renderMarkdown("[click](javascript:alert(1))", "bad.md"), /rejected unsafe link URL/);
  assert.throws(() => renderMarkdown("# Top heading not allowed", "bad.md"), /use ## or ###/);
  assert.throws(() => renderMarkdown("```sh\nunclosed", "bad.md"), /unclosed fenced code block/);
  assert.ok(estimateReadingMinutes("word ".repeat(440)) === 2);
});

test("renderAtomFeed produces well-formed RFC 4287 XML with escaped special characters", () => {
  const xml = renderAtomFeed([
    {
      slug: "2026-12-06-escape-test",
      title: `Cats & Dogs <"test"> 'quote'`,
      date: "2026-12-06",
      category: "engineering",
      i18nKey: "escapeTest",
      summary: `Summary & <tag> "quoted" 'single'`,
      issues: [],
      body: "Body.",
      readingMinutes: 1,
    },
  ]);
  assert.match(xml, /^<\?xml version="1\.0" encoding="UTF-8"\?>/);
  assert.match(xml, /<feed xmlns="http:\/\/www\.w3\.org\/2005\/Atom" xml:lang="en">/);
  assert.ok(xml.includes("&lt;&quot;test&quot;&gt; &apos;quote&apos;"));
  assert.ok(xml.includes("Summary &amp; &lt;tag&gt; &quot;quoted&quot; &apos;single&apos;"));
  assert.ok(xml.includes('<updated>2026-12-06T00:00:00Z</updated>'));
  assert.ok(xml.includes('<link href="https://totaldrop.app/news/feed.xml" rel="self" type="application/atom+xml"/>'));
});

test("checked-in posts, generated hub/articles/feed, homepage preview, and sitemap stay in sync", () => {
  const posts = loadPosts(POSTS_DIR);
  assert.ok(posts.length >= 3, "expected at least 3 launch articles");

  const hub = read(NEWS_OUT_DIR, "index.html");
  assert.equal(hub, renderNewsHub(posts), "site/public/news/index.html matches generator output");

  const feed = read(NEWS_OUT_DIR, "feed.xml");
  assert.equal(feed, renderAtomFeed(posts), "site/public/news/feed.xml matches generator output");

  const home = read(PUBLIC_DIR, "index.html");
  assert.match(home, /<section class="block" id="news"/, "homepage includes #news preview strip");
  assert.match(home, /rel="alternate" type="application\/atom\+xml" title="TotalDrop News" href="https:\/\/totaldrop\.app\/news\/feed\.xml"/);

  const sitemap = read(PUBLIC_DIR, "sitemap.xml");
  assert.ok(sitemap.includes("<loc>https://totaldrop.app/news/</loc>"));

  for (let i = 0; i < posts.length; i++) {
    const post = posts[i];
    const nextPost = i > 0 ? posts[i - 1] : null;
    const prevPost = i + 1 < posts.length ? posts[i + 1] : null;
    const postFile = join(NEWS_OUT_DIR, post.slug, "index.html");
    assert.ok(existsSync(postFile), `generated article exists: ${post.slug}`);
    const html = read(postFile);
    assert.equal(html, renderNewsPost(post, prevPost, nextPost), `${post.slug}/index.html matches generator output`);
    assert.doesNotMatch(html, /\bdata-redirect\b/, `${post.slug}: no data-redirect on English article`);
    assert.doesNotMatch(html, /app\.js/, `${post.slug}: no app.js on English article`);
    assert.doesNotMatch(html, /\sstyle="[^"]*"/i, `${post.slug}: strict CSP (no inline styles)`);
    assert.doesNotMatch(html, /\son[a-z]+=/i, `${post.slug}: strict CSP (no inline handlers)`);
    assert.ok(sitemap.includes(`<loc>https://totaldrop.app/news/${post.slug}/</loc>`), `sitemap includes ${post.slug}`);
    if (i < 3) {
      assert.ok(home.includes(`href="/news/${post.slug}/"`), `homepage #news links to latest article ${post.slug}`);
    }
  }
});

test("all 35 locales translate every /news/ hub and post summary key", () => {
  const posts = loadPosts(POSTS_DIR);
  const requiredKeys = [
    "nav.news",
    "foot.news",
    "foot.newsRss",
    "meta.news.title",
    "meta.news.desc",
    "news.eyebrow",
    "news.title",
    "news.lede",
    "news.feed",
    "news.releases",
    "news.englishNote",
    "news.latest",
    "news.all",
    "news.read",
    "news.minRead",
    ...Object.values(CATEGORIES).map((c) => c.key),
    ...posts.flatMap((p) => [`news.post.${p.i18nKey}.title`, `news.post.${p.i18nKey}.summary`]),
  ];

  const en = JSON.parse(read(PUBLIC_DIR, "i18n", "en.json"));
  for (const post of posts) {
    assert.equal(en[`news.post.${post.i18nKey}.title`], post.title, `en.json title matches ${post.slug}`);
    assert.equal(en[`news.post.${post.i18nKey}.summary`], post.summary, `en.json summary matches ${post.slug}`);
  }

  for (const tag of TAGS) {
    const dict = JSON.parse(read(PUBLIC_DIR, "i18n", `${tag}.json`));
    for (const key of requiredKeys) {
      assert.equal(typeof dict[key], "string", `${tag}.json missing ${key}`);
      assert.ok(dict[key].trim().length > 0, `${tag}.json empty ${key}`);
    }
  }
  assert.ok(existsSync(join(root, "site", "news", "posts")));
});
