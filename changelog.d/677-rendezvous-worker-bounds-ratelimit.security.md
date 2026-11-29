- **Server:** Enforce pre-parse frame size and CBOR array length limits in
  the Cloudflare rendezvous Worker and count `/v0/allocate` upgrades against
  the per-client rate limit before accepting the socket (#677).
