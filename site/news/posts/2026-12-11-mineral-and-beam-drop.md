---
slug: 2026-12-11-mineral-and-beam-drop
title: Mineral and Beam Drop: monochrome precision, zero trackers, and zero FOUC
date: 2026-12-11
category: engineering
i18nKey: mineralDesign
issues: 529, 774, 839
summary: Mineral surfaces (ADR 0022), self-hosted IBM Plex Mono and zero-cookie theme switching (#774), and the Monochrome Ink Beam Drop mark (ADR 0030) unify totaldrop.app (the 3.55 s hero drop introduced in #839 was later retired in #986).
---

TotalDrop's desktop and mobile apps follow the operating system they run on: neutral surfaces, crisp hairlines, and calm system accents. In [ADR 0022](https://github.com/totaldrop-app/totaldrop/blob/main/docs/kararlar/0022-mineral-web-design-system.md) (`#529`), `#774`, and [ADR 0030](https://github.com/totaldrop-app/totaldrop/blob/main/docs/kararlar/0030-monochrome-beam-drop-mark.md) (`#839`), we unified `totaldrop.app` around **Mineral** surfaces and the **Monochrome Ink Beam Drop** identity while keeping every privacy, accessibility, and strict CSP guarantee intact.

## Neutral Mineral grounds

Mineral separates the mark (`--mark`) from interactive controls (`--accent`) so surfaces stay quiet and legible:

- **Light mode:** Alabaster (`#F7F7F5`), Paper (`#FFFFFF`), and Stone (`#EEEEEC`) grounds paired with Obsidian Ink (`#14161D`) text/mark and Cobalt (`#1E47B8`) for links, primary buttons, and focus rings.
- **Dark mode:** Obsidian (`#0F1116`), Graphite (`#161922`), and Slate (`#1E222E`) grounds paired with Chalk White (`#F2F4F8`) text/mark and Ice Cobalt (`#7DB4FF`).
- **Zero decorative bloat:** Hierarchy comes strictly from tonal steps and `1px` `--rule` hairlines—never drop shadows, gradients, or backdrop blur.

Primary text, secondary text, and interactive accents exceed WCAG AA across both themes, and both primary ink and the Monochrome Ink mark exceed 16:1 contrast on the page ground.

## Self-hosted typography and zero-FOUC theme switching

In `#774`, we added self-hosted `IBM Plex Mono` (`latin` WOFF2, SIL OFL-1.1) beside `Bricolage Grotesque` and `Atkinson Hyperlegible` so commands, transfer codes, and cryptographic specs render sharply without contacting any third-party font CDN.

For visitors who want to flip between light and dark mode without changing their OS theme, we built a two-state theme switcher that keeps our strict Content Security Policy (`script-src 'self'; style-src 'self'`) and zero-cookie rule intact:

- A tiny blocking helper inside `lang.js` reads `localStorage["totaldrop.theme"]` in `<head>` before first paint and updates `<meta name="color-scheme">`.
- `styles.css` mirrors all Mineral tokens through `:root:has(> head > meta[name="color-scheme"][content="dark"])` and `[content="light"]`.
- Toggling back to match your OS preference removes the `localStorage` entry cleanly, and when JavaScript is disabled (`@media (scripting: none)`), the toggle stays hidden and the browser follows `prefers-color-scheme` natively.

## Monochrome Ink Beam Drop and direct fluid physics

In [ADR 0030](https://github.com/totaldrop-app/totaldrop/blob/main/docs/kararlar/0030-monochrome-beam-drop-mark.md) (`#839`), we introduced the **Beam Drop** mark—an upright geometric droplet cleanly bisected by a 45° diagonal negative-space beam—and initially replaced the endlessly rotating homepage emblem with a 3.55-second one-shot `Phone ↓ PC` fluid-physics drop driven purely by SVG attributes in `site/public/app.js` (later retired in `#986` in favor of the static Beam Drop mark).

- Once the droplet landed and sculpted into the centered Beam Drop mark, `requestAnimationFrame` stopped completely (`0%` idle CPU), with a keyboard-accessible replay button.
- Under `prefers-reduced-motion: reduce`, with JavaScript off, and now by default after `#986`, the motionless Beam Drop mark renders immediately with zero layout shift.
- Downloadable monochrome SVGs, PNGs, and social/press assets are published on the [Brand page](/brand/).

## Tested across 35 languages at 320 px

Every website change is verified in CI by headless Chrome across all 35 supported languages—including right-to-left scripts (`ar`, `fa`, `he`, `ur`)—and all English `/news/` articles at a 320 px viewport width with zero horizontal overflow allowed.

## Verify and read more

- **Brand assets:** Download monochrome SVGs, PNGs, and social/press assets on the [Brand page](/brand/).
- **Design decisions:** Read [ADR 0022 (Mineral web design system)](https://github.com/totaldrop-app/totaldrop/blob/main/docs/kararlar/0022-mineral-web-design-system.md) and [ADR 0030 (Monochrome Ink Beam Drop mark)](https://github.com/totaldrop-app/totaldrop/blob/main/docs/kararlar/0030-monochrome-beam-drop-mark.md).
- **320 px verification:** Inspect the headless Chrome layout checker in [site/tools/check-layout-320.mjs](https://github.com/totaldrop-app/totaldrop/blob/main/site/tools/check-layout-320.mjs).
