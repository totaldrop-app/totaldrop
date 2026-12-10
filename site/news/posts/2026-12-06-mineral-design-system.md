---
slug: 2026-12-06-mineral-design-system
title: Introducing Mineral: precision surfaces, zero trackers, and zero FOUC
date: 2026-12-06
category: engineering
i18nKey: mineralDesign
issues: 529, 774, 791, 792
summary: How ADR 0022 moved totaldrop.app to neutral Mineral surfaces, self-hosted IBM Plex Mono, zero-cookie theme switching, an interactive Protocol v0 walkthrough, and a dedicated security architecture page.
---

TotalDrop's desktop and mobile apps follow the operating system they run on: neutral surfaces, crisp hairlines, and calm system accents, leaving the violet **Köşe** mark (`#6D4AE0` in light mode, `#A68BFF` in dark mode) as the single unmistakable anchor. Until recently, the website painted every surface, card, heading, and button in shades of purple, making the site feel detached from the shipped Linux and Android applications.

In [ADR 0022](https://github.com/totaldrop-app/totaldrop/blob/main/docs/kararlar/0022-mineral-web-design-system.md) (`#529`), we adopted the **Mineral** surface and colour system for `totaldrop.app`. Over four follow-up changes (`#774`, `#788`, `#791`, `#792`), we extended Mineral into a precision engineering interface while preserving every privacy and performance constraint of the site.

## Neutral grounds, one brand anchor

Mineral separates brand identity (`--mark`) from interactive controls (`--accent`):

- **Light mode:** Alabaster (`#F7F7F5`), Paper (`#FFFFFF`), and Stone (`#EEEEEC`) grounds paired with Cobalt (`#1E47B8`) for links, primary buttons, and focus rings.
- **Dark mode:** Obsidian (`#0F1116`), Graphite (`#161922`), and Slate (`#1E222E`) grounds paired with Ice Cobalt (`#7DB4FF`).
- **Zero decorative bloat:** Separation comes strictly from `1px` `--rule` hairlines and surface hierarchy—never drop shadows, gradients, or backdrop blur.

Primary text, secondary text, and interactive accents exceed WCAG AA across both themes, and primary/secondary text exceeds 7:1 AAA contrast on the page ground.

## Self-hosted typography and zero-FOUC theme switching

In `#774`, we added self-hosted `IBM Plex Mono` (`latin` and `latin-ext` WOFF2, SIL OFL-1.1) beside `Bricolage Grotesque` and `Atkinson Hyperlegible` so commands, transfer codes, SHA-256 digests, and cryptographic specs render cleanly without contacting any third-party font CDN.

For visitors who want to flip between light and dark mode without changing their OS theme, we built a two-state theme switcher that keeps our strict Content Security Policy (`script-src 'self'; style-src 'self'`) and zero-cookie guarantee intact:

- A tiny blocking helper inside `lang.js` reads `localStorage["totaldrop.theme"]` in `<head>` before first paint and updates `<meta name="color-scheme">`.
- `styles.css` mirrors all Mineral tokens through `:root:has(> head > meta[name="color-scheme"][content="dark"])` and `[content="light"]`.
- Switching back to match your OS preference removes the `localStorage` entry cleanly, and when JavaScript is disabled (`@media (scripting: none)`), the toggle stays hidden and the browser follows `prefers-color-scheme` natively.

## Explaining the protocol and verifying every claim

Rather than burying cryptography behind marketing copy, `#791` added an interactive four-stage **Protocol v0** walkthrough directly on the homepage (`CPace PAKE` → `Noise XXpsk3 + ML-KEM-768` → `4-Word SAS` → `Direct QUIC / Blind Relay`) with a side-by-side matrix of what our servers see and what they never see. It also states plainly that transfers run only in the signed TotalDrop apps, never in a web browser.

Finally, `#792` introduced a dedicated 35-language [Security architecture](/security/) page with a trust-boundary diagram, cryptographic stack table, all seven Tamarin models, all eight `cargo-fuzz` targets, and links to verifiable GitHub Actions release provenance.

## Tested across 35 languages at 320 px

Every layout change in this series is checked in CI by headless Chrome across all 35 supported languages—including right-to-left scripts (`ar`, `fa`, `he`, `ur`)—at a 320 px viewport width with zero horizontal overflow allowed.
