# TotalDrop — Agent Invariants & Commands

Read `docs/ARCHITECTURE.md` before any architectural, protocol, cryptographic, or cross-layer change.

## Non-Negotiable Architecture Boundaries

- **One-way crate layers (`tools/check-layers.mjs`):** `totaldrop-proto`, `totaldrop-crypto`, and `totaldrop-l10n` have zero internal runtime dependencies; `totaldrop-core` depends only on `crypto` + `proto`; servers (`totaldrop-rendezvous`, `totaldrop-relay`) link only `proto` (never `crypto` or `core`); apps (`totaldrop-cli`, `totaldrop-linux`, `rust_lib_totaldrop`) depend on `core` + `proto` + `l10n`; nothing depends on an app.
- **Cryptography & safety:** All protocol cryptography lives strictly in `crates/totaldrop-crypto` and `crates/totaldrop-core`. Workspace lints set `unsafe_code = "forbid"`; only FFI bridges in `linux/Cargo.toml` and `app/rust/Cargo.toml` are exempt by defining their own `[lints]` tables instead of inheriting `lints.workspace = true`. UI layers (`app/lib/`, `linux/qml/`, `site/`) never implement cryptography or bypass `totaldrop-proto` wire/path validators.
- **Generated & secret files:** Never hand-edit `app/rust/src/frb_generated.rs`, `app/lib/src/rust/**`, `app/lib/l10n/**`, or `CHANGELOG.md`. Never read, print, or commit secrets (`key.properties`, `*.jks`, `*.keystore`, `.gitleaksignore`).
- **Dual-server parity & zero-knowledge:** Rendezvous/relay protocol changes must update both Rust (`server/totaldrop-*`) and Workers (`server/rendezvous-worker`, `server/relay-worker`), keep `"observability": { "enabled": false }` on both (the Email Routing `server/mail-worker` logs failed-destination counts only, with `invocation_logs: false`), and reject browser `Origin` upgrades with 403.
- **Repository policy:** All code, comments, docs, ADRs, commits, and PRs are English (ADR 0019). User-visible copy lives in 35-language catalogs (`l10n/`, `site/public/i18n/`). New source files require SPDX headers (`tools/check-spdx.sh`); PRs add a `changelog.d/` fragment.
- **Co-maintainer review (`GOVERNANCE.md`):** Never push directly to `main`, force-push, or self-merge. Every PR requires green `CI` and the other Core Maintainer's explicit `APPROVED` review (`@ozdil` ↔ `@sadikkuzu`).

## Verified Build, Lint, Type-Check & Quiet Test Commands

- **Rust core, CLI, and Rust servers (`RUSTFLAGS="-D warnings"` in CI):**
  ```sh
  cargo fmt --check -p totaldrop-crypto -p totaldrop-proto -p totaldrop-core -p totaldrop-cli -p totaldrop-l10n -p totaldrop-rendezvous -p totaldrop-relay
  cargo clippy --workspace --exclude totaldrop-linux --exclude rust_lib_totaldrop --all-targets --locked -- -D warnings
  cargo test -q --workspace --exclude totaldrop-linux --exclude rust_lib_totaldrop --locked
  ```
- **Cloudflare Workers (`server/rendezvous-worker`, `server/relay-worker`, `server/mail-worker`):**
  ```sh
  npm run check && npm test
  ```
- **Android (`app/`):** `flutter analyze` · `flutter test -r compact` · `cargo test -q -p rust_lib_totaldrop --locked`
- **Linux (`linux/`):** `cargo test -q -p totaldrop-linux --locked` · `linux/tests/qml/run.sh`
- **Site (`site/`):** `node site/tools/check-i18n.mjs` · `node --test site/tools/test-*.mjs`
- **Formal (`formal/`):** `formal/check.sh`
- **Fast repository gates:**
  ```sh
  node tools/check-layers.mjs && node tools/check-doc-refs.mjs && node tools/check-agent-instructions.mjs
  node tools/check-test-patterns.mjs && node tools/check-state-machines.mjs && tools/check-spdx.sh
  node tools/version.mjs check && node tools/changelog.mjs check
  ```
