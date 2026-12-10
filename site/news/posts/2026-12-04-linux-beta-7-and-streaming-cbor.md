---
slug: 2026-12-04-linux-beta-7-and-streaming-cbor
title: Linux 0.3.0-beta.7, zero-DOM streaming CBOR, and guided installs
date: 2026-12-04
category: release
i18nKey: linuxBeta7
issues: 47, 392, 788
summary: Linux 0.3.0-beta.7 and CLI 0.2.0-beta.6 ship with router port mapping and unified packages, streaming CBOR cuts peak manifest memory from ~1 GiB to 74 MiB, and download.totaldrop.app adds guided distro steps.
---

We published **Linux 0.3.0-beta.7** alongside **CLI 0.2.0-beta.6** (`#392`), replaced our wire CBOR decoder with a zero-DOM streaming parser (`#47`), and redesigned the Linux installation guide on [download.totaldrop.app](https://download.totaldrop.app/) (`#788`) so installing from a browser download works reliably on the first try.

## Highlights in Linux 0.3.0-beta.7 and CLI 0.2.0-beta.6

Commits `5fc73dd` and `7f197a7` bring together weeks of transport, packaging, and desktop fixes:

- **More direct connections:** Automatic router port mapping (UPnP / NAT-PMP / PCP) with stale-mapping cleanup and reliable port release on quit, reducing fallback to the blind relay.
- **One package per distribution:** Unified `.deb`, `.rpm`, `.pkg.tar.zst`, and `.flatpak` packages bundle the Qt 6 desktop app, `totaldrop` CLI, and file-manager actions (Dolphin, Files, Nemo) together.
- **Faster, cleaner cancellation:** Closing a window or stopping a transfer cancels cleanly and avoids lingering wait delays.
- **Hardened packaging:** Updated Fedora 44 RPM packaging, pinned Flatpak SDK builds (`org.kde.Platform//6.11`), and Arch `PKGBUILD` hardening.

## Cutting peak manifest memory from ~1 GiB to 74 MiB

In commit `0842b9c` (`#47`), we replaced `ciborium::Value` DOM allocations in `crates/totaldrop-proto/src/wire.rs` with a deterministic RFC 8949 encoder and zero-DOM streaming cursor in `crates/totaldrop-proto/src/cbor.rs`:

- **Zero new dependencies** and **`unsafe_code = "forbid"`** preserved across the entire crate.
- **100% byte-for-byte v0 compatibility**, verified by differential tests against `ciborium` plus exhaustive malformed-input unit tests.
- **Stack-allocated `MapIndex`:** Avoids per-entry heap maps while keeping strict UTF-8, recursion depth (`16`), duplicate-key, trailing-byte, and indefinite-length checks intact.

In the near-maximum manifest memory test (`crates/totaldrop-proto/tests/manifest_memory.rs`), decoding a **100,000-entry / 15,039 KiB** wire manifest now peaks at **74 MiB** Linux `VmHWM`—down from the previous **~1 GiB** DOM allocation spike.

## Fixing real-world Linux beta installation friction

Testing the beta on fresh Linux desktops exposed three common failure points in our old one-line install instructions:

1. Running `sudo apt install ./totaldrop_*.deb` from the home directory fails when the browser saved the file in `~/Downloads/`.
2. Installing a local `.flatpak` bundle without first adding Flathub (`--user`) fails because Flatpak cannot fetch the `org.kde.Platform//6.11` runtime.
3. Native `.deb` and `.rpm` packages require Qt 6.8+, which older stable releases (Ubuntu 24.04 LTS, Debian 12, Fedora 43 and older) do not carry in their default repositories—those systems should use the Flatpak bundle instead.

In `#788`, the [Download page](https://download.totaldrop.app/) now walks through distro tabs (Ubuntu/Debian, Fedora, Arch, Flatpak, CLI), exact `~/Downloads/<filename>` copy-ready commands hydrated directly from release assets, `x86-64` / `ARM64` selection, SHA-256 and Sigstore bundle verification steps, and a troubleshooting accordion for common package-manager errors.
