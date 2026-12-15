# TotalDrop

This file guides Claude Code sessions working in this repository.

- The project runs with the discipline of a senior software team: software engineering practice is applied without shortcuts. The working process in `docs/surec.md` is binding:
  - every task starts with an issue, is done on a short-lived branch, and enters `main` through a PR;
  - nothing is merged until all CI checks are green and a reviewer who did not write the code (a separate review agent) has read it;
  - the "definition of done" and release checklist are followed step by step; every published package is built in CI.
- Architectural decisions live in `docs/kararlar/`, protocol decisions in `docs/protocol-v0.1-notes.md`, and the threat model in `docs/tehdit-modeli.md`.
- The repository is written in English: documents, decision records, issues, pull requests, commits and changelog entries ([decision 0019](docs/kararlar/0019-english-by-default.md)); the Turkish documents that remain stay binding until they are translated (#490). Text that users read stays in every supported language ([0008](docs/kararlar/0008-diller-ve-bolgeler.md)). Replies to the maintainers stay in their language (Turkish).
- Design rules: `docs/tasarim.md`. These rules are binding, especially these two:
  - The interface matches the system theme 100 percent on every platform. On Linux, KDE, Hyprland, and Omarchy are supported. All three are checked at every step.
  - The Monochrome Ink **Beam Drop** mark ([decision 0030](docs/kararlar/0030-monochrome-beam-drop-mark.md)) is shared across web, Android, and Linux; during an active in-app transfer, Android and Linux play the identical upright `2.4 s` **Beam Pulse** animation (`docs/tasarim.md`, "Motion"), while on the website the mark stays completely motionless (the former one-shot hero drop animation was retired in #985).
- Secrets (`key.properties`, signing key passphrase) are never read and never added to the repository.
- Packages are built only in CI; CI outputs (e.g. `.aab` for Play Console) are uploaded as workflow artifacts (for local download under `~/Projects/totaldrop/dist`) and, when `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON` is configured in `play-release`, uploaded as a **`draft`** release to Google Play Console (`docs/play-release.md`) so a maintainer still reviews and presses Publish in Play Console.
  The only exception is Flathub: Flathub builds the Flatpak on its own infrastructure from the `packaging/flatpak` recipe and the tagged source, and signs it with its own key; the same recipe is also built on every PR in our CI ([decision 0014](docs/kararlar/0014-steam-deck.md)).
- Skills live in the repository under `.claude/skills/<name>/SKILL.md`; Claude Code discovers them automatically from the clone (#458). Skills are agent instructions and are written in English. At the start of every task, load the skills below matching the area of the folders being changed (if multiple areas apply, load all of them; the branch name is only a hint — the folders decide). `software-engineering-discipline` always applies; for tasks with no matching row in the table, load only that one:

  | Area | Folder (branch hint) | Skill |
  | --- | --- | --- |
  | Android; iOS / iPadOS (split repos) | `app/` (`*android*`); `totaldrop-ios`, `totaldrop-ipados` (`*ios*`, `*ipados*`) | `android-app-engineering`; `ios-app-engineering` for iOS/iPadOS code |
  | Linux desktop (Qt 6, QML, CXX-Qt) | `linux/`, `packaging/` (`*linux*`, `*packaging*`) | `fullstack-engineering` (no separate skill for Qt/QML; interface rules are in `docs/tasarim.md`) |
  | Website | `site/` (`*site*`) | `web-design-pro`; for `site/functions/` and `site/public/_headers` also `fullstack-engineering` and `security-engineering-analyst` |
  | Servers, Workers, CI | `server/`, `.github/` | `fullstack-engineering`, `security-engineering-analyst` |
  | Protocol, cryptography, core | `crates/totaldrop-crypto`, `-proto`, `-core`, `fuzz/`, `docs/protocol-v0.1-notes.md` (`*core*`) | `applied-cryptography-review`, `security-engineering-analyst` |
  | Command line | `crates/totaldrop-cli` (`*cli*`) | `fullstack-engineering` |
  | Dependencies and supply chain | `Cargo.toml`, `Cargo.lock`, `deny.toml`, Dependabot PRs | `security-engineering-analyst` |
  | Security and privacy | `docs/tehdit-modeli.md`, `site/public/privacy.html`, `SECURITY.md` | `security-engineering-analyst` (vulnerability reports arrive through the private channel in `SECURITY.md`, not a public issue) |
  | Languages and translations | `l10n/`, `crates/totaldrop-l10n` | rules are in `docs/kararlar/0008-diller-ve-bolgeler.md` and `docs/ceviri.md` |
  | macOS, Windows | later `macos/`, `windows/` | `macos-app-engineering`, `windows-app-engineering` |
- For every task where the table asks for `security-engineering-analyst` (including `site/functions/` and `site/public/_headers`), in addition to that skill also use the `/securitymaxxing:` commands of the `securitymaxxing` plugin (`diff`, `deps`, `secrets`, `crypto`, and others as relevant). The plugin is installed at the account level and is not copied into the repository; in a session where it is not installed, skip this step and note it in the PR. The version whose files have all been read is v0.2.1 (#422: Markdown only, no hooks or MCP servers); do not use a newer version until its files have been read and this line updated. Three boundaries:
  1. A leaked key or token is never verified with a live call (`redteam` and the plugin's `PROMPTS.md` recommend doing so). The agent never reads or uses secrets: `secrets` scans only files tracked by `git ls-files` and git history; gitignored secret files (such as `key.properties`, `*.jks`) are never opened. Only the location of a discovered secret (`file:line`, never any part of its value) is reported to the project lead ([GOVERNANCE.md](GOVERNANCE.md)) through the private channel ([SECURITY.md](SECURITY.md)), never written to a public issue or PR; the project lead rotates the value ([Secrets](docs/surec.md#gizli-bilgiler)).
  2. `redteam` sends real attacks. Run it locally: against the Rust servers on loopback or against Workers started with `wrangler dev --local` (as in `.github/workflows/server.yml`; there is no separate staging environment). Run it against `totaldrop.app` and live servers only with explicit approval from the project lead; never run it against third-party systems.
  3. `fix` writes code, but the issue → branch → PR → independent review flow still applies in full. The `crypto` command does not replace `applied-cryptography-review`, the Tamarin model, or human cryptographic review; it is used alongside them.

## Commands

CI is the binding check; the commands below are the local counterparts of the same checks (details: `docs/gelistirme.md`, "Local checks").

- Rust core, CLI, and Rust servers (same as `core.yml`; `linux/` is built in `linux.yml` because it needs Qt 6, and the Android bridge `app/rust` is built in `android.yml`, so both are excluded here). CI builds with `RUSTFLAGS=-D warnings`; to see the same locally, prefix the commands with `RUSTFLAGS="-D warnings"` (e.g. `RUSTFLAGS="-D warnings" cargo test …`):
  ```sh
  cargo fmt --check -p totaldrop-crypto -p totaldrop-proto -p totaldrop-core -p totaldrop-cli -p totaldrop-l10n -p totaldrop-rendezvous -p totaldrop-relay
  cargo clippy --workspace --exclude totaldrop-linux --exclude rust_lib_totaldrop --all-targets --locked -- -D warnings
  cargo test --workspace --exclude totaldrop-linux --exclude rust_lib_totaldrop --locked
  cargo test -p totaldrop-proto <test_name>             # single test
  cargo test -p totaldrop-cli --test end_to_end --locked   # CLI ↔ server end-to-end
  ```
  Locally, `end_to_end` runs only against the Rust servers. To run it against the Workers, start them with `wrangler dev` and set `TOTALDROP_TEST_SERVER`, `TOTALDROP_TEST_SERVER_LIMITED`, and `TOTALDROP_TEST_RELAY` (`.github/workflows/server.yml`, "End to end against both Workers").
  In CI it runs with `TOTALDROP_REQUIRE_IPV6=1` (so dual-stack tests do not fall back to IPv4, #403). Coverage threshold (`core.yml`): `cargo llvm-cov --locked --summary-only --fail-under-lines 90` with the same seven `-p` flags as the `fmt` line.
- Workers (`server/rendezvous-worker`, `server/relay-worker`, `server/mail-worker`, in each): `npm ci && npm run check && npm run --if-present test` (`relay-worker` has no `test` script).
- Site: `node site/tools/check-i18n.mjs`, `node --test site/tools/test-*.mjs`; `node site/tools/build.mjs` writes the published folder (`site/dist`, `/<lang>/` pages for every language, decision 0021); the tools that check generated files (`news.mjs`, `privacy.mjs`, `team.mjs`, `favicons.mjs`, `brand-files.mjs`, `asset-versions.mjs`, `check-readmes.mjs`) rewrite them with `--write`; CI only checks (`.github/workflows/site.yml`). Every `/news/` article must follow the fixed editorial structure in `site/news/README.md` and `site/news/TEMPLATE.md` (enforced by `site/tools/news.mjs`).
- Android (`app/`): `flutter pub get --enforce-lockfile`, `flutter gen-l10n`, `flutter analyze`, `flutter test`; bridge crate `cargo test -p rust_lib_totaldrop --locked`.
- Linux QML component tests (no Rust build needed): `linux/tests/qml/run.sh`.
- Tamarin model: `formal/check.sh`, `formal/mutants.py` (`formal/README.md`).
- Repository checks: `node tools/changelog.mjs check`, `tools/check-spdx.sh`, `tools/check-component-versions.sh`, `packaging/check-versions.sh`, `tools/check-advisory-ignores.sh`, `node tools/check-test-patterns.mjs` (weak test patterns, #399), `node tools/check-layers.mjs` (crate layers), `node tools/check-doc-refs.mjs` (`docs/ARCHITECTURE.md` line references; warns on moved lines, `--fix` updates them, `--strict` also fails on moved lines).
- All at once: `pre-commit run -c .pre-commit-config-extra.yaml --all-files` (skip unavailable tools with `SKIP=dart-format,flutter-analyze,worker-tsc`).

## Easy to forget in PRs

- Changelog: every PR adds `changelog.d/<issue>-<short-name>.<section>.md`; section is `added|changed|deprecated|removed|fixed|security|none`. A security fix with no public issue before release is named `ghsa-<id>-<short-name>.security.md`. The entry format is documented at the top of `tools/changelog.mjs`. `CHANGELOG.md` is never edited by hand, only at release time with `node tools/changelog.mjs release "<heading>"`.
- Every file carries an SPDX header (`tools/check-spdx.sh`, `REUSE.toml`).
- Every new user-visible string goes into all 35 languages, not just TR/EN: app and Linux desktop strings in `l10n/app/*.arb`, CLI in `l10n/cli/*.arb`, site in `site/public/i18n/*.json`, privacy in `site/privacy/`, README translations in `docs/readme/` (`docs/ceviri.md`). The English file is the template; add the key there first with its description. CI only reports missing translations (falling back to English), but the project rule is to fill in the translations in the same PR. There are more than 35 files because regional variants also have a base file (`app_pt.arb`, `app_pt_BR.arb`).
- Every platform has its own version (`docs/versioning.md`); `tools/check-component-versions.sh` checks that component versions stay consistent.

## Architecture (big picture)

Details are in `docs/mimari.md`; the file-and-line counterpart is `docs/ARCHITECTURE.md`. In brief:

- Single Cargo workspace (`Cargo.toml`): `crates/*`, both Rust servers, `app/rust` (Android bridge), `linux`. `fuzz/` is a separate workspace. Workspace lints set `unsafe_code = forbid`; `missing_docs` and `unwrap/expect/panic/indexing_slicing/arithmetic_side_effects` warn (an undocumented `pub` item breaks CI too); CI treats warnings as errors (`RUSTFLAGS=-D warnings`, clippy `-D warnings`).
- The core is shared across all platforms and all cryptography lives only there: `totaldrop-crypto` (CPace, key derivation, STREAM chunk encryption), `totaldrop-proto` (transfer code, limits, path safety, CBOR wire messages; all external input is parsed here, fuzz targets in `fuzz/`), `totaldrop-core` (client engine: rendezvous, QUIC with raw public keys, Noise XXpsk3 + ML-KEM-768, send/receive, fallback to relay), `totaldrop-l10n`.
- Interfaces call the core and do no cryptography: Linux Qt 6/QML + CXX-Qt (`linux/`), Android Flutter + flutter_rust_bridge (`app/`, `app/rust`; `frb_generated.rs` is a generated file and is never edited by hand), CLI (`crates/totaldrop-cli`).
- Each server has two implementations and both pass the same end-to-end test suite: Rust (`server/totaldrop-rendezvous`, `server/totaldrop-relay`; for self-hosting and tests) and Cloudflare Workers + Durable Objects (`server/*-worker`; `totaldrop.app`). Any behavioural change is made in both. Servers never see file contents and keep no logs. The project runs no STUN server: the default is `stun.cloudflare.com`, or the discovery port of a self-hosted relay server (`server/totaldrop-relay/src/lib.rs:8-10`, `docs/mimari.md`).
- The site (`site/`) is hosted on Cloudflare Pages and loads nothing from third parties; there is no sending from the browser.
- CI: `ci.yml` inspects changed folders and calls the relevant platform workflows; the final `CI` job is the single required check for `main`. Releases are built from tags by `android-release.yml` / `linux-release.yml`, and deployments by `deploy.yml`.
