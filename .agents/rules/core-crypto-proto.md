---
trigger: glob
globs:
  - crates/totaldrop-crypto/**
  - crates/totaldrop-proto/**
  - crates/totaldrop-core/**
  - fuzz/**
  - formal/**
---

# Core, Protocol, Cryptography, Fuzz, and Formal Rules

- **Layer isolation:** `totaldrop-proto` and `totaldrop-crypto` have zero internal crate dependencies; `totaldrop-core` depends only on `totaldrop-crypto` and `totaldrop-proto` (never `totaldrop-l10n`, UI crates, or servers).
- **Zero unsafe & zero panics:** `unsafe_code = "forbid"` is mandatory. Avoid `unwrap`, `expect`, `panic`, unchecked indexing, and unchecked arithmetic (`Cargo.toml` workspace lints; CI fails on warnings).
- **Cryptographic invariants (`totaldrop-crypto`):**
  - Never invent primitives; compose audited crates already in `Cargo.toml`.
  - Keep `Purpose::context` strings immutable and domain-separated (`crates/totaldrop-crypto/src/lib.rs`).
  - Wipe secret key material with `Zeroize` / `ZeroizeOnDrop`; never log or format secrets in `Debug`/`Display`.
  - Keep `totaldrop_crypto::Error` opaque (`Inauthentic`, `Malformed`, `Random`) to avoid cryptographic oracles.
- **Wire & path safety (`totaldrop-proto`):**
  - Parse all untrusted network/peer input here under explicit `limits` and `SafePath` validation.
  - Every new or changed wire, manifest, code, or relay parser requires unit tests asserting specific error variants and a matching libFuzzer target under `fuzz/fuzz_targets/`.
- **Core engine (`totaldrop-core`):**
  - Keep the public client surface minimal (`PreparedSend`, `IncomingOffer`, `Event`).
  - Preserve receiver disk confinement (`check_beneath`, symlink-safe `make_dir`, `place_no_clobber`), privacy mode (`PathOptions.relay_only`), and receiver relay allowlisting (`receiver_relay`).
  - Map user-facing failures through `totaldrop_core::Error` + `Cause` without leaking secrets.
- **Formal models & coverage:** Handshake, key-schedule, or Ghost Ring changes require updating `formal/` and running `formal/check.sh`. Maintain >= 90% Rust line coverage (`core.yml`) and avoid weak test patterns (`node tools/check-test-patterns.mjs`).
