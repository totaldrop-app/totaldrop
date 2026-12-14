---
trigger: glob
globs:
  - app/**
  - linux/**
  - crates/totaldrop-cli/**
---

# Client Applications, UI, and FFI Bridge Rules

- **No cryptography in UI or bridges:** `app/lib/`, `app/rust/`, `linux/`, and `crates/totaldrop-cli/` call `totaldrop-core` (`PreparedSend`, `IncomingOffer`), `totaldrop-proto`, and `totaldrop-l10n` only. Never implement cryptography or bypass `totaldrop-proto` path/code validators.
- **Untrusted string hygiene:** Sanitize untrusted filenames, peer labels, and remote error strings against control and Bidi characters before rendering in terminal or UI.
- **Android / Flutter (`app/`):**
  - Never hand-edit generated files: `app/rust/src/frb_generated.rs`, `app/lib/src/rust/**`, `app/lib/l10n/**`.
  - Follow `tools/check-state-machines.mjs` in every `ChangeNotifier`: use declared `enum` types for stage fields/getters, snapshot `_generation` or `_resets` before `await` and recheck after, and invalidate counters in `dispose()`.
  - Never open, log, or commit `key.properties` or Android signing keystores.
  - Verify with `flutter analyze`, `flutter test -r compact`, `cargo test -q -p rust_lib_totaldrop --locked`, and `node tools/check-state-machines.mjs`.
- **Linux Qt 6 / QML (`linux/`):**
  - Confine `unsafe` strictly to CXX-Qt bridge declarations; keep all other Rust code safe and panic-free.
  - Preserve explicit `Stage`/`Role` state enums and live system-theme parity across KDE Plasma, Hyprland, and Omarchy (`docs/tasarim.md`).
  - Verify with `cargo test -q -p totaldrop-linux --locked` and `linux/tests/qml/run.sh`.
- **CLI (`crates/totaldrop-cli/`):** Preserve exit codes (`0` ok, `1` error, `2` usage, `130` cancel) and `ws://` loopback-only restriction (`wss://` required for non-loopback servers).
