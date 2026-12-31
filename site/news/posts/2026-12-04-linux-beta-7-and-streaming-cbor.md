---
slug: 2026-12-04-linux-beta-7-and-streaming-cbor
title: Linux 0.3.0-beta.7, router port mapping, and zero-DOM streaming CBOR
date: 2026-12-04
category: release
i18nKey: linuxBeta7
issues: 47, 392, 403, 406, 462
summary: Linux 0.3.0-beta.7 and CLI 0.2.0-beta.6 shipped on 2026-11-28 with direct IPv6 paths, router port mapping, and Fedora 44 packages; streaming CBOR (#47) then landed on main for the next release, keeping 100,000-entry manifest memory under 200 MiB.
---

On 28 November 2026, we shipped **Linux 0.3.0-beta.7** alongside **CLI 0.2.0-beta.6** (`#392`, `#403`, `#406`), and on 2 December 2026 we merged a zero-DOM streaming CBOR parser in `totaldrop-proto` (`#47`, released in `android-0.4.0-beta.1` on 14 December 2026) so large folder transfers stay fast and memory-bounded across every platform.

## Highlights in Linux 0.3.0-beta.7

- **More direct connections:** Transfers now try direct IPv6 paths when both devices support IPv6—without exposing addresses derived from your network card's hardware address (`#403`). On Linux, TotalDrop also requests temporary two-minute port mappings via PCP, NAT-PMP, or UPnP, renews them while a transfer runs, cleans up stale leftover UPnP rules (`#462`), and closes them on finish or exit (never in privacy mode, `#406`).
- **Stay awake and recover faster:** Linux asks the system not to suspend on idle while a transfer is active (`systemd-logind` in native packages and the desktop portal in Flatpak, `#340`), notifies peers promptly on stop/window close, and resumes immediately when a direct path recovers after relay fallback.
- **Unified distribution packages:** Native `.pkg.tar.zst` (Arch, x86-64), `.deb` (Debian/Ubuntu, x86-64 and ARM64), `.rpm` (updated for Fedora 44, x86-64 and ARM64, `#392`), and `.flatpak` (x86-64 and ARM64) bundles ship together on [download.totaldrop.app](https://download.totaldrop.app/) and [GitHub Releases](https://github.com/totaldrop-app/totaldrop/releases) with SHA-256 checksums and signed `.sigstore.json` build provenance.
- **Accessibility and desktop polish:** Screen readers such as Orca announce every transfer stage (`#273`), Flatpak CLI saves received files to `~/Downloads/TotalDrop` (`#350`), and receiving checks free disk space before accepting.

## Streaming CBOR without DOM allocation spikes

Merged onto `main` after the `0.3.0-beta.7` release (recorded in [CHANGELOG.md](https://github.com/totaldrop-app/totaldrop/blob/main/CHANGELOG.md) under `android-0.4.0-beta.1`, 2026-12-14), `#47` replaces `ciborium::Value` DOM allocations in `crates/totaldrop-proto/src/wire.rs` with a deterministic RFC 8949 encoder and zero-DOM streaming cursor in [crates/totaldrop-proto/src/cbor.rs](https://github.com/totaldrop-app/totaldrop/blob/main/crates/totaldrop-proto/src/cbor.rs):

- **Zero new dependencies** and **`unsafe_code = "forbid"`** preserved across the entire crate.
- **100% byte-for-byte v0 compatibility**, backed by differential tests and malformed-input regression tests.
- **Strict bounds without an intermediate DOM:** Enforces UTF-8 validation, recursion depth (`RECURSION_LIMIT = 16`), map-key limits (`MAX_MAP_KEYS = 64`), duplicate-key rejection, remaining-byte length bounds, and trailing-byte rejection while keeping v0 indefinite-length wire compatibility.

In [crates/totaldrop-proto/tests/manifest_memory.rs](https://github.com/totaldrop-app/totaldrop/blob/main/crates/totaldrop-proto/tests/manifest_memory.rs), decoding a near-16 MiB manifest with **100,000 entries** (`MAX_ENTRIES`) now enforces Linux `VmHWM` peak RSS strictly under **200 MiB**—eliminating the previous **~1 GiB** DOM allocation spike.

## Verify and read more

- **Download packages:** Get signed Linux `0.3.0-beta.7` builds on [download.totaldrop.app](https://download.totaldrop.app/) or inspect release provenance on [GitHub Releases](https://github.com/totaldrop-app/totaldrop/releases).
- **Streaming CBOR source:** Inspect [crates/totaldrop-proto/src/cbor.rs](https://github.com/totaldrop-app/totaldrop/blob/main/crates/totaldrop-proto/src/cbor.rs) and the 100,000-entry memory test in [crates/totaldrop-proto/tests/manifest_memory.rs](https://github.com/totaldrop-app/totaldrop/blob/main/crates/totaldrop-proto/tests/manifest_memory.rs).
- **Test `#47` on `main`:** Build `main` from the [TotalDrop repository](https://github.com/totaldrop-app/totaldrop) with Cargo (or read the `android-0.4.0-beta.1` entry in [CHANGELOG.md](https://github.com/totaldrop-app/totaldrop/blob/main/CHANGELOG.md)).
