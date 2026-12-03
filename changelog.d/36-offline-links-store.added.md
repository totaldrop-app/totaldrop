- **Offline links and store server:** Send files or short texts as
  end-to-end encrypted offline links that work even after the sender goes
  offline, lasting from 1 hour to 7 days (`totaldrop send --link
  [--expires]`, `totaldrop receive <link>`, `totaldrop revoke`,
  `totaldrop report`). The decryption key stays strictly after `#` in
  `https://totaldrop.app/l#<id>.<key>` and never reaches the server or a
  browser decryptor. Adds the self-hostable Rust store server
  (`server/totaldrop-store`), the Cloudflare Workers + Durable Objects +
  R2 store Worker (`server/store-worker`) with stateless keyed-BLAKE3
  proof-of-work, `Origin` browser rejection, hard expiry, early
  revocation, and opaque-ID abuse reporting, plus the `/l` landing page,
  ADR 0005 R2 cost transparency on `/donate/`, and privacy policy
  version 9 in all 35 languages (#36).
