# TotalDrop News — Editorial Structure & Authoring Guide

Every article published at `https://totaldrop.app/news/<slug>/` follows one
fixed editorial and visual structure so all updates share the same calm
Mineral cadence with zero layout drift. Every structural rule below is
enforced mechanically in CI by [`site/tools/news.mjs`](../tools/news.mjs) and
tested by [`site/tools/test-news.mjs`](../tools/test-news.mjs).

## Fixed article anatomy

Copy [`site/news/TEMPLATE.md`](TEMPLATE.md) into
`site/news/posts/YYYY-MM-DD-<kebab-slug>.md` and keep this exact structure:

1. **Frontmatter in canonical key order**
   - `slug`: matches the filename stem and starts with `YYYY-MM-DD-`.
   - `title`: plain text, 15–90 characters, no trailing period, no emoji.
   - `date`: real ISO date (`YYYY-MM-DD`), matching the `slug` prefix.
   - `category`: one of `release`, `security`, or `engineering`.
   - `i18nKey`: camelCase key (`^[a-z][a-zA-Z0-9]{1,40}$`) used for the
     35-language title and summary entries in `site/public/i18n/<tag>.json`.
   - `issues` *(optional)*: comma-separated GitHub issue numbers in strictly
     ascending order without duplicates.
   - `summary`: one complete plain-text sentence, 60–260 characters, ending
     with `.`, no emoji.
2. **Opening context paragraph**
   - Exactly **one** paragraph immediately after `---` and before the first
     `##` heading, stating what changed, why it matters, and what release,
     ADR, or issue anchors it.
3. **Core sections (`##`, 2–5 sections)**
   - Sentence-case `##` headings (no trailing period, no empty headings, no
     `#` or `####+`, no `###` before a `##`, no back-to-back headings without
     content, no emoji).
   - Calm, factual prose anchored in verifiable repository facts (exact files,
     tags, ADR numbers, and test counts) with `- **Lead-in:** ...` bullets or
     fenced code blocks.
   - Never describe unreleased `main` changes as already included in an
     older tagged release.
   - Zero raw HTML, inline styles, third-party embeds, or custom CSS classes.
4. **Uniform closing section (`## Verify and read more`)**
   - Every article MUST end with `## Verify and read more` containing a single
     bullet list of 2–4 items where each item includes a Markdown link (site
     page, source/ADR file, or local verification guide).
   - No extra sections or paragraphs after `## Verify and read more`.

## Publishing workflow

1. Create `site/news/posts/YYYY-MM-DD-<slug>.md` from [`TEMPLATE.md`](TEMPLATE.md).
2. Add `news.post.<i18nKey>.title` and `news.post.<i18nKey>.summary` in
   alphabetical order to all 35 `site/public/i18n/<tag>.json` files
   (`en.json` must match the frontmatter `title` and `summary` verbatim).
3. Add `<loc>https://totaldrop.app/news/<slug>/</loc>` to
   `site/public/sitemap.xml`.
4. Regenerate and verify:
   ```sh
   node site/tools/news.mjs --write
   node site/tools/build.mjs
   node --test site/tools/test-news.mjs
   node site/tools/check-i18n.mjs
   node site/tools/news.mjs
   node site/tools/check-layout-320.mjs --build
   ```
