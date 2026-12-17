---
trigger: glob
globs: server/**
---

# Server and Cloudflare Worker Rules

- **Strict dependency ceiling:** Rust server crates (`server/totaldrop-rendezvous`, `server/totaldrop-relay`) may depend only on `totaldrop-proto` internally — never on `totaldrop-crypto` or `totaldrop-core` (`tools/check-layers.mjs`).
- **Dual-implementation parity:** Rendezvous and relay exist in both Rust (`server/totaldrop-*`) and Cloudflare Workers (`server/rendezvous-worker`, `server/relay-worker`). Any protocol, limit, cooldown, or error-code change must be applied to both implementations and pass the shared `cargo test -q -p totaldrop-cli --test end_to_end --locked` suite. That suite exercises the Workers only when local `wrangler dev --local` instances are running and all four `TOTALDROP_TEST_SERVER`, `TOTALDROP_TEST_SERVER_LIMITED`, `TOTALDROP_TEST_RELAY`, and `TOTALDROP_TEST_RELAY_LIMITED` URLs are configured (see `.github/workflows/server.yml` for the exact local Worker startup commands and ports).
- **Zero-knowledge & no-log invariants:**
  - Servers never handle file plaintext or client session keys.
  - Keep `"observability": { "enabled": false }` in `server/rendezvous-worker/wrangler.jsonc` and `server/relay-worker/wrangler.jsonc` (`server/mail-worker` keeps `invocation_logs: false` and logs only failed-destination counts).
  - Never log IP addresses, mailbox contents, transfer codes, or peer keys.
- **Browser origin blocking:** Reject any WebSocket upgrade carrying an `Origin` header with HTTP 403 in both rendezvous and relay Workers (#450).
- **Mail worker isolation:** `server/mail-worker` is strictly for maintainer email forwarding and must never couple to transfer protocol code or storage.
- **Verification & probe safety:** Run `npm run check && npm test` inside each modified `server/*-worker` directory. Never probe, fuzz, or load-test live production endpoints (`totaldrop.app`, `rendezvous.totaldrop.app`, `relay.totaldrop.app`); test against local loopback Rust servers or `wrangler dev --local`.
