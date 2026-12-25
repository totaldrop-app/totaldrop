- **Server:** Both relays (Cloudflare and Rust) now accept an
  `X-TotalDrop-Auth` Ed25519 signature on WebSocket Upgrade, bound to the
  pair name and a Unix timestamp (±60 s skew), so an outsider who knows a
  pair name cannot hold waiting slots and block updated peers with HTTP
  409; invalid or expired headers get HTTP 403. Legacy clients without
  the header keep working behind the unsigned waiting-slot limit (and
  remain vulnerable to unsigned waiting-slot saturation); updated clients
  automatically fall back to an unsigned Upgrade once if the signed
  Upgrade receives HTTP 403 (for example, when the device clock is more
  than 60 s off) or skip the header when the system clock is before the
  Unix epoch; in that fallback path they use the unsigned waiting-slot
  limit and are exposed to unsigned slot saturation again like legacy
  clients (#78).
