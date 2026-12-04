# TotalDrop store Worker

Cloudflare Worker implementation of the TotalDrop offline link store server
(Protocol v0 §9, `store.totaldrop.app`), backed by a SQLite Durable Object
(`StoreIndex`) for metadata and Cloudflare R2 (`BLOBS`) for encrypted manifest
and chunk ciphertexts.

## Security invariants

- **Zero decryption keys:** The `LinkKey` lives strictly in the `#` fragment
  of `https://totaldrop.app/l#<id>.<key>` and never reaches this Worker.
- **Browser `Origin` rejection (T9):** Any request carrying an `Origin` header
  immediately returns HTTP `403` (`browsers are not served`) before rate-limit
  accounting, PoW verification, or storage access.
- **Zero client logging:** `"observability": { "enabled": false }`; rate-limit
  counters live only in Durable Object memory under a random keyed hash and are
  never written to storage.
- **Hard 7-day expiry:** Container lifetimes are strictly bounded to
  `3600..=604800` seconds. Downloads immediately return HTTP `404` once
  `now >= expires_at`, and the Durable Object `alarm()` hard-deletes expired
  index rows and R2 objects. Configure an R2 bucket lifecycle expiration rule
  (8 days) on `totaldrop-store-blobs` as a secondary safety net.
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
