# 0028 — Hosted Ciphertext Store for Offline Links (`store.totaldrop.app`)

- **Status:** Proposed
- **Date:** 2026-12-04
- **Tracking:** [#36](https://github.com/totaldrop-app/totaldrop/issues/36),
  [ADR 0003](0003-cloudflare-altyapi.md),
  [ADR 0027](0027-transfer-size-and-hosted-limits.md)

## Context

Until now, TotalDrop's hosted infrastructure (`rendezvous.totaldrop.app` and
`relay.totaldrop.app`, [ADR 0003](0003-cloudflare-altyapi.md)) only introduces
two online peers and forwards live encrypted QUIC datagrams; neither server
ever persists file data at rest.

Offline links (#36) allow a sender to upload an end-to-end encrypted container
and share a link (`https://totaldrop.app/l#<id>.<key>`) so the recipient can
download the files later while the sender is offline. Running a project-hosted
store at `store.totaldrop.app` backed by Cloudflare Workers, a SQLite Durable
Object index, and Cloudflare R2 changes three things that require an explicit
architecture decision before production rollout:

1. **Privacy promise boundary:** encrypted user ciphertext is persisted at rest
   in R2 for up to 7 days rather than forwarded transiently in memory.
2. **Infrastructure cost:** R2 storage, Class A/B operations, and Durable Object
   billing are paid by the project (currently funded only by voluntary
   donations, [ADR 0005](0005-bagis.md)).
3. **Abuse & legal exposure:** hosting stored ciphertext introduces abuse
   reporting and takedown obligations, even though the server cannot decrypt
   the contents.

## Decision

When this record is accepted by the project lead, TotalDrop will operate a
strictly bounded, zero-knowledge encrypted store at `store.totaldrop.app`
(`server/store-worker`) alongside the `/l` landing page and Privacy Policy v9:

1. **Zero-knowledge cryptographic boundary:**
   - The 32-byte `link_key` lives strictly in the URL `#` fragment and is never
     transmitted to `totaldrop.app`, `store.totaldrop.app`, HTTP proxies, or
     Cloudflare edge sampling.
   - `https://totaldrop.app/l` is `noindex`, sets `Referrer-Policy: no-referrer`,
     and never decrypts files in the browser.
   - Manifests and 1 MiB chunks are authenticated client-side (`LinkManifest`
     ChaCha20-Poly1305 with `container_id` AAD; `LinkContent` STREAM
     `EntryCipher`); `store-worker` never sees plaintext filenames or contents.
   - Server-side PoW challenge MACs, PoW verification, and delete-token
     verification use native WebCrypto `HMAC-SHA-256` and `SHA-256`
     (`crypto.subtle`, zero hand-rolled cryptographic primitives).
2. **Hard early-stage resource guardrails ([ADR 0027](0027-transfer-size-and-hosted-limits.md)):**
   - Default container cap: **`100 MiB`** (`MAX_CONTAINER_BYTES` configurable
     for self-hosted operators up to `1 GiB`).
   - Global hosted storage cap: **`1 GiB`** (`MAX_TOTAL_BYTES`), staying well
     within Cloudflare R2's `10 GB`/month free tier (`$0` egress).
   - Hard expiry: **`1 hour..=7 days`** (`MIN_TTL_SECS..=MAX_TTL_SECS`),
     enforcing immediate HTTP `404` on expiry and physical R2 + Durable Object
     deletion via scheduled Durable Object alarms.
   - Abuse resistance: immediate HTTP `403` on any browser `Origin` header,
     per-IPv4 / IPv6-`/64` GCRA rate limits, and single-use stateless PoW.
3. **Abuse reporting & takedown model:**
   - `POST /v0/store/<id>/report` accepts only an opaque `container_id`, an
     enum category (`malware`, `illegal`, `harassment`, `spam`, `other`), and
     an optional control/Bidi-stripped note — never the `link_key`.
   - Reporter IP addresses are not stored (`observability.enabled = false`).
   - Containers crossing the configured auto-takedown report threshold (or
     removed by manual operator takedown) are physically deleted from R2 and
     the Durable Object index immediately.
   - Privacy Policy v9 (`site/privacy/*.html` in all 35 languages) discloses
     hosted encrypted storage, R2 retention bounds, Cloudflare edge sampling of
     `/v0/store/<id>` (never the `#` fragment), and abuse report handling.
4. **Rollout gate:**
   - Protocol/crypto/fuzzing (Part 1, #754) and the self-hosted Rust store
     server + CLI (Part 2, #755) can be reviewed and merged independently.
   - Production Cloudflare Worker deployment (`deploy.yml`), `store.totaldrop.app`,
     `/l`, and Privacy Policy v9 (Part 3) remain gated until this ADR moves
     from `Proposed` to `Accepted` and the project lead approves the first
     `cloudflare` environment deployment.

## Consequences

- **Positive:** Users gain zero-knowledge offline delivery with predictable
  `$0`-headroom early-stage hosting costs, hard 7-day data minimization, early
  sender revocation, and self-host parity (`server/totaldrop-store`).
- **Trade-offs:** The project accepts operational responsibility for abuse
  takedown requests against opaque container IDs and must monitor R2 / Durable
  Object quotas before raising the `100 MiB` / `1 GiB` caps.
- **Reversibility:** Disabling or sunsetting hosted `store.totaldrop.app` is
  clean because all containers hard-expire within 7 days and self-hosted
  `--store` servers continue working unchanged.
