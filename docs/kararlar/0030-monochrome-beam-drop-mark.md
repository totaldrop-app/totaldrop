# 0030: Monochrome Ink Beam Drop mark and direct fluid-physics hero motion

- **Status:** Accepted, 11 December 2026 (Ozan, #839)
- **Context:** Under [decision 0022](0022-mineral-web-design-system.md), the website adopted the neutral **Mineral** surface system (`#F7F7F5` Alabaster light / `#0F1116` Obsidian dark) while retaining the violet **Köşe** mark (`#6D4AE0` / `#A68BFF`) and its endless 3.2-second 90° clockwise spinning loop pointing at four corner devices. In practice, two design tensions remained:

  1. *Mechanical spinning vs. real drop physics:* A continuously rotating square-cornered shape around four static devices feels mechanical and distracts while reading the hero copy, rather than showing TotalDrop's core action — a real drop moving directly from one device into another with zero middleman.
  2. *Violet mark vs. Mineral monochrome precision:* Keeping purple exclusively for the mark while the rest of the interface uses crisp black/white Mineral typography and Cobalt interactive accents introduced a second unrelated hue on every page and social card.

- **Options considered:**

  1. *Keep the violet Köşe mark and 3.2 s spinning hero.* Zero migration work, but leaves the mechanical spinning animation and purple-on-Mineral visual split in place.
  2. *Replace the hero animation only, keeping the violet Köşe mark.* Improves hero readability, but does not modernize the mark silhouette or unify the brand palette with Mineral monochrome clarity.
  3. *Adopt the Monochrome Ink **Beam Drop** mark (`#14161D` / `#F2F4F8`) and a one-shot direct `Phone ↓ PC` fluid-physics hero that settles into the motionless mark, rolled out in two isolated phases.*

- **Decision:** Option 3.

  - **Mark geometry (`0 0 112 112`):** The **Beam Drop** mark is an upright geometric droplet (`70 × 84.5` units: circular belly centred at `(56, 62.5)` with radius `35`, 90° tangents rising from `(31.25, 37.75)` and `(80.75, 37.75)` to apex `(56, 13.00)`) cleanly bisected by a 45° diagonal negative-space beam (`x + y = 118.5`, `9.5` units perpendicular width) separating the upper-left sender half from the lower-right receiver half. Canonical path (two disjoint closed subpaths requiring no special fill rule): `M56.00 13.00L77.39 34.39L28.12 83.66A35.00 35.00 0 0 1 31.25 37.75ZM83.88 41.34A35.00 35.00 0 0 1 34.84 90.38Z`. In the completed (`done`) state, the two halves unite into the intact droplet (`M56.00 13.00L80.75 37.75A35.00 35.00 0 1 1 31.25 37.75Z`) with a centred inverse check (`M41 63L52 74L72 52`). The mark remains a single flat colour with zero shadows, gradients, or blur, legible down to `16 × 16 px` favicons and app icons, and is never mirrored in right-to-left languages.
  - **Colours (Monochrome Ink):** `--mark` is Obsidian Ink `#14161D` on light grounds (`16.8:1` WCAG AAA contrast on `#F7F7F5`) and Chalk White `#F2F4F8` on dark grounds (`17.2:1` WCAG AAA contrast on `#0F1116`). App icon tiles place the Chalk White mark (`#F2F4F8`) on an Obsidian Ink (`#14161D`) rounded squircle (`0.68` scale on a `128 × 128` desktop squircle; `0.59` scale on Android's `108 dp` adaptive icon canvas, keeping max apex reach at `25.37 dp`, comfortably inside the `36 dp` circle mask).
  - **Direct fluid-physics hero motion (`Phone ↓ PC` → motionless mark):** On `totaldrop.app`, a zero-dependency 60 fps analytical SVG fluid solver (`site/public/app.js`, strict CSP `script-src 'self'; style-src 'self'` with zero inline styles) runs a 3.55-second one-shot sequence:
    1. A pendant meniscus swells off the bottom rim of a minimalist phone icon and pinches off with Plateau–Rayleigh necking `(1 − u)^0.67` and subtle rim recoil.
    2. The detached droplet falls under quadratic gravity (`y = y0 + v0·t + 0.5·g·t²`) with volume-conserving Rayleigh `n=2` capillary oscillation and a trailing satellite micro-droplet directly into a minimalist desktop display below — zero middleman, zero text labels (universal across all 35 languages).
    3. On impact, the display absorbs kinetic recoil while a screen-clipped splash crown, six ballistic micro-ejecta droplets, three dispersive capillary ripples (`r ∝ t^0.72`), and a central Worthington rebound jet sculpt smoothly into the Beam Drop mark inside the display glass.
    4. The sending phone fades out, the receiving display glides smoothly to center stage full-frame, and its frame dissolves away — leaving **only the centered, completely motionless Beam Drop mark** with `0%` idle CPU (`requestAnimationFrame` stops at `3.55 s`). Visitors can replay the drop on click/tap or keyboard activation.
    5. Under `prefers-reduced-motion: reduce` or when JavaScript is disabled, the page renders the crisp motionless Beam Drop mark immediately with zero layout shift.
  - **In-app active transfer motion (Beam Pulse, #840):** Inside the Android and Linux apps while a transfer is active, the upright droplet never rotates; instead, its two halves breathe apart and back together diagonally across the 45° transfer beam on a calm `2.4 s` cycle (`800 ms` open to `2.0` units per axis, `800 ms` close to `0`, `800 ms` rest; `cubic-bezier(0.65, 0, 0.35, 1)`), staying motionless when idle, when `done`, or under reduced motion.
  - **Phased rollout:**
    - *Phase 1 (#839):* ADR 0030, `docs/tasarim.md`, `totaldrop.app` (Beam Drop mark, `--mark` tokens, hero fluid physics, favicons, `/brand/` specimens and downloads, social media & press kit assets, `docs/assets/lockup-*.svg`, `social-preview.png`).
    - *Phase 2 (#840):* Synchronized native Android (`app/assets/logo.svg`, `MarkGeometry`, `MarkMotion`, adaptive launcher icon) and Linux (`packaging/linux/app.totaldrop.TotalDrop*.svg`, `packaging/render-icons.sh`, `linux/qml/Mark.qml`, `linux/qml/Theme.qml`) assets to Beam Drop and Beam Pulse, and re-enabled strict cross-repo mark equality checks in `site/tools/favicons.mjs` and `site/tools/brand-files.mjs`.

- **Consequences:**

  - The website, favicons, brand downloads, and official `@totaldropapp` social/press assets share a cohesive, high-contrast black-and-white Mineral identity anchored by a geometric negative-space mark legible from `16 px` up to hero scale.
  - The homepage hero communicates direct peer-to-peer transfer in 3.55 seconds and then rests completely still, staying below the WCAG 2.2.2 five-second persistent-motion threshold and eliminating idle animation CPU cost.
  - Native Android and Linux builds remain unaffected during Phase 1 and migrate cleanly together in Phase 2 (#840).

- **Amendment (26 December 2026, #985):** The one-shot website `Phone ↓ PC` fluid-physics drop animation (`[data-drop-sim]` on `/` and `/brand/#motion`, ~350 lines in `site/public/app.js`, and its associated CSS/i18n keys) was retired to keep the homepage hero tone aligned with TotalDrop's serious cryptographic positioning and to leave the Mineral v2 transfer-code card clean and uncluttered. The static **Monochrome Ink Beam Drop** mark, all favicons/brand downloads/social assets, and the native app **Beam Pulse** animation remain unchanged.
- **Amendment (26 December 2026, #987):** Website motion is now a once-per-session homepage **opening splash** (about 2.4 s; secure, anonymous by design, every platform) described in [`docs/tasarim.md`](../tasarim.md) under *Motion*. It uses the static Beam Drop mark only, is decorative (`aria-hidden`), dismisses on any input, and never plays with reduced motion, without scripting, or in print.

