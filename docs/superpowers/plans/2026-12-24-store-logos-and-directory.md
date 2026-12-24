<!-- SPDX-FileCopyrightText: 2026 The TotalDrop Contributors -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Store Logos and Detailed Cross-Platform Store Directory Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add self-hosted monochrome store logos and a detailed 24-channel cross-platform distribution directory to `totaldrop.app` (8-tile flagship strip in `#apps`) and `download.totaldrop.app` (full categorized `#stores` directory), with reachable channels (`GitHub Releases`, `Google Play`) full-contrast and clickable and all 22 unreleased channels dimmed and non-interactive across all 35 languages.

**Architecture:** Three data files under `site/stores/` (`stores.json`, `icons-simple.json`, `icons-custom.json`) act as the single source of truth, cleanly separating `CC0-1.0` Simple Icons paths from `GPL-3.0-or-later` custom TotalDrop glyphs in `REUSE.toml`. A zero-dependency Node generator/checker (`site/tools/stores.mjs`) renders marker-delimited HTML blocks plus per-page inline SVG `<symbol>` sprites into `site/public/index.html` and `site/public/download/index.html`, styled with flat Mineral v2 tokens and `subgrid` cards in `site/public/styles.css`. `site/tools/test-stores.mjs` and `.github/workflows/site.yml` enforce schema, icon, link, contrast-structure, and byte-for-byte sync invariants.

**Tech Stack:** Static HTML5, CSS3 (`subgrid`, custom properties, `forced-colors`), Vanilla JS (ES modules), Node.js 24 (`node:test`, `node:assert/strict`), `simple-icons@16.41.0` (`CC0-1.0` path extraction only — no runtime or `package.json` dependency).

**Spec:** [docs/superpowers/specs/2026-12-24-store-logos-and-directory-design.md](../specs/2026-12-24-store-logos-and-directory-design.md)

## Global Constraints

- Active site is `totaldrop-app/totaldrop/site/` (never `totaldrop-app/totaldrop-site`).
- 100% English for all code, comments, identifiers, docs, commit messages, branch names, issues, and PRs (`ADR 0019`); 35-language parity for user-visible site copy (`ADR 0008`).
- Strict CSP (`default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:`): zero external assets/CDNs, zero inline scripts/styles, inline `<svg class="store-sprite">` + local `<use href="#td-store-<id>">`.
- Mineral v2 (`docs/tasarim.md`, `ADR 0022`, `ADR 0030`): flat surfaces (`--bg`, `--surface`, `--bg-raised`), `1 px` hairlines (`--rule`, `--outline`), zero shadows/gradients/blur/glow, `--r-box` (`8 px`) / `--r-btn` (`10 px`) / `--r-card` (`12 px`) / `--r-pill` (`999 px`), `clamp()` rules mixing `rem + vw`, `44×44 px` minimum touch targets.
- Text/pill contrast stays WCAG AA/AAA (`--text-2`, `7.6:1` light / `8.2:1` dark) even on dimmed `is-soon` cards; only the decorative `.store-icon` (`aria-hidden="true"`), border (`1px dashed var(--rule)`), and recessed `--bg` background fade unreleased entries.
- Exactly `24` channels (`2` active: `github-releases` `available`, `google-play` `beta`; `13` `in-preparation`; `9` `planned`; `8` `featured` on homepage); zero cancelled `web` entry (`#30`).
- `homeHref` / `downloadHref` / `ctaKey` allowed ONLY on `available` and `beta` channels; forbidden on `in-preparation` and `planned`.
- `data-i18n` elements must contain text only (no child elements), match `site/public/i18n/en.json` verbatim, keep keys sorted alphabetically across all 35 `i18n/*.json` files, contain no extra domains/links/markup/invisible chars, and keep `dl.verify.v1` and `docs/marka.md` unchanged.
- SPDX headers (`SPDX-FileCopyrightText: 2026 The TotalDrop Contributors` and `SPDX-License-Identifier: GPL-3.0-or-later`) in top 5 lines of every new `.mjs` file; explicit `REUSE.toml` annotation for `site/stores/icons-simple.json` (`CC0-1.0`) and `site/stores/icons-custom.json` (`GPL-3.0-or-later`).
- Keep changes tightly scoped to marker-delimited store regions, one CSS block, `stores.*` i18n keys, `site/stores/*`, `site/tools/{stores,test-stores}.mjs`, `REUSE.toml`, `.github/workflows/site.yml`, `site/public/app.js` (only if `#android` hash scroll fix is needed), `asset-versions.mjs --write`, `privacy.mjs --write`, and `changelog.d/`.
- Never push directly to `main`; run pre-PR `teamwork` review before opening the PR for `@sadikkuzu`.

## Review Focus

1. **SVG path injection / hardcoded fills in icon JSON:** If an icon file contained `<script>`, event handlers, `fill="#..."`, or malformed SVG syntax, `stores.mjs` must reject it loudly rather than emitting unsafe or theme-broken SVG markup into HTML.
2. **Unreleased store leaking an interactive link or wrong `homeHref` anchor:** An `in-preparation`/`planned` store with `homeHref`/`downloadHref`/`ctaKey` set, or an active store pointing to a nonexistent `#anchor` (like `#android` on `index.html`), must fail `stores.mjs` validation.
3. **HTML attribute/text escaping & `data-i18n` child-element trap:** Verbatim package IDs, distro names containing `>` (`Install > Package`), or `&` must be HTML-escaped properly, and no `data-i18n` element may wrap `<code>` or `<span>` children (which `check-i18n.mjs` forbids and `app.js` would erase).
4. **In-page `#android` jump from `#stores` inside a `hidden="until-found"` tabpanel:** Clicking `Go to Android beta instructions` (`href="#android"`) from `#stores` on `download.totaldrop.app` must reveal the Android tabpanel and scroll `#android` cleanly into view rather than leaving the user stranded below or on the wrong tab.
5. **Long package/architecture strings overflowing `320 px` viewports or breaking RTL:** Strings like `.pkg.tar.zst · .deb · .rpm · .flatpak` or `x86_64 · aarch64 · armv7 · ppc64le · riscv64 · loongarch64` and `pkg.totaldrop.app/apt` must wrap cleanly inside `minmax(0, 1fr)` / `overflow-wrap: anywhere` without horizontal scroll across all 35 languages, and store icons must stay unmirrored in RTL.

---

### File Structure

- Create: `site/stores/icons-simple.json` — Pinned `simple-icons@16.41.0` (`CC0-1.0`) monochrome SVG `d` paths + source metadata (`version`, `slug`, `title`).
- Create: `site/stores/icons-custom.json` — TotalDrop-authored `24×24` monochrome SVG primitives (`GPL-3.0-or-later`) for channels absent from Simple Icons or needing distinct repo marks (`microsoft-store`, `winget`, `scoop`, `apt-repo`, `rpm-repo`, `arch-repo`).
- Create: `site/stores/stores.json` — Single source of truth for the `5` categories and `24` channels (exact fields from spec §5.1–§5.2).
- Modify: `REUSE.toml` — Add `CC0-1.0` override annotation for `site/stores/icons-simple.json` and explicit `GPL-3.0-or-later` clarity for `site/stores/icons-custom.json`.
- Create: `site/tools/stores.mjs` — Zero-dependency validator & renderer (`--write` updates marker-delimited HTML blocks in `index.html` and `download/index.html`; check mode fails non-zero on drift or invariant violations).
- Create: `site/tools/test-stores.mjs` — `node:test` suite exercising valid generation, drift detection, and all Review Focus failure modes.
- Modify: `site/public/index.html` — Insert `<!-- stores:featured:start --> ... <!-- stores:featured:end -->` inside `#apps` right after `.app-cli-bar` (line 231).
- Modify: `site/public/download/index.html` — Insert `<!-- stores:directory:start --> ... <!-- stores:directory:end -->` immediately after the `.dl-console` `<section>` and before `#dl-new`.
- Modify: `site/public/styles.css` — Append Mineral v2 store strip, directory grid, `subgrid`, dimmed `is-soon` state, RTL, and `forced-colors` rules.
- Modify: `site/public/app.js` — Ensure `hashchange` to `#android` (and sibling OS hashes) reveals the tabpanel and scrolls to the target cleanly when triggered from `#stores` (only if confirmed needed by test).
- Modify: `site/public/i18n/*.json` (all 35 files) — Add sorted `stores.*` keys with complete translations across all 35 locales.
- Modify: `.github/workflows/site.yml` — Add `node --test site/tools/test-stores.mjs && node site/tools/stores.mjs` step.
- Modify (via tooling): `site/public/*.html` and `site/public/privacy/*.html` via `node site/tools/asset-versions.mjs --write` and `node site/tools/privacy.mjs --write`.
- Create: `changelog.d/<issue>-site-store-directory.added.md` — Release note fragment once GitHub Issue `#N` is created.

---

### Task 1: Store Data, Split Licensed Icon Files, and `REUSE.toml`

**Files:**
- Create: `site/stores/icons-simple.json`
- Create: `site/stores/icons-custom.json`
- Create: `site/stores/stores.json`
- Modify: `REUSE.toml`

**Interfaces:**
- Produces:
  - `site/stores/icons-simple.json`: `{ "source": "simple-icons", "version": "16.41.0", "license": "CC0-1.0", "icons": { "<slug>": { "title": string, "viewBox": "0 0 24 24", "path": string } } }`
  - `site/stores/icons-custom.json`: `{ "license": "GPL-3.0-or-later", "icons": { "<key>": { "title": string, "viewBox": "0 0 24 24", "path": string } } }`
  - `site/stores/stores.json`: `{ "categories": Category[], "stores": Store[] }` matching spec §5.1–§5.2 exactly:
    - `Category`: `{ id, titleKey, descKey, noteKey?, noteHref?, noteCtaKey? }`
    - `Store`: `{ id, category, name, status, year?, featured, iconSource: "simple"|"custom", iconKey, channelType, homeHref?, downloadHref?, ctaKey?, meta: { platforms, platformsKey?, format, arches, archesNoteKey?, trustKey } }`

- [ ] **Step 1: Extract the 18 unique Simple Icons `16.41.0` paths into `site/stores/icons-simple.json`**

Inspect `macos` vs `apple` in `simple-icons@16.41.0` first (use `apple` if `macos` is a wordmark rather than a `24×24` square mark; verify visually by inspecting SVG path bounds). Extract exact single-path `d` strings for all 18 slugs: `github`, `googleplay`, `fdroid`, `appstore`, `apple` (or `macos`), `flathub`, `snapcraft`, `archlinux` (for `aur`), `omarchy`, `appimage`, `fedora` (for `copr`), `opensuse` (for `obs`), `nixos` (for `nixpkgs`), `alpinelinux` (for `alpine`), `freebsd`, `openbsd`, `homebrew`, and `rust` (for `crates-io`). Delete temporary `/tmp/si-extract` directory immediately after extraction.

- [ ] **Step 2: Author 6 crisp, unique `24×24` single-color fill paths in `site/stores/icons-custom.json`**

Author balanced, minimalist flat monochrome silhouettes (clean geometric primitives converted to a single SVG `d` path, `fill="currentColor"` compatible, no `fill="#..."`, no stroke hacks) for:
- `microsoft-store` (shopping bag with 4-pane window cutout)
- `winget` (rounded terminal frame with downward arrow)
- `scoop` (minimal bucket/scoop container)
- `apt-repo` (archive package box with shield/dot mark)
- `rpm-repo` (hexagonal package node with corner pin)
- `arch-repo` (chevron/prism repository tile distinct from upstream `archlinux`)

(`18` Simple Icons slugs + `6` custom icons = `24` unique icons, 1 per store.)

- [ ] **Step 3: Write `site/stores/stores.json` with all 5 categories and 24 channels from spec §5.2**

Double-check counts and exact fields:
- Categories (`5`): `mobile`, `apple`, `windows`, `linux`, `bsd-cli` (`bsd-cli` has `noteKey: "stores.cat.bsd.note"`, `noteHref: "#cli"`, `noteCtaKey: "stores.cat.bsd.cta"`).
- Active (`2`, `featured: true`): `github-releases` (`available`, `project-releases`, both hrefs `https://github.com/totaldrop-app/totaldrop/releases`), `google-play` (`beta`, `official-store`, `homeHref: "https://download.totaldrop.app/#android"`, `downloadHref: "#android"`).
- `in-preparation` (`13`): `flathub` (`featured`, `official-store`), `snap-store` (`featured`, `official-store`), `apt-repo` (`project-repo`), `rpm-repo` (`project-repo`), `arch-repo` (`project-repo`), `aur` (`project-repo`), `omarchy` (`distribution-repo`), `appimagehub` (`community-repo`), `copr` (`distribution-repo`), `obs` (`distribution-repo`), `nixpkgs` (`distribution-repo`), `alpine` (`distribution-repo`), `homebrew` (`project-repo`).
- `planned` (`9`): `fdroid` (`featured`, `community-repo`), `app-store` (`featured`, `year: "2027"`, `official-store`), `mac-app-store` (`featured`, `year: "2027"`, `official-store`), `microsoft-store` (`featured`, `year: "2027"`, `official-store`), `winget` (`registry`), `scoop` (`project-repo`), `freebsd` (`distribution-repo`), `openbsd` (`distribution-repo`), `crates-io` (`registry`).

- [ ] **Step 4: Add explicit `REUSE.toml` annotations for `site/stores/icons-simple.json` and `site/stores/icons-custom.json`**

Append after line 92 of `REUSE.toml`:
```toml
# Monochrome store silhouettes extracted from simple-icons (CC0-1.0);
# underlying store names and marks remain trademarks of their owners.
[[annotations]]
path = "site/stores/icons-simple.json"
precedence = "override"
SPDX-FileCopyrightText = "Simple Icons Contributors"
SPDX-License-Identifier = "CC0-1.0"

# TotalDrop-authored monochrome icons for channels absent from simple-icons.
[[annotations]]
path = "site/stores/icons-custom.json"
precedence = "override"
SPDX-FileCopyrightText = "2026 The TotalDrop Contributors"
SPDX-License-Identifier = "GPL-3.0-or-later"
```

- [ ] **Step 5: Verify JSON syntax and unique icon coverage**

Run: `node -e 'const fs=require("node:fs"); const s=JSON.parse(fs.readFileSync("site/stores/stores.json","utf8")); const si=JSON.parse(fs.readFileSync("site/stores/icons-simple.json","utf8")); const cu=JSON.parse(fs.readFileSync("site/stores/icons-custom.json","utf8")); const keys=s.stores.map(x=>x.iconSource+":"+x.iconKey); console.log({categories:s.categories.length,stores:s.stores.length,featured:s.stores.filter(x=>x.featured).length,uniqueIcons:new Set(keys).size}); if(s.stores.length!==24||new Set(keys).size!==24) process.exit(1);'`
Expected: `{ categories: 5, stores: 24, featured: 8, uniqueIcons: 24 }` and exit code `0`.

- [ ] **Step 6: Commit**

```bash
git add REUSE.toml site/stores/icons-simple.json site/stores/icons-custom.json site/stores/stores.json
git commit -m "feat(site): add 24-channel store catalog and split-licensed monochrome icons"
```

---

### Task 2: Store Validator & HTML Generator (`site/tools/stores.mjs`) + Unit Tests (`site/tools/test-stores.mjs`)

**Files:**
- Create: `site/tools/stores.mjs`
- Create: `site/tools/test-stores.mjs`

**Interfaces:**
- Consumes: `site/stores/stores.json`, `site/stores/icons-simple.json`, `site/stores/icons-custom.json`
- Produces:
  - `validateCatalog(catalog, simpleIcons, customIcons, htmlTargets)` -> returns `string[]` errors (empty array when valid)
  - `renderFeaturedBlock(catalog, iconMap)` -> HTML string containing hidden `<svg class="store-sprite">` (8 `<symbol>`s) + `<div class="store-strip">`
  - `renderDirectoryBlock(catalog, iconMap)` -> HTML string containing hidden `<svg class="store-sprite">` (24 `<symbol>`s) + `<section class="block store-directory" id="stores" aria-labelledby="stores-title">`
  - `escapeHtml(str)` -> escapes `&`, `<`, `>`, `"`, `'`
  - CLI: `node site/tools/stores.mjs` (check mode, exits non-zero on drift or validation error) and `node site/tools/stores.mjs --write` (writes marker blocks into `site/public/index.html` and `site/public/download/index.html`)

- [ ] **Step 1: Write failing unit tests in `site/tools/test-stores.mjs`**

Test cases (using `node:test` and `node:assert/strict`, covering every Review Focus item):
1. `validates the repository store catalog with exact 24/8/2/13/9 counts and no web entry`
2. `rejects unreleased store defining homeHref, downloadHref, or ctaKey` (Review Focus #2)
3. `rejects active store missing safe href or using javascript:/http: scheme` (Review Focus #2)
4. `rejects #anchor href whose id does not exist on the target page` (Review Focus #2 — explicitly test `#android` failing on `index.html` and passing on `download/index.html`)
5. `rejects SVG path containing markup, quotes, control chars, or non-path characters` (Review Focus #1 — allow only `^[MmLlHhVvCcSsQqTtZzAa0-9.,eE+\s-]+$`)
6. `rejects icon lookup missing from icons-simple.json or icons-custom.json`
7. `escapes special HTML characters like > and & in rendered platforms/format metadata` (Review Focus #3)
8. `emits no nested elements inside any data-i18n element and no <a> inside .is-soon` (Review Focus #2 & #3)
9. `every <use href="#td-store-..."> matches a <symbol id="td-store-..."> in the same rendered block`
10. `rendered output includes unique accessible link text on active footer CTAs and attribution note`

- [ ] **Step 2: Run tests to verify failure**

Run: `node --test site/tools/test-stores.mjs`
Expected: FAIL (`Cannot find module './stores.mjs'`).

- [ ] **Step 3: Implement `site/tools/stores.mjs`**

Include SPDX header lines 1–2. Export `loadStoreData()`, `validateCatalog(catalog, simpleIcons, customIcons, htmlTargets)`, `buildIconMap(simpleIcons, customIcons)`, `renderFeaturedBlock(catalog, iconMap)`, `renderDirectoryBlock(catalog, iconMap)`, and `replaceMarkerBlock(html, markerName, content)`.
Key details:
- Strict SVG path allowlist: `/^[MmLlHhVvCcSsQqTtZzAa0-9.,eE+\s-]+$/` and `viewBox === "0 0 24 24"`.
- Strict href allowlist for active stores: starts with `#`, `mailto:`, or `https://` (no `http://`, `javascript:`, `data:`).
- Anchor existence check parses all `id="([^"]+)"` in the target HTML file outside the marker block (plus known category section ids generated inside the marker block).
- `data-i18n` attributes always use double quotes with leading space on lowercase tags, text-only content (matching `check-i18n.mjs` regex).
- Category jump nav renders plain `<a class="store-jump" href="#stores-<id>">` inside `<nav class="store-jump-nav" aria-label="Store categories" data-i18n-label="stores.nav">`.
- Each `<article class="store-card is-live|is-soon" data-store="<id>" data-status="<status>">` uses direct children: `<header>`, `<dl class="store-meta">`, and (active only) `<footer><a class="btn btn-quiet" href="..." data-i18n="...">...</a></footer>`.
- `#stores-bsd-cli` renders a `<div class="callout is-quiet">` with `data-i18n="stores.cat.bsd.note"` and `<a class="dl-inline-action" href="#cli" data-i18n="stores.cat.bsd.cta">`.
- Only execute CLI side effects when `import.meta.url === pathToFileURL(process.argv[1]).href` (so importing in `test-stores.mjs` never runs CLI exit).
- Note: check `index.html` and `download/index.html` markers cleanly; fail clearly if markers are missing.

- [ ] **Step 4: Run tests to verify pass**

Run: `node --test site/tools/test-stores.mjs`
Expected: PASS (10/10 tests pass).

- [ ] **Step 5: Commit**

```bash
git add site/tools/stores.mjs site/tools/test-stores.mjs
git commit -m "feat(site): add stores.mjs generator, validator, and unit tests"
```

---

### Task 3: Wire Markers, CSS Styles, and `#android` Hash Scroll Fix

**Files:**
- Modify: `site/public/index.html` (between `.app-cli-bar` closing `</div>` and `</section>` of `#apps`)
- Modify: `site/public/download/index.html` (immediately after `.dl-console` closing `</section>`, before `#dl-new`)
- Modify: `site/public/styles.css` (append Mineral v2 store strip & directory styles)
- Modify: `site/public/app.js` (only if `#android` hashchange scroll behavior needs adjustment)
- Modify: `site/tools/test-download.mjs` (add assertion if `app.js` hashchange scroll behavior changes)

**Interfaces:**
- Consumes: `site/tools/stores.mjs --write`
- Produces: Rendered static HTML blocks inside `index.html` and `download/index.html`, responsive Mineral v2 CSS classes (`.store-sprite`, `.store-strip`, `.store-strip-grid`, `.store-tile`, `.store-directory`, `.store-legend`, `.store-jump-nav`, `.store-group`, `.store-grid`, `.store-card`, `.store-icon`, `.store-meta`, `.is-live`, `.is-soon`, `.pill.is-prep`, `.pill.is-planned`).

- [ ] **Step 1: Add marker comments to `site/public/index.html` and `site/public/download/index.html`, then run generator**

Add `<!-- stores:featured:start -->\n<!-- stores:featured:end -->` in `index.html` inside `#apps`, and `<!-- stores:directory:start -->\n<!-- stores:directory:end -->` in `download/index.html` right before `<section class="block" aria-labelledby="dl-new">`.
Run: `node site/tools/stores.mjs --write && node site/tools/stores.mjs`
Expected: writes both blocks and check mode exits `0`.

- [ ] **Step 2: Append Mineral v2 store styles to `site/public/styles.css`**

Requirements:
- Zero shadows, gradients, blur, or glow; zero `clamp()` without `rem + vw`.
- `.store-sprite`: `position: absolute; width: 0; height: 0; overflow: hidden; pointer-events: none;`
- `.store-icon`: `width: 1.5rem; height: 1.5rem; flex: none; fill: currentColor;` (never mirrored in RTL).
- Homepage `.store-strip`: top border `1px solid var(--rule)`, `.store-strip-grid` `repeat(4, minmax(0, 1fr))` -> `2` cols at `max-width: 54rem` -> `1` col at `max-width: 28rem`.
- Active `.store-tile.is-live` & `.store-card.is-live`: `background: var(--surface); border: 1px solid var(--rule); border-radius: var(--r-card);`, hover border `--accent`, `:focus-visible` `3px solid var(--accent)` offset `3px`, icon `color: var(--text)`.
- Unreleased `.store-tile.is-soon` & `.store-card.is-soon`: `background: var(--bg); border: 1px dashed var(--rule); border-radius: var(--r-card);`, decorative `.store-icon` `color: var(--outline); opacity: 0.55;`, **all text and pills keep `color: var(--text-2)` (`7.6:1`/`8.2:1` AAA)** — never apply `opacity` to the whole card!
- `.store-jump-nav`: wrapping flex list of `min-height: 44px` pill links (`border: 1px solid var(--outline); border-radius: var(--r-pill);`).
- `.store-grid`: `grid-template-columns: repeat(auto-fill, minmax(min(100%, 19rem), 1fr)); gap: var(--s24);` with progressive `@supports (grid-template-rows: subgrid)` row alignment (`grid-row: span 3; grid-template-rows: subgrid;` for `<header>`, `<dl>`, `<footer>`).
- `.store-meta`: `<dt>` uppercase micro label (`0` letter-spacing & `text-transform: none` for `ar/fa/ur/ps`), `<dd>` and `<code>` with `min-width: 0; overflow-wrap: anywhere;` (Review Focus #5).
- Under `@media (forced-colors: active)`, rely on `border-style: dashed` + visible pill text.

- [ ] **Step 3: Check and fix `#android` in-page hash navigation in `site/public/app.js`**

Inspect `app.js:435-452`: currently `window.addEventListener("hashchange", ...)` calls `activateOsKey(hashTarget)` with `{ focus: false, scroll: false }`. Change `activateOsKey(key, opts)` so initial load keeps `{ focus: false, scroll: false }`, while `hashchange` calls `activateOsKey(hashTarget, { focus: true, scroll: true })` (or scrolls `document.getElementById(hashTarget)` if present, without breaking `test-download.mjs`). Update `test-download.mjs` to assert `scroll` / tab activation on `hashchange` for `#android` (Review Focus #4).

- [ ] **Step 4: Run `test-download.mjs`, `test-showcase.mjs`, and `stores.mjs`**

Run: `node --test site/tools/test-download.mjs site/tools/test-showcase.mjs site/tools/test-stores.mjs && node site/tools/stores.mjs`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add site/public/index.html site/public/download/index.html site/public/styles.css site/public/app.js site/tools/test-download.mjs
git commit -m "feat(site): render flagship store strip, 24-channel directory, and #android hash scroll"
```

---

### Task 4: Complete 35-Language Translations (`site/public/i18n/*.json`)

**Files:**
- Modify: `site/public/i18n/en.json`
- Modify: all other 34 files in `site/public/i18n/*.json` (`ar`, `bn`, `cs`, `da`, `de`, `el`, `es`, `fa`, `fi`, `fr`, `he`, `hi`, `hu`, `id`, `it`, `ja`, `ko`, `ms`, `nb`, `nl`, `pl`, `pt-BR`, `pt-PT`, `ro`, `ru`, `sv`, `sw`, `th`, `tr`, `uk`, `ur`, `vi`, `zh-Hans`, `zh-Hant`)

**Interfaces:**
- Consumes: exact `data-i18n` and `data-i18n-label` keys emitted by `site/tools/stores.mjs`
- Produces: alphabetically sorted `stores.*` entries in all 35 `site/public/i18n/*.json` files passing `node site/tools/check-i18n.mjs` with zero missing-key warnings.

- [ ] **Step 1: Add all `stores.*` keys to `site/public/i18n/en.json` (sorted alphabetically) and verify against HTML**

Run: `node site/tools/check-i18n.mjs`
Expected: zero errors for `en.json`; prints missing counts for the 34 non-English files.

- [ ] **Step 2: Translate all `stores.*` keys naturally into all 34 non-English locales**

Follow `docs/ceviri.md` tone (calm, plain, sentence-case, matching existing terminology in each locale file; keep proper nouns, ADR numbers, and currency `99 USD` consistent; zero markup, zero extra URLs/domains, zero invisible control chars; sort keys alphabetically). Batch-apply cleanly via a short inline Node script checking `JSON.parse` + alphabetical key sort, keeping zero temp scripts in the repo.

- [ ] **Step 3: Verify `check-i18n.mjs` passes with zero errors AND zero missing strings for `stores.*`**

Run: `node site/tools/check-i18n.mjs`
Expected: exits `0` with `site translations ok: ...` and zero missing-string warnings.

- [ ] **Step 4: Commit**

```bash
git add site/public/i18n/*.json
git commit -m "i18n(site): add store logo and directory strings across all 35 languages"
```

---

### Task 5: CI Wiring, Asset Hashes, Privacy Rebuild, Full Verification, and Pre-PR Review

**Files:**
- Modify: `.github/workflows/site.yml`
- Modify (via tooling): `site/public/*.html` and `site/public/privacy/*.html` (`asset-versions.mjs --write`, `privacy.mjs --write`)
- Create (once GitHub Issue exists): `changelog.d/<issue>-site-store-directory.added.md`

- [ ] **Step 1: Wire `test-stores.mjs` and `stores.mjs` into `.github/workflows/site.yml`**

Add right after the `test-protocol-flow.mjs` step (line 63):
```yaml
      - name: Store catalog, icons, and 24-channel directory stay in sync
        run: node --test site/tools/test-stores.mjs && node site/tools/stores.mjs
```

- [ ] **Step 2: Refresh asset cache-busting hashes and privacy pages**

Run:
```bash
node site/tools/asset-versions.mjs --write
node site/tools/privacy.mjs --write
node site/tools/stores.mjs --write
```
Verify: `node site/tools/stores.mjs && node site/tools/asset-versions.mjs && node site/tools/privacy.mjs` exits `0`.

- [ ] **Step 3: Run the full site verification suite and repository gates**

Run:
```bash
node --check site/public/app.js && node --check site/public/lang.js && node --check site/public/msg.js && node --check site/functions/_middleware.js
node site/tools/check-i18n.mjs
node site/tools/build.mjs
node --test site/tools/test-*.mjs
./tools/check-spdx.sh
node tools/check-doc-refs.mjs
node tools/check-agent-instructions.mjs
```
Also run `node site/tools/check-layout-320.mjs` if headless Chrome/Chromium is available in the VM (Review Focus #5), and inspect rendered screenshots/DOM in light + dark + RTL (`ar`) + `320 px` if available.

- [ ] **Step 4: Verify `reuse lint` (if installed) or confirm `REUSE.toml` annotation syntax**

Check `command -v reuse && reuse lint` or validate TOML parsing cleanly with Python `tomllib`.

- [ ] **Step 5: Commit CI & asset-hash updates**

```bash
git add .github/workflows/site.yml site/public/
git commit -m "chore(site): wire store directory CI check and refresh asset hashes"
```

- [ ] **Step 6: Create English GitHub Issue, add `changelog.d/` fragment, run mandatory pre-PR `teamwork` code & security review, fix any confirmed findings, push topic branch, and open PR requesting `@sadikkuzu`**

Follow `totaldrop-governance` strictly:
1. Create English Issue via `GH_TOKEN="$GITHUB_PAT" gh issue create --repo totaldrop-app/totaldrop ...`
2. Add `changelog.d/<issue>-site-store-directory.added.md` and run `node tools/changelog.mjs check`.
3. Run independent pre-PR code & security review (`teamwork` / fresh reviewer subagent), resolve all critical/risk findings, re-verify locally.
4. Push `feat/site-store-directory` via `$GITHUB_PAT` (never `main`) and open PR with `--reviewer sadikkuzu`.

---

## Self-Review

- **Spec coverage:** Every spec requirement maps to a task:
  - 24 channels & exact `channelType`/`status`/`featured`/`year` counts -> Task 1 (`stores.json`).
  - Split `CC0-1.0` Simple Icons + `GPL-3.0-or-later` custom icons + `REUSE.toml` overrides -> Task 1.
  - `homeHref` vs `downloadHref` split, anchor verification, strict SVG/href validation, `stores.mjs` + `test-stores.mjs` -> Task 2.
  - Homepage `#apps` 8-tile strip, download `#stores` full directory, `#stores-bsd-cli` CLI note, Mineral v2 CSS (`subgrid`, dimmed icon + AAA text contrast, `forced-colors`, RTL), `#android` hash scroll check -> Task 3.
  - Complete 35-language `stores.*` translations, sorted keys, `check-i18n.mjs` -> Task 4.
  - `site.yml`, `asset-versions.mjs --write`, `privacy.mjs --write`, full CI checks, `check-layout-320.mjs`, Issue + `changelog.d/` + pre-PR review + PR -> Task 5.
- **Step scan:** Every step specifies exact file paths, exact schemas/values, exact commands, and expected results with zero TBDs and no pasted transcript bodies.
- **Type consistency:** `stores.json`, `icons-simple.json`, `icons-custom.json`, `channelType` (6-value enum), `homeHref`/`downloadHref`, `iconSource`/`iconKey`, `stores.mjs` exports, and CSS classes match across spec and Tasks 1–5.
- **Review Focus:** All 5 failure modes (SVG injection/hardcoded fill, unreleased href leak / missing anchor, HTML escaping / `data-i18n` child elements, `#android` tabpanel hash scroll, `320 px` wrapping / RTL icon mirroring) are explicitly tied to tests/checks in Tasks 2, 3, and 5.
- **Proportion:** Concise, actionable, no bloat.
