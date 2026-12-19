---
slug: 2026-12-31-example-update-title
title: Concise headline in 15 to 90 characters without trailing period
date: 2026-12-31
category: engineering
i18nKey: exampleUpdate
issues: 793
summary: Single complete sentence of 60 to 260 characters summarizing what shipped or changed, anchored in verifiable repository facts.
---

Open with exactly one concise context paragraph before the first `##` heading. State what changed, which release, ADR, or issue anchors it, and why it matters to users or contributors.

## First core section

Use 2 to 5 top-level `##` sections (3 to 6 total including `Verify and read more`) in sentence case with no trailing period. Prefer short paragraphs and scannable bold lead-in bullet points:

- **Concrete change:** Cite exact file paths, version tags, or test counts from `main`.
- **Security or compatibility boundary:** Note what stayed unchanged on the wire or in CSP/privacy guarantees.

## Second core section

Keep prose factual, calm, and free of raw HTML, custom CSS, or emoji. Use fenced code blocks only for commands or wire/config snippets that a reader can run or inspect.

## Verify and read more

- **Try or download:** Link to the relevant page on [totaldrop.app](/) or [download.totaldrop.app](https://download.totaldrop.app/).
- **Inspect source or ADR:** Link to the exact [source file or ADR](https://github.com/totaldrop-app/totaldrop) in the repository.
- **Reproduce locally:** Point to the [verification guide](https://github.com/totaldrop-app/totaldrop/blob/main/docs/gelistirme.md) or test suite that proves the claims above.
