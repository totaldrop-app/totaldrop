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
(`server/store-worker`) alongside the `/l` landing page and Privacy Policy v11:

1. **Zero-knowledge cryptographic & streaming architecture:**
   - The 32-byte `link_key` lives strictly in the URL `#` fragment and is never
     transmitted to `totaldrop.app`, `store.totaldrop.app`, HTTP proxies, or
     Cloudflare edge sampling.
   - `https://totaldrop.app/l` is `noindex`, sets `Referrer-Policy: no-referrer`,
     and never decrypts files in the browser.
   - Manifests and 1 MiB chunks are authenticated client-side (`LinkManifest`
     ChaCha20-Poly1305 under a per-seal key derived from `(K_manifest,
     container_id, random 24-byte salt)` with `container_id || salt` AAD;
     `LinkContent` STREAM `EntryCipher`); `store-worker` never sees plaintext
     filenames or contents.
   - **DO-for-metadata, Worker-streams-R2:** the `StoreIndex` SQLite Durable
     Object handles only authorization, per-container locking, quota/rate
     accounting, and metadata — it never buffers manifest or chunk payloads in
     the DO's 128 MB isolate memory. On `PUT .../manifest` and
     `PUT .../chunks/<entry>/<idx>`, the Worker asks the DO to authorize and
     reserve the write-once slot, streams `request.body` directly into R2 with
     an exact `FixedLengthStream(contentLength)` bound, and calls the DO to
     commit the metadata (or cleans up the R2 object if the container expired
     or was deleted mid-upload). On `GET`, the DO authorizes and returns the R2
     key, and the Worker streams `R2ObjectBody.body` directly to the client.
   - Server-side PoW challenge MACs, PoW verification, and delete-token
     verification use native WebCrypto `HMAC-SHA-256` and `SHA-256`
     (`crypto.subtle`, zero hand-rolled cryptographic primitives).
2. **Hard early-stage resource & anti-abuse guardrails ([ADR 0027](0027-transfer-size-and-hosted-limits.md)):**
   - Default container cap: **`100 MiB`** (`MAX_CONTAINER_BYTES` configurable
     for self-hosted operators up to `1 GiB`).
   - Global hosted storage cap: **`1 GiB`** (`MAX_TOTAL_BYTES`), staying well
     within Cloudflare R2's `10 GB`/month free tier (`$0` egress).
   - **Abandoned-reservation protection:** unfinalized containers expire at a
     short upload deadline (`UPLOAD_TTL_SECS`, default **1 hour**, clamped to
     `<= ttl_secs`) rather than holding reservations for 7 days; expired
     unfinalized containers are reclaimed both on DO alarms and inline during
     `POST /v0/store/alloc`. Unfinalized reservations are additionally bounded
     by a per-client cap (`120 MiB` per IPv4 / IPv6 `/64`, HTTP `429`) and a
     separate global in-flight cap (`256 MiB`); upon finalization, only actual
     uploaded bytes count toward `MAX_TOTAL_BYTES`.
   - **Write-once & fixed-chunk-size enforcement (R2 Class A cap):** duplicate
     `PUT .../manifest` or `PUT .../chunks/<entry>/<idx>` returns HTTP `409
     Conflict`. Every non-final chunk of an entry must have exact encrypted size
     `1 MiB + 16` (`MAX_ENCRYPTED_CHUNK_BYTES`), with at most one shorter final
     chunk at each entry's highest index, and a per-container cap of `4,096`
     chunks (`413 Payload Too Large`), preventing tiny-chunk flooding.
   - Hard expiry: **`1 hour..=7 days`** (`MIN_TTL_SECS..=MAX_TTL_SECS`),
     enforcing immediate HTTP `404` on expiry and physical R2 + Durable Object
     deletion via scheduled Durable Object alarms, backed by an **8-day R2
     bucket lifecycle expiration rule** on `totaldrop-store-blobs` verified in
     `deploy.yml`.
   - Abuse resistance: immediate HTTP `403` on any browser `Origin` header,
     per-IPv4 / IPv6-`/64` GCRA rate limits, and single-use stateless PoW.
3. **Abuse reporting & takedown model:**
   - `POST /v0/store/<id>/report` accepts only an opaque `container_id`, an
     enum category (`malware`, `illegal`, `harassment`, `spam`, `other`), and
     an optional control/Bidi-stripped note — never the `link_key`.
   - The Worker sets `observability.enabled = false` and stores no reporter IP
     addresses in Durable Object storage or R2. However, as already disclosed
     in Privacy Policy v8+, Cloudflare's own request sampling retains IP
     addresses and URL paths for at least 31 days — which includes
     `/v0/store/<id>/...` and `/v0/store/<id>/report` carrying the opaque
     container ID (never the `#` fragment `link_key`).
   - Containers crossing the configured auto-takedown report threshold (or
     removed by manual operator takedown) are physically deleted from R2 and
     the Durable Object index immediately.
   - Privacy Policy v11 (`site/privacy/*.html` in all 35 languages) discloses
     hosted encrypted storage, R2 retention bounds, Cloudflare edge sampling of
     `/v0/store/<id>/...` including `/report` (never the `#` fragment), and
     abuse report handling.
4. **Rollout gate:**
   - Protocol/crypto/fuzzing (Part 1, #754) and the self-hosted Rust store
     server + CLI (Part 2, #755) can be reviewed and merged independently.
   - Before the first production deployment, the operator must provision the R2
     bucket `totaldrop-store-blobs` with an **8-day object expiration lifecycle
     rule** (checked automatically by `deploy.yml` via
     `wrangler r2 bucket lifecycle list` prior to `wrangler deploy`).
   - Production Cloudflare Worker deployment (`deploy.yml`), `store.totaldrop.app`,
     `/l`, and Privacy Policy v11 (Part 3) remain gated until this ADR moves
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
