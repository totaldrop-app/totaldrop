<!-- SPDX-FileCopyrightText: 2026 The TotalDrop Contributors -->
<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# 0027 — Transfer Size Policy and Hosted Service Limits

- **Status:** Accepted (2026-12-06)
- **Date:** 2026-12-04 (accepted 2026-12-06)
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
| **Hosted Relay (`relay.totaldrop.app`)** | **`2 GiB` / `2 hours`** per key/pair across reconnects (upfront + post-connect `2 GiB` check in new clients; staged on server via `wrangler.jsonc` vars + next Privacy Policy revision replacing the `32 GiB / 6 h` disclosure once pre-flight client ships) | Cloudflare Workers + DO | Single unified budget (`SESSION_BYTES` and `SESSION_TIME_MS`, code default `32 GiB` / `6 hours`, matching `#606`) in both `relay-worker` and `totaldrop-relay`. Hosted growth path as donations scale: `2 GiB -> 4 GiB -> 8 GiB -> 32 GiB`. |
| **Size Padding (`#39` — *planned, non-binding context*)** | Out of scope for `#751`; see §3 | Multiplies wire bytes (`1×`..`2×` for `>= 64 KiB` files) | Tracked and decided separately under `#39` (expected opt-in CLI-only power-of-two buckets `64 KiB`..`1 MiB`). |
| **Offline Link Store (`#36` — *planned, non-binding context*)** | Out of scope for `#751`; see §4 | Cloudflare R2 + SQLite DO (`<= 10%` of R2 10 GB free tier, `$0` storage bill) | Requires its own accepted ADR (`0028`) and Privacy Policy disclosure before deployment (`100 MiB` container, `1 GiB` global cap, `7 days` max TTL). |

### 1. Direct P2P Remains Unlimited

Direct peer-to-peer transfers cost TotalDrop `$0` in server bandwidth regardless of payload size. Imposing an arbitrary byte cap on direct transfers would penalize LAN and direct-WAN users for no operational benefit. Existing protocol safety limits (`MAX_ENTRIES = 100,000`, `MAX_MANIFEST_BYTES = 16 MiB`, `MAX_CHUNKS = 2^32`) remain unchanged.

### 2. Hosted Relay Early-Stage Cap (`2 GiB / 2 hours`) and Configurability

- Both relay implementations (`server/relay-worker` and `server/totaldrop-relay`) share one unified per-pair/per-key budget across reconnects (`#190` / `#606`), keeping **`32 GiB / 6 hours`** as their code defaults and reading optional positive-integer overrides **`SESSION_BYTES`** (bytes) and **`SESSION_TIME_MS`** (milliseconds, capped at `365 days` in `totaldrop-relay` to avoid monotonic-clock overflow). Invalid, zero, negative, non-base-10, or out-of-range values safely fall back to the defaults, and `PairCore` parses them once at construction.
- Keeping the `server/relay-worker` code default at `32 GiB / 6 hours` guarantees that routine Worker deploys from `main` cannot activate the `2 GiB` cap prematurely before a client release containing the pre-flight check ships. Once that client release is live — and alongside the next Privacy Policy revision across all 35 languages replacing the `"32 GiB and 6-hour limits"` statement (`site/public/privacy.html`; `v11` already shipped for email routing) — `relay.totaldrop.app` activates the **`2 GiB / 2 hours`** (`2,147,483,648` bytes / `7,200,000` ms) early-stage hosted cap by setting `SESSION_BYTES` and `SESSION_TIME_MS` in `server/relay-worker/wrangler.jsonc`.
- Self-hosted `server/totaldrop-relay` operators keep the generous **`32 GiB / 6 hours`** default (their own infrastructure pays, not TotalDrop) and can raise or lower either bound at runtime via `SESSION_BYTES` / `SESSION_TIME_MS` without rebuilding.
- In `totaldrop-core`, clients keep **`32 GiB / 6 hours`** as the relay link reconnect/lifetime bound until the `server/relay-worker` cutover (so slow `1.8 GiB` uploads and parked fallback links are not cut off at 2 hours while the server still allows 6 hours), while custom self-hosted `--relay` URLs omit that ceiling (`u64::MAX` bytes / 365-day clock guard, stopping on `refused >= 10` once the operator's server enforces its configured cap).
- **Pre-flight and post-connect hosted relay check:** Before allocating a code in `--relay-only` mode (or before dialing the hosted relay when neither side has any dialable direct address), **and** right after `sender_connection` completes when `path::is_relay(conn.remote_address())` holds (covering NAT setups where unreachable LAN addresses bypassed pre-flight), `totaldrop-core` checks `estimated_wire_bytes(entries) <= HOSTED_RELAY_MAX_BYTES` (including a conservative 10% relay+QUIC datagram/ACK margin plus 64 KiB handshake floor). If over the cap, it fails immediately with `Error::RelayLimitExceeded` (surfaced distinctly on CLI, Android, and Linux) so the user does not upload gigabytes only to fail mid-transfer. This check **never** blocks direct P2P or custom self-hosted relays.
- **Growth thresholds:** As recurring donations ([ADR 0005](0005-bagis.md)) cover higher Cloudflare Durable Object and WebSocket volume with comfortable headroom, the hosted `relay.totaldrop.app` cap can be raised step by step (`2 GiB -> 4 GiB -> 8 GiB -> 32 GiB`) by updating `SESSION_BYTES` / `SESSION_TIME_MS` in `wrangler.jsonc`, `HOSTED_RELAY_MAX_BYTES`, and the Privacy Policy.

### 3. Opt-In Size Padding (`#39`) — Non-Binding Context

> *Note:* Size padding is out of scope for `#751` and is tracked and decided separately under `#39`. The notes below record non-binding budget context only.

- Size padding is intended to remain an explicit opt-in (`#39`), detached from the existing app "Hide my address" (`relay_only`) setting, using deterministic power-of-two buckets (`64 KiB` floor .. `1 MiB` ceiling) and subject to the hosted relay pre-flight check once implemented.

### 4. Offline Link Store (`#36`) — Non-Binding Context

> *Note:* Hosted offline storage is out of scope for `#751` and requires its own decision record (proposed ADR 0028 under `#36`). The notes below record non-binding budget context only.

- Any future hosted `store.totaldrop.app` service is expected to stay within Cloudflare R2's free tier (`100 MiB` max container, `1 GiB` global cap, `7 days` max TTL), keep container keys strictly in URL fragments (`#<container_id>.<link_key>`), enforce PoW + rate limits + revocation, and ship with explicit Privacy Policy disclosure (replacing the prior version) before deployment.

## Consequences

- **Positive:** Protects early-stage donation funds from runaway relay costs; eliminates mid-transfer failures on oversized hosted relay-only and NAT-fallback transfers via immediate pre-flight and post-connect errors with clear CLI/Android/Linux user messages; keeps direct P2P 100% unlimited; preserves a single unified budget (`SESSION_BYTES` / `SESSION_TIME_MS`, `32 GiB / 6 hours` code default) across both the Worker and self-hosted Rust relay.
- **Compatibility & rollout impact on already-released clients:** Older released clients do not have the upfront pre-flight check; because `server/relay-worker` keeps `32 GiB / 6 hours` in code, routine deploys from `main` do not break older clients. After a client release containing the pre-flight check ships, lowering `relay.totaldrop.app` to `2 GiB / 2 hours` requires both setting `SESSION_BYTES` / `SESSION_TIME_MS` in `server/relay-worker/wrangler.jsonc` and shipping the next Privacy Policy revision (across all 35 languages) replacing the `"32 GiB and 6-hour limits"` disclosure.
- **Trade-offs:** Users behind strict symmetric NATs or in `--relay-only` mode who need to move files larger than `2 GiB` through `relay.totaldrop.app` must either enable a direct path (LAN / IPv6 / router port mapping) or run a self-hosted `totaldrop-relay` until donations fund a higher hosted cap.
- **Documentation & site honesty:** Technical docs (`docs/aktarma.md`, `docs/protocol-v0.1-notes.md`, `docs/tehdit-modeli.md`, `server/relay-worker/README.md`) state clearly that direct transfers have no size limit from TotalDrop while the hosted relay early-stage cap is `2 GiB / 2 hours`, and `#529` removed the old landing-page promise that transfer size was bounded only by disk space.
