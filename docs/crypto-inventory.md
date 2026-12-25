# Cryptographic Inventory & Post-Quantum Transition Plan (NSA PP-26-4956)

This document is TotalDrop's authoritative cryptographic inventory (CBOM) and
Plan of Action and Milestones (POA&M), aligned with NSA Cybersecurity Advisory
**PP-26-4956 (December 2026 Ver 1.0)**, *Immediate Actions to Push Toward
Post-Quantum*, CNSS Policy 15 (**CNSA 2.0 / CNSA 1.0**), **IETF RFC 10024**,
and **Cloudflare Project Quantum Leap** (December 3, 2026 — accelerating
Cloudflare's full post-quantum encryption and authentication target from 2029
to 2027).

The machine-checked counterpart lives in
[crypto-inventory.json](crypto-inventory.json) and is validated in CI by
`node tools/check-crypto-inventory.mjs`. Architectural decisions for protocol
evolution live in
[ADR 0029](kararlar/0029-pqc-tls-and-cnsa2-alignment.md).

## Alignment with NSA PP-26-4956 Immediate Actions

| NSA Action | Status in TotalDrop | Enforcement / Verification |
| --- | --- | --- |
| **1. Inventory cryptography** | Complete | [crypto-inventory.json](crypto-inventory.json) + CI guard `tools/check-crypto-inventory.mjs` |
| **2. Move TLS to TLS 1.3 + approved profiles & RFC 10024 hybrid KX** | Implemented | `crates/totaldrop-core/src/tls.rs` (`X25519MLKEM768` + `SecP384r1MLKEM1024`, 256-bit AEAD only on `wss://`, 256-bit preferred on QUIC with `TLS13_AES_128_GCM_SHA256` last only for `rustls 0.23.47+` `quic_initial()`, no `P-256`, no TLS 1.2); `server/totaldrop-relay/deploy/Caddyfile` |
| **3. Stand up / verify PQC-ready CAs & roots (RSA >= 3K / P-384)** | Interim + POA&M | Self-hosted Caddy uses `key_type p384`; Android upload key uses RSA-4096; public WebPKI roots and Cloudflare 2027 Public CA / MTCs tracked via `webpki-roots` & `POAM-004` |
| **4. Replace / reconfigure certs, PKI & code signing** | Implemented + POA&M | Hybrid `Ed25519 + ML-DSA-65` v1 device certs shipped on `main` (`#42` / `#721`); `SHA512SUMS` added alongside `SHA256SUMS`; Sigstore/Play/Flathub tracked in `POAM-006`/`POAM-007` |
| **5. Update software & disable non-PQC defaults** | Implemented | `ml-kem 0.3` + `rustls 0.23` + `ring 0.17` upgraded to PQ-first defaults (`TlsPolicy::HybridPreferred` and fail-closed `TlsPolicy::PostQuantumOnly`), weak defaults removed |
| **6. Triage non-upgradable systems & add live weak-crypto detection** | Implemented | `server/tools/tls-audit.mjs` (including FIPS 204 ML-DSA & FIPS 205 SLH-DSA DER SPKI inspection) + `server/tools/probe.mjs` post-deploy TLS & TLS 1.2 rejection audit; `NegotiatedTls` core inspection API in `totaldrop-core`; `fuzz/fuzz_targets/tls_hybrid_kx.rs` cargo-fuzz harness; 11-item POA&M below |

## Cloudflare Project Quantum Leap (2026–2027) Synchronization

Because `totaldrop.app`, `rendezvous.totaldrop.app`, and `relay.totaldrop.app`
are hosted on Cloudflare Workers and Pages, TotalDrop tracks Cloudflare's
accelerated 2027 full post-quantum roadmap directly:

| Cloudflare Milestone | Cloudflare Scope | TotalDrop Readiness & Synchronized Action |
| --- | --- | --- |
| **End of 2026** | Key internal components and edge TLS 1.3 `X25519MLKEM768` ready | **Done:** `totaldrop.app` zone pinned to **Full (Strict)** + **Minimum TLS Version = TLS 1.3** + **Origin Automatic Key Exchange = On**; `totaldrop-core` `wss://` prefers `X25519MLKEM768` (`0x11EC`); `server/tools/tls-audit.mjs` recognizes FIPS 204 `ML-DSA-{44,65,87}` and FIPS 205 `SLH-DSA-*` SPKI OIDs directly from DER (preventing false `WEAK_CERT_KEY` failures on Node 22 when Cloudflare switches to PQ certificates). All Workers (`rendezvous`, `relay`, `mail`) and Pages already use `compatibility_date = "2026-10-01"` with **zero JWTs, zero RSA, and zero ECDSA**. |
| **Q1 2027** | Cloudflare Public CA issues free **Merkle Tree Certificates (MTCs)** (`draft-ietf-plants-merkle-tree-certs` + TLS Trust Expressions) with GlobalSign-backed classical X.509 fallback | **Safe & tracked (`POAM-001`, `POAM-004`, `POAM-009`):** `crates/totaldrop-core/src/rendezvous.rs` uses `webpki-roots` without leaf/intermediate pinning, so non-MTC clients receive classical X.509 fallback chains automatically without breakage. Keep `webpki-roots` current via Dependabot for Cloudflare's CA roots and track `rustls` / `rustls-webpki` MTC support. Hybrid `Ed25519 + ML-DSA-65` v1 device certificates are shipped (`#42` / `#721`); retire v0 fallback and upgrade opt-in community relay directory signatures (`#43`). |
| **Q2 2027** | All customer-facing & internal interfaces support PQ-authenticated TLS, SSH, and PQ JWTs | **Tracked (`POAM-004`, `POAM-011`):** `probe.mjs` + `tls-audit.mjs` report `authPostQuantum` and pass cleanly as Cloudflare rolls out PQ-authenticated TLS certificates. Upgrade `server/relay-worker/src/pair-core.ts` (`SYS-007`, the only classical asymmetric primitive in TotalDrop's Cloudflare Workers — ephemeral Ed25519 endpoint challenge-response) to hybrid `Ed25519 + ML-DSA` once Cloudflare Workers WebCrypto (`crypto.subtle`) exposes FIPS 204 ML-DSA (`POAM-011`). |
| **End of 2027** | 100% of Cloudflare products & internal infrastructure post-quantum; PQC required from critical vendors | **Target (`POAM-002`, `POAM-003`, `POAM-008`):** Retire pre-PQC-TLS `TD0` fallback (`TlsPolicy::PostQuantumOnly`), finalize `TD1` PQ authentication (manifest signatures, QUIC RPK auth, CNSA 2.0 `ML-KEM-1024`/`ML-DSA-87` option), and align Ghost Ring accounts (`HKDF-SHA-384` + PQ auth) before shipping account code. |

## System Cryptographic Inventory

| ID | System / Surface | Internet-Facing | Long-Term (HNDL) | Key Establishment | Signatures | Symmetric / Hash | Status |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `SYS-001` | Transfer code PAKE (`cpace.rs`) | Yes | No (ephemeral) | CPace (ristretto255) | — | SHA-512, BLAKE3 | Ephemeral classical (`POAM-010`) |
| `SYS-002` | Rendezvous mailbox AEAD (`channel.rs`) | Yes | No | Derived from CPace ISK | — | ChaCha20-Poly1305 (256-bit), BLAKE3 | Implemented |
| `SYS-003` | Client `wss://` TLS 1.3 (`tls.rs`, `rendezvous.rs`) | Yes | **Yes** | `X25519MLKEM768`, `SecP384r1MLKEM1024`, fallback `P-384`/`X25519` | WebPKI TLS 1.3 (no cert pinning; `webpki-roots` MTC-ready) | `TLS13_AES_256_GCM_SHA384`, `TLS13_CHACHA20_POLY1305_SHA256` | PQ hybrid implemented (`POAM-004`, `POAM-008`) |
| `SYS-004` | Peer-to-peer QUIC / TLS 1.3 (`tls.rs`, `transport.rs`) | Yes | **Yes** | `X25519MLKEM768`, `SecP384r1MLKEM1024`, fallback `X25519`/`P-384` | Single-use Ed25519 RPK (RFC 7250) | `TLS13_AES_256_GCM_SHA384`, `TLS13_CHACHA20_POLY1305_SHA256`, `TLS13_AES_128_GCM_SHA256` (last; `rustls 0.23.47+` `quic_initial()`, server prefers 256-bit) | PQ hybrid defense-in-depth implemented (`POAM-008`) |
| `SYS-005` | Inner handshake (`secure.rs`, `identity.rs`) | Yes | **Yes** | Noise XXpsk3 (X25519) + FIPS 203 `ML-KEM-768` | `Ed25519 + ML-DSA-65` (v1 hybrid, `#721`); v0 Ed25519 legacy | ChaCha20-Poly1305 (256-bit), BLAKE2b-512, BLAKE3 | PQ hybrid implemented (`POAM-001`, `POAM-002`) |
| `SYS-006` | File STREAM encryption (`lib.rs`, `transfer.rs`) | Yes | **Yes** | 256-bit random `ContentKey` over PQ channel | Ed25519 manifest sig (v0) | ChaCha20-Poly1305 STREAM (256-bit), BLAKE3-256 | PQ-protected (`POAM-002`) |
| `SYS-007` | Relay challenge auth (`relay.rs`, `pair-core.ts`) | Yes | No (ephemeral) | — | Single-use Ed25519 (Workers `crypto.subtle`) | — | Ephemeral classical (`POAM-011`) |
| `SYS-008` | Self-hosted relay Caddy (`Caddyfile`) | Yes | **Yes** | `X25519MLKEM768` (Caddy >= 2.10), `P-384`, `X25519`, `P-256` (default while `curves` is commented out) | ECDSA P-384 ACME cert | TLS 1.3 only | CNSA 1.0 baseline (`POAM-005`) |
| `SYS-009` | Cloudflare edge (`totaldrop.app`, Workers) | Yes | **Yes** | `X25519MLKEM768` (always-on TLS 1.3 + Full Strict) | Cloudflare Universal SSL -> Q1/Q2 2027 MTC & PQ TLS (zero JWT/RSA/ECDSA in Workers) | TLS 1.3 (audited on deploy, ML-DSA/SLH-DSA ready) | Vendor dependency (`POAM-004`, `POAM-011`) |
| `SYS-010` | Linux releases (`linux-release.yml`) | Yes | No | — | Sigstore Fulcio ECDSA P-256; Flathub GPG | `SHA512SUMS` + `SHA256SUMS` | Vendor dependency (`POAM-006`, `POAM-007`) |
| `SYS-011` | Android releases (`android-release.yml`) | Yes | No | — | RSA-4096 upload key; Google Play App Signing; Sigstore | `SHA512SUMS` + `SHA256SUMS` | Vendor dependency (`POAM-006`, `POAM-007`) |
| `SYS-012` | Ghost Ring accounts (`docs/hesap.md`) | Yes | **Yes** | X-Wing (`X25519 + ML-KEM-768`), HPKE | `Ed25519 + ML-DSA-65` | 256-bit AEAD, `HKDF-SHA-256` -> `HKDF-SHA-384` | Design only (`POAM-003`) |
| `SYS-013` | STUN / PCP / NAT-PMP / UPnP | Yes | No | — | — | OS CSPRNG nonces | Isolated via `--relay-only` & pinned QUIC key |
| `SYS-014` | Offline links (`link.rs`, `store.rs`) | Yes | **Yes** | 256-bit `LinkKey` in URL `#` fragment (no asymmetric step) | — | ChaCha20-Poly1305 (`K_seal`, `EntryCipher`), BLAKE3 `derive_key`, HMAC-SHA-256 PoW, SHA-256 `delete_token` | Primitives implemented; store pending ADR 0028 |

## Plan of Action and Milestones (POA&M)

| ID | Component | Residual / Non-CNSA-2.0 Item | Criticality | Status | Mitigation & Path Forward | Target |
| --- | --- | --- | --- | --- | --- | --- |
| `POAM-001` | Device certificates (`SYS-005`) | Legacy v0 Ed25519 fallback & CNSA 2.0 `ML-DSA-87` evaluation | High | Interim mitigated | Hybrid `Ed25519 + ML-DSA-65` v1 certificates with anti-downgrade verification merged on `main` (`#42` / `#721`); retire legacy v0 acceptance and evaluate `ML-DSA-87` in `TD1` (ADR 0029). | `Q1 2027 / 1.0` |
| `POAM-002` | Inner `TD0` suite (`SYS-005`, `SYS-006`) | `ML-KEM-768` / `ChaCha20-Poly1305` / `BLAKE3` / Ed25519 manifests vs. CNSA 2.0 `ML-KEM-1024` / `ML-DSA-87` / `AES-256` / `SHA-384` | High | Planned | Outer QUIC/TLS 1.3 provides `X25519MLKEM768` / `SecP384r1MLKEM1024` + `AES-256-GCM-SHA384` defense-in-depth. Design `TD1` crypto agility & PQ auth (ADR 0029) on Cloudflare's 2027 schedule. | `End of 2027 / TD1` |
| `POAM-003` | Ghost Ring accounts (`SYS-012`) | `HKDF-SHA-256` in design doc | High | Planned | Upgrade `HKDF-SHA-256` to `HKDF-SHA-384`/`512` and evaluate `ML-KEM-1024`/`ML-DSA-87` before implementation. | `pre-accounts-code` |
| `POAM-004` | WebPKI & Cloudflare edge certs (`SYS-003`, `SYS-009`) | Public CA roots / Universal SSL certs still use ECDSA P-256 or RSA-2048 until Cloudflare Q1–Q2 2027 MTC & PQ TLS rollout | Medium | Monitored | Servers/CAs are untrusted for content confidentiality (E2E CPace + Noise + ML-KEM). No cert pinning in `rendezvous.rs`; keep `webpki-roots` current for Cloudflare Public CA / GlobalSign roots, track `rustls` MTC (`draft-ietf-plants-merkle-tree-certs` + TLS Trust Expressions), and audit with ML-DSA/SLH-DSA-ready `tls-audit.mjs` on every deploy. | `Q1–Q2 2027` |
| `POAM-005` | Self-hosted Caddy (`SYS-008`) | Debian 13 ships Caddy 2.6.2 (no `x25519mlkem768`) | Medium | Interim mitigated | `Caddyfile` enforces `protocols tls1.3` and `key_type p384`; operators can upgrade to Caddy >= 2.10 (`curves x25519mlkem768 secp384r1 x25519`) or front the relay with Cloudflare Tunnel (`cloudflared`) for immediate PQ transport. | `Caddy 2.10` |
| `POAM-006` | Sigstore provenance (`SYS-010`, `SYS-011`) | Fulcio uses keyless ECDSA P-256 | Medium | Monitored | Publish `SHA512SUMS` alongside `SHA256SUMS`; enable PQC Sigstore attestations once GitHub/Sigstore ship ML-DSA or LMS support. | `Upstream` |
| `POAM-007` | Store & Flathub signing (`SYS-010`, `SYS-011`) | Platform-controlled keys | Medium | Monitored | Android upload key is RSA-4096 (CNSA 1.0 compliant). Track Google Play and Flathub PQC signing support. | `Upstream` |
| `POAM-008` | Legacy `TD0` TLS fallback (`SYS-003`, `SYS-004`) | `SECP384R1`/`X25519` fallback allowed under `HybridPreferred` | Medium | Interim mitigated | `P-256` removed from both `wss://` and QUIC and `AES-128` removed from `wss://` (kept last on QUIC only for `rustls 0.23.47+` `quic_initial()`, with `ignore_client_order = true` preferring 256-bit suites); `TlsPolicy::PostQuantumOnly` available for strict fail-closed cutover after legacy beta retirement. | `End of 2027 / 1.0` |
| `POAM-009` | Community relay directory (`#43`, `relay_directory.rs`) | Ed25519-only directory signing | Low | Planned | Strictly opt-in; upgrade directory signing to hybrid `Ed25519 + ML-DSA` using the shipped `totaldrop-crypto` identity primitives (`#42` / `#721`). | `Q1 2027 / 1.0` |
| `POAM-010` | CPace PAKE (`SYS-001`) | Classical ristretto255 PAKE | Low | Monitored | Strictly ephemeral and interactive (non-HNDL), protected by outer PQ TLS 1.3. Track IETF CFRG PQ PAKE standardization. | `Future TD2` |
| `POAM-011` | Cloudflare Relay Worker auth (`SYS-007`, `pair-core.ts`) | Ephemeral Ed25519 endpoint challenge-response (`crypto.subtle`) | Medium | Monitored | Sole classical asymmetric primitive in TotalDrop's Cloudflare Workers (zero JWTs/RSA/ECDSA). Ephemeral/interactive and wrapped in PQ TLS 1.3; upgrade `/v1/relay` auth to hybrid `Ed25519 + ML-DSA` once Cloudflare Workers WebCrypto exposes FIPS 204 ML-DSA. | `Q2 2027` |

## Operator & Maintainer Verification Checklist

1. **CI policy & CBOM check (every PR):**
   ```sh
   node tools/check-crypto-inventory.mjs
   ```
2. **Self-hosted relay live weak-crypto check (Action 6):**
   ```sh
   node server/tools/tls-audit.mjs relay.example.org --check-tls12 --strict-pqc
   ```
3. **Cloudflare production dashboard settings (`totaldrop.app` zone):**
   - **SSL/TLS → Overview → SSL/TLS encryption:** fixed **Full (Strict)** (disable Automatic SSL/TLS mode so origin TLS cannot downgrade).
   - **SSL/TLS → Edge Certificates → Minimum TLS Version:** set to **TLS 1.3** (and confirm **TLS 1.3** is enabled). Visitor-to-Cloudflare edge `X25519MLKEM768` (`0x11EC`) is enabled automatically by Cloudflare on all TLS 1.3 connections with no separate Edge Certificates toggle.
   - **SSL/TLS → Overview → Origin connection & post-quantum encryption:** confirm **Automatic key exchange** is **On** (default; prefers `X25519MLKEM768` on outbound TLS 1.3 connections without breaking non-PQC destinations).
   - Post-deploy verification runs automatically via `node server/tools/probe.mjs <target>` in `.github/workflows/deploy.yml`, logging negotiated TLS version, cipher suite, key exchange group, TLS 1.2 rejection status, and leaf certificate strength (including FIPS 204 ML-DSA and FIPS 205 SLH-DSA post-quantum certificates).
