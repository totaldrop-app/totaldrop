# TotalDrop store Worker

Cloudflare Worker implementation of the TotalDrop offline link store server
(Protocol v0 §9, `store.totaldrop.app`), backed by a SQLite Durable Object
(`StoreIndex`) for metadata and Cloudflare R2 (`BLOBS`) for encrypted manifest
and chunk ciphertexts.

## Security invariants

- **Zero decryption keys:** The `LinkKey` lives strictly in the `#` fragment
  of `https://totaldrop.app/l#<id>.<key>` and never reaches this Worker.
- **DO-for-metadata, streaming Worker-to-R2:** `StoreIndex` (SQLite Durable
  Object) handles only authorization, rate/quota accounting, locking, and
  metadata. Manifest and chunk payloads stream directly between the Worker
  edge and R2 (`FixedLengthStream` on `PUT`, `R2ObjectBody.body` on `GET`)
  without buffering blob bytes in the Durable Object's 128 MB isolate memory.
- **Browser `Origin` rejection (T9):** Any request carrying an `Origin` header
  immediately returns HTTP `403` (`browsers are not served`) before rate-limit
  accounting, PoW verification, or storage access.
- **Zero client logging:** `"observability": { "enabled": false }`; rate-limit
  counters live in Durable Object memory under a random keyed hash, and
  in-flight upload client reservations store only an HMAC-SHA-256 hash cleared
  immediately upon finalization or deletion. Cloudflare's edge request sample
  (Privacy Policy v10) still retains sampled IPs and URL paths (including
  `/v0/store/<id>/report`, never `#` fragments) for at least 31 days.
- **Abandoned-reservation & tiny-chunk protection:** Unfinalized containers
  expire at `UPLOAD_TTL_SECS` (default 1 hour, clamped to `<= ttl_secs`) and
  are capped per client (`120 MiB`, HTTP `429`) and globally (`256 MiB`).
  Manifests and chunks are write-once (`409 Conflict` on overwrite); non-final
  chunks must be exact `1 MiB + 16`, with at most one shorter final chunk per
  entry and at most `4,096` chunks per container.
- **Hard 7-day expiry:** Container lifetimes are strictly bounded to
  `3600..=604800` seconds. Downloads immediately return HTTP `404` once
  `now >= expires_at`, and the Durable Object `alarm()` hard-deletes expired
  index rows and R2 objects. `deploy.yml` verifies an 8-day R2 bucket
  lifecycle expiration rule on `totaldrop-store-blobs` before deploying.
- **Stateless WebCrypto HMAC-SHA-256 / SHA-256 PoW:** Allocation requires
  solving a server-MACed single-use challenge nonce (`GET /v0/store/challenge`
  -> `POST /v0/store/alloc`).
- **Early revocation & abuse takedown:** Senders can delete early with
  `DELETE /v0/store/<id>` (`Authorization: Bearer <delete_token>`), and anyone
  can submit an opaque-ID abuse report via `POST /v0/store/<id>/report`.

## Development & checks

```bash
npm run test
npm run check
npm run dev
```
