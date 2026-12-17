---
trigger: glob
globs: l10n/**, crates/totaldrop-l10n/**, site/**
---

# Localization and Static Website Rules

- **35-language parity (`l10n/`, `crates/totaldrop-l10n/`):**
  - Add each new user-visible key to the English template of its applicable catalog set first (`l10n/app/app_en.arb` for app strings or `l10n/cli/cli_en.arb` for CLI strings) with descriptions, then update all 37 ARB catalogs in that set (the 35 language catalogs plus the `pt` and `zh` base catalogs, including RTL `ar`, `fa`, `he`, `ur` and regional variants; do not duplicate app keys into `l10n/cli/` or CLI keys into `l10n/app/`).
  - Never weaken `l10n/status.json` security-string review gates (unreviewed languages keep critical verification/accept/decline copy in English per ADR 0008).
  - `crates/totaldrop-l10n` must keep zero internal runtime dependencies (`totaldrop-proto` is allowed in `dev-dependencies` only for share-text round-trip tests).
- **Static site (`site/`):**
  - Zero third-party scripts, fonts, CDNs, trackers, or ads (`site/public/_headers` CSP invariants).
  - Never add browser-side file sending/receiving (explicit Non-Goal in `docs/ARCHITECTURE.md`).
  - Keep all 35 languages in sync across `site/public/i18n/*.json` and `site/privacy/*.html`; use `site/tools/*.mjs` generators instead of hand-patching generated outputs.
  - Verify with `node site/tools/check-i18n.mjs` and `node --test site/tools/test-*.mjs`.
