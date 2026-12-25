- **Core, server, fuzz, CI:** Harden TLS 1.3 transport for both `wss://`
  and peer-to-peer QUIC with IETF RFC 10024 post-quantum hybrid key
  exchange (`X25519MLKEM768` and CNSA 2.0 `SecP384r1MLKEM1024`), remove
  `P-256` from TLS 1.3 negotiation and `AES-128-GCM` from `wss://` (keeping
  it last on QUIC only for `rustls 0.23.47+` `quic_initial()` with server
  cipher-order enforcement), harden self-hosted
  relay Caddy TLS to TLS 1.3 and P-384 certificates, publish `SHA512SUMS`
  alongside `SHA256SUMS`, add a `tls_hybrid_kx` fuzz target, and add a
  CI-enforced cryptographic inventory and ML-DSA/SLH-DSA-ready live TLS
  auditor aligned with NSA CSA PP-26-4956 and Cloudflare Project Quantum
  Leap (#723).
