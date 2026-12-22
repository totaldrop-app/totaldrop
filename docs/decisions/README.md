# Decision records

Each architectural decision lives here as a short document covering context,
decision, rationale and consequences. When a decision changes, the old record
is kept in place; its status becomes "Superseded by" and links to the new
record. A record that has not yet been approved opens as "Proposed" and
becomes "Accepted" once Ozan approves it before merge.

| No | Decision | Status |
| --- | --- | --- |
| [0001](0001-monorepo.md) | Monorepo with separate folders, versions and CI per platform | Accepted |
| [0002](0002-protocol-v0.md) | Protocol v0: CPace, Noise XXpsk3 + ML-KEM-768, QUIC | Accepted |
| [0003](0003-cloudflare-infrastructure.md) | Site, rendezvous and relay hosted on Cloudflare | Accepted |
| [0004](0004-mullvad-style-account.md) | Account is a random number only | Superseded by [0013](0013-ghost-ring-account.md) |
| [0005](0005-donations.md) | Funded by donations only, via GitHub Sponsors | Accepted |
| [0006](0006-linux-qt.md) | Linux app uses Qt 6 and QML, matching the system theme | Accepted |
| [0007](0007-process.md) | Issues, pull requests, independent review and CI-built releases | Accepted |
| [0008](0008-languages-and-regions.md) | Every language and region: single-source ARB, ICU and CLDR | Accepted |
| [0009](0009-ios-macos.md) | iOS and macOS: free CI, Apple developer account only for publishing | Accepted |
| [0010](0010-android-background-transfer.md) | Android transfers continue in the background as a user-initiated job | Accepted |
| [0011](0011-android-material-3-expressive.md) | Android adopts Material 3 Expressive incrementally with the official package | Accepted |
| [0012](0012-name-and-mark.md) | Code is open, name and mark are reserved for TotalDrop's official builds | Accepted |
| [0013](0013-ghost-ring-account.md) | Accounts are not stored on the server: Ghost Ring | Accepted |
| [0014](0014-steam-deck.md) | TotalDrop for Steam Deck, Steam Machine and Steam Frame: part of the Linux build, Flathub and full keyboard/gamepad support | Accepted |
| [0015](0015-package-managers.md) | Package managers start from CI-built CLI binaries | Accepted |
| [0016](0016-windows-microsoft-store.md) | Windows app is written with WinUI 3 and distributed through the Microsoft Store | Accepted |
| [0017](0017-personal-donation-page.md) | Donations temporarily go through the project lead's GitHub Sponsors and Buy Me a Coffee pages until a dedicated TotalDrop entity exists | Accepted |
| [0018](0018-connection-roadmap.md) | Keep the connection layer in our own stack; increase direct paths with IPv6, port mapping and network-change handling | Accepted |
| [0019](0019-english-by-default.md) | The repository is written in English | Accepted |
| [0021](0021-site-language-addresses.md) | The site has an address for every page in every language, written by a build step | Accepted |
| [0022](0022-mineral-web-design-system.md) | Mineral surface and colour system for the website | Accepted |
| [0023](0023-android-qr-camera-scanner.md) | On-device QR code display and CameraX + zxing-cpp scanner on Android | Accepted |
| [0025](0025-modular-repositories.md) | Split the monorepo into modular repositories pinned to versioned `totaldrop-core` releases | Proposed |
| [0026](0026-automated-component-versioning.md) | Single-source component versioning and deterministic release automation | Proposed |
| [0030](0030-monochrome-beam-drop-mark.md) | Monochrome Ink Beam Drop mark and direct fluid-physics hero motion | Accepted |
| [0031](0031-architecture-baseline.md) | Architecture baseline and AI agent governance (`AGENTS.md`, `.agents/rules/`) | Proposed |

For a new decision, create `NNNN-short-name.md` with the next number and add it
to this table.
