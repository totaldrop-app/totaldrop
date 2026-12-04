<!-- SPDX-FileCopyrightText: 2026 The TotalDrop Contributors -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0027 — Transfer Size Policy and Hosted Service Limits

- **Status:** Proposed
- **Date:** 2026-12-04
- **Tracking issue:** `#751`
- **Related:** [ADR 0003](0003-cloudflare-altyapi.md), [ADR 0005](0005-bagis.md), [ADR 0018](0018-baglanti-yol-haritasi.md), `#36`, `#39`, `#190`, `#606`

## Context

TotalDrop carries transfers over four distinct paths with sharply different infrastructure costs and privacy trade-offs:

1. **Direct peer-to-peer (QUIC over LAN or WAN):** Bytes travel directly between the two devices. Zero payload bytes touch TotalDrop's servers (`$0` marginal infrastructure cost).
2. **Hosted Cloudflare Relay (`relay.totaldrop.app`):** Used only when NAT, firewalls, or privacy mode (`--relay-only` / "Hide my address") prevents a direct QUIC connection. Runs on Cloudflare Workers + Durable Objects under a volunteer, donation-funded budget ([ADR 0003](0003-cloudflare-altyapi.md), [ADR 0005](0005-bagis.md)).
3. **Opt-in size padding (`#39`):** Pads ciphertext chunk boundaries to hide exact file sizes from passive observers or the relay, multiplying wire bytes for folders with many small files.
4. **Opt-in offline link store (`store.totaldrop.app`, `#36`):** Temporarily stores an end-to-end encrypted container in Cloudflare R2 so a receiver can download later without both devices being online at once.

Previously, `relay.totaldrop.app` and the self-hosted `totaldrop-relay` defaulted to **`32 GiB` and `6 hours`** per connection. In early beta / pre-1.0, that ceiling is unnecessarily large for a donation-funded Cloudflare Workers Paid plan (`$5/month` base): a single `32 GiB` relay transfer consumes hundreds of thousands of WebSocket messages and hours of Durable Object duration, and flat `1 MiB` per-file size padding would amplify a `40,000 × 100 KiB` (`~4 GB`) folder into `~40 GiB` of relay traffic. Meanwhile, `#36` introduces persistent encrypted blob storage for the first time without a recorded architectural decision for capacity bounds, cost containment, privacy-policy wording, and abuse handling.

## Decision

We establish explicit, path-aware transfer size and hosted service limits for early-stage (beta / pre-1.0) operation, while keeping serverless direct transfers unlimited and self-hosted servers configurable:

| Transfer Path | Early-Stage Default Limit | Server Cost | Override / Growth Policy |
| --- | --- | --- | --- |
| **Direct P2P (QUIC LAN/WAN)** | **Unlimited** (bounded only by disk, connection, and protocol manifest caps: `100,000` entries / `16 MiB` manifest) | `$0` | Never artificially capped. |
| **Hosted Relay (`relay.totaldrop.app`)** | **`2 GiB` / `2 hours`** per transfer | Cloudflare Workers + DO | Configurable via `RELAY_SESSION_BYTES` and `RELAY_SESSION_MS` for self-hosted `relay-worker` / `totaldrop-relay`. Hosted growth path as donations scale: `2 GiB -> 4 GiB -> 8 GiB -> 32 GiB`. |
| **Size Padding (`#39`)** | **Opt-in CLI only** (`--pad` / `--full-privacy`); deterministic **power-of-two buckets** (`64 KiB` floor .. `1 MiB` ceiling) | Multiplies wire bytes (`1×`..`2×` for `>= 64 KiB` files) | Detached from app "Hide my address" (`relay_only`). Refused upfront if padded wire size exceeds hosted relay cap. |
| **Offline Link Store (`store.totaldrop.app`, `#36`)** | **`100 MiB`** per container, **`1 GiB`** global store cap, **`7 days`** max TTL | Cloudflare R2 + SQLite DO (`<= 10%` of R2 10 GB free tier, `$0` storage bill) | Enforced server-side before upload; requires Privacy Policy v9 transparency distinguishing live P2P/relay from opt-in stored offline links. |

### 1. Direct P2P Remains Unlimited

Direct peer-to-peer transfers cost TotalDrop `$0` in server bandwidth regardless of payload size. Imposing an arbitrary byte cap on direct transfers would penalize LAN and direct-WAN users for no operational benefit. Existing protocol safety limits (`MAX_ENTRIES = 100,000`, `MAX_MANIFEST_BYTES = 16 MiB`, `MAX_CHUNKS = 2^32`) remain unchanged.

### 2. Hosted Relay Early-Stage Cap (`2 GiB / 2 hours`) and Configurability

- Both `server/relay-worker` and `server/totaldrop-relay` change their default session limits from `32 GiB / 6 hours` to **`2 GiB / 2 hours`** (`2 * 1024 * 1024 * 1024` bytes, `7,200,000` ms).
- Both servers read optional positive-integer environment variables **`RELAY_SESSION_BYTES`** and **`RELAY_SESSION_MS`** so self-hosted operators can raise or lower limits without modifying or rebuilding code. Invalid, zero, negative, or non-integer values safely fall back to the defaults.
- In `totaldrop-core`, the client applies `HOSTED_RELAY_MAX_BYTES` (`2 GiB`) and `HOSTED_RELAY_MAX_SECS` (`2 hours`) to the default hosted relay (`wss://relay.totaldrop.app/v0/relay`), while allowing custom self-hosted `--relay` URLs to run up to their operator's configured cap.
- **Pre-flight hosted relay check:** Before allocating a code in `--relay-only` mode (or before dialing the hosted relay when no direct peer addresses are available), `totaldrop-core` checks `estimated_wire_bytes(entries) <= HOSTED_RELAY_MAX_BYTES`. If over the cap, it fails immediately with `Error::RelayLimitExceeded` so the user does not upload gigabytes only to fail mid-transfer. This check **never** blocks direct P2P or custom self-hosted relays.
- **Growth thresholds:** As recurring donations ([ADR 0005](0005-bagis.md)) cover higher Cloudflare Durable Object and WebSocket volume with comfortable headroom, the hosted `relay.totaldrop.app` cap can be raised step by step (`2 GiB -> 4 GiB -> 8 GiB -> 32 GiB`) by updating the Worker environment variables and `HOSTED_RELAY_MAX_BYTES`.

### 3. Opt-In Size Padding (`#39`) Guardrails

- Size padding is **not** automatically enabled by the existing app "Hide my address" (`relay_only`) setting. It remains an explicit opt-in (`--pad` / `--full-privacy`) until UX and bandwidth budgeting are validated.
- Padded chunks use deterministic **power-of-two buckets** (`64 KiB` floor, `1 MiB` ceiling: `64 KiB`, `128 KiB`, `256 KiB`, `512 KiB`, `1 MiB`) computed directly from the receiver-known plaintext chunk size `want` in the encrypted manifest, avoiding 10× small-file amplification while requiring zero extra wire fields.
- When combined with the hosted relay, the pre-flight check uses the padded wire size so oversized padded transfers fail before sending.

### 4. Offline Link Store (`#36`) Architectural Guardrails

Enabling `store.totaldrop.app` is the first feature where a TotalDrop server persists user ciphertext at rest. Under this ADR, the offline store is accepted only under the following invariants:

1. **Strict budget containment:** `100 MiB` maximum encrypted container size, `1 GiB` global store capacity (staying within 10% of Cloudflare R2's `10 GB/month` free tier so storage remains `$0`), and `7 days` maximum TTL with automatic expiry and cleanup.
2. **Zero-knowledge ciphertext:** Containers are encrypted client-side with a fresh random key kept strictly in the URL fragment (`#k=...`), which browsers and HTTP clients never transmit to the server.
3. **Abuse & revocation controls:** Upload endpoints require stateless Proof-of-Work (WebCrypto `HMAC-SHA-256` / `SHA-256` on Workers, matching `sha2` in Rust — never hand-rolled cryptographic primitives in TypeScript), per-IPv4/IPv6-`/64` rate limits, and a high-entropy delete token so senders (or operators responding to abuse reports) can revoke stored blobs immediately.
4. **Honest privacy disclosure:** Before deploying `store.totaldrop.app`, the Privacy Policy (v9) and website copy across all 35 languages must explicitly distinguish live direct/relayed transfers (nothing stored on disk) from opt-in offline links (encrypted ciphertext temporarily held in Cloudflare R2 until download or expiry).

## Consequences

- **Positive:** Protects early-stage donation funds from runaway relay or R2 costs; eliminates mid-transfer failures on oversized relay-only transfers via immediate pre-flight errors; keeps direct P2P 100% unlimited; preserves full flexibility for self-hosted operators via `RELAY_SESSION_BYTES` / `RELAY_SESSION_MS`; gives `#36` and `#39` clear, agreed architectural guardrails.
- **Trade-offs:** Users behind strict symmetric NATs or in `--relay-only` mode who need to move files larger than `2 GiB` through `relay.totaldrop.app` must either enable a direct path (LAN / IPv6 / router port mapping) or run a self-hosted `totaldrop-relay` until donations fund a higher hosted cap.
- **Documentation & site honesty:** Technical docs (`docs/aktarma.md`, `docs/protocol-v0.1-notes.md`, `docs/tehdit-modeli.md`, `server/relay-worker/README.md`) and user-facing site copy (`why.r4.d` across 35 languages) must state clearly that direct transfers have no size limit from TotalDrop while the hosted relay is capped at `2 GiB` (early beta).
