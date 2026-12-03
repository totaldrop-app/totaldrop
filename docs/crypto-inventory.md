# Cryptographic Inventory & Post-Quantum Transition Plan (NSA PP-26-4956)

This document is TotalDrop's authoritative cryptographic inventory (CBOM) and
Plan of Action and Milestones (POA&M), aligned with NSA Cybersecurity Advisory
**PP-26-4956 (December 2026 Ver 1.0)**, *Immediate Actions to Push Toward
Post-Quantum*, CNSS Policy 15 (**CNSA 2.0 / CNSA 1.0**), and **IETF RFC 10024**.

The machine-checked counterpart lives in
[crypto-inventory.json](crypto-inventory.json) and is validated in CI by
`node tools/check-crypto-inventory.mjs`. Architectural decisions for protocol
evolution live in
[ADR 0022](kararlar/0022-pqc-tls-and-cnsa2-alignment.md).

## Alignment with NSA PP-26-4956 Immediate Actions

| NSA Action | Status in TotalDrop | Enforcement / Verification |
| --- | --- | --- |
| **1. Inventory cryptography** | Complete | [crypto-inventory.json](crypto-inventory.json) + CI guard `tools/check-crypto-inventory.mjs` |
| **2. Move TLS to TLS 1.3 + approved profiles & RFC 10024 hybrid KX** | Implemented | `crates/totaldrop-core/src/tls.rs` (`X25519MLKEM768` + `SecP384r1MLKEM1024`, 256-bit AEAD only, no `P-256`, no `AES-128`, no TLS 1.2); `server/totaldrop-relay/deploy/Caddyfile` |
| **3. Stand up / verify PQC-ready CAs & roots (RSA >= 3K / P-384)** | Interim + POA&M | Self-hosted Caddy uses `key_type p384`; Android upload key uses RSA-4096; public WebPKI roots tracked via `webpki-roots` & `POAM-004` |
| **4. Replace / reconfigure certs, PKI & code signing** | In progress + POA&M | Hybrid `Ed25519 + ML-DSA-65` device certs in PR #721 (`#42`); `SHA512SUMS` added alongside `SHA256SUMS`; Sigstore/Play/Flathub tracked in `POAM-006`/`POAM-007` |
| **5. Update software & disable non-PQC defaults** | Implemented | `ml-kem 0.3` + `rustls 0.23` + `ring 0.17` upgraded to PQ-first defaults (`TlsPolicy::HybridPreferred` and fail-closed `TlsPolicy::PostQuantumOnly`), weak defaults removed |
| **6. Triage non-upgradable systems & add live weak-crypto detection** | Implemented | `server/tools/tls-audit.mjs` + `server/tools/probe.mjs` post-deploy TLS & TLS 1.2 rejection audit; `NegotiatedTls` core inspection API in `totaldrop-core`; `fuzz/fuzz_targets/tls_hybrid_kx.rs` cargo-fuzz harness; 10-item POA&M below |

## System Cryptographic Inventory

| ID | System / Surface | Internet-Facing | Long-Term (HNDL) | Key Establishment | Signatures | Symmetric / Hash | Status |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `SYS-001` | Transfer code PAKE (`cpace.rs`) | Yes | No (ephemeral) | CPace (ristretto255) | — | SHA-512, BLAKE3 | Ephemeral classical (`POAM-010`) |
| `SYS-002` | Rendezvous mailbox AEAD (`channel.rs`) | Yes | No | Derived from CPace ISK | — | ChaCha20-Poly1305 (256-bit), BLAKE3 | Implemented |
| `SYS-003` | Client `wss://` TLS 1.3 (`tls.rs`, `rendezvous.rs`) | Yes | **Yes** | `X25519MLKEM768`, `SecP384r1MLKEM1024`, fallback `P-384`/`X25519` | WebPKI TLS 1.3 | `TLS13_AES_256_GCM_SHA384`, `TLS13_CHACHA20_POLY1305_SHA256` | PQ hybrid implemented (`POAM-004`, `POAM-008`) |
| `SYS-004` | Peer-to-peer QUIC / TLS 1.3 (`tls.rs`, `transport.rs`) | Yes | **Yes** | `SecP384r1MLKEM1024`, `X25519MLKEM768`, fallback `P-384`/`X25519` | Single-use Ed25519 RPK (RFC 7250) | `TLS13_AES_256_GCM_SHA384`, `TLS13_CHACHA20_POLY1305_SHA256` | PQ hybrid (ML-KEM-1024) implemented (`POAM-008`) |
| `SYS-005` | Inner handshake (`secure.rs`, `identity.rs`) | Yes | **Yes** | Noise XXpsk3 (X25519) + FIPS 203 `ML-KEM-768` | Ed25519 (v0); `Ed25519 + ML-DSA-65` (PR #721) | ChaCha20-Poly1305 (256-bit), BLAKE2b-512, BLAKE3 | PQ hybrid (`POAM-001`, `POAM-002`) |
| `SYS-006` | File STREAM encryption (`lib.rs`, `transfer.rs`) | Yes | **Yes** | 256-bit random `ContentKey` over PQ channel | Ed25519 manifest sig (v0) | ChaCha20-Poly1305 STREAM (256-bit), BLAKE3-256 | PQ-protected (`POAM-002`) |
| `SYS-007` | Relay challenge auth (`relay.rs`, `pair.ts`) | Yes | No (ephemeral) | — | Single-use Ed25519 | — | Ephemeral classical (`POAM-010`) |
| `SYS-008` | Self-hosted relay Caddy (`Caddyfile`) | Yes | **Yes** | `X25519MLKEM768` (Caddy >= 2.10), `P-384`, `X25519` | ECDSA P-384 ACME cert | TLS 1.3 only | CNSA 1.0 baseline (`POAM-005`) |
| `SYS-009` | Cloudflare edge (`totaldrop.app`, Workers) | Yes | **Yes** | `X25519MLKEM768`, `X25519`, `P-384` | Cloudflare Universal SSL | TLS 1.3 (audited on deploy) | Vendor dependency (`POAM-004`) |
| `SYS-010` | Linux releases (`linux-release.yml`) | Yes | No | — | Sigstore Fulcio ECDSA P-256; Flathub GPG | `SHA512SUMS` + `SHA256SUMS` | Vendor dependency (`POAM-006`, `POAM-007`) |
| `SYS-011` | Android releases (`android-release.yml`) | Yes | No | — | RSA-4096 upload key; Google Play App Signing; Sigstore | `SHA512SUMS` + `SHA256SUMS` | Vendor dependency (`POAM-006`, `POAM-007`) |
| `SYS-012` | Ghost Ring accounts (`docs/hesap.md`) | Yes | **Yes** | X-Wing (`X25519 + ML-KEM-768`), HPKE | `Ed25519 + ML-DSA-65` | 256-bit AEAD, `HKDF-SHA-256` -> `HKDF-SHA-384` | Design only (`POAM-003`) |
| `SYS-013` | STUN / PCP / NAT-PMP / UPnP | Yes | No | — | — | OS CSPRNG nonces | Isolated via `--relay-only` & pinned QUIC key |

## Plan of Action and Milestones (POA&M)

| ID | Component | Residual / Non-CNSA-2.0 Item | Criticality | Status | Mitigation & Path Forward | Target |
| --- | --- | --- | --- | --- | --- | --- |
| `POAM-001` | Device certificates (`SYS-005`) | v0 uses Ed25519 only | High | In progress | PR #721 (`#42`) adds hybrid `Ed25519 + ML-DSA-65`; evaluate `ML-DSA-87` in `TD1` (ADR 0022). | `1.0` |
| `POAM-002` | Inner `TD0` suite (`SYS-005`, `SYS-006`) | `ML-KEM-768` / `ChaCha20-Poly1305` / `BLAKE3` vs. CNSA 2.0 `ML-KEM-1024` / `AES-256` / `SHA-384` | High | Planned | Outer QUIC/TLS 1.3 already provides `SecP384r1MLKEM1024` + `AES-256-GCM-SHA384`. Design `TD1` crypto agility (ADR 0022). | `1.x` |
| `POAM-003` | Ghost Ring accounts (`SYS-012`) | `HKDF-SHA-256` in design doc | High | Planned | Upgrade `HKDF-SHA-256` to `HKDF-SHA-384`/`512` and evaluate `ML-KEM-1024`/`ML-DSA-87` before implementation. | `pre-accounts-code` |
| `POAM-004` | WebPKI & Cloudflare edge certs (`SYS-003`, `SYS-009`) | Public CA roots / Universal SSL certs still use ECDSA P-256 or RSA-2048 | Medium | Monitored | Servers/CAs are untrusted for content confidentiality (E2E CPace + Noise + ML-KEM). Keep `webpki-roots` current, enforce Cloudflare TLS 1.3 + `X25519MLKEM768`, and audit on every deploy via `probe.mjs`. | Continuous |
| `POAM-005` | Self-hosted Caddy (`SYS-008`) | Debian 13 ships Caddy 2.6.2 (no `x25519mlkem768`) | Medium | Interim mitigated | `Caddyfile` enforces `protocols tls1.3` and `key_type p384`; document upgrade to Caddy >= 2.10 with `curves x25519mlkem768 secp384r1 x25519`. | Caddy 2.10 |
| `POAM-006` | Sigstore provenance (`SYS-010`, `SYS-011`) | Fulcio uses keyless ECDSA P-256 | Medium | Monitored | Publish `SHA512SUMS` alongside `SHA256SUMS`; enable PQC Sigstore attestations once GitHub/Sigstore ship ML-DSA or LMS support. | Upstream |
| `POAM-007` | Store & Flathub signing (`SYS-010`, `SYS-011`) | Platform-controlled keys | Medium | Monitored | Android upload key is RSA-4096 (CNSA 1.0 compliant). Track Google Play and Flathub PQC signing support. | Upstream |
| `POAM-008` | Legacy `TD0` TLS fallback (`SYS-003`, `SYS-004`) | `SECP384R1`/`X25519` fallback allowed under `HybridPreferred` | Medium | Interim mitigated | `AES-128` and `P-256` removed immediately; `TlsPolicy::PostQuantumOnly` available for strict fail-closed cutover after legacy beta retirement. | `1.0` |
| `POAM-009` | Community relay directory (`#43`, PR #722) | Ed25519-only directory signing | Low | Planned | Strictly opt-in; upgrade to hybrid `Ed25519 + ML-DSA` after `#42` merges. | `1.0` |
| `POAM-010` | CPace PAKE & relay auth (`SYS-001`, `SYS-007`) | Classical ristretto255 / ephemeral Ed25519 | Low | Monitored | Strictly ephemeral and interactive (non-HNDL), protected by outer PQ TLS 1.3. Track IETF CFRG PQ PAKE standardization. | Future `TD2` |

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
   - **SSL/TLS → Edge Certificates → Minimum TLS Version:** set to **TLS 1.3** (and confirm **TLS 1.3** is enabled). Visitor-to-Cloudflare edge `X25519MLKEM768` (`0x11EC`) is enabled automatically by Cloudflare on all TLS 1.3 connections with no separate Edge Certificates toggle.
   - **SSL/TLS → Overview → Origin connection & post-quantum encryption:** confirm **Automatic key exchange** is **On** (default; prefers `X25519MLKEM768` on outbound TLS 1.3 connections without breaking non-PQC destinations).
   - Post-deploy verification runs automatically via `node server/tools/probe.mjs <target>` in `.github/workflows/deploy.yml`, logging negotiated TLS version, cipher suite, key exchange group, TLS 1.2 rejection status, and leaf certificate strength.
