// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// node --test site/tools/test-news.mjs
//
// Verifies the /news/ engineering blog generator, strict Markdown/HTML/XML
// escaping, frontmatter validation, Atom 1.0 feed output, homepage Latest News
// sync, Beam Drop mark parity, headers/routes, CSP hygiene, and 35-language parity (#793).
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  BEAM_DROP_PATH,
  CATEGORIES,
  CLOSING_HEADING,
  MAX_POST_BYTES,
  NEWS_OUT_DIR,
  POSTS_DIR,
  PUBLIC_DIR,
  checkInternalLinks,
  estimateReadingMinutes,
  isSafeHref,
  isValidIsoDate,
  loadPosts,
  parseFrontmatter,
  renderAtomFeed,
  renderInline,
  renderMarkdown,
  renderNewsHub,
  renderNewsPost,
  syncHomepageLatest,
  validateArticleStructure,
} from "./news.mjs";
import { TAGS } from "./build.mjs";

const root = join(PUBLIC_DIR, "..", "..");
const read = (...parts) => readFileSync(join(...parts), "utf8");

const VALID_BODY = [
  "Opening context paragraph explaining what shipped and why it matters to readers.",
  "",
  "## First technical section",
  "",
  "Detailed engineering notes backed by concrete repository references.",
  "",
  "## Second technical section",
  "",
  "- **Key property:** Verifiable technical detail.",
  "",
  `## ${CLOSING_HEADING}`,
  "",
  "- **Site page:** Visit the [Brand page](/brand/).",
  "- **Source code:** Inspect the [TotalDrop repository](https://github.com/totaldrop-app/totaldrop).",
].join("\n");

function makePost(overrides = {}) {
  const fields = {
    slug: "2026-12-06-valid-post",
    title: "Valid engineering update title",
    date: "2026-12-06",
    category: "security",
    i18nKey: "validPost",
    issues: "41, 793",
    summary: "A concise single-sentence summary of at least sixty characters grounded in repository facts.",
    body: VALID_BODY,
    ...overrides,
  };
  const header = [
    `slug: ${fields.slug}`,
    `title: ${fields.title}`,
    `date: ${fields.date}`,
    `category: ${fields.category}`,
    `i18nKey: ${fields.i18nKey}`,
    ...(fields.issues !== null ? [`issues: ${fields.issues}`] : []),
    `summary: ${fields.summary}`,
  ].join("\n");
  return `---\n${header}\n---\n\n${fields.body}\n`;
}

test("parseFrontmatter enforces canonical key order, bounds, slug/date prefix, ascending issues, plain text, and uniform article structure", () => {
  const base = makePost();
  const ok = parseFrontmatter(base, "2026-12-06-valid-post.md");
  assert.equal(ok.slug, "2026-12-06-valid-post");
  assert.deepEqual(ok.issues, [41, 793]);
  assert.equal(ok.readingMinutes, 1);

  const multiQuoted = parseFrontmatter(
    makePost({ title: '"Mineral" and "Beam Drop" design update' }),
    "2026-12-06-valid-post.md",
  );
  assert.equal(multiQuoted.title, '"Mineral" and "Beam Drop" design update');

  const outerQuoted = parseFrontmatter(
    makePost({ title: '"Quoted engineering update title"' }),
    "2026-12-06-valid-post.md",
  );
  assert.equal(outerQuoted.title, "Quoted engineering update title");

  // TEMPLATE.md itself must always stay valid against parseFrontmatter, renderNewsPost, and checkInternalLinks.
  const templatePath = join(root, "site", "news", "TEMPLATE.md");
  const templatePost = parseFrontmatter(read(templatePath), "2026-12-31-example-update-title.md");
  assert.equal(templatePost.slug, "2026-12-31-example-update-title");
  assert.deepEqual(
    checkInternalLinks(renderNewsPost(templatePost), templatePost.slug, new Set([templatePost.slug])),
    [],
    "TEMPLATE.md internal links must resolve cleanly",
  );

  // Omitting optional `issues` succeeds.
  const noIssues = parseFrontmatter(makePost({ issues: null }), "2026-12-06-valid-post.md");
  assert.deepEqual(noIssues.issues, []);

  assert.throws(() => parseFrontmatter("no frontmatter"), /frontmatter/);
  assert.throws(() => parseFrontmatter(base + "a".repeat(MAX_POST_BYTES), "2026-12-06-valid-post.md"), /maximum post size/);
  assert.throws(() => parseFrontmatter(base.replace("summary:", "no-colon-line\nsummary:"), "2026-12-06-valid-post.md"), /invalid frontmatter line/);
  assert.throws(() => parseFrontmatter(base.replace("summary:", "extra: 1\nsummary:"), "2026-12-06-valid-post.md"), /unsupported frontmatter key/);
  assert.throws(() => parseFrontmatter(base.replace("summary:", "title: Dup\nsummary:"), "2026-12-06-valid-post.md"), /duplicate frontmatter key/);
  assert.throws(
    () => parseFrontmatter(base.replace("title: Valid engineering update title\ndate: 2026-12-06", "date: 2026-12-06\ntitle: Valid engineering update title"), "2026-12-06-valid-post.md"),
    /out of canonical order/,
  );
  assert.throws(() => parseFrontmatter(base.replace(/summary: .*\n/, ""), "2026-12-06-valid-post.md"), /missing required frontmatter field `summary`/);
  assert.throws(() => parseFrontmatter(makePost({ slug: "../evil" }), "x.md"), /invalid slug/);
  assert.throws(() => parseFrontmatter(makePost({ slug: "UpperCaseSlug" }), "x.md"), /invalid slug/);
  assert.throws(() => parseFrontmatter(makePost({ slug: "ab" }), "x.md"), /invalid slug/);
  assert.throws(() => parseFrontmatter(makePost({ slug: "2026-12-01-valid-post" }), "2026-12-01-valid-post.md"), /must start with date prefix/);
  assert.throws(() => parseFrontmatter(makePost({ slug: "2026-12-06-" }), "2026-12-06-.md"), /invalid slug suffix/);
  assert.throws(() => parseFrontmatter(makePost({ slug: "2026-12-06-bad--slug" }), "2026-12-06-bad--slug.md"), /invalid slug suffix/);
  assert.throws(() => parseFrontmatter(makePost({ slug: "2026-12-06-trailing-" }), "2026-12-06-trailing-.md"), /invalid slug suffix/);
  assert.throws(() => parseFrontmatter(makePost({ i18nKey: "bad_key" }), "2026-12-06-valid-post.md"), /invalid i18nKey/);
  assert.throws(() => parseFrontmatter(makePost({ i18nKey: "UpperCamel" }), "2026-12-06-valid-post.md"), /invalid i18nKey/);
  assert.throws(() => parseFrontmatter(makePost({ date: "2026-02-30" }), "2026-12-06-valid-post.md"), /invalid ISO date/);
  assert.throws(() => parseFrontmatter(base, "wrong-name.md"), /must match filename stem/);
  assert.throws(() => parseFrontmatter(makePost({ category: "marketing" }), "2026-12-06-valid-post.md"), /unsupported category/);
  assert.throws(() => parseFrontmatter(makePost({ title: "<b>XSS injection title</b>" }), "2026-12-06-valid-post.md"), /plain text/);
  assert.throws(() => parseFrontmatter(makePost({ summary: "<b>Markup inside a sufficiently long summary sentence for testing purposes.</b>" }), "2026-12-06-valid-post.md"), /plain text/);
  assert.throws(() => parseFrontmatter(makePost({ title: "Launch update with rocket 🚀" }), "2026-12-06-valid-post.md"), /must not contain emoji/);
  assert.throws(() => parseFrontmatter(makePost({ summary: "Summary sentence with at least sixty characters and an emoji 🚀 at the end." }), "2026-12-06-valid-post.md"), /must not contain emoji/);
  assert.throws(() => parseFrontmatter(makePost({ title: "Too short" }), "2026-12-06-valid-post.md"), /title length must be/);
  assert.throws(() => parseFrontmatter(makePost({ title: `"      Hi.      "` }), "2026-12-06-valid-post.md"), /title length must be/);
  assert.throws(() => parseFrontmatter(makePost({ title: "a".repeat(91) }), "2026-12-06-valid-post.md"), /title length must be/);
  assert.throws(() => parseFrontmatter(makePost({ title: "Valid title that ends with a period." }), "2026-12-06-valid-post.md"), /title must not end with a period/);
  assert.throws(() => parseFrontmatter(makePost({ summary: "Too short." }), "2026-12-06-valid-post.md"), /summary length must be/);
  assert.throws(() => parseFrontmatter(makePost({ summary: `"${" ".repeat(40)}Too short.${" ".repeat(20)}"` }), "2026-12-06-valid-post.md"), /summary length must be/);
  assert.throws(() => parseFrontmatter(makePost({ summary: `${"a".repeat(260)}.` }), "2026-12-06-valid-post.md"), /summary length must be/);
  assert.throws(() => parseFrontmatter(makePost({ summary: "A summary that is well over sixty characters long but forgets its trailing period" }), "2026-12-06-valid-post.md"), /summary must end with a period/);
  assert.throws(() => parseFrontmatter(makePost({ issues: "" }), "2026-12-06-valid-post.md"), /empty `issues` field/);
  assert.throws(() => parseFrontmatter(makePost({ issues: "abc" }), "2026-12-06-valid-post.md"), /invalid issue number/);
  assert.throws(() => parseFrontmatter(makePost({ issues: "793, 41" }), "2026-12-06-valid-post.md"), /strictly ascending without duplicates/);
  assert.throws(() => parseFrontmatter(makePost({ issues: "41, 41" }), "2026-12-06-valid-post.md"), /strictly ascending without duplicates/);
  assert.throws(() => parseFrontmatter(base + "\u202e", "2026-12-06-valid-post.md"), /forbidden control or bidi/);
  assert.throws(() => parseFrontmatter(base + "\r", "2026-12-06-valid-post.md"), /forbidden control or bidi/);
  assert.throws(() => parseFrontmatter(makePost({ body: "" }), "2026-12-06-valid-post.md"), /body is empty/);
  assert.equal(isValidIsoDate("2024-02-29"), true);
  assert.equal(isValidIsoDate("2026-02-29"), false);
});

test("validateArticleStructure enforces uniform opening paragraph, section hierarchy, and closing Verify and read more links", () => {
  assert.ok(validateArticleStructure(VALID_BODY, "ok.md").length > 0);
  assert.ok(
    validateArticleStructure(
      VALID_BODY.replace(
        "## Second technical section\n\n",
        "## Second technical section\n\nSection overview.\n\n### Subsection detail\n\nExtra context.\n\n",
      ),
      "sub.md",
    ).length > 0,
  );
  assert.throws(() => validateArticleStructure("## No opening paragraph\n\nBody.", "a.md"), /open with a single context paragraph/);
  assert.throws(
    () => validateArticleStructure("Para one.\n\n### Early subheading\n\nText.", "a.md"),
    /### heading `Early subheading` must appear inside a ## section/,
  );
  assert.throws(
    () => validateArticleStructure("Para one.\n\nPara two.\n\n## Section\n\nText.", "a.md"),
    /exactly one opening context paragraph/,
  );
  assert.throws(
    () => validateArticleStructure("Intro.\n\n## One\n\nBody.\n\n## Two\n\nBody.\n\n### Sub without content", "a.md"),
    /heading `Sub without content` must be followed by body content/,
  );
  assert.throws(
    () => validateArticleStructure("Intro.\n\n## One\n\n## Two\n\nBody.", "a.md"),
    /heading `One` must be followed by body content/,
  );
  assert.throws(
    () => validateArticleStructure(`Intro.\n\n## Only one core section\n\nBody.\n\n## ${CLOSING_HEADING}\n\n- [A](/brand/)\n- [B](/news/)`, "a.md"),
    /must contain 3-6 ## sections/,
  );
  assert.throws(
    () =>
      validateArticleStructure(
        `Intro.\n\n## S1\n\nB.\n\n## S2\n\nB.\n\n## S3\n\nB.\n\n## S4\n\nB.\n\n## S5\n\nB.\n\n## S6\n\nB.\n\n## ${CLOSING_HEADING}\n\n- [A](/brand/)\n- [B](/news/)`,
        "a.md",
      ),
    /must contain 3-6 ## sections/,
  );
  assert.throws(
    () => validateArticleStructure("Intro.\n\n## One\n\nBody.\n\n## Two\n\nBody.\n\n## Wrong closing heading\n\n- [A](/brand/)\n- [B](/news/)", "a.md"),
    /final ## section must be titled `Verify and read more`/,
  );
  assert.throws(
    () => validateArticleStructure(`Intro.\n\n## One\n\nBody.\n\n## Two\n\nBody.\n\n## ${CLOSING_HEADING}\n\nJust a paragraph.`, "a.md"),
    /must contain only a single bullet list of links/,
  );
  assert.throws(
    () => validateArticleStructure(`Intro.\n\n## One\n\nBody.\n\n## Two\n\nBody.\n\n## ${CLOSING_HEADING}\n\n- [A](/brand/)\n- [B](/news/)\n\nExtra trailing paragraph.`, "a.md"),
    /must contain only a single bullet list of links/,
  );
  assert.throws(
    () => validateArticleStructure(`Intro.\n\n## One\n\nBody.\n\n## Two\n\nBody.\n\n## ${CLOSING_HEADING}\n\n- [Only one](/brand/)`, "a.md"),
    /must contain 2-4 bullet links/,
  );
  assert.throws(
    () => validateArticleStructure(`Intro.\n\n## One\n\nBody.\n\n## Two\n\nBody.\n\n## ${CLOSING_HEADING}\n\n- [A](/brand/)\n- [B](/news/)\n- [C](/team/)\n- [D](/roadmap/)\n- [E](/donate/)`, "a.md"),
    /must contain 2-4 bullet links/,
  );
  assert.throws(
    () => validateArticleStructure(`Intro.\n\n## One\n\nBody.\n\n## Two\n\nBody.\n\n## ${CLOSING_HEADING}\n\n- [Has link](/brand/)\n- Missing a link`, "a.md"),
    /must include a Markdown link/,
  );
  assert.throws(
    () => validateArticleStructure(`Intro.\n\n## One\n\nBody.\n\n## Two\n\nBody.\n\n## ${CLOSING_HEADING}\n\n- [Has link](/brand/)\n- **Code only:** \`[Fake](/brand/)\``, "a.md"),
    /must include a Markdown link/,
  );
  assert.throws(
    () => validateArticleStructure(`Intro.\n\n## One\n\nBody.\n\n## Two\n\nBody.\n\n## ${CLOSING_HEADING}\n\n- [Has link](/brand/)\n- [Bad](javascript:alert(1))`, "a.md"),
    /rejected unsafe link URL/,
  );
});

test("renderMarkdown escapes raw HTML/XSS, handles inline edge cases, and rejects unsafe links, empty headings/lists/quotes, and invalid headings", () => {
  const safe = renderMarkdown([
    "## Section & <script>alert(1)</script>",
    "",
    "Text with `<code>` and **bold** and *italic* and [TotalDrop](https://totaldrop.app/brand/).",
    "",
    "#hashtag and --- stay plain paragraphs.",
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
  assert.ok(safe.includes("<p>#hashtag and --- stay plain paragraphs.</p>"));
  assert.ok(safe.includes('href="https://totaldrop.app/brand/"'));
  assert.ok(safe.includes("<ol>"));
  assert.ok(safe.includes("<ul>"));
  assert.ok(safe.includes("<blockquote>"));
  assert.ok(safe.includes('<pre class="post-code" tabindex="0"><code>echo &quot;&lt;tag&gt;&quot;</code></pre>'));

  assert.equal(renderInline("**Use `**` operator**"), "<strong>Use <code>**</code> operator</strong>");
  assert.equal(renderInline("*glob `a*b` here*"), "<em>glob <code>a*b</code> here</em>");
  assert.equal(renderInline("***bold italic***"), "<strong><em>bold italic</em></strong>");
  assert.equal(renderInline("formal/*.spthy and crates/*.rs"), "formal/*.spthy and crates/*.rs");
  assert.equal(
    renderInline("[Spec](https://example.org/Spec_(draft))"),
    '<a href="https://example.org/Spec_(draft)">Spec</a>',
  );
  assert.equal(
    renderInline("[Nested](https://example.org/a_(b_(c)))"),
    '<a href="https://example.org/a_(b_(c))">Nested</a>',
  );

  assert.equal(isSafeHref("https://totaldrop.app/news/"), true);
  assert.equal(isSafeHref("/brand/"), true);
  assert.equal(isSafeHref("/#security"), true);
  assert.equal(isSafeHref("javascript:alert(1)"), false);
  assert.equal(isSafeHref("data:text/html,hi"), false);
  assert.equal(isSafeHref("http://example.com/"), false);
  assert.equal(isSafeHref("//evil.example/"), false);
  assert.equal(isSafeHref("/\\evil.example/"), false);
  assert.equal(isSafeHref("/../README.md"), false);
  assert.equal(isSafeHref("/news/./foo"), false);
  assert.equal(isSafeHref("/brand/\u202e"), false);
  assert.equal(isSafeHref("https://user:pass@totaldrop.app/"), false);

  assert.throws(() => renderMarkdown("[click](javascript:alert(1))", "bad.md"), /rejected unsafe link URL/);
  assert.throws(() => renderMarkdown("[escape](/../README.md)", "bad.md"), /rejected unsafe link URL/);
  assert.throws(() => renderMarkdown("# Top heading not allowed", "bad.md"), /use ## or ###/);
  assert.throws(() => renderMarkdown("#", "bad.md"), /use ## or ###/);
  assert.throws(() => renderMarkdown("#### Too deep heading", "bad.md"), /headings deeper than ###/);
  assert.throws(() => renderMarkdown("####### Seven hashes", "bad.md"), /headings deeper than ###/);
  assert.throws(() => renderMarkdown("Intro.\n\n## \n\nOutro.", "bad.md"), /empty heading/);
  assert.throws(() => renderMarkdown("Intro.\n\n##\n\nOutro.", "bad.md"), /empty heading/);
  assert.throws(() => renderMarkdown("Intro.\n\n###\t\n\nOutro.", "bad.md"), /empty heading/);
  assert.throws(() => renderMarkdown("## foo\rbar", "bad.md"), /forbidden control or bidi/);
  assert.throws(() => renderMarkdown("## foo\u2028bar", "bad.md"), /forbidden control or bidi/);
  assert.throws(() => renderMarkdown("## foo\u2029bar", "bad.md"), /forbidden control or bidi/);
  assert.throws(() => renderMarkdown("## Heading ending in period.", "bad.md"), /must not end with a period/);
  assert.throws(() => renderMarkdown("## Heading with emoji 🚀", "bad.md"), /must not contain emoji/);
  assert.throws(() => renderMarkdown("- ", "bad.md"), /empty bullet list item/);
  assert.throws(() => renderMarkdown("-", "bad.md"), /empty bullet list item/);
  assert.throws(() => renderMarkdown("1. ", "bad.md"), /empty numbered list item/);
  assert.throws(() => renderMarkdown("1.", "bad.md"), /empty numbered list item/);
  assert.throws(() => renderMarkdown("> ", "bad.md"), /empty blockquote line/);
  assert.throws(() => renderMarkdown(">", "bad.md"), /empty blockquote line/);
  assert.throws(() => renderMarkdown("```sh\nunclosed", "bad.md"), /unclosed fenced code block/);
  assert.equal(estimateReadingMinutes("word ".repeat(440)), 2);
});

test("checkInternalLinks rejects broken, traversal, directory-only, orphan /news/, trailing-slash feed, and broken same-site absolute links", () => {
  const valid = new Set(["2026-12-11-mineral-and-beam-drop"]);
  const okHtml = [
    '<a href="/">Home</a>',
    '<a href="/security/">Security</a>',
    '<a href="/brand/">Brand</a>',
    '<a href="/news/">News</a>',
    '<a href="/news/feed.xml">Feed</a>',
    '<a href="/news/2026-12-11-mineral-and-beam-drop/">Post</a>',
    '<a href="https://totaldrop.app/privacy">Privacy</a>',
    '<a href="https://totaldrop.app:443/news/2026-12-11-mineral-and-beam-drop/">Port 443 valid</a>',
    '<a href="https://github.com/totaldrop-app/totaldrop">GitHub</a>',
  ].join(" ");
  assert.deepEqual(checkInternalLinks(okHtml, "test-post", valid), []);

  const badHtml = [
    '<a href="/no-such-page/">Missing page</a>',
    '<a href="/../README.md">Traversal</a>',
    '<a href="/fonts/">Directory without index</a>',
    '<a href="/news/feed.xml/">Trailing slash on file</a>',
    '<a href="https://totaldrop.app/does-not-exist/">Missing same-site absolute</a>',
    '<a href="https://totaldrop.app:443/news/no-such-article/">Missing port 443 article</a>',
  ].join(" ");
  const errors = checkInternalLinks(badHtml, "test-post", valid);
  assert.equal(errors.length, 6);
  assert.match(errors[0], /broken internal link \/no-such-page\//);
  assert.match(errors[1], /invalid internal link \/\.\.\/README\.md/);
  assert.match(errors[2], /broken internal link \/fonts\//);
  assert.match(errors[3], /broken internal link \/news\/feed\.xml\//);
  assert.match(errors[4], /broken internal link \/does-not-exist\//);
  assert.match(errors[5], /broken internal link \/news\/no-such-article\//);

  // Even when a stale generated article file exists on disk, links to deleted
  // article slugs (both root-relative and same-site absolute) must fail validation.
  const tmpPub = mkdtempSync(join(tmpdir(), "td-pub-test-"));
  try {
    mkdirSync(join(tmpPub, "news", "2026-11-01-deleted"), { recursive: true });
    writeFileSync(join(tmpPub, "news", "2026-11-01-deleted", "index.html"), "<html>stale</html>");
    const orphanErrors = checkInternalLinks(
      '<a href="/news/2026-11-01-deleted/">Stale</a> <a href="https://totaldrop.app/news/2026-11-01-deleted/">Abs</a>',
      "test-post",
      valid,
      tmpPub,
    );
    assert.equal(orphanErrors.length, 2);
    assert.match(orphanErrors[0], /broken internal link \/news\/2026-11-01-deleted\//);
    assert.match(orphanErrors[1], /broken internal link \/news\/2026-11-01-deleted\//);
  } finally {
    rmSync(tmpPub, { recursive: true, force: true });
  }
});

test("loadPosts sorts newest-first and rejects duplicate i18nKey, symlinks, and missing homepage markers", () => {
  const dir = mkdtempSync(join(tmpdir(), "td-news-test-"));
  try {
    writeFileSync(
      join(dir, "2026-12-01-older.md"),
      makePost({ slug: "2026-12-01-older", date: "2026-12-01", i18nKey: "olderPost" }),
    );
    writeFileSync(
      join(dir, "2026-12-10-newer.md"),
      makePost({ slug: "2026-12-10-newer", date: "2026-12-10", i18nKey: "newerPost" }),
    );

    const loaded = loadPosts(dir);
    assert.deepEqual(loaded.map((p) => p.slug), ["2026-12-10-newer", "2026-12-01-older"]);

    writeFileSync(
      join(dir, "2026-12-05-dupkey.md"),
      makePost({ slug: "2026-12-05-dupkey", date: "2026-12-05", i18nKey: "olderPost" }),
    );
    assert.throws(() => loadPosts(dir), /duplicate i18nKey: olderPost/);
    rmSync(join(dir, "2026-12-05-dupkey.md"));

    symlinkSync(join(dir, "2026-12-01-older.md"), join(dir, "2026-12-02-link.md"));
    assert.throws(() => loadPosts(dir), /must be a regular file/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }

  assert.throws(() => syncHomepageLatest("<html><body>no markers</body></html>", []), /missing <!-- news:latest --> markers/);
});

test("renderAtomFeed produces well-formed RFC 4287 XML with escaped special characters and computes max updated date", () => {
  const xml = renderAtomFeed([
    {
      slug: "2026-12-01-older",
      title: "Older post",
      date: "2026-12-01",
      category: "release",
      i18nKey: "olderPost",
      summary: "Older summary.",
      issues: [],
      body: "Body.",
      readingMinutes: 1,
    },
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
  assert.match(xml, /<link href="https:\/\/totaldrop\.app\/news\/" rel="alternate" type="text\/html"\/>\n  <updated>2026-12-06T00:00:00Z<\/updated>/);
  assert.ok(xml.includes('<link href="https://totaldrop.app/news/feed.xml" rel="self" type="application/atom+xml"/>'));
});

function hasHtmlAttr(html, attrNameRe) {
  for (const tag of html.matchAll(/<[a-z0-9-]+\b((?:[^"'<>]|"[^"]*"|'[^']*')*)>/gi)) {
    for (const attr of tag[1].matchAll(/\s+([a-z0-9:-]+)(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?/gi)) {
      if (attrNameRe.test(attr[1])) return true;
    }
  }
  return false;
}

test("checked-in posts, generated hub/articles/feed, homepage preview, headers, routes, and sitemap stay in sync", () => {
  const posts = loadPosts(POSTS_DIR);
  assert.ok(posts.length >= 3, "expected at least 3 launch articles");

  const hub = read(NEWS_OUT_DIR, "index.html");
  assert.equal(hub, renderNewsHub(posts), "site/public/news/index.html matches generator output");
  assert.ok(hub.includes(BEAM_DROP_PATH), "news hub uses canonical Beam Drop mark");

  const feed = read(NEWS_OUT_DIR, "feed.xml");
  assert.equal(feed, renderAtomFeed(posts), "site/public/news/feed.xml matches generator output");

  const home = read(PUBLIC_DIR, "index.html");
  assert.match(home, /<section class="block" id="news"/, "homepage includes #news preview strip");
  assert.equal(home, syncHomepageLatest(home, posts), "homepage #news cards match latest posts");
  assert.match(home, /rel="alternate" type="application\/atom\+xml" title="TotalDrop News" href="https:\/\/totaldrop\.app\/news\/feed\.xml"/);

  const headers = read(PUBLIC_DIR, "_headers");
  assert.match(headers, /(?:^|\n)\/news\/feed\.xml\n  ! Content-Type\n  Content-Type: application\/atom\+xml; charset=utf-8(?:\n|$)/);
  const { exclude } = JSON.parse(read(PUBLIC_DIR, "_routes.json"));
  assert.equal(exclude.filter((r) => r === "/news/feed.xml").length, 1, "_routes.json excludes /news/feed.xml once");

  const sitemap = read(PUBLIC_DIR, "sitemap.xml");
  assert.ok(sitemap.includes("<loc>https://totaldrop.app/news/</loc>"));

  const validSlugs = new Set(posts.map((p) => p.slug));
  for (let i = 0; i < posts.length; i++) {
    const post = posts[i];
    const nextPost = i > 0 ? posts[i - 1] : null;
    const prevPost = i + 1 < posts.length ? posts[i + 1] : null;
    const postFile = join(NEWS_OUT_DIR, post.slug, "index.html");
    assert.ok(existsSync(postFile), `generated article exists: ${post.slug}`);
    const html = read(postFile);
    assert.equal(html, renderNewsPost(post, prevPost, nextPost), `${post.slug}/index.html matches generator output`);
    assert.deepEqual(checkInternalLinks(html, post.slug, validSlugs), [], `${post.slug}: all internal links resolve`);
    assert.ok(html.includes(BEAM_DROP_PATH), `${post.slug}: uses canonical Beam Drop mark`);
    assert.doesNotMatch(html, /href="\/news\/"\s+aria-current="page"/, `${post.slug}: parent /news/ nav link is not aria-current=page`);
    assert.doesNotMatch(html, /\bdata-redirect\b/, `${post.slug}: no data-redirect on English article`);
    assert.doesNotMatch(html, /<script\b[^>]*\bapp\.js\b/i, `${post.slug}: no app.js script on English article`);
    assert.doesNotMatch(html.slice(html.indexOf("<body")), /<script\b/i, `${post.slug}: no scripts in article body`);
    assert.equal(hasHtmlAttr(html, /^style$/i), false, `${post.slug}: strict CSP (no inline styles)`);
    assert.equal(hasHtmlAttr(html, /^on[a-z]+$/i), false, `${post.slug}: strict CSP (no inline handlers)`);
    assert.ok(sitemap.includes(`<loc>https://totaldrop.app/news/${post.slug}/</loc>`), `sitemap includes ${post.slug}`);
    assert.ok(
      hub.includes(`<a class="news-card-link" href="/news/${post.slug}/" hreflang="en" aria-describedby="news-read-${post.slug}"`) &&
        hub.includes(`<span id="news-read-${post.slug}" data-i18n="news.read">`),
      `news card links to English article with hreflang="en" and aria-describedby (${post.slug})`,
    );
    if (i < 3) {
      assert.ok(home.includes(`href="/news/${post.slug}/"`), `homepage #news links to latest article ${post.slug}`);
    }
  }
  const codePost = renderNewsPost({
    slug: "2026-12-06-code-sample",
    title: "Escaped command attributes in code examples",
    date: "2026-12-06",
    category: "engineering",
    i18nKey: "codeSample",
    summary: "Verifies that online=true and style='compact' in code spans remain allowed.",
    issues: [],
    body: "Use `style='compact'` inline.\n\n```sh\nenv online=true node --version\n```",
    readingMinutes: 1,
  });
  assert.equal(hasHtmlAttr(codePost, /^style$/i), false);
  assert.equal(hasHtmlAttr(codePost, /^on[a-z]+$/i), false);
  assert.equal(hasHtmlAttr('<div style="color:red">', /^style$/i), true);
  assert.equal(hasHtmlAttr('<img src="x" onerror="alert(1)">', /^on[a-z]+$/i), true);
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
  assert.equal(en["news.read"], "Read article", "en.json news.read stays plain English");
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
    if (tag !== "en") {
      assert.match(
        dict["news.read"],
        /[(\uff08][^()\uff08\uff09]+[)\uff09]/,
        `${tag}.json news.read must mark English-only destination with parenthetical indicator`,
      );
    }
  }
  assert.ok(existsSync(join(root, "site", "news", "posts")));
});

test("header, menu, and footer wire /news/ and feed across site pages", () => {
  const indexHtml = read(PUBLIC_DIR, "index.html");
  assert.equal((indexHtml.match(/href="\/news\/" data-i18n="(nav|foot)\.news"/g) || []).length, 3, "index.html header, menu, and footer link to /news/");
  assert.match(indexHtml, /href="\/news\/feed\.xml" data-i18n="foot\.newsRss"/);
  for (const sub of ["404.html", "brand/index.html", "donate/index.html", "download/index.html", "r/index.html", "roadmap/index.html", "security/index.html", "team/index.html"]) {
    const subHtml = read(PUBLIC_DIR, sub);
    assert.equal(
      (subHtml.match(/href="https:\/\/totaldrop\.app\/news\/" data-i18n="(nav|foot)\.news"/g) || []).length,
      3,
      `${sub} header, menu, and footer must link to /news/`
    );
    assert.match(subHtml, /href="https:\/\/totaldrop\.app\/news\/feed\.xml" data-i18n="foot\.newsRss"/);
  }
  const newsHtml = read(PUBLIC_DIR, "news", "index.html");
  assert.match(newsHtml, /<div class="foot-grid">/, "/news/ hub uses shared foot-grid footer");
});
