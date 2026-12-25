# 0029: Post-quantum TLS 1.3 hardening and CNSA 2.0 alignment

- **Status:** Proposed (#723)
- **References:**
  - [NSA Cybersecurity Advisory PP-26-4956 (December 2026 Ver 1.0), *Immediate Actions to Push Toward Post-Quantum*](https://media.defense.gov/2026/Dec/01/2004039413/-1/-1/0/CSA_Immediate_Actions_Push_Toward_PQC.PDF)
  - CNSS Policy 15 (CNSA 2.0 / CNSA 1.0)
  - [IETF RFC 10024 (August 2026), *Post-Quantum Traditional (PQ/T) Hybrid Key Agreement Mechanisms for TLS 1.3*](https://www.rfc-editor.org/info/rfc10024/) (formerly `draft-ietf-tls-ecdhe-mlkem`)
  - [Cloudflare Project Quantum Leap (December 3, 2026)](https://blog.cloudflare.com/project-quantum-leap/) — full post-quantum encryption and authentication in 2027, including Q1 2027 Merkle Tree Certificates and Q2 2027 PQ-authenticated TLS
  - [ADR 0002](0002-protokol-v0.md); [ADR 0013](0013-hayalet-halka-hesap.md); [Cryptographic Inventory](../crypto-inventory.md).

## Context

TotalDrop's `TD0` inner session protocol already protects file transfers against
Harvest-Now-Decrypt-Later (HNDL) adversaries through `Noise_XXpsk3` combined
with FIPS 203 `ML-KEM-768` and 256-bit `ChaCha20-Poly1305` (alongside hybrid
`Ed25519 + ML-DSA-65` v1 device certificates shipped under #42 / #721). However,
reviewing TotalDrop against all six actions in NSA PP-26-4956 (December 2026)
and Cloudflare's accelerated Project Quantum Leap 2027 timeline (which moves
post-quantum TLS authentication, Merkle Tree Certificates, and Workers PQ
primitives onto a Q1–Q4 2027 schedule) identified four concrete gaps:

1. **Outer TLS 1.3 key exchange and cipher suite defaults:** Both `wss://`
   connections to rendezvous/relay servers (`rendezvous.rs`) and peer-to-peer
   QUIC/TLS 1.3 (`transport.rs`) relied on `rustls::crypto::ring::default_provider()`,
   which lacked RFC 10024 post-quantum hybrid key exchange and still advertised
   `TLS13_AES_128_GCM_SHA256` and `SECP256R1` (P-256).
2. **Self-hosted relay TLS defaults:** `server/totaldrop-relay/deploy/Caddyfile`
   left Caddy's default TLS 1.2 support and ECDSA P-256 certificates enabled.
3. **No machine-verified cryptographic inventory (CBOM) or live weak-crypto
   detection:** Algorithm choices and vendor dependencies (Cloudflare edge
   certificates, WebPKI roots, Sigstore Fulcio, Google Play App Signing,
   Flathub GPG) were scattered across documents without an automated CI guard
   or post-deploy TLS auditor prepared for 2027 PQ-authenticated certificates.
4. **CNSA 2.0 parameter-set alignment for future protocol versions (`TD1` and
   Ghost Ring accounts):** CNSA 2.0 specifies `ML-KEM-1024`, `ML-DSA-87`,
   `AES-256`, and `SHA-384`/`SHA-512`, whereas `TD0` uses `ML-KEM-768` and the
   Ghost Ring design (`docs/hesap.md`) currently specifies `HKDF-SHA-256`.

## Decision

1. **RFC 10024 PQ/T hybrid TLS 1.3 with zero new dependencies:**
   - Implement `X25519MLKEM768` (`0x11EC`) and `SecP384r1MLKEM1024` (`0x11ED`)
     as `rustls::crypto::SupportedKxGroup` providers in `crates/totaldrop-core/src/tls.rs`,
     composing the workspace's existing `rustls::crypto::ring` classical ECDHE
     with ephemeral `ML-KEM-768` and `ML-KEM-1024` wrappers in
     `crates/totaldrop-crypto/src/kem.rs` (backed by FIPS 203 `ml-kem 0.3`).
   - Verify both hand-composed groups in both client and server roles against
     an independent OpenSSL 3.5 implementation (`node:tls` loopback interop
     tests executed across Linux, macOS, and Windows in `core.yml`).
   - Do **not** switch the workspace to `aws-lc-rs`: composing `ring` +
     pure-Rust `ml-kem` preserves `unsafe_code = "forbid"` in all workspace
     crates, adds zero external crates to `Cargo.lock`, and avoids C/CMake/bindgen
     cross-compilation failures across Android NDK, Windows ARM64, and offline
     Flatpak builds.
   - Remove `SECP256R1` from TotalDrop's TLS 1.3 profile and remove
     `TLS13_AES_128_GCM_SHA256` from `websocket_provider` completely. Prefer
     `TLS13_AES_256_GCM_SHA384` first and `TLS13_CHACHA20_POLY1305_SHA256`
     second. On QUIC, `rustls 0.23.47+` (`#3472`, `#3489`) requires
     `TLS13_AES_128_GCM_SHA256` inside `provider.cipher_suites` for RFC 9001
     section 5.2 Initial packets even when Quinn is constructed with
     `with_initial`; `quic_provider` therefore appends it at lowest priority
     and `transport.rs` sets `server_tls.ignore_client_order = true` so
     TotalDrop peers always negotiate `TLS13_AES_256_GCM_SHA384` (while inner
     payloads remain protected by 256-bit `Noise_XXpsk3` + `ML-KEM-768`).
     Re-evaluate strict removal if upstream `rustls`/`quinn` separates the
     Initial suite from offered handshake suites or exposes the negotiated
     cipher suite on `HandshakeData`.
   - Prefer `X25519MLKEM768` first on both `wss://` (1-RTT with Cloudflare and
     Caddy >= 2.10) and peer-to-peer QUIC/TLS 1.3, with `SecP384r1MLKEM1024`
     offered second. On P2P QUIC, the inner `TD0` session already provides
     post-quantum confidentiality (`Noise_XXpsk3` + `ML-KEM-768`); outer QUIC
     hybrid KX is explicit **defense in depth** protecting QUIC transport
     metadata, stream framing, and the outer handshake envelope against HNDL
     observers (including passive observers on relayed UDP paths). Putting
     `X25519MLKEM768` (1,216 B client share) ahead of `SecP384r1MLKEM1024`
     (1,665 B client share) keeps QUIC Initial packets smaller while still
     supporting CNSA 2.0 `SecP384r1MLKEM1024` peers and preserving 1-RTT
     `X25519` / `SECP384R1` interoperability with older `TD0` clients.
   - Provide `TlsPolicy::PostQuantumOnly` for fail-closed PQC-only enforcement
     once legacy beta clients retire, and `NegotiatedTls` introspection to
     detect residual classical-only transport connections.
   - Disable TLS session resumption explicitly on `wss://` clients and QUIC
     servers as well as QUIC clients.
   - Keep `rendezvous.rs` free of leaf or intermediate certificate pinning so
     Cloudflare's Q1 2027 Public CA / Merkle Tree Certificate rollout (with
     GlobalSign-backed classical X.509 fallback) rotates seamlessly as
     `webpki-roots` updates.
2. **Self-hosted relay TLS 1.3 & P-384 baseline:**
   - **Hybrid KX is preferred, not required** on the self-hosted relay and
     `totaldrop.app`: `server/totaldrop-relay/deploy/Caddyfile` pins
     `protocols tls1.3` and `key_type p384` without restricting named groups
     to PQ-only. Caddy >= 2.10 (`curves x25519mlkem768 secp384r1 x25519`)
     and Cloudflare Edge prefer `X25519MLKEM768` while continuing to accept
     classical-only TLS 1.3 clients (`secp384r1` / `x25519`, such as older
     Android WebViews and `curl` builds without ML-KEM). This also preserves
     compatibility with Debian 13's stock Caddy 2.6.2 and optional
     Cloudflare Tunnel (`cloudflared`) interim PQ termination.
3. **Live residual weak-crypto detection & machine-verified CBOM:**
   - Maintain `docs/crypto-inventory.json` and `docs/crypto-inventory.md` as
     the single cryptographic inventory and POA&M, enforced on every PR by
     `tools/check-crypto-inventory.mjs`.
   - Run `server/tools/tls-audit.mjs` automatically inside
     `server/tools/probe.mjs` on every Cloudflare deployment and make it
     available to self-hosted relay operators. Inspect X.509
     `SubjectPublicKeyInfo` OIDs directly from DER for NIST FIPS 204 ML-DSA and
     FIPS 205 SLH-DSA so Node 22 CI runners never misclassify 2027 PQ TLS
     certificates as weak keys.
4. **Release digests & protocol agility (`TD1` and Ghost Ring):**
   - Publish `SHA512SUMS` alongside `SHA256SUMS` for Linux and Android
     releases (CNSA 2.0 SHA-512 alignment).
   - Keep `TD0` wire compatibility frozen (`VERSIONS = [0]`). Before writing
     Ghost Ring implementation code, upgrade `docs/hesap.md` from `HKDF-SHA-256`
     to `HKDF-SHA-384` (or `HKDF-SHA-512`) and evaluate CNSA 2.0 parameter sets
     (`ML-KEM-1024`, `ML-DSA-87`) for both Ghost Ring and the `TD1` transfer
     suite.

## Consequences

- Every `wss://` connection to Cloudflare (`rendezvous.totaldrop.app`,
  `relay.totaldrop.app`) and every peer-to-peer QUIC transfer between updated
  TotalDrop clients gains RFC 10024 post-quantum hybrid TLS 1.3 confidentiality
  immediately, without breaking compatibility with deployed `TD0` beta clients.
- Regressions to TLS 1.2, `AES-128-GCM` on `wss://` (or outside QUIC's
  `rustls 0.23.47+` `quic_initial()` tail entry), `SECP256R1`, raw
  `ring::default_provider()`, or dropped `zeroize` features fail CI
  automatically.
- Non-upgradable third-party dependencies (public WebPKI CA roots, Cloudflare
  Universal SSL certs transitioning to 2027 MTCs/PQ TLS, Workers WebCrypto
  ML-DSA support, Sigstore Fulcio P-256 attestations, Google Play App Signing,
  Flathub GPG) are explicitly tracked in the POA&M with concrete mitigations,
  Cloudflare 2027 milestones, and re-evaluation triggers.

## Review conditions

Re-evaluate this decision if:
- `rustls` ships a pure-Rust FIPS-validated or native RFC 10024 provider that
  replaces our `tls.rs` `SupportedKxGroup` wrapper with equivalent cross-platform
  build guarantees;
- `rustls`, `rustls-webpki`, and `webpki-roots` ship support for IETF PLANTS
  Merkle Tree Certificates (`draft-ietf-plants-merkle-tree-certs`) and TLS
  Trust Expressions, or Cloudflare Workers WebCrypto (`crypto.subtle`) exposes
  FIPS 204 ML-DSA for relay endpoint authentication (`POAM-011`);
- Sigstore / GitHub build provenance attestations adopt FIPS 204 ML-DSA or
  NIST SP 800-208 LMS/XMSS signing;
- All deployed `TD0` beta clients prior to this release are retired, allowing
  `TlsPolicy::PostQuantumOnly` to become the default on peer-to-peer QUIC.
