# Architecture map (code level)

This document is the code-level counterpart to [mimari.md](mimari.md).
`mimari.md` explains the parts and a transfer conceptually; this document
traces the same structure by asking **which file, which function**. The
reasons behind decisions live in [kararlar/](kararlar/README.md), the
protocol itself in [protocol-v0.1-notes.md](protocol-v0.1-notes.md), and
trust boundaries in [tehdit-modeli.md](tehdit-modeli.md); they are not
repeated here.

- Status: code-level traces verified through `main` `e767b5b` (14 November
  2026); baseline boundaries, inventories, error policy, and non-goals
  refreshed against `main` `1f20477` (14 December 2026). The first version
  was written against `18ba4df`; updated on 11 November for UPnP, audit
  fixes (#424–#427), and relay Worker unit tests; on 12 November for moved
  lines only; on 13 November for Workers rejecting `Origin` (#450); and on
  14 November for site and Android link checks (#445, #509). The coverage
  figures in 5.2 and the counts in section 6 are from `18ba4df`.
- Code is cited as `path:line`, with paths always from the repository
  root. CI catches broken references: `tools/check-doc-refs.mjs` compares
  the text of each cited line against the snapshot in
  `docs/ARCHITECTURE.refs.json`. If the code only moved, CI emits a
  warning (so unrelated PRs do not conflict on this map) and
  `node tools/check-doc-refs.mjs --fix` updates the numbers (`--strict`
  also fails on moved lines); if the line itself changed, CI fails so the
  claim is re-read against the code, corrected, and recorded with
  `--accept`.
- Places marked "**Not sure**" have not been verified against the code,
  have not been measured, or rely on an older measurement.
- Security findings are tracked in the
  [10 November audit](#appendix-relation-to-the-10-november-audit) issues
  (#424–#428); only those touching the architecture are noted here.

## Contents

0. [Current State vs. Target Architecture](#0-current-state-vs-target-architecture)
1. [Layers and dependency direction](#1-layers-and-dependency-direction)
2. [Flow traces](#2-flow-traces)
3. [Data model and state](#3-data-model-and-state)
4. [Configuration](#4-configuration)
5. [Tests, builds, and coverage](#5-tests-builds-and-coverage)
6. [History: hot spots](#6-history-hot-spots)
7. [Architectural observations](#7-architectural-observations)
8. [Security, privacy, identity, and cryptography boundaries](#8-security-privacy-identity-and-cryptography-boundaries)
9. [Error handling policy](#9-error-handling-policy)
10. [Non-Goals](#10-non-goals)

## 0. Current State vs. Target Architecture

Every architectural claim in this repository distinguishes between code
verified on `main` and planned architectural evolutions recorded in ADRs.

### Current State (Verified from Repository)

- **Monorepo Rust workspace (`Cargo.toml`):** 9 workspace crates across
  `crates/` (`totaldrop-crypto`, `totaldrop-proto`, `totaldrop-core`,
  `totaldrop-l10n`, `totaldrop-cli`), `server/` (`totaldrop-rendezvous`,
  `totaldrop-relay`), `app/rust` (`rust_lib_totaldrop`), and `linux/`
  (`totaldrop-linux`), pinned to Rust `1.99.1` (`rust-toolchain.toml`).
- **Verification suites:** standalone `fuzz/` workspace with 9 libFuzzer
  targets (`fuzz/Cargo.toml`) and `formal/` with Tamarin (`.spthy`) and
  TLA+ (`GhostRingTiming.tla`) models.
- **Servers (`server/`):** dual implementations of rendezvous and relay —
  self-hosted Rust crates and Cloudflare Workers + Durable Objects in
  TypeScript (`server/rendezvous-worker`, `server/relay-worker`), plus
  `server/mail-worker` for maintainer email forwarding (not part of the
  transfer protocol).
- **Client UIs and packaging:** CLI (`crates/totaldrop-cli`), Linux Qt 6 /
  QML desktop app (`linux/`, packaged under `packaging/` for Arch, Debian,
  RPM, Flatpak, AppImage, and Snap), and Android Flutter app (`app/` +
  `app/rust` via `flutter_rust_bridge`).
- **Localization and static site:** 35-language (4 RTL) catalogs under
  `l10n/` and static Cloudflare Pages site under `site/`.
- **Not present in this repository:** there are no `windows/`, `macos/`,
  `ios/`, `ipados/`, or `tvos/` client source directories, no `go.mod`,
  and no root `package.json`.

### Target Architecture (Proposed)

- **Modular multi-repository split (ADR 0025, Proposed):** migrating
  components from this monorepo into dedicated repositories pinned to
  immutable `core-vX.Y.Z` releases, attested `l10n` archives, and an
  attested `security-floor.json` gate (`docs/kararlar/0025-modular-repositories.md`).
- **Serverless Ghost Ring optional accounts (ADR 0013, Planned):**
  device-held identity rings with zero server account state
  (`docs/hesap.md`, `docs/ghost-ring-protocol-spec.md`, formally modeled
  in `formal/hayalet-halka-*.spthy` and `formal/GhostRingTiming.tla`).
  Key-derivation contexts `Purpose::LinkContent`, `Purpose::LinkManifest`,
  `Purpose::Inbox`, and `Purpose::Sync` are reserved in
  `crates/totaldrop-crypto/src/lib.rs:44-51`, but the account transfer
  flow is not yet wired into clients.
- **Additional native clients (Planned):** Windows WinUI 3 client
  (`docs/kararlar/0016-windows-microsoft-store.md`) and Apple-platform
  clients (`docs/kararlar/0009-ios-macos.md`, `docs/kararlar/0025-modular-repositories.md`),
  developed in their dedicated repositories rather than this tree.
- **Single cryptography dependency stack (Open, #428):** replacing the
  older `chacha20poly1305` and `curve25519-dalek` versions pulled in by
  `snow 0.10` (see section 7.5).

## 1. Layers and dependency direction

Arrows mean "uses" (Cargo dependency) and always point downward; dotted
arrows are dependencies used only in tests. Who talks to whom over the
network is shown in the next diagram.

```mermaid
%% layers
flowchart TB
  subgraph UI["Apps (GPL-3.0; interface, no cryptography)"]
    direction LR
    DART["Flutter interface<br/>app/lib (Dart)"]
    AND["rust_lib_totaldrop<br/>app/rust"]
    LNX["totaldrop-linux<br/>linux/ (Qt 6, QML, CXX-Qt)"]
    CLI["totaldrop-cli<br/>crates/totaldrop-cli"]
  end
  CORE["totaldrop-core (client engine, MIT OR Apache-2.0)<br/>rendezvous, pairing, transport, path,<br/>relay, portmap, secure, transfer"]
  subgraph BASE["Core libraries (MIT OR Apache-2.0)"]
    direction LR
    L10N["totaldrop-l10n<br/>35 languages"]
    CRYPTO["totaldrop-crypto<br/>CPace, ML-KEM, STREAM"]
    PROTO["totaldrop-proto<br/>code, limits, path safety,<br/>CBOR wire format"]
  end
  subgraph SRV["Rust servers (AGPL-3.0)"]
    direction LR
    RZR["totaldrop-rendezvous"]
    RLR["totaldrop-relay"]
  end

  DART -- "flutter_rust_bridge" --> AND
  AND --> CORE
  LNX --> CORE
  CLI --> CORE
  AND --> L10N
  LNX --> L10N
  CLI --> L10N
  AND --> PROTO
  LNX --> PROTO
  CLI --> PROTO
  CORE --> CRYPTO
  CORE --> PROTO
  RZR --> PROTO
  RLR --> PROTO
  CLI -. "test" .-> RZR
  CLI -. "test" .-> RLR
  L10N -. "test" .-> PROTO
```

At run time (network):

```mermaid
flowchart LR
  A["Sender<br/>app + core"]
  B["Receiver<br/>app + core"]
  RZ["rendezvous-worker<br/>Directory + Mailbox<br/>(Durable Objects, SQLite)"]
  RL["relay-worker<br/>Pair (Durable Object)"]
  STUN["STUN: stun.cloudflare.com<br/>(not project-run) or own<br/>relay server's UDP discovery port"]
  GW["Each side's own router<br/>PCP / NAT-PMP / UPnP IGD"]
  A -- "wss /v0/allocate, /v0/mailbox/n<br/>(encrypted mailbox messages)" --> RZ
  B -- "wss /v0/mailbox/n" --> RZ
  A -. "UDP" .-> STUN
  B -. "UDP" .-> STUN
  A -. "UDP, port request" .-> GW
  B -. "UDP, port request" .-> GW
  A == "QUIC + Noise XXpsk3 + ML-KEM-768<br/>(direct)" ==> B
  A -- "wss /v0/relay/A-B<br/>(when no direct path)" --> RL
  B -- "wss /v0/relay/A-B" --> RL
```

Self-hosters run the Rust servers that speak the same protocol
(`server/totaldrop-rendezvous`, `server/totaldrop-relay`) instead of the
Workers.

Rules and their evidence:

| Rule | Evidence |
| --- | --- |
| `proto` and `crypto` depend on no internal crate | `crates/totaldrop-proto/Cargo.toml`, `crates/totaldrop-crypto/Cargo.toml` (no `totaldrop-*` under `[dependencies]`) |
| `l10n` depends on no internal crate; it uses `proto` only in its tests (every language's share text must round-trip its code, #148) | `crates/totaldrop-l10n/Cargo.toml:21-23` |
| `core` depends only on `crypto` and `proto`; it knows no interface strings | `crates/totaldrop-core/Cargo.toml:24-25` |
| Servers link only `proto`: cryptography and the client engine never enter a server | `server/totaldrop-rendezvous/Cargo.toml:20`, `server/totaldrop-relay/Cargo.toml:18` |
| Apps use `core`, `proto`, `l10n`; nothing depends on an app | `crates/totaldrop-cli/Cargo.toml:20-22`, `linux/Cargo.toml:22-24`, `app/rust/Cargo.toml:19-21` |
| The CLI uses both Rust servers only as dev-dependencies for end-to-end tests | `crates/totaldrop-cli/Cargo.toml:28-29` |
| `core` and the servers share no code dependency; only the wire protocol is shared (`proto`) | `tools/check-layers.mjs` `ALLOWED` table |

The code, this table, and the layer diagram above are kept equal in CI
(`.github/workflows/ci.yml`, `Crate layers` job): `tools/check-layers.mjs`
asks Cargo for the workspace (`cargo metadata --no-deps`; builds nothing)
and compares it against the allowlist (`ALLOWED`, `ALLOWED_DEV`); an
unlisted internal dependency, an allowed dependency no longer in the code,
or a new crate missing from the table turns the job red. The same script
parses the Mermaid block starting with `%% layers` in this document (solid
arrows for normal dependencies, dotted arrows for test dependencies) and
fails if the arrows do not match the table one for one. Because Cargo
reads the manifests, how a dependency is written (`[dependencies.x]` table,
dotted key, target-specific table, renaming) does not affect the result.
The check itself is tested by `tools/test-check-layers.mjs`: those forms
are tested in a temporary workspace, and removing an arrow, adding an
extra arrow, or drawing a dotted arrow as solid are all verified to fail.
It was also verified manually: temporarily adding
`[dependencies.totaldrop-core]` to `server/totaldrop-relay/Cargo.toml`
made the script print `totaldrop-relay -> totaldrop-core: not allowed` and
exit 1 (**passed**); the change was reverted.

Limits:

- The check covers only dependencies between Rust crates. Dart (`app/lib`)
  and TypeScript (`server/*-worker`) are separate build units; the Workers
  do not use Rust code and reimplement the wire format themselves
  (`server/rendezvous-worker/src/cbor.ts`,
  `server/relay-worker/src/pair-core.ts`). Parity between the two
  implementations is guarded by the shared end-to-end test suite
  ([section 5](#5-tests-builds-and-coverage)).
- `fuzz/` (MIT OR Apache-2.0) and `server/fuzz/` (AGPL-3.0-or-later) are
  outside the workspace (`Cargo.toml:4`) and are not checked by
  `tools/check-layers.mjs` (`Core` compile-checks both `fuzz/` and
  `server/fuzz/` with `--locked`); `fuzz/` uses `proto`, `crypto`, `core`,
  and `l10n` (`fuzz/Cargo.toml:13-16`), while `server/fuzz/` links only
  `totaldrop-rendezvous` under the server license.

Licences do not align strictly with the layers: the core libraries and
`totaldrop-core` are MIT OR Apache-2.0 (`crates/totaldrop-core/Cargo.toml:4`),
the servers are AGPL-3.0, and the apps (including the CLI) are GPL-3.0
(`REUSE.toml`, [LICENSING.md](../LICENSING.md)).

## 2. Flow traces

### 2.1 `totaldrop send file.txt`

Sending has two stages: preparation (generate the code, claim the mailbox)
and execution (pairing, connection, transfer). The apps make the same two
calls ([2.3](#23-the-same-flow-in-the-apps)).

```mermaid
sequenceDiagram
  autonumber
  participant CLI as cli main.rs
  participant LIB as core lib.rs
  participant RZ as rendezvous (Worker)
  participant PEER as Receiving device
  CLI->>LIB: PreparedSend::new
  LIB->>LIB: transfer::scan
  LIB->>RZ: rendezvous::allocate
  RZ-->>LIB: nameplate + token
  LIB->>RZ: Mailbox::claim
  Note over CLI: code printed on screen
  CLI->>LIB: run_with
  LIB->>LIB: bind_socket, own_hints (STUN + port mapping)
  LIB->>RZ: pairing::exchange: pake, confirm, hints
  RZ-->>PEER: mailbox messages (encrypted)
  LIB->>PEER: transport::sender_connection (QUIC, direct or relay)
  LIB->>PEER: secure::handshake_on (Noise XXpsk3 + ML-KEM-768)
  LIB->>PEER: transfer::send_files (manifest, 1 MiB chunks)
  PEER-->>LIB: accept / progress / done
  LIB-->>CLI: SendReport
```

There are no line numbers in the diagram; the checked references
(`tools/check-doc-refs.mjs`) are in the steps below.

Step by step:

1. `main` parses arguments, sets up the Tokio runtime, chooses the path
   (`crates/totaldrop-cli/src/main.rs:933`, `crates/totaldrop-cli/src/main.rs:979` → `crates/totaldrop-cli/src/main.rs:298` `paths()`),
   enters the `Send` branch (`crates/totaldrop-cli/src/main.rs:1001`), and
   calls `send()` (`crates/totaldrop-cli/src/main.rs:634`).
2. `PreparedSend::new` scans files on a separate thread
   (`crates/totaldrop-core/src/lib.rs:492`,
   `crates/totaldrop-core/src/transfer.rs:1015` `scan`). For sending text,
   `PreparedSend::text` (`crates/totaldrop-core/src/lib.rs:506`, `crates/totaldrop-core/src/transfer.rs:815` `text_entry`).
3. `ready` generates device keys, allocates a nameplate from rendezvous,
   generates the code on the device, and claims the mailbox
   (`crates/totaldrop-core/src/lib.rs:515-526`;
   `crates/totaldrop-core/src/rendezvous.rs:242` `allocate`, `crates/totaldrop-core/src/rendezvous.rs:279`
   `Mailbox::claim`; `crates/totaldrop-proto/src/lib.rs:231`
   `TransferCode`).
4. `run_with` (`crates/totaldrop-core/src/lib.rs:575`):
   - UDP socket (`crates/totaldrop-core/src/transport.rs:309`
     `bind_socket`) and single-use endpoint key (`crates/totaldrop-core/src/transport.rs:76`).
   - `own_hints` (`crates/totaldrop-core/src/lib.rs:103`): local
     addresses, STUN (`crates/totaldrop-core/src/relay.rs:161` `discover`),
     and in parallel a router port request: PCP and NAT-PMP race, and if
     both stay silent UPnP IGD is tried
     (`crates/totaldrop-core/src/portmap.rs:476` `start`). The wait is at
     most `MAPPING_GRACE` = 300 ms (`crates/totaldrop-core/src/lib.rs:97`);
     if the gateway answered over UPnP, it waits until the attempt finishes
     (`crates/totaldrop-core/src/portmap.rs:534` `Asking::wait`).
   - `pairing::exchange` (`crates/totaldrop-core/src/pairing.rs:178`):
     in the mailbox, `pake` (CPace, `crates/totaldrop-core/src/pairing.rs:212-215`),
     `confirm` (certificate, `crates/totaldrop-core/src/pairing.rs:224-234`),
     and `hints` (`crates/totaldrop-core/src/pairing.rs:240-244`; addresses
     are encrypted).
   - `transport::endpoint` (`crates/totaldrop-core/src/transport.rs:441`)
     and paths (`crates/totaldrop-core/src/lib.rs:295` `paths_to`): the
     relay connection (`crates/totaldrop-core/src/relay.rs:505` `spawn`)
     and all direct candidates are tried together; `sender_connection`
     (`crates/totaldrop-core/src/transport.rs:607`) → `connect_any`
     (`crates/totaldrop-core/src/transport.rs:713`). The reverse direction
     starts after 400 ms and the relay after 1200 ms
     (`crates/totaldrop-core/src/transport.rs:547`, `crates/totaldrop-core/src/transport.rs:551`).
   - If a direct path wins, the relay connection is parked and
     `path::Fallback` (`crates/totaldrop-core/src/path.rs:120`) watches
     the path, switching to the relay after 8 s of silence
     (`crates/totaldrop-core/src/path.rs:91` `FALLBACK_SILENCE`). The state
     is a named type: `Keep` (`crates/totaldrop-core/src/lib.rs:345`).
   - `secure::handshake_on` (`crates/totaldrop-core/src/secure.rs:135`):
     Noise XXpsk3 (`crates/totaldrop-core/src/secure.rs:16`), followed by
     ML-KEM-768 and four verification words
     (`crates/totaldrop-crypto/src/channel.rs:116` `session_keys`,
     `crates/totaldrop-crypto/src/channel.rs:131` `verification_indices`).
   - `transfer::send_files` (`crates/totaldrop-core/src/transfer.rs:1302`):
     manifest, 4 parallel streams
     (`crates/totaldrop-core/src/transfer.rs:755`), chunks encrypted with
     STREAM (`crates/totaldrop-crypto/src/lib.rs:164` `EntryCipher`).
5. Exit: `main` maps the result to an exit code
   (`crates/totaldrop-cli/src/main.rs:1056-1081`): 0 on success, 130 on
   cancellation, 1 on error, 2 on usage error (invalid code, privacy mode
   without a relay `crates/totaldrop-cli/src/main.rs:980-983`, clap's own
   errors), plus a sentence in the user's language and an English detail
   line (`crates/totaldrop-cli/src/main.rs:1095` `error_key`,
   `crates/totaldrop-cli/src/main.rs:1087` `detail_line`).

### 2.2 `totaldrop receive <code>`

1. `crates/totaldrop-cli/src/main.rs:1027` → `receive()` (`crates/totaldrop-cli/src/main.rs:703`) → `IncomingOffer::connect_with`
   (`crates/totaldrop-cli/src/main.rs:757` → `crates/totaldrop-core/src/lib.rs:785`).
2. `IncomingOffer::connect` (`crates/totaldrop-core/src/lib.rs:821`):
   parses the code (`TransferCode::parse`), claims the mailbox without a
   token (`crates/totaldrop-core/src/lib.rs:824`), and runs the same
   `own_hints` and `pairing::exchange` steps in the responder role.
3. The relay is used only if the relay proposed by the sender **matches
   the receiver's own setting** (`crates/totaldrop-core/src/lib.rs:239`
   `receiver_relay`; #68: so a sender cannot learn the receiver's address
   using their own server).
4. `transport::receiver_connection` (`crates/totaldrop-core/src/transport.rs:575`),
   `secure::handshake` (`crates/totaldrop-core/src/secure.rs:108`), `transfer::receive_offer`
   (`crates/totaldrop-core/src/transfer.rs:1680`): the manifest is
   validated and nothing is written to disk.
5. Once the user accepts, `accept_with` (`crates/totaldrop-cli/src/main.rs:840` → `crates/totaldrop-core/src/lib.rs:908`) →
   `transfer::accept` (`crates/totaldrop-core/src/transfer.rs:2278`).
   Write path: `check_beneath` (`crates/totaldrop-core/src/transfer.rs:1860`),
   `make_dir` which does not follow symlinks (`crates/totaldrop-core/src/transfer.rs:1877`),
   and `place_no_clobber` which refuses to overwrite (`crates/totaldrop-core/src/transfer.rs:1828`).
   For text, `accept_text` (`crates/totaldrop-core/src/transfer.rs:2134`);
   for declining, `decline` (`crates/totaldrop-core/src/transfer.rs:1750`).

### 2.3 The same flow in the apps

| Entry point | Sending | Receiving |
| --- | --- | --- |
| CLI | `crates/totaldrop-cli/src/main.rs:652`, `crates/totaldrop-cli/src/main.rs:679` | `crates/totaldrop-cli/src/main.rs:757`, `crates/totaldrop-cli/src/main.rs:840` |
| Linux (QML → CXX-Qt) | `linux/src/bridge/transfer.rs:720` `start_send` → `linux/src/bridge/transfer.rs:743`, `linux/src/bridge/transfer.rs:779` | `linux/src/bridge/transfer.rs:797` `receive` → `linux/src/bridge/transfer.rs:814`, `linux/src/bridge/transfer.rs:890` |
| Android (Dart → flutter_rust_bridge) | `app/rust/src/api/transfer.rs:395` `prepare_send` → `app/rust/src/api/transfer.rs:414`; `app/rust/src/api/transfer.rs:468` `run_send` → `app/rust/src/api/transfer.rs:481` | `app/rust/src/api/transfer.rs:561` `connect_receive` |

The apps translate events (`Event`, `crates/totaldrop-core/src/lib.rs:52`)
into their own UI state: Qt properties on Linux
(`linux/src/bridge/transfer.rs:54-65`), and a `StreamSink` on Android
(`app/rust/src/api/transfer.rs:468`).

### 2.4 A server request: `wss://rendezvous.totaldrop.app/v0/mailbox/<n>`

1. Worker entry: `server/rendezvous-worker/src/index.ts:167` `fetch`.
   Only WebSocket upgrades are accepted
   (`server/rendezvous-worker/src/index.ts:174`, otherwise 426).
   Immediately after, any upgrade carrying an `Origin` header is rejected
   with 403 (`server/rendezvous-worker/src/index.ts:178`, #450): a web
   page's WebSocket always sends that header while the apps and CLI never
   do, so a web page cannot exhaust its visitors' per-client limit. The
   client key is derived from `CF-Connecting-IP` solely for rate limiting
   (`server/rendezvous-worker/src/index.ts:181`).
2. Routing: `/v0/allocate` → `allocate()` (`server/rendezvous-worker/src/index.ts:182`, `server/rendezvous-worker/src/index.ts:88`);
   `/v0/mailbox/<n>` → `mailbox()` (`server/rendezvous-worker/src/index.ts:183`, `server/rendezvous-worker/src/index.ts:134`);
   everything else returns 404 (`server/rendezvous-worker/src/index.ts:189`).
3. `mailbox()` queries the single directory object:
   `DIRECTORY.getByName("directory").lookup` (`server/rendezvous-worker/src/index.ts:137`,
   `server/rendezvous-worker/src/directory.ts:244`). None of the client's
   headers are forwarded; only the `x-td-*` headers constructed by the
   Worker (`server/rendezvous-worker/src/index.ts:146-151`).
4. Mailbox object: `MAILBOX.getByName(record.mailbox).fetch`
   (`server/rendezvous-worker/src/index.ts:159`) → `Mailbox.fetch`
   (`server/rendezvous-worker/src/mailbox.ts:208`) → messages in
   `webSocketMessage` (`server/rendezvous-worker/src/mailbox.ts:303`),
   closing and expiry in `webSocketClose` (`server/rendezvous-worker/src/mailbox.ts:506`)
   and `alarm` (`server/rendezvous-worker/src/mailbox.ts:516`). Retries
   for occasional platform "internal error" responses live in `withRetry`
   (`server/rendezvous-worker/src/retry.ts`, #119).
5. The relay Worker follows the same pattern:
   `server/relay-worker/src/index.ts:31`. Upgrades with an `Origin` header
   get 403 here too (`server/relay-worker/src/index.ts:38-40`), before the
   `PREFIX` path check (`server/relay-worker/src/index.ts:41`). Then
   → `PAIR.getByName(name).fetch` (`server/relay-worker/src/index.ts:47`)
   → `Pair.fetch` (`server/relay-worker/src/pair.ts:34`),
   `webSocketMessage` (`server/relay-worker/src/pair.ts:46`),
   `alarm` (`server/relay-worker/src/pair.ts:58`); the state machine lives in
   `PairCore` (`server/relay-worker/src/pair-core.ts:177`).

The Rust servers are the second implementation of the same protocol:
`server/totaldrop-rendezvous/src/lib.rs:540` `serve`,
`server/totaldrop-relay/src/lib.rs:390` `serve`.

## 3. Data model and state

### 3.1 Main data structures

| Structure | Location | What it holds |
| --- | --- | --- |
| `TransferCode` | `crates/totaldrop-proto/src/lib.rs:231` | Nameplate + words; parsing and canonical form |
| `limits` | `crates/totaldrop-proto/src/lib.rs:17-50` | 100,000 entries, 16 MiB manifest, depth 64, 1 MiB chunk, 10 s rendezvous I/O timeout |
| `SafePath` | `crates/totaldrop-proto/src/lib.rs:114`, `crates/totaldrop-proto/src/lib.rs:149` `validate_path` | Validated relative path |
| `ClientMessage` / `ServerMessage` | `crates/totaldrop-proto/src/wire.rs:86`, `crates/totaldrop-proto/src/wire.rs:200` | Rendezvous wire messages (CBOR) |
| `Certificate`, `Hints` | `crates/totaldrop-proto/src/wire.rs:344`, `crates/totaldrop-proto/src/wire.rs:536` | Device certificate; addresses, endpoint key, relay URL |
| `Manifest`, `Entry`, `Control`, `DataHeader` | `crates/totaldrop-proto/src/wire.rs:789`, `crates/totaldrop-proto/src/wire.rs:658`, `crates/totaldrop-proto/src/wire.rs:916`, `crates/totaldrop-proto/src/wire.rs:1230` | Offer, entries, control messages, data stream header |
| `Batch` | `crates/totaldrop-proto/src/relay.rs:157` | Relay frames (custom binary format) |
| `DeviceKeys` | `crates/totaldrop-crypto/src/identity.rs:66` | Ed25519 + ML-DSA-65 + X25519 + ML-KEM-768 keys regenerated for every transfer |
| `Cpace`, `MailboxCipher`, `Sealer`/`Opener`, `EntryCipher` | `crates/totaldrop-crypto/src/cpace.rs:144`, `crates/totaldrop-crypto/src/channel.rs:32`, `crates/totaldrop-crypto/src/channel.rs:166`/`crates/totaldrop-crypto/src/channel.rs:172`, `crates/totaldrop-crypto/src/lib.rs:164` | Key agreement and encryption states |
| `SendOptions`, `ReceiveOptions`, `PathOptions` | `crates/totaldrop-core/src/lib.rs:418`, `crates/totaldrop-core/src/lib.rs:742`, `crates/totaldrop-core/src/lib.rs:156` | Inputs to the client engine |
| `PreparedSend`, `IncomingOffer` | `crates/totaldrop-core/src/lib.rs:438`, `crates/totaldrop-core/src/lib.rs:761` | Two-stage objects of the public API |
| `Event` | `crates/totaldrop-core/src/lib.rs:52` | Events sent to the UI (`Waiting`, `Connected`, `Progress`, …) |

### 3.2 Database schemas

The project's only persistent databases are the SQLite stores of the
Cloudflare Durable Objects (`new_sqlite_classes` in `wrangler.jsonc`).
There is no database on the client.

**`Directory`** (rendezvous; single instance named `"directory"`):
`server/rendezvous-worker/src/directory.ts:59-100`

| Table | Columns | Purpose |
| --- | --- | --- |
| `active` | `n` PK, `mailbox`, `token`, `created`, `full` | Nameplates in use; index `(full, created)` |
| `resting` | `n` PK, `until`, `retired` | Cooldown for released nameplates: 10 min rest, or 24 h retirement when closed on a wrong code (`server/rendezvous-worker/src/directory.ts:19-22`); indexes `until`, `(retired, n)` |
| `scary` | `t` | Wrong-code closures (10 min window, `server/rendezvous-worker/src/directory.ts:26`); index `t` |
| `pool` | `n` PK | Nameplates available for reuse, lowest first |
| `state` | `id = 0`, `high`, `active` | Highest nameplate and active count (single row) |

**`Mailbox`** (rendezvous; one instance per code):
`server/rendezvous-worker/src/mailbox.ts:81-112`

| Table | Columns | Purpose |
| --- | --- | --- |
| `meta` | `id = 0`, `nameplate`, `mailbox`, `token`, `created`, `released`, `scared` | The mailbox itself |
| `sides` | `side` PK, `conn`, `posted`, `closed` | Connections of the two sides |
| `pending` | `id`, `from_side`, `phase`, `body` | **Encrypted** messages waiting until the peer arrives |
| `tombstone` | `id = 0`, `until`, `nameplate`, `mailbox`, `retire` | Blocks zombie re-init until `mailboxTtl` and retries failed scary retirements |

Lifetimes: unclaimed mailbox 15 min, mailbox at most 60 min
(`server/rendezvous-worker/src/directory.ts:16`,
`server/rendezvous-worker/src/directory.ts:18`). `pending` is deleted once
both sides close or on a wrong code
(`server/rendezvous-worker/src/mailbox.ts:438`).

**`Pair`** (relay; one instance per key pair): no custom SQL tables. Per-socket
state is kept as a WebSocket attachment (`Attachment`,
`server/relay-worker/src/pair-core.ts:59-83`: challenge, key, closing flag,
unanswered pings); across reconnections the pair's start time and per-key
sent byte totals live in `ctx.storage.kv` under `"totals"` (`PairTotals`,
`server/relay-worker/src/totals.ts:56`) alongside the alarm that wipes
storage once the 6-hour window ends
(`server/relay-worker/src/pair-core.ts:581`). Verification: `sql.exec` does
not appear in `pair.ts`, `pair-core.ts`, or `totals.ts` (checked with grep).

### 3.3 Where state lives

| Place | State | Lifetime |
| --- | --- | --- |
| Client engine | In memory for the transfer: keys (`zeroize`), connection, `Fallback`, port mapping | Dropped when the transfer ends; no persistent keys |
| Linux | `~/.config/totaldrop/settings.toml`: server and privacy mode (`linux/src/settings.rs:4`, `linux/src/settings.rs:17-22`); UI stage in `Stage`/`Role` types (`linux/src/bridge/stage.rs:18`, `linux/src/bridge/stage.rs:101`) | Settings persistent, stage in memory |
| Android | `SharedPreferencesWithCache`: `rendezvous_server`, `privacy_mode`, background-permission flags (`app/lib/data/settings_repository.dart:13-17`); stages `SendStage`, `ReceiveStage` (`app/lib/ui/send/send_view_model.dart:21`, `app/lib/ui/receive/receive_view_model.dart:27`) | Settings persistent, stage in memory |
| Rendezvous Worker | The SQLite tables above; rate-limit counters in memory (`server/rendezvous-worker/src/limit.ts:114` `RateLimiter`) | Mailbox at most 60 min; counters drop when the object sleeps |
| Relay Worker | WebSocket attachments + per-pair `"totals"` in DO KV + alarm | Pair window at most 6 hours, then `deleteAll()` |
| Rust servers | In memory only: `HashMap` (`server/totaldrop-rendezvous/src/lib.rs:349-352`, `server/totaldrop-relay/src/lib.rs:201-213`) | Pair totals swept after 6 hours; dropped on process restart |

## 4. Configuration

### 4.1 Environment variables

Variables read by the project's own code. Third-party build tools
(`app/rust_builder/cargokit`, Gradle, Cargo) and CI's own variables are
not counted.

| Variable | Read by | What it does |
| --- | --- | --- |
| `TOTALDROP_SERVER`, `TOTALDROP_RELAY`, `TOTALDROP_STUN` | CLI (`crates/totaldrop-cli/src/main.rs:34`, `crates/totaldrop-cli/src/main.rs:39`, `crates/totaldrop-cli/src/main.rs:43`) | Environment equivalents of `--server`, `--relay`, `--stun` |
| `TOTALDROP_TEST_GATEWAY` | CLI (`crates/totaldrop-cli/src/main.rs:285`) | In debug builds only (`cfg(debug_assertions)`), disables router port mapping (`""`) or points subprocess tests at a loopback (`127.0.0.1`) fake router |
| `TOTALDROP_THEME` | Linux (`linux/src/theme/host.rs:79-81`) | Overrides the detected theme |
| `XDG_CURRENT_DESKTOP`, `QT_QPA_PLATFORMTHEME`, `HYPRLAND_INSTANCE_SIGNATURE`, `NIRI_SOCKET`, `XDG_DATA_DIRS`, `HOST_XDG_CONFIG_HOME`, `HOST_XDG_DATA_HOME`, `SNAP`, `SNAP_REAL_HOME` | Linux theme detection (`linux/src/theme/host.rs:70-92`) | Desktop integration (snapshotted once at startup); `HOST_*` locates the host's theme from inside Flatpak and `SNAP` / `SNAP_REAL_HOME` locate the host's theme and Downloads folder from inside Snap |
| `XDG_ACTIVATION_TOKEN`, `DESKTOP_STARTUP_ID` | Linux single window (`linux/src/instance.rs:840`, `linux/src/instance.rs:844`) | Brings the existing window to the front on a second launch |
| `LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LC_NUMERIC`, `LANG` | `totaldrop-l10n` (`crates/totaldrop-l10n/src/locale.rs:91-109`) | Interface language and number formatting (gettext order) |
| `TOTALDROP_TEST_SERVER`, `TOTALDROP_TEST_SERVER_LIMITED`, `TOTALDROP_TEST_RELAY`, `TOTALDROP_TEST_RELAY_LIMITED` | End-to-end tests (`crates/totaldrop-cli/tests/end_to_end.rs:28`, `crates/totaldrop-cli/tests/end_to_end.rs:49`, `crates/totaldrop-cli/tests/end_to_end.rs:80`, `crates/totaldrop-cli/tests/end_to_end.rs:95`) | Runs tests against Workers (`wrangler dev`) instead of the Rust servers (`.github/workflows/server.yml:118-121`) |
| `SESSION_BYTES`, `SESSION_TIME_MS` | Relay Worker vars (`server/relay-worker/src/pair-core.ts:214-230`) | Per-key byte limit and per-pair time limit; unset in production, CI passes low values to local `wrangler dev --var` (`.github/workflows/server.yml:104`) |
| `TOTALDROP_REQUIRE_IPV6` | Core tests (`crates/totaldrop-core/src/transport.rs:1137`) | Fails the test instead of skipping on machines without IPv6 |
| `CI` | Linux tests (`linux/src/instance.rs:956`, `linux/src/sleep.rs:203`) | Adjusts checks that require a desktop session in CI |
| `TOTALDROP_UNSIGNED_RELEASE`, `ANDROID_UPLOAD_STORE_FILE`, `ANDROID_UPLOAD_PASSWORD`, `ANDROID_UPLOAD_ALIAS`, `TOTALDROP_REQUIRE_RELEASE_KEY` | Android build (`app/android/app/build.gradle.kts:18-63`) | CI sets `TOTALDROP_UNSIGNED_RELEASE=1` in a secret-free `build` job and signs the unsigned AAB artifact afterwards in an isolated `sign` job with no checkout or build steps (`.github/workflows/android-release.yml:106-153`); local release builds can supply `ANDROID_UPLOAD_STORE_FILE` (with `TOTALDROP_REQUIRE_RELEASE_KEY` failing if unsigned unless `TOTALDROP_UNSIGNED_RELEASE=1` is set, which takes precedence) |
| `CLOUDFLARE_API_TOKEN` | Deploy step only (`.github/workflows/deploy.yml:155`) | Guarded by the `cloudflare` environment approval |
| `RATE_BURST`, `RATE_INTERVAL_MS` | Rendezvous Worker vars (`server/rendezvous-worker/src/directory.ts:50`) | Per-client rate limit; unset in production, defaults live in `limit.ts`; CI passes low values via `--var` (`.github/workflows/server.yml:93`, `.github/workflows/server.yml:97`) |
| `WAYLAND_DISPLAY`, `DISPLAY`, `QT_WAYLAND_DECORATION`, `QT_QPA_PLATFORMTHEME`, `QT_QUICK_CONTROLS_STYLE`, `QT_PLUGIN_PATH`, `QML_IMPORT_PATH`, `QML2_IMPORT_PATH` | Linux startup (`linux/src/main.rs:121-167`, `linux/src/main.rs:186`) | Discovers QML/Qt plugins; on GNOME Wayland with `libqadwaitadecorations.so` **sets** `QT_WAYLAND_DECORATION=adwaita` if unset; preserves native platform themes on KDE/LXQt/Deepin/UKUI and otherwise **sets** `QT_QPA_PLATFORMTHEME` (`xdgdesktopportal` on COSMIC or without `libqgtk3.so`, else `gtk3`) if unset; sets the controls style if unset |
| `XDG_RUNTIME_DIR` | Linux Hyprland detection (`linux/src/theme/host.rs:77`) | Locates the Hyprland socket (native installs only; unused in Flatpak) |
| `TOTALDROP_VERSION` | Dart compile-time define (`app/lib/main.dart:31-32`) | Version shown in Settings |
| `TOTALDROP_TRUSTED_PROXIES` | Rust rendezvous server (`server/totaldrop-rendezvous/src/main.rs:25`) | Comma-separated reverse-proxy peer IPs trusted for `X-Forwarded-For` rate limiting (off by default; merged with `--trusted-proxy`; `X-Real-IP` and RFC 7239 `Forwarded` ignored) |
| `GITHUB_TOKEN` | Site tool (`site/tools/team.mjs:241`) | Higher API rate limit for `--fetch`; never printed |

### 4.2 Settings and configuration files

| File | What it configures |
| --- | --- |
| `Cargo.toml` (root) | Workspace, shared lints (`unsafe_code = "forbid"`, `unwrap_used`, etc.), release profile |
| `rust-toolchain.toml` | Pinned Rust version |
| `deny.toml`, `osv-scanner.toml` | Dependency licence and advisory checks |
| `server/rendezvous-worker/wrangler.jsonc`, `server/relay-worker/wrangler.jsonc` | Worker names, custom domains, Durable Object bindings, SQLite migrations, `"observability": { "enabled": false }` (no logs). No `vars`; rate-limit variables use their defaults (4.1) |
| `server/mail-worker/wrangler.jsonc` | Email Routing Worker (`workers_dev: false`, no HTTP address); intentionally enables `"observability": { "enabled": true, "logs": { "enabled": true, "invocation_logs": false } }` (`server/mail-worker/wrangler.jsonc:6-9`) so only failed-destination counts are logged while invocation logs (sender, recipient, timing) stay off |
| `site/wrangler.toml` | Pages output directory |
| `app/pubspec.yaml`, `app/l10n.yaml`, `app/flutter_rust_bridge.yaml` | Flutter dependencies, translation codegen, bridge codegen |
| `packaging/` | Linux package recipes (deb, rpm, Arch, Flatpak, AppImage, Snap) |
| `REUSE.toml` | Per-file licensing |
| `~/.config/totaldrop/settings.toml` (user) | Linux app settings |

The Rust servers take configuration from command-line arguments and, for
reverse-proxy trust on the rendezvous server, one opt-in environment variable.
The rendezvous server takes an optional positional listen address (default
`127.0.0.1:4000`, `server/totaldrop-rendezvous/src/main.rs:24`) and
repeatable `--trusted-proxy <IP>` flags (merged with
`TOTALDROP_TRUSTED_PROXIES`, disabled by default). When the direct TCP peer
matches `trusted_proxies`, rate limiting extracts the rightmost untrusted
`X-Forwarded-For` address (`X-Real-IP` and RFC 7239 `Forwarded` are
intentionally ignored, failing closed to the TCP peer when `X-Forwarded-For`
is absent or malformed); trusting loopback (`127.0.0.1`/`::1`) under host
networking lets any local process on the same host pick its rate-limit bucket
and is suitable only for dedicated single-tenant hosts (and the reverse proxy
must overwrite client-supplied `X-Forwarded-For` or append the real client IP
on the right). By contrast, the Cloudflare rendezvous Worker reads the
platform-injected `CF-Connecting-IP` header
(`server/rendezvous-worker/src/index.ts:171`), which external clients cannot
forge. `--trusted-proxy` / `TOTALDROP_TRUSTED_PROXIES` applies only to
`totaldrop-rendezvous`: `totaldrop-relay` does not rate-limit by peer IP
(it enforces per-pair byte and lifetime limits, so per-IP connection limits
belong at the reverse proxy). The relay server takes two positional arguments:
the WebSocket address and the UDP discovery address (both default to
`127.0.0.1:4100`, one TCP and one UDP; `server/totaldrop-relay/src/main.rs:20-24`).
Timeouts and limits come from the in-code defaults of `Config`
(`Config::default()`, `server/totaldrop-rendezvous/src/main.rs:206-210`; structs at
`server/totaldrop-rendezvous/src/lib.rs:58`,
`server/totaldrop-relay/src/lib.rs:53`); no config file is read.

### 4.3 Feature flags

There are **no** compile-time feature flags: no `Cargo.toml` defines a
`[features]` table, and Android has no product flavors (checked with
grep). The only compile-time define in Dart is `TOTALDROP_VERSION`
(`app/lib/main.dart:31-32`); it is only the version shown in Settings and
does not change behaviour. Options that change behaviour are all at run
time:

- **Privacy mode** (`PathOptions.relay_only`, `crates/totaldrop-core/src/lib.rs:166`):
  no addresses are advertised, and no direct connection or port mapping is
  attempted.
- **Port-mapping gateway** `portmap::Gateway` (`crates/totaldrop-core/src/portmap.rs:72`):
  `Auto` (default route's gateway, Linux only today), `Off`, or
  `At(address)` (tests; Android later) (`crates/totaldrop-core/src/portmap.rs:72-81`).
- **Code strength** `--strong` (3 words instead of 2, `crates/totaldrop-cli/src/main.rs:645`).

## 5. Tests, builds, and coverage

### 5.1 How to run

CI is the binding check; the local mirror is `.pre-commit-config-extra.yaml`
([gelistirme.md](gelistirme.md#local-checks)).

| Area | Command | CI job |
| --- | --- | --- |
| Rust (excluding Linux and bridge) | `cargo fmt --check -p` (7 crates, on Linux only); `cargo clippy --workspace --exclude totaldrop-linux --exclude rust_lib_totaldrop --all-targets -- -D warnings`; `cargo test` with the same exclusions | `.github/workflows/core.yml:39-50` |
| Rust coverage | `cargo llvm-cov --fail-under-lines 90 -p …` (7 crates) | `.github/workflows/core.yml:84` |
| Linux | `cargo test -p totaldrop-linux`; QML: `linux/tests/qml/run.sh` (qmltestrunner) | `.github/workflows/linux.yml:40-45` |
| Android | `flutter analyze`, `flutter test` (`app/test/`, 30 files) | `.github/workflows/android.yml:38`, `.github/workflows/android.yml:48` |
| Workers | `npm run check` (`tsc`), `npm run --if-present test` | `.github/workflows/server.yml:40-42` |
| Both server implementations, same tests | `cargo test -p totaldrop-cli --test end_to_end` first against the Rust servers, then against the Workers under `wrangler dev` | `.github/workflows/server.yml:55-130` |
| Fuzz | `cargo fuzz run <target>` (10 targets: `code`, `crypto_inputs`, `hybrid_certificate`, `message`, `path`, `portmap`, `relay`, `relay_directory`, `web_url`, `wire`) | `.github/workflows/fuzz.yml` (scheduled) |
| Formal model | Tamarin (`formal/check.sh`) and TLA+ (`tlc2.TLC` on `formal/GhostRingTiming.tla`; see `formal/README.md:41-47`, #251) | `.github/workflows/formal.yml` |
| Site | `site/tools/*.mjs` checks and page generation (`build.mjs`) | `.github/workflows/site.yml:27-78` |
| Layers | `node --test tools/test-check-layers.mjs && node tools/check-layers.mjs` | `.github/workflows/ci.yml` `Crate layers` |

### 5.2 Where coverage is weak

For Rust, CI holds line coverage at 90% or higher
(`.github/workflows/core.yml:84`, `cargo llvm-cov --summary-only`). The
numbers below come from the 10 November 2026 14:23 UTC run of that job
([run 42832925629](https://github.com/totaldrop-app/totaldrop/actions/runs/42832925629/job/129887743611),
per-file summary of the "Coverage" job). Overall line coverage was
**93.3%** (813 of 12,152 lines uncovered). Current numbers appear in the
same job on every run; only the relatively weaker spots are listed here.

| Location | Line coverage | Notes |
| --- | --- | --- |
| `server/totaldrop-*/src/main.rs` | 0% | Argument parsing only; the libraries are at 93.6% and 93.7% |
| `crates/totaldrop-core/src/rendezvous.rs` | 83.3% | Lowest-coverage library file; WebSocket error and close paths |
| `crates/totaldrop-cli/src/main.rs` | 86.8% | Interactive prompts and error paths are tested out-of-process (`crates/totaldrop-cli/tests/program.rs`, `crates/totaldrop-cli/tests/end_to_end.rs`); llvm-cov measures those processes too |
| `crates/totaldrop-core/src/error.rs` | 88.1% | |
| `crates/totaldrop-core/src/transfer.rs` | 90.8% | Largest file (1,494 measured lines; 137 uncovered lines in that run) |
| `crates/totaldrop-core/src/pairing.rs` | 91.5% | |

Not measured at all (no coverage in CI):

- **Workers**: TypeScript coverage is not measured. Tests run at
  `.github/workflows/server.yml:42`: the rendezvous Worker has 4 files
  under `server/rendezvous-worker/test/`, and the relay Worker has three
  files under `server/relay-worker/test/`
  (`server/relay-worker/test/count.test.ts`,
  `server/relay-worker/test/totals.test.ts`,
  `server/relay-worker/test/pair.test.ts`; #426 and #190). The Durable
  Object wrapper is also covered by the shared end-to-end tests.
- **`linux/` and `app/rust`**: `cargo test` runs, but neither is included
  in llvm-cov (`.github/workflows/core.yml:20` `EXCLUDE`).
- **Dart**: `flutter test` does not produce a coverage report.
- **QML**: seven component tests (`linux/tests/qml/tst_actioncard.qml`,
  `tst_announce.qml`, `tst_mark.qml`, `tst_resultpanel.qml`, `tst_rtl.qml`,
  `tst_sendpage.qml`, `tst_settingspage.qml`).

## 6. History: hot spots

The repository started on 27 October 2026 and had 539 commits up to
`18ba4df`. Counts were extracted with `git log --name-only`.

Most frequently changed code files (commit count; `.rs`, `.ts`, `.dart`,
`.qml`, `.kt`, `.js`, `.mjs`, and workflow `.yml` files only; translations
and generated files excluded):

| File | Commits |
| --- | --- |
| `crates/totaldrop-cli/src/main.rs` | 32 |
| `crates/totaldrop-cli/tests/end_to_end.rs` | 29 |
| `crates/totaldrop-core/src/lib.rs` | 28 |
| `.github/workflows/ci.yml` | 27 |
| `crates/totaldrop-core/src/transport.rs` | 22 |
| `app/lib/main.dart` | 22 |
| `.github/workflows/site.yml` | 22 |
| `linux/qml/SendPage.qml` | 21 |
| `app/lib/ui/send/send_view_model.dart` | 21 |
| `.github/workflows/linux.yml` | 20 |

Hot non-code files: `site/public/download/index.html` (44),
`site/public/styles.css` (26), `packaging/rpm/totaldrop.spec` (24),
`packaging/linux/app.totaldrop.TotalDrop.metainfo.xml` (23); download
links and package metadata change on every release. Translation files
(`site/public/i18n/*.json`, 36–52) and `CHANGELOG.md` (97) were excluded.

The hottest documents are `docs/tehdit-modeli.md` (50) and
`docs/protocol-v0.1-notes.md` (42): the protocol and threat model evolve
alongside the code, as the process requires.

Note: churn is highest in the CLI and the core entry point `lib.rs`; the
CLI is also the lowest-coverage Rust file. That overlap makes changes to
the CLI the riskiest area for review and testing (interpretation, not a
measurement).

Major changes and refactorings:

| Commit | Date | What |
| --- | --- | --- |
| `b85d053` | 27 Oct | Initial skeleton: chunk encryption, codes, path safety, CLI, CI |
| `1431d0b` | 27 Oct | First end-to-end transfer by code |
| `5d59c9a` | 27 Oct | Rendezvous on Cloudflare Workers; allocation separated from mailboxes (`Directory` / `Mailbox`) |
| `9c4d434` | 28 Oct | Relay on Workers (`Pair`) |
| `f301191` | 28 Oct | Single source for interface strings (`totaldrop-l10n`), CLI localised |
| `7e0e06e` | 30 Oct | Changelog moved to `changelog.d/` fragments |
| `6736c4a` | 4 Nov | Errors in the user's language (`Error::cause()`, #212) |
| `54b4b08` | 4 Nov | Silent direct connection falls back to the relay (`path::Fallback`) |
| `dd6ae98`, `c237f25`, `6eaa1bf` | 7 Nov | Implicit states turned into named types (`Keep`; Linux `Stage`/`Role`), Sadık's review |
| `0e1827e` | 10 Nov | Dual-stack QUIC socket, IPv6 paths (#403) |
| `35f01c8` | 10 Nov | Port mapping with PCP / NAT-PMP (#406) |

## 7. Architectural observations

These are not findings, only structural points noticed while reading the
code. No recommendation is given for any of them, only the state of
affairs; if work is needed, an issue is opened.

1. **Single directory object.** All nameplate allocations and mailbox
   lookups pass through one Durable Object (`getByName("directory")`,
   `server/rendezvous-worker/src/index.ts:80`,
   `server/rendezvous-worker/src/index.ts:137`). By design this keeps
   numbering consistent (nameplates live in one place), but the request
   rate a single object can handle is the upper bound for rendezvous.
   **Not sure:** we have not measured Cloudflare's per-object limit under
   this workload.
2. **Wire format in two languages.** CBOR messages are implemented
   separately in Rust (`crates/totaldrop-proto/src/wire.rs`) and in
   TypeScript (`server/rendezvous-worker/src/cbor.ts`,
   `server/rendezvous-worker/src/messages.ts`). Compatibility is guarded
   by the shared end-to-end test suite; there is no fuzz target on the
   Worker side.
3. **Servers do not link client cryptography.** Server crates link only
   `proto`; the relay server checks the challenge signature itself with
   `ring` (`server/totaldrop-relay/src/lib.rs:471-472`), and the Worker
   with Web Crypto (`server/relay-worker/src/pair-core.ts:152-154`). That rule
   is not what guarantees "the server cannot decrypt contents": that
   guarantee comes from keys never leaving the two devices (CPace and
   Noise keys stay on the endpoints, [tehdit-modeli.md](tehdit-modeli.md)).
   The rule here is narrower: server code cannot depend on client
   cryptography or the client engine, so a code path touching session keys
   cannot enter a server by accident; `tools/check-layers.mjs` enforces
   this.
4. **Small public surface in core.** The apps talk only to `PreparedSend`
   and `IncomingOffer` (`crates/totaldrop-core/src/lib.rs:438`,
   `crates/totaldrop-core/src/lib.rs:761`), which is why all three apps
   follow the same flow ([2.3](#23-the-same-flow-in-the-apps)).
   `crates/totaldrop-core/src/lib.rs`, however, also carries path
   selection and relay decisions across roughly 1,050 lines, consistent
   with its being the most frequently modified core file.
5. **Two crypto stacks.** `snow 0.10` pulls in older versions of
   `chacha20poly1305` and `curve25519-dalek` (audit B3, #428), whereas the
   `crypto` crate uses the newer versions (`crates/totaldrop-crypto/Cargo.toml`).

## 8. Security, privacy, identity, and cryptography boundaries

### Current State (Verified from Repository)

- **Cryptography confinement:** All protocol cryptography lives strictly in
  `crates/totaldrop-crypto` (suite `TD0`: CPace, BLAKE3 key derivation via
  immutable context strings in `crates/totaldrop-crypto/src/lib.rs:29-52`,
  `ChaCha20Poly1305` STREAM chunks, hybrid `Ed25519 + ML-DSA-65` and
  `X25519 + ML-KEM-768` device keys) and `crates/totaldrop-core` (QUIC raw
  public keys, Noise `XXpsk3` + `ML-KEM-768`). UI layers (`app/lib/`,
  `linux/qml/`, `site/`) and bridge wrappers never implement cryptography.
- **Memory safety (`unsafe_code = "forbid"`):** Workspace lints forbid
  `unsafe` across core, proto, crypto, l10n, CLI, and both Rust servers
  (`Cargo.toml:13-22`). Only FFI boundary crates (`linux/` CXX-Qt bridge and
  `app/rust` `flutter_rust_bridge`) permit generated bridge `unsafe`, because
  `linux/Cargo.toml` and `app/rust/Cargo.toml` define their own `[lints]`
  tables instead of inheriting `lints.workspace = true`.
- **Ephemeral identity & routing:** `DeviceKeys`
  (`crates/totaldrop-crypto/src/identity.rs:66-71`) are generated fresh per
  transfer from the OS CSPRNG and zeroized on drop. No long-lived identity
  or account exists on servers. Direct and relay paths are tried in parallel
  unless privacy mode (`PathOptions.relay_only`) suppresses local/STUN
  candidates and port mapping. On receive, a sender-proposed relay is used
  only when it matches the receiver's configured relay (`receiver_relay`,
  #68).
- **Untrusted input & filesystem confinement:** All external wire inputs are
  parsed in `crates/totaldrop-proto` under strict size/count/depth bounds
  (`limits`, `SafePath`, streaming CBOR) with 9 libFuzzer targets in `fuzz/`.
  Receiver disk writes enforce `check_beneath`, symlink-safe `make_dir`, and
  `place_no_clobber` (never overwrite, never follow symlinks). Untrusted
  display strings (filenames, errors, peer labels) are sanitized against
  control and Bidi characters before UI/terminal output.
- **Server zero-knowledge & abuse controls:** Servers link only
  `totaldrop-proto` (never `totaldrop-crypto` or `totaldrop-core`), keep
  `"observability": { "enabled": false }` in the rendezvous and relay
  Cloudflare Worker configs (`server/rendezvous-worker/wrangler.jsonc`,
  `server/relay-worker/wrangler.jsonc`; `server/mail-worker` keeps
  `invocation_logs: false` and emits count-only failed-destination logs), and
  reject WebSocket upgrades carrying a browser `Origin` header with HTTP 403
  (#450). Transfer secrets never leave the two endpoints.

### Target Boundaries (Proposed)

- **Ghost Ring identity custody (ADR 0013):** When optional accounts are
  implemented, identity rings and recovery material remain strictly on user
  devices; servers store zero account records (`docs/hesap.md`,
  `docs/ghost-ring-protocol-spec.md`).
- **Cross-repository security floor (ADR 0025):** Downstream client
  repositories will verify signed `security-floor.json` constraints against
  pinned `core-vX.Y.Z` releases before shipping.

## 9. Error handling policy

- **Opaque cryptographic errors:** `totaldrop_crypto::Error`
  (`crates/totaldrop-crypto/src/lib.rs:82-90`) exposes only three variants
  (`Inauthentic`, `Malformed`, `Random`) with no oracle-leaking detail.
- **Secret-free core errors + localized causes:** `totaldrop_core::Error`
  (`crates/totaldrop-core/src/error.rs:10-47`) keeps English technical
  `Display` strings free of secrets for diagnostics, while mapping every
  user-actionable failure to a stable `Cause` enum
  (`crates/totaldrop-core/src/error.rs:81-105`) translated across all 35
  languages in `l10n/`.
- **Panic-free production paths:** Workspace lints warn on `unwrap_used`,
  `expect_used`, `panic`, `indexing_slicing`, and `arithmetic_side_effects`
  (`Cargo.toml:13-22`), and CI promotes warnings to errors
  (`RUSTFLAGS="-D warnings"`, clippy `-D warnings`).
- **Explicit UI state machines:** Android `ChangeNotifier` view models use
  declared `enum` stages and guard every async `await` with generation/reset
  counters invalidated in `dispose()`, enforced by
  `tools/check-state-machines.mjs`. Linux UI state uses explicit `Stage` and
  `Role` enums.
- **Test strictness:** Catch-all error matchers and unallowlisted fixed
  sleeps in tests are rejected by `tools/check-test-patterns.mjs`.

## 10. Non-Goals

The following are explicitly out of scope for this architecture:

- **No browser-based file transfer client:** `site/` is a static marketing,
  download, and QR-landing site; Cloudflare Workers reject WebSocket
  upgrades with an `Origin` header (403).
- **No server-side user accounts, login credentials, or cloud file storage:**
  rendezvous holds only short-lived encrypted mailbox messages (max 60 min),
  and relay forwards opaque QUIC datagrams (max 6 h window).
- **No transfer-service logs or analytics:** Cloudflare Worker
  observability is disabled for rendezvous and relay (while `mail-worker`
  emits only failed-destination counts with `invocation_logs: false`), and
  `site/` loads zero third-party scripts, fonts, trackers, or advertisements.
- **No client-side database or transfer history ledger:** clients persist
  only minimal user preferences (`settings.toml` on Linux,
  `SharedPreferencesWithCache` on Android); keys and transfer state live
  solely in memory for the active transfer.
- **No project-operated STUN infrastructure:** clients use
  `stun.cloudflare.com` by default or a self-hosted relay's UDP discovery
  port.
- **No locally built or developer-signed release artifacts:** all published
  binaries and packages are built reproducibly in CI from tagged commits
  (with Flathub building from the tagged source and `packaging/flatpak`
  recipe).

## Appendix: relation to the 10 November audit

Findings from the repository-wide security review (10 November 2026,
`18ba4df`) that touch the architecture, and where they appear in this
document:

| Issue | Status / location | In this document |
| --- | --- | --- |
| #424 | Fixed: ping has a timeout (`crates/totaldrop-core/src/relay.rs:708` `ping_within`) | 2.1 (relay fallback) |
| #425 | Fixed: the losing mapping in the race is also closed (`crates/totaldrop-core/src/portmap.rs:331`) | 2.1 (`own_hints`) |
| #426 | Fixed: counting in `server/relay-worker/src/count.ts:36` `noteGiven` | 3.2 (`Pair`), 5.2 |
| #427 | Fixed: folder is opened via URL (`linux/qml/ResultPanel.qml:184`) | — (interface) |
| #428 | Fixed: STUN error loop (`crates/totaldrop-core/src/relay.rs:287` `collect_stun_replies`), Rust rendezvous token (`server/totaldrop-rendezvous/src/lib.rs:158` `token_matches`); open: `snow` | 2.1, 2.4, 7.5 |
