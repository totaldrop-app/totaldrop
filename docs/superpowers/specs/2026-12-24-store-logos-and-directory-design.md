<!-- SPDX-FileCopyrightText: 2026 The TotalDrop Contributors -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# Store Logos and Detailed Cross-Platform Store Directory — Design

- **Date:** 2026-12-24
- **Status:** Ready for user approval (builder check resolved)
- **Target Repository:** `totaldrop-app/totaldrop` (`site/`, `.github/workflows/site.yml`, `REUSE.toml`, `changelog.d/`)
- **Related Records:** [ADR 0008](../../kararlar/0008-diller-ve-bolgeler.md), [ADR 0009](../../kararlar/0009-ios-macos.md), [ADR 0012](../../kararlar/0012-ad-ve-isaret.md), [ADR 0014](../../kararlar/0014-steam-deck.md), [ADR 0015](../../kararlar/0015-paket-yoneticileri.md), [ADR 0016](../../kararlar/0016-windows-microsoft-store.md), [ADR 0019](../../kararlar/0019-english-by-default.md), [ADR 0021](../../kararlar/0021-site-language-addresses.md), [ADR 0022](../../kararlar/0022-mineral-web-design-system.md), [ADR 0030](../../kararlar/0030-monochrome-beam-drop-mark.md), [docs/linux-stores.md](../../linux-stores.md), [docs/tasarim.md](../../tasarim.md), [docs/marka.md](../../marka.md)

## 1. Intent and Why

Today, neither the homepage (`totaldrop.app`, `site/public/index.html`) nor the download page (`download.totaldrop.app`, `site/public/download/index.html`) displays store logos or a unified directory of distribution channels. Upcoming platforms (Windows, macOS, iPhone/iPad) are tucked inside the download page's `On the way` tab as plain text, and planned Linux, BSD, mobile, and CLI stores documented across `docs/linux-stores.md` and ADRs 0009/0014/0015/0016 are invisible to visitors.

Because TotalDrop aims to ship across all major platforms, visitors need to see:
1. Recognizable store logos for every active and planned distribution channel at a glance.
2. Immediate visual distinction between channels reachable today (full contrast, clickable) and channels not yet published (dimmed, non-clickable, explicitly labeled).
3. Detailed, trustworthy technical metadata per store (target devices/distributions, package format/ID, CPU architectures, build source/signing model, and channel type) without making false availability claims.

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- Add a single, validated source of truth (`site/stores/stores.json`) covering **all 24 documented distribution channels** across Mobile & TV/Watch, Apple, Windows, Linux, and BSD/CLI.
- Render **full-contrast, clickable** entries for reachable channels today:
  - **GitHub Releases** (`available`) — Linux packages (with bundled `totaldrop` CLI), source/release notes, and checksums.
  - **Google Play** (`beta`, full contrast per maintainer decision because it is reachable today via the closed beta invitation).
- Render **visibly dimmed, non-interactive** entries for all 22 unreleased channels, accurately distinguishing:
  - `in-preparation` (13 channels with staging scripts in `packaging/stores/`, `packaging/arch/`, or `packaging/snap/`), and
  - `planned` (9 channels without staging scripts yet, including `2027` labels for App Store, Mac App Store, and Microsoft Store).
- Surface a **two-tier Mineral experience**:
  - Compact **flagship store strip** (8 major stores) in `#apps` on `site/public/index.html`, linking to `https://download.totaldrop.app/#stores`.
  - Full **categorized, detailed store directory** (`#stores`) on `site/public/download/index.html`, immediately visible below the `.dl-console` OS tabs (not hidden behind `On the way`).
- Clarify inside `#stores-bsd-cli` that the `totaldrop` CLI (`0.2.0-beta.6`) is already available today via `cargo install --locked --git` (linking to `#cli`) and bundled in Linux packages, even though the four dedicated BSD/CLI repositories remain unreleased.
- Keep 100% compliance with Mineral v2 (no drop shadows, gradients, blur, or glow), light/dark/manual-theme switching, `forced-colors: active`, WCAG contrast, `320 px` zero-overflow responsiveness, strict CSP, and 35-language parity.

### Non-Goals
- Do **not** alter the hero device silhouettes or Beam Drop mark (`ADR 0030`).
- Do **not** modify `docs/marka.md` or the download page's verification warning (`dl.verify.v1`), which truthfully state that today TotalDrop is distributed only via Google Play and GitHub Releases.
- Do **not** introduce unapproved stores not backed by TotalDrop ADRs/repos (e.g., Galaxy Store, Amazon Appstore, Chocolatey).
- Do **not** change the existing `.dl-console` OS tabs (`Linux`, `Android`, `Command line`, `On the way`) or break `data-platform` / `data-os-tabs` detection in `app.js` and `test-download.mjs`.
- Do **not** touch the legacy `totaldrop-app/totaldrop-site` repository; `totaldrop-app/totaldrop/site/` is the live deployed site (`.github/workflows/deploy.yml`).
- Do **not** add the cancelled web transfer client (`data-platform="web"`, `#30`).

### Anti-Goals (Failure Conditions)
- Linking any unreleased store card to a 404, placeholder URL, or external store search page.
- Using official vendor marketing badges ("Get it on Google Play", "Download on the App Store") dimmed/desaturated in violation of Apple/Google/Microsoft brand guidelines.
- Lowering text or pill contrast below WCAG AA (`4.5:1`) on dimmed unreleased cards.
- Adding third-party CDN/image URLs (blocked by strict CSP `default-src 'none'; img-src 'self' data:`).
- Putting domains, URLs, version numbers, or HTML markup inside `data-i18n` elements in ways that trip `site/tools/check-i18n.mjs` or risk mistranslation.

## 3. Constraints

- **CSP & Zero Third-Party Requests (`site/public/_headers`):** All SVG marks must be self-hosted. External `<use href="...">` across origins or under strict `default-src 'none'` policies has historical browser quirks; **inline `<symbol>` definitions with local `<use href="#td-store-<id>">`** per page avoid extra requests, CSP edge cases, and manual-theme recoloring glitches.
- **Brand & Design System (`docs/tasarim.md`, ADR 0022, ADR 0030):** Flat Mineral surfaces (`--bg`, `--surface`, `--bg-raised`), `1 px` hairlines (`--rule`, `--outline`), zero shadows/gradients/glow/blur, corner scale `--r-box` (`8 px`) / `--r-btn` (`10 px`) / `--r-card` (`12 px`) / `--r-pill` (`999 px`), `clamp()` rules mixing `rem + vw` (verified by `test-showcase.mjs`), `44×44 px` minimum touch targets on interactive elements.
- **35-Language Parity (`ADR 0008`, `site/tools/check-i18n.mjs`):**
  - Every `data-i18n` element contains text only (no child elements).
  - `site/public/i18n/en.json` matches HTML text verbatim, with all keys sorted alphabetically across all 35 files.
  - Translations across all 35 locales contain no extra domains/links, no HTML markup, no forbidden invisible/control characters, and match English version numbers.
  - RTL languages (`ar`, `fa`, `he`, `ur`) mirror layouts cleanly; logos/icons are never mirrored; letter-spacing is `0` on Arabic-script pills/labels.
- **Licensing, Icon Provenance & REUSE 3.3 (`REUSE.toml`, `tools/check-spdx.sh`):**
  - Split icon geometry into two cleanly licensed files so licenses are never mixed inside one file:
    1. `site/stores/icons-simple.json` — monochrome brand silhouettes sourced from a pinned release of Simple Icons (`CC0-1.0`), recording the exact source package version and icon slug per entry, with an explicit `REUSE.toml` annotation (`SPDX-License-Identifier = "CC0-1.0"`, `SPDX-FileCopyrightText = "Simple Icons Contributors"`).
    2. `site/stores/icons-custom.json` — TotalDrop-authored monochrome `24×24` geometric icons (`GPL-3.0-or-later`, `SPDX-FileCopyrightText = "2026 The TotalDrop Contributors"`) for any channel absent from Simple Icons (e.g., `omarchy`, `apt-repo`, `rpm-repo`, `arch-repo`, `appimagehub`, or any missing store).
  - Third-party store names and marks remain trademarks of their respective owners (nominative identification only; include a concise non-affiliation notice below `#stores`, matching ADR 0014).
  - Every new `.mjs` file carries `SPDX-FileCopyrightText` and `SPDX-License-Identifier: GPL-3.0-or-later` headers in its top 5 lines.
- **CI & Asset Hashing:** Changing `styles.css` requires `node site/tools/asset-versions.mjs --write` and `node site/tools/privacy.mjs --write`. Adding `site/tools/test-stores.mjs` requires wiring it into `.github/workflows/site.yml` and adding a `changelog.d/` fragment before opening a PR.
- **Active PR Coordination:** Open PR `#868` in `totaldrop-app/totaldrop` modifies `site/public/index.html`, `site/public/download/index.html`, and `site/public/i18n/*.json`. Keep edits scoped strictly to the new marker-delimited store regions, CSS store section block, and `stores.*` i18n keys so any rebase stays clean.

## 4. Approaches Considered

| Approach | Summary | Trade-offs | Decision |
| --- | --- | --- | --- |
| **A. Two-tier Mineral monochrome store system** | Self-hosted monochrome `currentColor` SVG marks (Simple Icons `CC0-1.0` + TotalDrop custom `GPL-3.0-or-later` fallbacks) generated from `site/stores/stores.json`. Compact 8-store flagship strip on homepage `#apps`; full 24-channel categorized detailed card directory in `download.totaldrop.app/#stores`. Dimmed unreleased cards use recessed `--bg`, dashed `--rule`, and muted decorative icon while keeping text/pills high-contrast. | Best balance of visual calm on the homepage and full technical depth on `/download/`. Avoids vendor full-badge distortion rules, automatic 35-language and light/dark support, clean REUSE 3.3 separation. Requires adding `stores.*` keys across all 35 locales. | **Selected** |
| **B. Download-only comparison table** | No homepage change; render a 24-row `.compare.cards` table on `download.totaldrop.app`. | Smallest diff and lowest `#868` conflict surface, but hides cross-platform ambition from homepage visitors and feels like a dense spreadsheet rather than a store showcase. | Rejected |
| **C. Official full-color vendor marketing badges** | Embed unmodified official Google Play / App Store / Microsoft Store / Flathub PNG/SVG badges; fallback icons/text for other stores. | Familiar badge visuals, but vendor guidelines prohibit dimming/recoloring official badges, require 35×N localized badge assets, leave AUR/Omarchy/COPR/OBS/Alpine/Nix/BSD without badges, and clash visually with Mineral v2. | Rejected |
| **D. Neutral generic geometric icons only (no brand marks)** | Replace all third-party logos with TotalDrop-drawn generic glyphs (bag, box, triangle, prompt). | Zero third-party trademark glyphs, but weakens instant store recognition compared to the user's goal of showing store logos. | Rejected (maintainer chose Approach A with Simple Icons `CC0-1.0` + `REUSE.toml`) |

## 5. Detailed Design

### 5.1 Data Model & Generator (`site/stores/` + `site/tools/stores.mjs`)

Create `site/stores/stores.json`, `site/stores/icons-simple.json`, and `site/stores/icons-custom.json` as the single source of truth, following the pattern established by `site/team/team.json` + `site/tools/team.mjs`:

- `stores.json` top-level structure:
  - `categories`: ordered list (`mobile`, `apple`, `windows`, `linux`, `bsd-cli`) with `id`, `titleKey`, `descKey`, and optional `noteKey` + `noteHref` (used by `bsd-cli` to point visitors to `#cli` for the already-available `cargo install --locked --git` CLI).
  - `stores`: ordered array of 24 store records:
    - `id` (slug, e.g. `google-play`, `github-releases`, `flathub`)
    - `category` (category `id`)
    - `name` (verbatim proper noun, rendered in `<span lang="en">` or plain heading — never mangled in translation)
    - `status`: `"available" | "beta" | "in-preparation" | "planned"`
    - `year`: optional string (e.g. `"2027"`)
    - `featured`: boolean (`true` for the 8 homepage flagship tiles)
    - `iconSource`: `"simple" | "custom"` and `iconKey` (lookup into `icons-simple.json` or `icons-custom.json`; zero hard-coded hex colors, zero inline `<style>`, zero scripts; `24×24` `viewBox`)
    - `homeHref` & `downloadHref`: strings allowed **only** when `status` is `"available"` or `"beta"` (enforced by generator & test: must be `#anchor`, `mailto:`, or `https://`; forbidden when `in-preparation` or `planned`). Separating `homeHref` from `downloadHref` prevents broken in-page anchors:
      - `github-releases`: `homeHref` = `downloadHref` = `"https://github.com/totaldrop-app/totaldrop/releases"`.
      - `google-play`: `homeHref` = `"https://download.totaldrop.app/#android"` (rewritten per locale by `build.mjs` and `app.js`), `downloadHref` = `"#android"`.
    - `ctaKey`: optional `data-i18n` key for the active card footer link (only on active cards; unique descriptive accessible name per store)
    - `channelType`: `"official-store" | "project-releases" | "project-repo" | "distribution-repo" | "community-repo" | "registry"` (rendered via `stores.type.*` i18n keys)
    - `meta`: structured detail rows:
      - `platforms` (verbatim tokens or `i18nKey` when prose)
      - `format` (verbatim `<code>` package/install token, e.g. `.pkg.tar.zst · .deb · .rpm · .flatpak (+ CLI)`, `app.totaldrop.TotalDrop`, `MSIX`)
      - `arches` (verbatim `<code>`, e.g. `x86_64 · aarch64`)
      - `trustKey` (`data-i18n` key describing build source/signing model, keeping proper nouns/ADR IDs honest)

`site/tools/stores.mjs`:
- `--write`: renders marker-delimited HTML blocks inside:
  - `site/public/index.html` (`<!-- stores:featured:start -->` ... `<!-- stores:featured:end -->`) including hidden `<svg class="store-sprite" aria-hidden="true">` with only the 8 `<symbol>`s used on the homepage.
  - `site/public/download/index.html` (`<!-- stores:directory:start -->` ... `<!-- stores:directory:end -->`) including hidden `<svg class="store-sprite" aria-hidden="true">` with all 24 `<symbol>`s.
- Default (check mode, no `--write`): fails non-zero if either HTML file drifts from `stores.json` + icon files, if any `#anchor` in `homeHref` / `downloadHref` / `noteHref` is missing from the target page, or if any schema/security invariant fails.

### 5.2 Complete 24-Channel Inventory

Verified directly against `docs/linux-stores.md`, `packaging/stores/`, `packaging/arch/`, `packaging/snap/`, ADRs `0009/0014/0015/0016`, `docs/marka.md`, and modular repos. *(Builder-check call: `channelType` assignments follow the trust/custody taxonomy in `docs/linux-stores.md` and `docs/marka.md`.)*

#### Active / Reachable Today (Full Contrast, Clickable — 2)
| ID | Store | Category | Status | Channel Type | Featured | `homeHref` / `downloadHref` | Format / Channel | Arches | Build / Trust |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `github-releases` | GitHub Releases | `linux` | `available` | `project-releases` | Yes | `https://github.com/totaldrop-app/totaldrop/releases` *(both)* | `.pkg.tar.zst · .deb · .rpm · .flatpak` *(bundles `totaldrop` CLI; Cargo source via GitHub)* | `x86_64 · aarch64` *(Arch x86_64)* | GitHub Actions · SHA-256 · Sigstore |
| `google-play` | Google Play | `mobile` | `beta` | `official-store` | Yes | `https://download.totaldrop.app/#android` / `#android` | Closed beta (email invite) · planned Android TV, Wear OS | `arm64-v8a` | GitHub Actions · Play-signed |

#### Unreleased / Not Yet Published (Dimmed, Non-Interactive — 22)
| ID | Store | Category | Status | Channel Type | Featured | Target Platforms / Distros | Format / Package ID | Arches | Build / Trust |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `fdroid` | F-Droid | `mobile` | `planned` | `community-repo` | Yes | Android | APK | `arm64-v8a` | F-Droid build (tracked separately, ADR 0015) |
| `app-store` | App Store | `apple` | `planned` (`2027`) | `official-store` | Yes | iPhone, iPad (planned: tvOS, watchOS, visionOS) | App Store | `arm64` | Apple Developer (99 USD/yr required) |
| `mac-app-store` | Mac App Store | `apple` | `planned` (`2027`) | `official-store` | Yes | macOS | App Store | `arm64 · x86_64` | Apple notarized (same 99 USD/yr account) |
| `microsoft-store` | Microsoft Store | `windows` | `planned` (`2027`) | `official-store` | Yes | Windows 11 | `MSIX` | `x64 · ARM64` | Microsoft Store-signed (ADR 0016) |
| `winget` | winget | `windows` | `planned` | `registry` | No | Windows | `TotalDrop.CLI · msstore` | `x64 · ARM64` | CI archive + Store ID (ADR 0015) |
| `scoop` | Scoop | `windows` | `planned` | `project-repo` | No | Windows | `scoop-bucket · totaldrop-cli` | `x64 · ARM64` | CI archive · SHA-256 (ADR 0015) |
| `flathub` | Flathub | `linux` | `in-preparation` | `official-store` | Yes | GNOME Software, KDE Discover, Steam Deck / SteamOS, Mint, Pop!_OS, COSMIC Store, Bazaar, Elementary | `app.totaldrop.TotalDrop` | `x86_64 · aarch64` | Flathub buildbot (ADR 0014, T15) |
| `snap-store` | Snap Store | `linux` | `in-preparation` | `official-store` | Yes | Ubuntu App Center, Kubuntu, Ubuntu flavors | `snap (core24 strict)` | `amd64` | CI `.snap` · official publisher (ADR 0015) |
| `apt-repo` | TotalDrop APT repo | `linux` | `in-preparation` | `project-repo` | No | Debian, Ubuntu, Mint, Pop!_OS, Zorin, Elementary, Kali, Raspberry Pi OS, MX Linux | `apt · pkg.totaldrop.app/apt` | `amd64 · arm64 · armhf · ppc64el · riscv64 · s390x` | CI `.deb` · GPG `InRelease` |
| `rpm-repo` | TotalDrop RPM repo | `linux` | `in-preparation` | `project-repo` | No | Fedora, RHEL/Rocky/Alma, Nobara, openSUSE Tumbleweed/Leap | `dnf / zypper · pkg.totaldrop.app/rpm` | `x86_64 · aarch64 · ppc64le · s390x` *(+ armv7hl, riscv64 openSUSE)* | CI `.rpm` · GPG `repomd.xml.asc` |
| `arch-repo` | TotalDrop Arch repo | `linux` | `in-preparation` | `project-repo` | No | Arch Linux, EndeavourOS, CachyOS, Manjaro, Garuda, Omarchy | `pacman · pkg.totaldrop.app/arch` | `x86_64 · aarch64 · armv7h · riscv64` | CI `.pkg.tar.zst` · GPG `db.sig` |
| `aur` | AUR | `linux` | `in-preparation` | `project-repo` | No | Arch Linux, Omarchy, EndeavourOS, Manjaro, CachyOS, Garuda, Chaotic-AUR | `totaldrop / totaldrop-bin` | `x86_64 · aarch64 · armv7h · riscv64` | Source / CI binary · SHA-256 |
| `omarchy` | Omarchy Package Repo | `linux` | `in-preparation` | `distribution-repo` | No | Omarchy (`Install > Package`) | `omarchy pkg add totaldrop` | `x86_64 · aarch64` | Omarchy build farm (`pkgs.omarchy.org`) |
| `appimagehub` | AppImageHub / AM | `linux` | `in-preparation` | `community-repo` | No | AppImageHub, Gear Lever, AppImageLauncher, AM/AppMan | `.AppImage` | `x86_64 · aarch64 · armhf` | CI `.AppImage` · SHA-256 · Sigstore |
| `copr` | Fedora COPR | `linux` | `in-preparation` | `distribution-repo` | No | Fedora, RHEL / CentOS Stream | `dnf copr enable` | Distro build matrix | COPR build farm · SHA-256 |
| `obs` | openSUSE OBS | `linux` | `in-preparation` | `distribution-repo` | No | openSUSE Tumbleweed, Leap, `software.opensuse.org` | One-click RPM | Distro build matrix | OBS build farm · SHA-256 |
| `nixpkgs` | Nixpkgs | `linux` | `in-preparation` | `distribution-repo` | No | NixOS, Home Manager, `search.nixos.org` | `flake.nix / package.nix` | Nixpkgs Qt 6 platforms | Hydra / local source build |
| `alpine` | Alpine `aports` | `linux` | `in-preparation` | `distribution-repo` | No | Alpine Linux, postmarketOS | `apk add totaldrop` | `x86_64 · aarch64 · armv7 · ppc64le · riscv64 · loongarch64` | Alpine builders (`testing/`) |
| `freebsd` | FreeBSD `pkg` | `bsd-cli` | `planned` | `distribution-repo` | No | FreeBSD | `ports / pkg` | `x86_64 · aarch64 · riscv64` | Ports bootstrap (`totaldrop-freebsd`) |
| `openbsd` | OpenBSD `pkg` | `bsd-cli` | `planned` | `distribution-repo` | No | OpenBSD | `ports / pkg` | `x86_64 · aarch64 · riscv64` | Ports bootstrap (`totaldrop-openbsd`) |
| `homebrew` | Homebrew | `bsd-cli` | `in-preparation` | `project-repo` | No | Linuxbrew (Silverblue, Bazzite, Bluefin, WSL, Ubuntu) · macOS | `totaldrop-app/tap/totaldrop-cli · cask` | `x86_64 · aarch64` Linux · universal macOS | CI `cli-v*` archives (ADR 0015) |
| `crates-io` | crates.io | `bsd-cli` | `planned` | `registry` | No | Rust toolchain (all OSes) | `cargo install / cargo binstall` | 8 Linux arches + macOS + Windows | Source / CI binstall (ADR 0015) |

Totals: `2` active (`available`/`beta`) + `13` `in-preparation` + `9` `planned` = **`24` channels** (`8` featured on homepage). Channel-type totals: `6` `official-store`, `1` `project-releases`, `6` `project-repo`, `7` `distribution-repo`, `2` `community-repo`, `2` `registry` = **`24`**.

### 5.3 Visual, Semantic, and Accessibility Rules

- **Monochrome Icons (`modern-web-guidance` `icons` guide):**
  - Each page embeds a single visually hidden SVG sprite (`class="store-sprite"`, `aria-hidden="true"`, `position: absolute; width: 0; height: 0; overflow: hidden`) containing only the `<symbol id="td-store-<id>" viewBox="0 0 24 24">` marks rendered on that page.
  - Every card renders `<svg class="store-icon" viewBox="0 0 24 24" width="24" height="24" aria-hidden="true"><use href="#td-store-<id>"></use></svg>`.
  - Icons use `fill: currentColor`, never hard-coded hex colors, never `<img>` with CSS `filter` recoloring, and never mirrored in RTL (`dir="rtl"`).
- **Card Semantics (`modern-web-guidance` `card` guide):**
  - Homepage flagship strip (`#apps`, below `.app-cli-bar`): `<div class="store-strip">` with eyebrow/heading, `<ul class="store-strip-grid" role="list">`, and footer link `"See all 24 stores and package channels"` -> `https://download.totaldrop.app/#stores`.
    - Active tile (`available`/`beta`): `<a class="store-tile is-live" href="...">` wrapping icon, name, and status pill (single destination, no nested interactive elements; `min-height: 44px`).
    - Unreleased tile (`in-preparation`/`planned`): `<div class="store-tile is-soon" data-status="...">` (not a link, not focusable, no `aria-disabled` hack on non-interactive elements).
  - Download page directory (`#stores`, immediately below `.dl-console` section and above `#dl-new`):
    - Section heading + short legend explaining full-contrast reachable channels vs dimmed upcoming channels.
    - Quick category jump links (`Mobile`, `Apple`, `Windows`, `Linux`, `BSD & CLI`) — simple anchor links (`#stores-mobile`, etc.) with zero JS required and `44px` tap targets.
    - One `<section class="store-group" id="stores-<cat>">` per category with `<div class="store-grid">` containing `<article class="store-card is-live|is-soon" data-store="<id>" data-status="<status>">`.
    - Inside `#stores-bsd-cli`, a concise quiet note links to `#cli` noting that the `totaldrop` CLI works today via `cargo install --locked --git` and Linux packages while these four package channels remain unreleased.
    - Direct-child regions inside `<article>`:
      1. `<header>`: icon + `<h4>` store name + status `<span class="pill ...">` (`is-ready`, `is-beta`, or muted neutral pill with `In preparation` / `Planned` / `Planned · 2027`).
      2. `<dl class="store-meta">`: structured `<dt>`/`<dd>` rows for **Platforms**, **Format / ID**, **Architectures**, **Build & verification**, **Channel**.
      3. `<footer>` *(active cards only)*: single `<a class="btn btn-quiet" href="...">` with a unique descriptive accessible name (e.g. `Open GitHub Releases`, `Go to Android beta instructions` so screen-reader link lists remain unambiguous).
    - **In-page `#android` tab behavior check:** During implementation, verify in `site/public/app.js` that following `href="#android"` from `#stores` (and landing on `https://download.totaldrop.app/#android` from `/`) activates the Android tabpanel out of `hidden="until-found"` and scrolls `#android` cleanly into view (adjusting `hashchange` handling if `scroll: false` currently leaves it hidden or un-scrolled).
    - **Dimmed styling (`is-soon`):**
      - Surface shifts from `--surface` (`#FFFFFF` / `#161922`) to recessed `--bg` (`#F7F7F5` / `#0F1116`), border uses `1px dashed var(--rule)`, decorative `.store-icon` renders in `color: var(--outline); opacity: 0.55` (clearly faded relative to active `--text` `#14161D` / `#F2F4F8` at `16.8:1+`).
      - **Text contrast preserved:** store name, labels, metadata values, and status pills stay at `--text-2` (`7.6:1` light / `8.2:1` dark WCAG AAA), never dimmed with whole-card `opacity` so accessibility is never degraded.
      - Under `forced-colors: active`, rely on dashed border + visible status pill text (no color-only meaning).
    - **Attribution footer note:** right under the final category, include a plain `.note` stating that store names and marks belong to their respective owners and that TotalDrop is not affiliated with Valve, Apple, Google, or Microsoft (matching ADR 0014).
- **Layout & Subgrid:**
  - Homepage strip: `grid-template-columns: repeat(4, minmax(0, 1fr))` on wide desktop, stepping cleanly to `2` columns (`<= 54rem`) and `1` column (`<= 28rem`) with `minmax(0, 1fr)` so `320 px` viewports never overflow.
  - Download directory: `grid-template-columns: repeat(auto-fill, minmax(min(100%, 19rem), 1fr))` with `@supports (grid-template-rows: subgrid)` alignment for sibling card rows. Long package strings/paths in `<code>` use `overflow-wrap: anywhere` and `min-width: 0`.

### 5.4 Localization (`i18n/*.json`)

- Add namespaced `stores.*` keys in `site/public/i18n/en.json` and translate into all remaining **34** locales (`site/public/i18n/*.json`) in the same PR, keeping keys sorted alphabetically.
- Reuse existing keys where identical (`dl.beta` = `Beta`, `dl.ready` = `Available`, `rm.later.when` = `2027`).
- Keep verbatim proper nouns, package IDs, CLI commands, domains (`pkg.totaldrop.app/apt`, `pkgs.omarchy.org`), and CPU architecture identifiers outside `data-i18n` inside `<span lang="en">` or `<code>` elements so `check-i18n.mjs` passes strictly with zero domain/link/markup drift.

### 5.5 Verification & Tests

1. `site/tools/stores.mjs` (default check mode) + `site/tools/test-stores.mjs`:
   - Exactly 24 channels and 8 featured homepage tiles; no cancelled `web` entry.
   - Every icon lookup resolves in either `icons-simple.json` or `icons-custom.json`, with clean single-color `24×24` SVG geometry.
   - Active channels (`available`, `beta`) MUST define safe `homeHref` and `downloadHref` (`#...`, `mailto:`, or `https://`), and every `#anchor` resolves to an `id` on its target page.
   - Unreleased channels (`in-preparation`, `planned`) MUST NOT define `homeHref`, `downloadHref`, or `ctaKey`, and rendered HTML contains no `<a` inside `.is-soon`.
   - Every `<use href="#td-store-...">` resolves to a `<symbol>` defined on the same page.
   - `index.html` and `download/index.html` match `stores.mjs` output byte-for-byte.
   - Add `node --test site/tools/test-stores.mjs && node site/tools/stores.mjs` to `.github/workflows/site.yml`.
2. Existing repository gates:
   - `node site/tools/asset-versions.mjs --write` & `node site/tools/privacy.mjs --write`
   - `node site/tools/check-i18n.mjs`
   - `node site/tools/build.mjs`
   - `node --test site/tools/test-*.mjs`
   - `node site/tools/check-layout-320.mjs` (if headless Chrome is available locally, otherwise verified in CI)
   - `./tools/check-spdx.sh`
   - `REUSE.toml` check (verify `icons-simple.json` and `icons-custom.json` match the declared license annotations).
3. Add a `changelog.d/<issue>-site-store-directory.added.md` fragment.
4. Run the mandatory pre-PR `teamwork` code & security review before opening the PR for `@sadikkuzu`.

## 6. Left to the Builder

- Exact Simple Icons version/commit pinned in `site/stores/icons-simple.json` and which channels fall back to custom `24×24` monochrome glyphs in `site/stores/icons-custom.json` (e.g., `omarchy`, `apt-repo`, `rpm-repo`, `arch-repo`, `appimagehub`, or any store absent from Simple Icons).
- Exact spacing, gap, and media-query breakpoint numbers within the Mineral v2 token scale (`--s8`, `--s16`, `--s24`, `--s32`, `--r-card`, `--r-pill`).
- Handling any git rebase conflicts with PR `#868` if `#868` merges before this PR lands.

