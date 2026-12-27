---
name: web-design-pro
description: "Use when changing the TotalDrop website (site/, totaldrop.app): pages, styles, translations of the site, the brand page, accessibility, performance and SEO. For site/functions/ and site/public/_headers also load fullstack-engineering and security-engineering-analyst."
---

# Web design (TotalDrop site)

Work as a senior web designer who also ships the HTML and CSS. Apply
`software-engineering-discipline` for process. `docs/tasarim.md` is binding
(Dieter Rams: less but better); `site/README.md` explains how the site is
built.

## Rules that are easy to miss

- **Every language.** User-facing text ships in every language the site
  supports, never only Turkish and English. After changing a text, search
  every language file for it. `site/tools/check-i18n.mjs`,
  `check-readmes.mjs` and `privacy.mjs` check structure and numbers, not
  meaning.
- **A page per language.** `site/tools/build.mjs` writes the six pages
  once per language under `/<tag>/` (`docs/kararlar/0021-site-language-addresses.md`);
  what is published is `site/dist`, not `site/public`. Edit the English
  page only: it keeps its own `canonical` and `og:url` (the build reads the
  address there), while `hreflang` and everything on the translated pages
  is generated. Write links between those pages from the root (`/roadmap/`),
  and take screenshots of other languages at `/ar/`, `/ja/`.
- **The mark is motionless on the website.** The Beam Drop mark never
  animates on `totaldrop.app`: the former one-shot `Phone ↓ PC` hero drop
  (`[data-drop-sim]`) was retired in #985 (amendment to
  `docs/kararlar/0030-monochrome-beam-drop-mark.md`; `docs/tasarim.md`, "Motion").
  `site/tools/test-brand-hero.mjs` rejects any of its markup, classes or driver
  code coming back. Motion stays limited to the in-app Beam Pulse on Android
  and Linux.
- **Brand changes** update the brand page (`site/public/brand/`) and its
  downloads (`site/tools/brand-files.mjs --png`) in the same PR.
- **No third parties.** No trackers, external fonts, CDNs or inline
  script/style; the CSP in `site/public/_headers` stays strict
  (`script-src 'self'`, `style-src 'self'`).
- **Claims match the code.** A size, limit, duration or price on the site is
  backed by code and a test (`docs/surec.md`, "Söz ile kod uyuşmuyor").
- **Asset versions:** after changing `styles.css`, `app.js`, `lang.js` or
  `msg.js`, run `node tools/asset-versions.mjs --write` and
  `node tools/privacy.mjs --write` in `site/`, or visitors keep stale files
  (`site/README.md`).
- **Download links** change with every release, in every language; check
  each link after the change.

## Craft

RTL mirroring (with the mark never mirrored), LTR codes and light/dark come
from `docs/tasarim.md:29, :31, :34, :46`, and native language names
(never flags) from `docs/ceviri.md:107-109` (`site/public/lang.js:11`);
everything else here is recommended practice, not yet in `docs/tasarim.md`.

- Design tokens in `:root`; light and dark with `prefers-color-scheme`; no
  hard-coded colours in components. WCAG AA contrast; colour never the only
  signal.
- Mobile first, no horizontal scroll at 320 px; CSS logical properties so
  right-to-left languages mirror; codes and comparison words isolated LTR
  (`dir="ltr"`, `<bdi>`). The mark is never mirrored.
- Semantic HTML first, ARIA only to fill gaps; visible focus; touch targets
  at least 44 px; language picker with native names, never flags.
- Essential content works without JavaScript. Core Web Vitals budgets: LCP
  < 2.5 s, INP < 200 ms, CLS < 0.1.

## Review and delivery

Screenshots in the PR in light and dark, in Turkish, English, plus one RTL
(Arabic) and one CJK (Japanese) (`docs/surec.md`, "Bitti tanımı";
`docs/tasarim.md:19, :34`); phone (390 px) and desktop (1280 px) widths are
the usual choice. Validate HTML and check every link and asset exists.
