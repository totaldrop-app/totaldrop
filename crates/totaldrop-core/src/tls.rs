// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Hardened TLS 1.3 cryptography profile with IETF RFC 10024 post-quantum
//! hybrid key exchange (`X25519MLKEM768` and `SecP384r1MLKEM1024`).
//!
//! Aligned with NSA Cybersecurity Advisory PP-26-4956 (December 2026,
//! *Immediate Actions to Push Toward Post-Quantum*), CNSA 2.0 / CNSA 1.0,
//! and IETF RFC 10024:
//!
//! - **TLS 1.3 only** (no TLS 1.2 or earlier).
//! - **256-bit AEAD cipher suites preferred (WebSocket: 256-bit only):**
//!   `TLS13_AES_256_GCM_SHA384` (CNSA 2.0 preferred) and
//!   `TLS13_CHACHA20_POLY1305_SHA256`. `websocket_provider` excludes
//!   `TLS13_AES_128_GCM_SHA256` completely. `quic_provider` appends
//!   `TLS13_AES_128_GCM_SHA256` last solely because `rustls 0.23.47+`
//!   (`provider.quic_initial()`) requires it in `cipher_suites` for RFC 9001
//!   section 5.2 Initial packets even when Quinn receives `with_initial`; paired
//!   with `server_tls.ignore_client_order = true`, peer-to-peer TotalDrop QUIC
//!   always negotiates `TLS13_AES_256_GCM_SHA384`, and inner payloads stay
//!   encrypted with 256-bit `Noise_XXpsk3` + `ML-KEM-768`.
//! - **RFC 10024 PQ/T hybrid key exchange preferred:** `X25519MLKEM768`
//!   (`0x11EC`) and `SecP384r1MLKEM1024` (`0x11ED`, combining CNSA 2.0
//!   ML-KEM-1024 with CNSA 1.0 P-384). Weak/legacy `SECP256R1` (P-256) and
//!   finite-field DH groups are removed.
//! - **Zero new dependencies, `#![forbid(unsafe_code)]`:** composes the
//!   workspace's audited `rustls::crypto::ring` classical groups with
//!   `totaldrop_crypto::kem` (FIPS 203 `ml-kem`).

use std::fmt;
use std::sync::Arc;

use rustls::crypto::{
    ActiveKeyExchange, CompletedKeyExchange, CryptoProvider, SharedSecret, SupportedKxGroup,
};
use rustls::ffdhe_groups::FfdheGroup;
use rustls::{
    CipherSuite, CommonState, Error, NamedGroup, PeerMisbehaved, ProtocolVersion,
    SupportedCipherSuite,
};
use totaldrop_crypto::kem::{
    MLKEM768_CIPHERTEXT_SIZE, MLKEM768_ENCAP_KEY_SIZE, MLKEM1024_CIPHERTEXT_SIZE,
    MLKEM1024_ENCAP_KEY_SIZE, MlKem768KeyPair, MlKem1024KeyPair, mlkem768_encapsulate,
    mlkem1024_encapsulate,
};
use zeroize::Zeroizing;

/// IANA TLS Supported Groups code point for RFC 10024 `X25519MLKEM768`
/// (`4588` / `0x11EC`), combining FIPS 203 ML-KEM-768 with X25519.
pub const X25519MLKEM768_CODEPOINT: u16 = 0x11ec;

/// IANA TLS Supported Groups code point for RFC 10024 `SecP384r1MLKEM1024`
/// (`4589` / `0x11ED`), combining NIST P-384 ECDHE with FIPS 203 ML-KEM-1024.
pub const SECP384R1MLKEM1024_CODEPOINT: u16 = 0x11ed;

/// `rustls::NamedGroup` value for RFC 10024 `SecP384r1MLKEM1024` (`0x11ED`),
/// constructed via `NamedGroup::from` so upgrading `rustls` to a release with
/// a dedicated enum variant preserves exact equality.
pub fn secp384r1mlkem1024_group() -> NamedGroup {
    NamedGroup::from(SECP384R1MLKEM1024_CODEPOINT)
}

const X25519_SHARE_LEN: usize = 32;
const SECP384R1_SHARE_LEN: usize = 97;

const INVALID_KEY_SHARE: Error = Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare);

/// Approved TLS 1.3 cipher suites (256-bit keys only; `AES_128_GCM_SHA256` and
/// all TLS 1.2 suites are excluded).
pub const APPROVED_TLS13_CIPHER_SUITES: &[SupportedCipherSuite] = &[
    rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384,
    rustls::crypto::ring::cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
];

/// Controls whether classical TLS 1.3 key exchange (`SECP384R1`, `X25519`) is
/// permitted as a fallback when a remote peer or relay does not yet support
/// RFC 10024 post-quantum hybrid groups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TlsPolicy {
    /// Prefer RFC 10024 PQ hybrid key exchange, allowing fallback to strong
    /// classical groups (`SECP384R1`, `X25519`) for interoperability with
    /// older TotalDrop clients and non-PQC relays. `SECP256R1` is never offered
    /// on WebSocket TLS or QUIC. `AES_128_GCM_SHA256` is never offered on
    /// WebSocket TLS; on QUIC it is placed last only because `rustls 0.23.47+`
    /// requires it in `provider.cipher_suites` for RFC 9001 Initial packets.
    #[default]
    HybridPreferred,
    /// Exclusively permit RFC 10024 PQ hybrid key exchange (`X25519MLKEM768`
    /// and `SecP384r1MLKEM1024`). Handshakes with classical-only peers fail
    /// closed, and no classical component key share is offered.
    PostQuantumOnly,
}

/// Key exchange group negotiated by a completed TLS 1.3 handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlsKeyExchange {
    /// RFC 10024 `SecP384r1MLKEM1024` (`0x11ED`): CNSA 2.0 ML-KEM-1024 + P-384.
    SecP384r1MlKem1024,
    /// RFC 10024 `X25519MLKEM768` (`0x11EC`): ML-KEM-768 + X25519.
    X25519MlKem768,
    /// Classical NIST P-384 (`0x0018`, CNSA 1.0).
    SecP384r1,
    /// Classical X25519 (`0x001D`).
    X25519,
    /// Any other IANA `NamedGroup` code point.
    Other(u16),
}

impl TlsKeyExchange {
    /// Map a `rustls::NamedGroup` to a classified [`TlsKeyExchange`].
    pub fn from_named_group(group: NamedGroup) -> Self {
        match u16::from(group) {
            SECP384R1MLKEM1024_CODEPOINT => Self::SecP384r1MlKem1024,
            X25519MLKEM768_CODEPOINT => Self::X25519MlKem768,
            0x0018 => Self::SecP384r1,
            0x001d => Self::X25519,
            other => Self::Other(other),
        }
    }

    /// True if this group provides post-quantum hybrid key agreement.
    pub const fn is_post_quantum(self) -> bool {
        matches!(self, Self::SecP384r1MlKem1024 | Self::X25519MlKem768)
    }

    /// Stable ASCII name suitable for diagnostics and telemetry.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SecP384r1MlKem1024 => "SecP384r1MLKEM1024",
            Self::X25519MlKem768 => "X25519MLKEM768",
            Self::SecP384r1 => "secp384r1",
            Self::X25519 => "X25519",
            Self::Other(_) => "other",
        }
    }
}

/// Summary of the cryptographic parameters negotiated on a live TLS connection,
/// supporting detection of residual non-PQC or weak transport cryptography.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NegotiatedTls {
    /// Negotiated TLS version string (`"TLSv1.3"` for compliant connections).
    pub protocol: &'static str,
    /// Negotiated cipher suite identifier.
    pub cipher_suite: &'static str,
    /// Negotiated key exchange group, if reported by `rustls`.
    pub key_exchange: Option<TlsKeyExchange>,
}

impl NegotiatedTls {
    /// Inspect a completed `rustls` client or server connection.
    pub fn from_connection(conn: &CommonState) -> Self {
        let protocol = match conn.protocol_version() {
            Some(ProtocolVersion::TLSv1_3) => "TLSv1.3",
            Some(ProtocolVersion::TLSv1_2) => "TLSv1.2",
            Some(_) => "other",
            None => "none",
        };
        let cipher_suite = match conn.negotiated_cipher_suite().map(|s| s.suite()) {
            Some(CipherSuite::TLS13_AES_256_GCM_SHA384) => "TLS13_AES_256_GCM_SHA384",
            Some(CipherSuite::TLS13_CHACHA20_POLY1305_SHA256) => "TLS13_CHACHA20_POLY1305_SHA256",
            Some(CipherSuite::TLS13_AES_128_GCM_SHA256) => "TLS13_AES_128_GCM_SHA256",
            Some(_) => "other",
            None => "none",
        };
        let key_exchange = conn
            .negotiated_key_exchange_group()
            .map(|g| TlsKeyExchange::from_named_group(g.name()));
        Self {
            protocol,
            cipher_suite,
            key_exchange,
        }
    }

    /// True if the connection negotiated an RFC 10024 post-quantum hybrid group.
    pub const fn is_post_quantum(&self) -> bool {
        matches!(
            self.key_exchange,
            Some(TlsKeyExchange::SecP384r1MlKem1024 | TlsKeyExchange::X25519MlKem768)
        )
    }

    /// True if the connection negotiated the CNSA 2.0 cipher suite
    /// (`TLS13_AES_256_GCM_SHA384`).
    pub fn is_cnsa2_cipher(&self) -> bool {
        self.cipher_suite == "TLS13_AES_256_GCM_SHA384"
    }

    /// True if the connection is known to have fallen back to classical-only
    /// key exchange (returns `false` when the peer group was not reported).
    pub const fn has_residual_classical_only_kx(&self) -> bool {
        matches!(
            self.key_exchange,
            Some(TlsKeyExchange::SecP384r1 | TlsKeyExchange::X25519)
        )
    }

    /// True if the negotiated protocol, cipher, or key exchange falls below
    /// TotalDrop's minimum approved TLS 1.3 256-bit security floor.
    pub fn is_weak_or_legacy(&self) -> bool {
        let approved_cipher = matches!(
            self.cipher_suite,
            "TLS13_AES_256_GCM_SHA384" | "TLS13_CHACHA20_POLY1305_SHA256"
        );
        let approved_kx = matches!(
            self.key_exchange,
            Some(
                TlsKeyExchange::SecP384r1MlKem1024
                    | TlsKeyExchange::X25519MlKem768
                    | TlsKeyExchange::SecP384r1
                    | TlsKeyExchange::X25519
            )
        );
        self.protocol != "TLSv1.3" || !approved_cipher || !approved_kx
    }
}

/// Hardened `rustls::CryptoProvider` for `wss://` connections to rendezvous
/// and relay servers.
///
/// Offers `X25519MLKEM768` first for 1-RTT interoperability with Cloudflare
/// and Caddy >= 2.10, followed by CNSA 2.0 `SecP384r1MLKEM1024`. Under
/// [`TlsPolicy::HybridPreferred`], falls back to `SECP384R1` and `X25519`;
/// under [`TlsPolicy::PostQuantumOnly`], refuses classical-only servers.
pub fn websocket_provider(policy: TlsPolicy) -> Arc<CryptoProvider> {
    let kx_groups: Vec<&'static dyn SupportedKxGroup> = match policy {
        TlsPolicy::HybridPreferred => vec![
            X25519MLKEM768,
            SECP384R1MLKEM1024,
            rustls::crypto::ring::kx_group::SECP384R1,
            rustls::crypto::ring::kx_group::X25519,
        ],
        TlsPolicy::PostQuantumOnly => vec![X25519MLKEM768_STRICT, SECP384R1MLKEM1024_STRICT],
    };
    build_provider(kx_groups)
}

/// Hardened `rustls::CryptoProvider` for peer-to-peer QUIC/TLS 1.3 endpoints.
///
/// Offers `X25519MLKEM768` (`0x11EC`, 1,216 B client share) first so QUIC
/// Initial packets stay smaller while still providing post-quantum hybrid
/// defense-in-depth on the outer transport alongside the inner `TD0`
/// `Noise_XXpsk3 + ML-KEM-768` session. Offers `SecP384r1MLKEM1024` (`0x11ED`)
/// second for CNSA 2.0 peers. Under [`TlsPolicy::HybridPreferred`], the
/// classical `X25519` component is advertised alongside `X25519MLKEM768` (with
/// `SECP384R1` also enabled) so older `TD0` clients still connect in 1-RTT
/// without a `HelloRetryRequest`.
pub fn quic_provider(policy: TlsPolicy) -> Arc<CryptoProvider> {
    let kx_groups: Vec<&'static dyn SupportedKxGroup> = match policy {
        TlsPolicy::HybridPreferred => vec![
            X25519MLKEM768,
            SECP384R1MLKEM1024,
            rustls::crypto::ring::kx_group::X25519,
            rustls::crypto::ring::kx_group::SECP384R1,
        ],
        TlsPolicy::PostQuantumOnly => vec![X25519MLKEM768_STRICT, SECP384R1MLKEM1024_STRICT],
    };
    let mut provider =
        Arc::try_unwrap(build_provider(kx_groups)).unwrap_or_else(|arc| (*arc).clone());
    // rustls 0.23.47+ (#3472, #3489) checks provider.cipher_suites unconditionally
    // inside rustls::quic::{Client,Server}Connection::new for RFC 9001 section 5.2
    // Initial packet protection, even when Quinn is constructed with with_initial.
    // Keep it last so server_tls.ignore_client_order = true always prefers
    // TLS13_AES_256_GCM_SHA384 then TLS13_CHACHA20_POLY1305_SHA256.
    provider
        .cipher_suites
        .push(rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256);
    Arc::new(provider)
}

/// Seed a `CryptoProvider` from `rustls::crypto::ring`.
///
/// `rustls` 0.23.48 deprecated `ring::default_provider()` because `ring` lacks
/// built-in post-quantum key-exchange groups. `build_provider` immediately
/// replaces `cipher_suites` and `kx_groups` with our RFC 10024 PQ hybrid
/// profile (`X25519MLKEM768` / `SecP384r1MLKEM1024` via `totaldrop-crypto`),
/// using `ring` only for its private `SecureRandom`, `KeyProvider`, and
/// signature-verification tables so every cross-compilation target stays free
/// of `aws-lc-sys` build dependencies.
// rustls 0.23.48 deprecated `rustls::crypto::ring::default_provider()` in favor of
// `aws-lc-rs`; keep `ring` until a separate ADR evaluates any cross-build migration (#851).
#[allow(deprecated)]
fn ring_base_provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Classical stock `*ring*` provider, exposed only to crate unit tests that
/// verify backwards compatibility and fail-closed rejection against legacy
/// non-PQC peers.
#[cfg(test)]
pub(crate) fn classical_ring_provider() -> CryptoProvider {
    ring_base_provider()
}

fn build_provider(kx_groups: Vec<&'static dyn SupportedKxGroup>) -> Arc<CryptoProvider> {
    let mut provider = ring_base_provider();
    provider.cipher_suites = APPROVED_TLS13_CIPHER_SUITES.to_vec();
    provider.kx_groups = kx_groups;
    Arc::new(provider)
}

/// The RFC 9001 section 5.2 QUIC Initial packet obfuscation suite
/// (`TLS13_AES_128_GCM_SHA256`), supplied explicitly to Quinn via
/// `with_initial` alongside its lowest-priority entry in [`quic_provider`]
/// required by `rustls 0.23.47+`.
pub fn quic_initial_suite() -> core::result::Result<rustls::quic::Suite, crate::error::Error> {
    rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256
        .tls13()
        .and_then(|suite| suite.quic_suite())
        .ok_or_else(|| crate::error::Error::Connect("missing RFC 9001 QUIC initial suite".into()))
}

/// RFC 10024 `X25519MLKEM768` (`0x11EC`) hybrid key exchange (with classical
/// `X25519` component optimization enabled for `HybridPreferred`).
pub static X25519MLKEM768: &dyn SupportedKxGroup = &HybridKx {
    codepoint: X25519MLKEM768_CODEPOINT,
    classical: rustls::crypto::ring::kx_group::X25519,
    kem: KemKind::MlKem768,
    layout: HybridLayout {
        classical_share_len: X25519_SHARE_LEN,
        pq_client_share_len: MLKEM768_ENCAP_KEY_SIZE,
        pq_server_share_len: MLKEM768_CIPHERTEXT_SIZE,
        // RFC 10024 section 4.1-4.3: ML-KEM-768 precedes X25519.
        post_quantum_first: true,
    },
    advertise_classical_component: true,
};

/// RFC 10024 `X25519MLKEM768` (`0x11EC`) for [`TlsPolicy::PostQuantumOnly`]
/// (never advertises a standalone classical component key share).
pub static X25519MLKEM768_STRICT: &dyn SupportedKxGroup = &HybridKx {
    codepoint: X25519MLKEM768_CODEPOINT,
    classical: rustls::crypto::ring::kx_group::X25519,
    kem: KemKind::MlKem768,
    layout: HybridLayout {
        classical_share_len: X25519_SHARE_LEN,
        pq_client_share_len: MLKEM768_ENCAP_KEY_SIZE,
        pq_server_share_len: MLKEM768_CIPHERTEXT_SIZE,
        post_quantum_first: true,
    },
    advertise_classical_component: false,
};

/// RFC 10024 `SecP384r1MLKEM1024` (`0x11ED`) hybrid key exchange (with
/// classical `SECP384R1` component optimization enabled for `HybridPreferred`).
pub static SECP384R1MLKEM1024: &dyn SupportedKxGroup = &HybridKx {
    codepoint: SECP384R1MLKEM1024_CODEPOINT,
    classical: rustls::crypto::ring::kx_group::SECP384R1,
    kem: KemKind::MlKem1024,
    layout: HybridLayout {
        classical_share_len: SECP384R1_SHARE_LEN,
        pq_client_share_len: MLKEM1024_ENCAP_KEY_SIZE,
        pq_server_share_len: MLKEM1024_CIPHERTEXT_SIZE,
        // RFC 10024 section 4.1-4.3: secp384r1 precedes ML-KEM-1024.
        post_quantum_first: false,
    },
    advertise_classical_component: true,
};

/// RFC 10024 `SecP384r1MLKEM1024` (`0x11ED`) for [`TlsPolicy::PostQuantumOnly`]
/// (never advertises a standalone classical component key share).
pub static SECP384R1MLKEM1024_STRICT: &dyn SupportedKxGroup = &HybridKx {
    codepoint: SECP384R1MLKEM1024_CODEPOINT,
    classical: rustls::crypto::ring::kx_group::SECP384R1,
    kem: KemKind::MlKem1024,
    layout: HybridLayout {
        classical_share_len: SECP384R1_SHARE_LEN,
        pq_client_share_len: MLKEM1024_ENCAP_KEY_SIZE,
        pq_server_share_len: MLKEM1024_CIPHERTEXT_SIZE,
        post_quantum_first: false,
    },
    advertise_classical_component: false,
};

#[derive(Clone, Copy, Debug)]
enum KemKind {
    MlKem768,
    MlKem1024,
}

enum ActiveKem {
    MlKem768(MlKem768KeyPair),
    MlKem1024(MlKem1024KeyPair),
}

impl ActiveKem {
    fn start(kind: KemKind) -> Result<Self, Error> {
        match kind {
            KemKind::MlKem768 => MlKem768KeyPair::generate()
                .map(Self::MlKem768)
                .map_err(|_| Error::FailedToGetRandomBytes),
            KemKind::MlKem1024 => MlKem1024KeyPair::generate()
                .map(Self::MlKem1024)
                .map_err(|_| Error::FailedToGetRandomBytes),
        }
    }

    fn encapsulation_key(&self) -> &[u8] {
        match self {
            Self::MlKem768(kp) => kp.encapsulation_key(),
            Self::MlKem1024(kp) => kp.encapsulation_key(),
        }
    }

    fn decapsulate(&self, ciphertext: &[u8]) -> Result<Zeroizing<[u8; 32]>, Error> {
        let ss = match self {
            Self::MlKem768(kp) => kp.decapsulate(ciphertext),
            Self::MlKem1024(kp) => kp.decapsulate(ciphertext),
        };
        ss.map_err(|_| INVALID_KEY_SHARE)
    }

    fn encapsulate(kind: KemKind, peer_ek: &[u8]) -> Result<(Vec<u8>, Zeroizing<[u8; 32]>), Error> {
        let res = match kind {
            KemKind::MlKem768 => mlkem768_encapsulate(peer_ek),
            KemKind::MlKem1024 => mlkem1024_encapsulate(peer_ek),
        };
        match res {
            Ok((ct, ss)) => Ok((ct, ss)),
            Err(totaldrop_crypto::Error::Random) => Err(Error::FailedToGetRandomBytes),
            Err(_) => Err(INVALID_KEY_SHARE),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct HybridLayout {
    classical_share_len: usize,
    pq_client_share_len: usize,
    pq_server_share_len: usize,
    post_quantum_first: bool,
}

impl HybridLayout {
    fn split_client_share<'a>(&self, share: &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
        self.split(share, self.pq_client_share_len)
    }

    fn split_server_share<'a>(&self, share: &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
        self.split(share, self.pq_server_share_len)
    }

    /// Returns `(pq_part, classical_part)` if `share` has the exact expected length.
    fn split<'a>(&self, share: &'a [u8], pq_len: usize) -> Option<(&'a [u8], &'a [u8])> {
        let expected = self.classical_share_len.checked_add(pq_len)?;
        if share.len() != expected {
            return None;
        }
        if self.post_quantum_first {
            share.split_at_checked(pq_len)
        } else {
            let (classical, pq) = share.split_at_checked(self.classical_share_len)?;
            Some((pq, classical))
        }
    }

    fn concat(&self, pq: &[u8], classical: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(pq.len().saturating_add(classical.len()));
        if self.post_quantum_first {
            out.extend_from_slice(pq);
            out.extend_from_slice(classical);
        } else {
            out.extend_from_slice(classical);
            out.extend_from_slice(pq);
        }
        out
    }
}

struct HybridKx {
    codepoint: u16,
    classical: &'static dyn SupportedKxGroup,
    kem: KemKind,
    layout: HybridLayout,
    advertise_classical_component: bool,
}

impl fmt::Debug for HybridKx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(TlsKeyExchange::from_named_group(NamedGroup::from(self.codepoint)).as_str())
    }
}

impl SupportedKxGroup for HybridKx {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let classical = self.classical.start()?;
        let pq = ActiveKem::start(self.kem)?;
        let combined_pub_key = self
            .layout
            .concat(pq.encapsulation_key(), classical.pub_key());
        Ok(Box::new(ActiveHybridKx {
            codepoint: self.codepoint,
            classical,
            pq,
            layout: self.layout,
            combined_pub_key,
            advertise_classical_component: self.advertise_classical_component,
        }))
    }

    fn start_and_complete(&self, client_share: &[u8]) -> Result<CompletedKeyExchange, Error> {
        let (pq_share, classical_share) = self
            .layout
            .split_client_share(client_share)
            .ok_or(INVALID_KEY_SHARE)?;
        let classical = self.classical.start_and_complete(classical_share)?;
        let (pq_ct, pq_ss) = ActiveKem::encapsulate(self.kem, pq_share)?;

        let pub_key = self.layout.concat(&pq_ct, &classical.pub_key);
        let secret = SharedSecret::from(
            self.layout
                .concat(pq_ss.as_ref(), classical.secret.secret_bytes()),
        );
        Ok(CompletedKeyExchange {
            group: NamedGroup::from(self.codepoint),
            pub_key,
            secret,
        })
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn name(&self) -> NamedGroup {
        NamedGroup::from(self.codepoint)
    }

    fn fips(&self) -> bool {
        false
    }

    fn usable_for_version(&self, version: ProtocolVersion) -> bool {
        version == ProtocolVersion::TLSv1_3
    }
}

struct ActiveHybridKx {
    codepoint: u16,
    classical: Box<dyn ActiveKeyExchange>,
    pq: ActiveKem,
    layout: HybridLayout,
    combined_pub_key: Vec<u8>,
    advertise_classical_component: bool,
}

impl ActiveKeyExchange for ActiveHybridKx {
    fn complete(self: Box<Self>, peer_pub_key: &[u8]) -> Result<SharedSecret, Error> {
        let (pq_ct, classical_share) = self
            .layout
            .split_server_share(peer_pub_key)
            .ok_or(INVALID_KEY_SHARE)?;
        let classical_ss = self.classical.complete(classical_share)?;
        let pq_ss = self.pq.decapsulate(pq_ct)?;
        let combined = self
            .layout
            .concat(pq_ss.as_ref(), classical_ss.secret_bytes());
        Ok(SharedSecret::from(combined))
    }

    fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> {
        self.advertise_classical_component
            .then(|| (self.classical.group(), self.classical.pub_key()))
    }

    fn complete_hybrid_component(
        self: Box<Self>,
        peer_pub_key: &[u8],
    ) -> Result<SharedSecret, Error> {
        if !self.advertise_classical_component {
            return Err(INVALID_KEY_SHARE);
        }
        self.classical.complete(peer_pub_key)
    }

    fn pub_key(&self) -> &[u8] {
        &self.combined_pub_key
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn group(&self) -> NamedGroup {
        NamedGroup::from(self.codepoint)
    }
}

#[cfg(test)]
// Unit tests unwrap test fixtures and index fixed-size KEM/handshake test vectors.
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::io::{Read, Write};

    use ring::signature::KeyPair;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
    use rustls::{ClientConfig, ClientConnection, ServerConfig, ServerConnection};

    use super::*;

    fn run_raw_tls_handshake(
        client_provider: Arc<CryptoProvider>,
        server_provider: Arc<CryptoProvider>,
        server_versions: &[&'static rustls::SupportedProtocolVersion],
    ) -> core::result::Result<(ClientConnection, ServerConnection), rustls::Error> {
        let cert_key = {
            let rng = ring::rand::SystemRandom::new();
            let doc = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
            let pair = ring::signature::Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap();
            let mut server_spki = vec![
                0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
            ];
            server_spki.extend_from_slice(pair.public_key().as_ref());
            let signer = server_provider
                .key_provider
                .load_private_key(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                    doc.as_ref().to_vec(),
                )))
                .unwrap();
            (
                server_spki.clone(),
                Arc::new(rustls::sign::CertifiedKey::new(
                    vec![CertificateDer::from(server_spki)],
                    signer,
                )),
            )
        };

        #[derive(Debug)]
        struct AcceptRawKey {
            expected: Vec<u8>,
            algs: rustls::crypto::WebPkiSupportedAlgorithms,
        }

        impl rustls::client::danger::ServerCertVerifier for AcceptRawKey {
            fn verify_server_cert(
                &self,
                end_entity: &CertificateDer<'_>,
                intermediates: &[CertificateDer<'_>],
                _server_name: &ServerName<'_>,
                _ocsp_response: &[u8],
                _now: rustls::pki_types::UnixTime,
            ) -> core::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error>
            {
                if intermediates.is_empty() && end_entity.as_ref() == self.expected.as_slice() {
                    Ok(rustls::client::danger::ServerCertVerified::assertion())
                } else {
                    Err(rustls::Error::InvalidCertificate(
                        rustls::CertificateError::ApplicationVerificationFailure,
                    ))
                }
            }

            fn verify_tls12_signature(
                &self,
                _message: &[u8],
                _cert: &CertificateDer<'_>,
                _dss: &rustls::DigitallySignedStruct,
            ) -> core::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error>
            {
                Err(rustls::Error::PeerIncompatible(
                    rustls::PeerIncompatible::Tls12NotOffered,
                ))
            }

            fn verify_tls13_signature(
                &self,
                message: &[u8],
                cert: &CertificateDer<'_>,
                dss: &rustls::DigitallySignedStruct,
            ) -> core::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error>
            {
                rustls::crypto::verify_tls13_signature_with_raw_key(
                    message,
                    &rustls::pki_types::SubjectPublicKeyInfoDer::from(cert.as_ref()),
                    dss,
                    &self.algs,
                )
            }

            fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
                vec![rustls::SignatureScheme::ED25519]
            }

            fn requires_raw_public_keys(&self) -> bool {
                true
            }
        }

        let server_cfg = Arc::new(
            ServerConfig::builder_with_provider(server_provider)
                .with_protocol_versions(server_versions)?
                .with_no_client_auth()
                .with_cert_resolver(Arc::new(
                    rustls::server::AlwaysResolvesServerRawPublicKeys::new(cert_key.1),
                )),
        );
        let client_algs = client_provider.signature_verification_algorithms;
        let client_cfg = Arc::new(
            ClientConfig::builder_with_provider(client_provider)
                .with_protocol_versions(&[&rustls::version::TLS13])?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AcceptRawKey {
                    expected: cert_key.0,
                    algs: client_algs,
                }))
                .with_no_client_auth(),
        );

        let client = ClientConnection::new(client_cfg, ServerName::try_from("totaldrop").unwrap())?;
        let server = ServerConnection::new(server_cfg)?;
        pump_raw_tls_handshake(client, server)
    }

    fn pump_raw_tls_handshake(
        mut client: ClientConnection,
        mut server: ServerConnection,
    ) -> core::result::Result<(ClientConnection, ServerConnection), rustls::Error> {
        let mut c2s = Vec::new();
        let mut s2c = Vec::new();
        for _ in 0..16 {
            c2s.clear();
            client.write_tls(&mut c2s).unwrap();
            if !c2s.is_empty() {
                let mut rd = &c2s[..];
                server.read_tls(&mut rd).unwrap();
                server.process_new_packets()?;
            }
            s2c.clear();
            server.write_tls(&mut s2c).unwrap();
            if !s2c.is_empty() {
                let mut rd = &s2c[..];
                client.read_tls(&mut rd).unwrap();
                client.process_new_packets()?;
            }
            if !client.is_handshaking() && !server.is_handshaking() {
                break;
            }
        }
        client.writer().write_all(b"ping").unwrap();
        c2s.clear();
        client.write_tls(&mut c2s).unwrap();
        let mut rd = &c2s[..];
        server.read_tls(&mut rd).unwrap();
        server.process_new_packets()?;
        let mut buf = [0u8; 4];
        server.reader().read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"ping");
        Ok((client, server))
    }

    #[test]
    fn rfc10024_x25519mlkem768_wire_lengths_and_order() {
        assert_eq!(X25519MLKEM768.name(), NamedGroup::X25519MLKEM768);
        assert!(X25519MLKEM768.usable_for_version(ProtocolVersion::TLSv1_3));
        assert!(!X25519MLKEM768.usable_for_version(ProtocolVersion::TLSv1_2));
        assert_eq!(X25519MLKEM768.ffdhe_group(), None);
        assert!(!X25519MLKEM768.fips());
        assert_eq!(format!("{X25519MLKEM768:?}"), "X25519MLKEM768");

        let client = X25519MLKEM768.start().unwrap();
        assert_eq!(client.group(), NamedGroup::X25519MLKEM768);
        assert_eq!(client.ffdhe_group(), None);
        // RFC 10024 section 4.1: 1184 (ML-KEM-768) + 32 (X25519) = 1216 bytes.
        assert_eq!(client.pub_key().len(), 1216);
        let (comp_group, comp_share) = client.hybrid_component().unwrap();
        assert_eq!(comp_group, NamedGroup::X25519);
        assert_eq!(comp_share.len(), 32);
        // X25519 share is trailing (post_quantum_first = true).
        assert_eq!(&client.pub_key()[1184..], comp_share);

        let server = X25519MLKEM768.start_and_complete(client.pub_key()).unwrap();
        assert_eq!(server.group, NamedGroup::X25519MLKEM768);
        // RFC 10024 section 4.2: 1088 (ML-KEM-768 ct) + 32 (X25519) = 1120 bytes.
        assert_eq!(server.pub_key.len(), 1120);
        // RFC 10024 section 4.3: 32 (ML-KEM) + 32 (X25519) = 64 bytes.
        assert_eq!(server.secret.secret_bytes().len(), 64);

        let client_secret = client.complete(&server.pub_key).unwrap();
        assert_eq!(client_secret.secret_bytes(), server.secret.secret_bytes());
    }

    #[test]
    fn rfc10024_secp384r1mlkem1024_wire_lengths_and_order() {
        assert_eq!(SECP384R1MLKEM1024.name(), secp384r1mlkem1024_group());
        assert_eq!(u16::from(SECP384R1MLKEM1024.name()), 0x11ed);
        assert!(SECP384R1MLKEM1024.usable_for_version(ProtocolVersion::TLSv1_3));
        assert!(!SECP384R1MLKEM1024.usable_for_version(ProtocolVersion::TLSv1_2));
        assert_eq!(format!("{SECP384R1MLKEM1024:?}"), "SecP384r1MLKEM1024");

        let client = SECP384R1MLKEM1024.start().unwrap();
        // RFC 10024 section 4.1: 97 (P-384 uncompressed) + 1568 (ML-KEM-1024) = 1665 bytes.
        assert_eq!(client.pub_key().len(), 1665);
        assert_eq!(client.pub_key()[0], 0x04);
        let (comp_group, comp_share) = client.hybrid_component().unwrap();
        assert_eq!(comp_group, NamedGroup::secp384r1);
        assert_eq!(comp_share.len(), 97);
        // P-384 share is leading (post_quantum_first = false).
        assert_eq!(&client.pub_key()[..97], comp_share);

        let server = SECP384R1MLKEM1024
            .start_and_complete(client.pub_key())
            .unwrap();
        // RFC 10024 section 4.2: 97 (P-384 uncompressed 0x04||X||Y) + 1568 (ML-KEM-1024 ct) = 1665 bytes.
        assert_eq!(server.pub_key.len(), 1665);
        assert_eq!(server.pub_key[0], 0x04);
        // RFC 10024 section 4.3: 48 (P-384) + 32 (ML-KEM) = 80 bytes.
        assert_eq!(server.secret.secret_bytes().len(), 80);

        let client_secret = client.complete(&server.pub_key).unwrap();
        assert_eq!(client_secret.secret_bytes(), server.secret.secret_bytes());
    }

    #[test]
    fn rfc10024_independent_wire_format_and_secret_order_verification() {
        let rng = ring::rand::SystemRandom::new();

        // 1. X25519MLKEM768 (0x11EC): RFC 10024 sections 4.1-4.3 put ML-KEM-768
        //    FIRST and X25519 SECOND in client share, server share, and shared secret.
        let kem768 = MlKem768KeyPair::generate().unwrap();
        let x_priv =
            ring::agreement::EphemeralPrivateKey::generate(&ring::agreement::X25519, &rng).unwrap();
        let x_pub = x_priv.compute_public_key().unwrap();
        let mut client_share_768 = Vec::with_capacity(1184 + 32);
        client_share_768.extend_from_slice(kem768.encapsulation_key());
        client_share_768.extend_from_slice(x_pub.as_ref());

        let srv_768 = X25519MLKEM768
            .start_and_complete(&client_share_768)
            .unwrap();
        assert_eq!(srv_768.pub_key.len(), 1088 + 32);
        let pq_ss_768 = kem768.decapsulate(&srv_768.pub_key[..1088]).unwrap();
        let peer_x = ring::agreement::UnparsedPublicKey::new(
            &ring::agreement::X25519,
            &srv_768.pub_key[1088..],
        );
        let x_ss = ring::agreement::agree_ephemeral(x_priv, &peer_x, |s| s.to_vec()).unwrap();
        let mut expected_768 = Vec::with_capacity(32 + 32);
        expected_768.extend_from_slice(pq_ss_768.as_ref());
        expected_768.extend_from_slice(&x_ss);
        assert_eq!(srv_768.secret.secret_bytes(), expected_768.as_slice());

        // 2. SecP384r1MLKEM1024 (0x11ED): RFC 10024 sections 4.1-4.3 put P-384
        //    FIRST and ML-KEM-1024 SECOND in client share, server share, and shared secret.
        let p_priv =
            ring::agreement::EphemeralPrivateKey::generate(&ring::agreement::ECDH_P384, &rng)
                .unwrap();
        let p_pub = p_priv.compute_public_key().unwrap();
        let kem1024 = MlKem1024KeyPair::generate().unwrap();
        let mut client_share_1024 = Vec::with_capacity(97 + 1568);
        client_share_1024.extend_from_slice(p_pub.as_ref());
        client_share_1024.extend_from_slice(kem1024.encapsulation_key());

        let srv_1024 = SECP384R1MLKEM1024
            .start_and_complete(&client_share_1024)
            .unwrap();
        assert_eq!(srv_1024.pub_key.len(), 97 + 1568);
        assert_eq!(srv_1024.pub_key[0], 0x04);
        let peer_p = ring::agreement::UnparsedPublicKey::new(
            &ring::agreement::ECDH_P384,
            &srv_1024.pub_key[..97],
        );
        let p_ss = ring::agreement::agree_ephemeral(p_priv, &peer_p, |s| s.to_vec()).unwrap();
        assert_eq!(p_ss.len(), 48);
        let pq_ss_1024 = kem1024.decapsulate(&srv_1024.pub_key[97..]).unwrap();
        let mut expected_1024 = Vec::with_capacity(48 + 32);
        expected_1024.extend_from_slice(&p_ss);
        expected_1024.extend_from_slice(pq_ss_1024.as_ref());
        assert_eq!(srv_1024.secret.secret_bytes(), expected_1024.as_slice());
    }

    #[test]
    fn strict_groups_omit_classical_hybrid_component() {
        let x = X25519MLKEM768_STRICT.start().unwrap();
        assert!(x.hybrid_component().is_none());
        assert!(matches!(
            x.complete_hybrid_component(&[0x42u8; 32]),
            Err(Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare))
        ));
        let p = SECP384R1MLKEM1024_STRICT.start().unwrap();
        assert!(p.hybrid_component().is_none());
        assert!(matches!(
            p.complete_hybrid_component(&[0x04u8; 97]),
            Err(Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare))
        ));
    }

    #[test]
    fn hybrid_component_fallback_completes_cleanly() {
        let client = SECP384R1MLKEM1024.start().unwrap();
        let (_, comp_share) = client.hybrid_component().unwrap();
        let server = rustls::crypto::ring::kx_group::SECP384R1
            .start_and_complete(comp_share)
            .unwrap();
        let client_ss = client.complete_hybrid_component(&server.pub_key).unwrap();
        assert_eq!(client_ss.secret_bytes(), server.secret.secret_bytes());
    }

    #[test]
    fn rejects_malformed_shares_bad_modulus_and_low_order_points() {
        // Wrong lengths
        for bad_len in [0, 32, 97, 1184, 1215, 1217, 1664, 1666] {
            let buf = vec![0x04u8; bad_len];
            if bad_len != 1216 {
                assert!(X25519MLKEM768.start_and_complete(&buf).is_err());
            }
            if bad_len != 1665 {
                assert!(SECP384R1MLKEM1024.start_and_complete(&buf).is_err());
            }
        }

        // FIPS 203 section 7.2: unreduced ML-KEM-768 coefficient (0xFFF >= 3329).
        let c768 = X25519MLKEM768.start().unwrap();
        let mut bad_mod_768 = c768.pub_key().to_vec();
        bad_mod_768[0] = 0xff;
        bad_mod_768[1] |= 0x0f;
        assert!(matches!(
            X25519MLKEM768.start_and_complete(&bad_mod_768),
            Err(Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare))
        ));

        // RFC 7748: all-zero X25519 low-order point MUST be rejected.
        let mut bad_x25519 = c768.pub_key().to_vec();
        bad_x25519[1184..].fill(0);
        assert!(matches!(
            X25519MLKEM768.start_and_complete(&bad_x25519),
            Err(Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare))
        ));

        // FIPS 203 section 7.2: unreduced ML-KEM-1024 coefficient.
        let c1024 = SECP384R1MLKEM1024.start().unwrap();
        let mut bad_mod_1024 = c1024.pub_key().to_vec();
        bad_mod_1024[97] = 0xff;
        bad_mod_1024[98] |= 0x0f;
        assert!(matches!(
            SECP384R1MLKEM1024.start_and_complete(&bad_mod_1024),
            Err(Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare))
        ));

        // Invalid P-384 prefix (compressed/non-0x04) MUST be rejected.
        let mut bad_p384 = c1024.pub_key().to_vec();
        bad_p384[0] = 0x02;
        assert!(matches!(
            SECP384R1MLKEM1024.start_and_complete(&bad_p384),
            Err(Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare))
        ));

        // Wrong server share length on client complete().
        let c768_2 = X25519MLKEM768.start().unwrap();
        assert!(matches!(
            c768_2.complete(&[0u8; 10]),
            Err(Error::PeerMisbehaved(PeerMisbehaved::InvalidKeyShare))
        ));
    }

    #[test]
    fn provider_excludes_aes128_and_p256() {
        for p in [
            websocket_provider(TlsPolicy::HybridPreferred),
            websocket_provider(TlsPolicy::PostQuantumOnly),
        ] {
            assert!(
                p.cipher_suites
                    .iter()
                    .all(|s| s.suite() != CipherSuite::TLS13_AES_128_GCM_SHA256)
            );
            assert_eq!(
                p.cipher_suites[0].suite(),
                CipherSuite::TLS13_AES_256_GCM_SHA384
            );
            assert!(
                p.kx_groups
                    .iter()
                    .all(|g| g.name() != NamedGroup::secp256r1)
            );
        }

        for p in [
            quic_provider(TlsPolicy::HybridPreferred),
            quic_provider(TlsPolicy::PostQuantumOnly),
        ] {
            assert_eq!(
                p.cipher_suites
                    .iter()
                    .map(|s| s.suite())
                    .collect::<Vec<_>>(),
                vec![
                    CipherSuite::TLS13_AES_256_GCM_SHA384,
                    CipherSuite::TLS13_CHACHA20_POLY1305_SHA256,
                    // Required by rustls 0.23.47+ provider.quic_initial() (RFC 9001 s5.2).
                    CipherSuite::TLS13_AES_128_GCM_SHA256,
                ]
            );
            assert!(
                p.kx_groups
                    .iter()
                    .all(|g| g.name() != NamedGroup::secp256r1)
            );
        }
    }

    #[test]
    fn quic_server_ignores_client_aes128_preference() {
        let mut client_provider = classical_ring_provider();
        client_provider.cipher_suites = vec![
            rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256,
            rustls::crypto::ring::cipher_suite::TLS13_AES_256_GCM_SHA384,
        ];
        let server_key = crate::transport::EndpointKey::generate().unwrap();
        let client_key = crate::transport::EndpointKey::generate().unwrap();
        let server_cfg = Arc::new(
            crate::transport::quic_server_tls_config(
                &server_key,
                &client_key.public(),
                quic_provider(TlsPolicy::HybridPreferred),
            )
            .unwrap(),
        );
        let client_cfg = Arc::new(
            crate::transport::quic_client_tls_config(
                &client_key,
                &server_key.public(),
                Arc::new(client_provider),
            )
            .unwrap(),
        );
        let client =
            ClientConnection::new(client_cfg, ServerName::try_from("totaldrop").unwrap()).unwrap();
        let server = ServerConnection::new(server_cfg).unwrap();
        let (c, s) = pump_raw_tls_handshake(client, server).unwrap();
        assert_eq!(
            NegotiatedTls::from_connection(&c).cipher_suite,
            "TLS13_AES_256_GCM_SHA384"
        );
        assert_eq!(
            NegotiatedTls::from_connection(&s).cipher_suite,
            "TLS13_AES_256_GCM_SHA384"
        );
    }

    #[test]
    fn tls13_negotiates_x25519mlkem768_and_secp384r1mlkem1024() {
        // WebSocket profile prefers X25519MLKEM768 + TLS13_AES_256_GCM_SHA384.
        let (client, server) = run_raw_tls_handshake(
            websocket_provider(TlsPolicy::HybridPreferred),
            websocket_provider(TlsPolicy::HybridPreferred),
            &[&rustls::version::TLS13],
        )
        .unwrap();
        let info = NegotiatedTls::from_connection(&client);
        assert_eq!(info.protocol, "TLSv1.3");
        assert_eq!(info.cipher_suite, "TLS13_AES_256_GCM_SHA384");
        assert_eq!(info.key_exchange, Some(TlsKeyExchange::X25519MlKem768));
        assert!(info.is_post_quantum());
        assert!(info.is_cnsa2_cipher());
        assert!(!info.has_residual_classical_only_kx());
        assert!(!info.is_weak_or_legacy());
        assert_eq!(
            NegotiatedTls::from_connection(&server).key_exchange,
            Some(TlsKeyExchange::X25519MlKem768)
        );

        // QUIC profile prefers X25519MLKEM768 first (smaller QUIC Initial) +
        // TLS13_AES_256_GCM_SHA384, and also negotiates SecP384r1MLKEM1024 when
        // the peer requires CNSA 2.0 ML-KEM-1024.
        let (client, server) = run_raw_tls_handshake(
            quic_provider(TlsPolicy::HybridPreferred),
            quic_provider(TlsPolicy::HybridPreferred),
            &[&rustls::version::TLS13],
        )
        .unwrap();
        let info = NegotiatedTls::from_connection(&client);
        assert_eq!(info.key_exchange, Some(TlsKeyExchange::X25519MlKem768));
        assert!(info.is_post_quantum());
        assert!(info.is_cnsa2_cipher());
        assert_eq!(
            NegotiatedTls::from_connection(&server).key_exchange,
            Some(TlsKeyExchange::X25519MlKem768)
        );

        let p384_mlkem1024_server = build_provider(vec![SECP384R1MLKEM1024_STRICT]);
        let (client, server) = run_raw_tls_handshake(
            quic_provider(TlsPolicy::HybridPreferred),
            p384_mlkem1024_server,
            &[&rustls::version::TLS13],
        )
        .unwrap();
        let info = NegotiatedTls::from_connection(&client);
        assert_eq!(info.key_exchange, Some(TlsKeyExchange::SecP384r1MlKem1024));
        assert!(info.is_post_quantum());
        assert!(info.is_cnsa2_cipher());
        assert_eq!(
            NegotiatedTls::from_connection(&server).key_exchange,
            Some(TlsKeyExchange::SecP384r1MlKem1024)
        );
    }

    #[test]
    fn tls13_hybrid_preferred_falls_back_to_classical_while_pq_only_fails_closed() {
        let classical_server = Arc::new(classical_ring_provider());

        // HybridPreferred still interoperates with legacy classical TLS 1.3 servers
        // (and detects the residual classical-only key exchange).
        let (client, _) = run_raw_tls_handshake(
            websocket_provider(TlsPolicy::HybridPreferred),
            classical_server.clone(),
            &[&rustls::version::TLS13],
        )
        .unwrap();
        let info = NegotiatedTls::from_connection(&client);
        assert_eq!(info.protocol, "TLSv1.3");
        assert_eq!(info.cipher_suite, "TLS13_AES_256_GCM_SHA384");
        assert!(info.has_residual_classical_only_kx());
        assert!(!info.is_weak_or_legacy());

        // Unknown key exchange must not be reported as classical fallback,
        // while policy checks still treat it as unapproved.
        let unknown = NegotiatedTls {
            protocol: "TLSv1.3",
            cipher_suite: "TLS13_AES_256_GCM_SHA384",
            key_exchange: None,
        };
        assert!(!unknown.is_post_quantum());
        assert!(!unknown.has_residual_classical_only_kx());
        assert!(unknown.is_weak_or_legacy());

        // An unrecognized group ID may be a future hybrid group, so do not
        // label it as classical-only fallback while still failing policy checks.
        let future_group = NegotiatedTls {
            protocol: "TLSv1.3",
            cipher_suite: "TLS13_AES_256_GCM_SHA384",
            key_exchange: Some(TlsKeyExchange::Other(0x9999)),
        };
        assert!(!future_group.is_post_quantum());
        assert!(!future_group.has_residual_classical_only_kx());
        assert!(future_group.is_weak_or_legacy());

        // PostQuantumOnly MUST fail closed against classical-only servers.
        assert!(
            run_raw_tls_handshake(
                websocket_provider(TlsPolicy::PostQuantumOnly),
                classical_server,
                &[&rustls::version::TLS13],
            )
            .is_err()
        );
    }

    #[test]
    fn tls13_rejects_p256_only_and_aes128_only_servers() {
        let mut p256_only = classical_ring_provider();
        p256_only.kx_groups = vec![rustls::crypto::ring::kx_group::SECP256R1];
        assert!(
            run_raw_tls_handshake(
                websocket_provider(TlsPolicy::HybridPreferred),
                Arc::new(p256_only),
                &[&rustls::version::TLS13],
            )
            .is_err()
        );

        let mut aes128_only = classical_ring_provider();
        aes128_only.cipher_suites =
            vec![rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256];
        assert!(
            run_raw_tls_handshake(
                websocket_provider(TlsPolicy::HybridPreferred),
                Arc::new(aes128_only),
                &[&rustls::version::TLS13],
            )
            .is_err()
        );
    }

    #[test]
    fn key_exchange_classification_and_strings() {
        assert_eq!(
            TlsKeyExchange::from_named_group(secp384r1mlkem1024_group()).as_str(),
            "SecP384r1MLKEM1024"
        );
        assert_eq!(
            TlsKeyExchange::from_named_group(NamedGroup::X25519MLKEM768).as_str(),
            "X25519MLKEM768"
        );
        assert_eq!(
            TlsKeyExchange::from_named_group(NamedGroup::secp384r1).as_str(),
            "secp384r1"
        );
        assert_eq!(
            TlsKeyExchange::from_named_group(NamedGroup::X25519).as_str(),
            "X25519"
        );
        let p256 = TlsKeyExchange::from_named_group(NamedGroup::secp256r1);
        assert_eq!(p256, TlsKeyExchange::Other(0x0017));
        assert_eq!(p256.as_str(), "other");
        assert!(!p256.is_post_quantum());

        let weak = NegotiatedTls {
            protocol: "TLSv1.3",
            cipher_suite: "TLS13_AES_128_GCM_SHA256",
            key_exchange: Some(TlsKeyExchange::X25519),
        };
        assert!(weak.is_weak_or_legacy());
        assert!(!weak.is_cnsa2_cipher());
    }

    fn der_wrap(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(content.len().saturating_add(5));
        out.push(tag);
        let len = content.len();
        if len < 0x80 {
            out.push(len as u8);
        } else if len <= 0xff {
            out.push(0x81);
            out.push(len as u8);
        } else {
            out.push(0x82);
            out.push((len >> 8) as u8);
            out.push((len & 0xff) as u8);
        }
        out.extend_from_slice(content);
        out
    }

    fn der_seq(parts: &[&[u8]]) -> Vec<u8> {
        let mut body = Vec::new();
        for p in parts {
            body.extend_from_slice(p);
        }
        der_wrap(0x30, &body)
    }

    fn der_bit_string(bytes: &[u8]) -> Vec<u8> {
        let mut body = Vec::with_capacity(bytes.len().saturating_add(1));
        body.push(0x00);
        body.extend_from_slice(bytes);
        der_wrap(0x03, &body)
    }

    fn encode_pem(label: &str, der: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut b64 = String::with_capacity(der.len().div_ceil(3).saturating_mul(4));
        for chunk in der.chunks(3) {
            let b0 = u32::from(chunk[0]);
            let b1 = if chunk.len() > 1 {
                u32::from(chunk[1])
            } else {
                0
            };
            let b2 = if chunk.len() > 2 {
                u32::from(chunk[2])
            } else {
                0
            };
            let n = (b0 << 16) | (b1 << 8) | b2;
            b64.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            b64.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            b64.push(if chunk.len() > 1 {
                TABLE[((n >> 6) & 0x3f) as usize] as char
            } else {
                '='
            });
            b64.push(if chunk.len() > 2 {
                TABLE[(n & 0x3f) as usize] as char
            } else {
                '='
            });
        }
        let mut pem = format!("-----BEGIN {label}-----\n");
        for line in b64.as_bytes().chunks(64) {
            pem.push_str(std::str::from_utf8(line).unwrap());
            pem.push('\n');
        }
        pem.push_str(&format!("-----END {label}-----\n"));
        pem
    }

    /// Builds a minimal Ed25519 test CA and signed end-entity X.509 v3 leaf
    /// certificate valid for `DNS:localhost` and `IP:127.0.0.1` using only
    /// `ring`, with zero extra crates or external `openssl` binaries.
    fn test_ed25519_ca_and_leaf() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        use ring::signature::KeyPair;

        let rng = ring::rand::SystemRandom::new();
        let ca_pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let ca_key = ring::signature::Ed25519KeyPair::from_pkcs8(ca_pkcs8.as_ref()).unwrap();
        let leaf_pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let leaf_key = ring::signature::Ed25519KeyPair::from_pkcs8(leaf_pkcs8.as_ref()).unwrap();

        // OID 1.3.101.112 (id-Ed25519)
        let alg_ed25519 = der_seq(&[&[0x06, 0x03, 0x2b, 0x65, 0x70]]);
        let version_v3 = der_wrap(0xa0, &[0x02, 0x01, 0x02]);
        let validity = der_seq(&[
            &der_wrap(0x17, b"250101000000Z"),
            &der_wrap(0x17, b"491231235959Z"),
        ]);

        let make_name = |cn: &[u8]| {
            let atv = der_seq(&[&[0x06, 0x03, 0x55, 0x04, 0x03], &der_wrap(0x0c, cn)]);
            der_seq(&[&der_wrap(0x31, &atv)])
        };
        let ca_name = make_name(b"TotalDrop Test CA");
        let leaf_name = make_name(b"localhost");

        // 1. Self-signed CA certificate (CA=TRUE, keyCertSign).
        let ca_spki = der_seq(&[&alg_ed25519, &der_bit_string(ca_key.public_key().as_ref())]);
        let ca_bc_val = der_seq(&[&[0x01, 0x01, 0xff]]);
        let ca_ext_bc = der_seq(&[
            &[0x06, 0x03, 0x55, 0x1d, 0x13],
            &[0x01, 0x01, 0xff],
            &der_wrap(0x04, &ca_bc_val),
        ]);
        // KeyUsage: keyCertSign (bit 5 = 0x04, 2 unused bits)
        let ca_ku_val = der_wrap(0x03, &[0x02, 0x04]);
        let ca_ext_ku = der_seq(&[
            &[0x06, 0x03, 0x55, 0x1d, 0x0f],
            &[0x01, 0x01, 0xff],
            &der_wrap(0x04, &ca_ku_val),
        ]);
        let ca_exts = der_wrap(0xa3, &der_seq(&[&ca_ext_bc, &ca_ext_ku]));
        let ca_tbs = der_seq(&[
            &version_v3,
            &[0x02, 0x01, 0x01],
            &alg_ed25519,
            &ca_name,
            &validity,
            &ca_name,
            &ca_spki,
            &ca_exts,
        ]);
        let ca_sig = ca_key.sign(&ca_tbs);
        let ca_der = der_seq(&[&ca_tbs, &alg_ed25519, &der_bit_string(ca_sig.as_ref())]);

        // 2. End-entity leaf certificate (CA=FALSE, digitalSignature, serverAuth, SAN).
        let leaf_spki = der_seq(&[
            &alg_ed25519,
            &der_bit_string(leaf_key.public_key().as_ref()),
        ]);
        let leaf_bc_val = der_seq(&[]);
        let leaf_ext_bc = der_seq(&[
            &[0x06, 0x03, 0x55, 0x1d, 0x13],
            &[0x01, 0x01, 0xff],
            &der_wrap(0x04, &leaf_bc_val),
        ]);
        // KeyUsage: digitalSignature (bit 0 = 0x80, 7 unused bits)
        let leaf_ku_val = der_wrap(0x03, &[0x07, 0x80]);
        let leaf_ext_ku = der_seq(&[
            &[0x06, 0x03, 0x55, 0x1d, 0x0f],
            &[0x01, 0x01, 0xff],
            &der_wrap(0x04, &leaf_ku_val),
        ]);
        // ExtendedKeyUsage: id-kp-serverAuth (1.3.6.1.5.5.7.3.1)
        let eku_val = der_seq(&[&[0x06, 0x08, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01]]);
        let leaf_ext_eku = der_seq(&[&[0x06, 0x03, 0x55, 0x1d, 0x25], &der_wrap(0x04, &eku_val)]);
        // SubjectAlternativeName: DNS:localhost, IP:127.0.0.1
        let san_val = der_seq(&[
            &der_wrap(0x82, b"localhost"),
            &der_wrap(0x87, &[127, 0, 0, 1]),
        ]);
        let leaf_ext_san = der_seq(&[&[0x06, 0x03, 0x55, 0x1d, 0x11], &der_wrap(0x04, &san_val)]);
        let leaf_exts = der_wrap(
            0xa3,
            &der_seq(&[&leaf_ext_bc, &leaf_ext_ku, &leaf_ext_eku, &leaf_ext_san]),
        );
        let leaf_tbs = der_seq(&[
            &version_v3,
            &[0x02, 0x01, 0x02],
            &alg_ed25519,
            &ca_name,
            &validity,
            &leaf_name,
            &leaf_spki,
            &leaf_exts,
        ]);
        let leaf_sig = ca_key.sign(&leaf_tbs);
        let leaf_der = der_seq(&[&leaf_tbs, &alg_ed25519, &der_bit_string(leaf_sig.as_ref())]);

        (ca_der, leaf_der, leaf_pkcs8.as_ref().to_vec())
    }

    fn node_openssl_version() -> Option<(u32, u32, String)> {
        let out = std::process::Command::new("node")
            .args(["-p", "process.versions.openssl"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let mut parts = ver.split('.');
        let major: u32 = parts.next()?.parse().ok()?;
        let minor_str = parts.next()?;
        let minor_digits: String = minor_str
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let minor: u32 = minor_digits.parse().ok()?;
        Some((major, minor, ver))
    }

    /// Independent implementation interoperability test: exercises our
    /// hand-composed RFC 10024 `X25519MLKEM768` (`0x11EC`) and
    /// `SecP384r1MLKEM1024` (`0x11ED`) `SupportedKxGroup` providers directly
    /// against Node's bundled OpenSSL >= 3.5 over loopback TCP, in **both**
    /// client and server roles.
    ///
    /// A symmetric bug in our share layout or shared-secret concatenation order
    /// would pass self-tests but immediately fail TLS 1.3 Finished MAC
    /// verification against OpenSSL 3.5.
    #[test]
    fn tls13_interoperates_with_independent_openssl35_implementation() {
        use rustls::pki_types::PrivateKeyDer;
        use std::io::{BufRead, BufReader};
        use std::net::{TcpListener, TcpStream};
        use std::process::{Command, Stdio};

        let require = std::env::var("TOTALDROP_REQUIRE_PQC_INTEROP").as_deref() == Ok("1");
        let Some((major, minor, ver)) = node_openssl_version() else {
            assert!(
                !require,
                "TOTALDROP_REQUIRE_PQC_INTEROP=1 but `node` is unavailable on PATH"
            );
            return;
        };
        if (major, minor) < (3, 5) {
            assert!(
                !require,
                "TOTALDROP_REQUIRE_PQC_INTEROP=1 but Node bundles OpenSSL {ver} (< 3.5)"
            );
            return;
        }

        let (ca_der, leaf_der, pkcs8_der) = test_ed25519_ca_and_leaf();
        let ca_pem = encode_pem("CERTIFICATE", &ca_der);
        let leaf_pem = encode_pem("CERTIFICATE", &leaf_der);
        let key_pem = encode_pem("PRIVATE KEY", &pkcs8_der);

        let mut roots = rustls::RootCertStore::empty();
        roots.add(CertificateDer::from(ca_der.clone())).unwrap();

        let cases: &[(&str, &'static dyn SupportedKxGroup, TlsKeyExchange)] = &[
            (
                "X25519MLKEM768",
                X25519MLKEM768_STRICT,
                TlsKeyExchange::X25519MlKem768,
            ),
            (
                "SecP384r1MLKEM1024",
                SECP384R1MLKEM1024_STRICT,
                TlsKeyExchange::SecP384r1MlKem1024,
            ),
        ];

        // 1. Rust HybridKx client <-> OpenSSL 3.5 (node:tls) server.
        let server_script = r#"
const tls = require("node:tls");
const server = tls.createServer({
  key: process.env.TD_KEY_PEM,
  cert: process.env.TD_CERT_PEM,
  minVersion: "TLSv1.3",
  maxVersion: "TLSv1.3",
  ciphers: "TLS_AES_256_GCM_SHA384",
  ecdhCurve: process.env.TD_GROUP,
}, (sock) => {
  const info = {
    protocol: sock.getProtocol(),
    cipher: sock.getCipher()?.name,
    eph: sock.getEphemeralKeyInfo(),
  };
  let buf = "";
  sock.on("data", (chunk) => {
    buf += chunk.toString("utf8");
    if (buf.includes("rust-client-hello")) {
      sock.end("openssl-server-ack:" + JSON.stringify(info));
      server.close();
    }
  });
});
server.listen(0, "127.0.0.1", () => {
  console.log("PORT=" + server.address().port);
});
"#;

        struct KillOnDrop(Option<std::process::Child>);
        impl KillOnDrop {
            fn wait(mut self) -> std::io::Result<std::process::ExitStatus> {
                self.0.take().unwrap().wait()
            }
        }
        impl Drop for KillOnDrop {
            fn drop(&mut self) {
                if let Some(mut child) = self.0.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }

        for &(group_name, group_impl, expected_kx) in cases {
            let mut child = KillOnDrop(Some(
                Command::new("node")
                    .args(["-e", server_script])
                    .env("TD_CERT_PEM", &leaf_pem)
                    .env("TD_KEY_PEM", &key_pem)
                    .env("TD_GROUP", group_name)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .unwrap(),
            ));

            let mut stdout = BufReader::new(child.0.as_mut().unwrap().stdout.take().unwrap());
            let mut port_line = String::new();
            stdout.read_line(&mut port_line).unwrap();
            assert!(
                port_line.starts_with("PORT="),
                "unexpected node server stdout: {port_line:?}"
            );
            let port: u16 = port_line
                .trim()
                .strip_prefix("PORT=")
                .unwrap()
                .parse()
                .unwrap();

            let provider = build_provider(vec![group_impl]);
            let client_cfg = Arc::new(
                ClientConfig::builder_with_provider(provider)
                    .with_protocol_versions(&[&rustls::version::TLS13])
                    .unwrap()
                    .with_root_certificates(roots.clone())
                    .with_no_client_auth(),
            );
            let mut conn =
                ClientConnection::new(client_cfg, ServerName::try_from("localhost").unwrap())
                    .unwrap();
            let mut tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
            tcp.set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            tcp.set_write_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            let mut reply = String::new();
            {
                let mut stream = rustls::Stream::new(&mut conn, &mut tcp);
                stream.write_all(b"rust-client-hello").unwrap();
                stream.flush().unwrap();
                let _ = stream.read_to_string(&mut reply);
            }
            conn.send_close_notify();
            let _ = conn.write_tls(&mut tcp);
            let _ = tcp.flush();
            let _ = tcp.shutdown(std::net::Shutdown::Write);
            drop(tcp);

            let negotiated = NegotiatedTls::from_connection(&conn);
            assert_eq!(negotiated.protocol, "TLSv1.3");
            assert_eq!(negotiated.cipher_suite, "TLS13_AES_256_GCM_SHA384");
            assert_eq!(negotiated.key_exchange, Some(expected_kx));
            assert!(
                reply.starts_with("openssl-server-ack:")
                    && reply.contains("\"TLSv1.3\"")
                    && reply.contains("\"TLS_AES_256_GCM_SHA384\""),
                "unexpected OpenSSL 3.5 server reply for {group_name}: {reply:?}"
            );

            let status = child.wait().unwrap();
            assert!(
                status.success(),
                "node OpenSSL 3.5 server exited with {status} for {group_name}"
            );
        }

        // 2. OpenSSL 3.5 (node:tls) client <-> Rust HybridKx server.
        let client_script = r#"
const tls = require("node:tls");
const sock = tls.connect({
  host: "127.0.0.1",
  port: Number(process.env.TD_PORT),
  servername: "localhost",
  ca: process.env.TD_CA_PEM,
  minVersion: "TLSv1.3",
  maxVersion: "TLSv1.3",
  ciphers: "TLS_AES_256_GCM_SHA384",
  ecdhCurve: process.env.TD_GROUP,
}, () => {
  const info = {
    protocol: sock.getProtocol(),
    cipher: sock.getCipher()?.name,
    eph: sock.getEphemeralKeyInfo(),
  };
  sock.write("openssl-client-hello:" + JSON.stringify(info) + "\n");
});
let reply = "";
sock.on("data", (chunk) => {
  reply += chunk.toString("utf8");
  if (reply.includes("rust-server-ack")) {
    console.log("CLIENT_OK=" + JSON.stringify(sock.getEphemeralKeyInfo()));
    sock.end();
  }
});
sock.on("error", (err) => {
  console.error(err);
  process.exit(1);
});
"#;

        for &(group_name, group_impl, expected_kx) in cases {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let provider = build_provider(vec![group_impl]);
            let key = PrivateKeyDer::try_from(pkcs8_der.clone()).unwrap();
            let server_cfg = Arc::new(
                ServerConfig::builder_with_provider(provider)
                    .with_protocol_versions(&[&rustls::version::TLS13])
                    .unwrap()
                    .with_no_client_auth()
                    .with_single_cert(vec![CertificateDer::from(leaf_der.clone())], key)
                    .unwrap(),
            );

            let srv_handle = std::thread::spawn(move || {
                let (mut tcp, _) = listener.accept().unwrap();
                tcp.set_read_timeout(Some(std::time::Duration::from_secs(10)))
                    .unwrap();
                tcp.set_write_timeout(Some(std::time::Duration::from_secs(10)))
                    .unwrap();
                let mut conn = ServerConnection::new(server_cfg).unwrap();
                let mut line = String::new();
                {
                    let mut stream = rustls::Stream::new(&mut conn, &mut tcp);
                    let mut reader = BufReader::new(&mut stream);
                    reader.read_line(&mut line).unwrap();
                    drop(reader);
                    stream.write_all(b"rust-server-ack").unwrap();
                    stream.flush().unwrap();
                }
                conn.send_close_notify();
                let _ = conn.write_tls(&mut tcp);
                let _ = tcp.flush();
                // Half-close write side and drain the client's close_notify/FIN
                // before dropping the socket so Windows Winsock does not emit a
                // TCP RST while the Node client is finishing `sock.end()`.
                let _ = tcp.shutdown(std::net::Shutdown::Write);
                let mut drain = [0u8; 256];
                while matches!(tcp.read(&mut drain), Ok(n) if n > 0) {}
                let info = NegotiatedTls::from_connection(&conn);
                (line, info)
            });

            let output = Command::new("node")
                .args(["-e", client_script])
                .env("TD_PORT", port.to_string())
                .env("TD_CA_PEM", &ca_pem)
                .env("TD_GROUP", group_name)
                .output()
                .unwrap();

            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let (peer_msg, negotiated) = if output.status.success() {
                srv_handle.join().unwrap()
            } else {
                // Wake the listener's blocking `accept()` if Node died before connecting.
                let _ = TcpStream::connect(("127.0.0.1", port));
                let _ = srv_handle.join();
                assert!(
                    output.status.success(),
                    "OpenSSL 3.5 client failed for {group_name}: stdout={stdout:?} stderr={stderr:?}"
                );
                return;
            };
            assert_eq!(negotiated.protocol, "TLSv1.3");
            assert_eq!(negotiated.cipher_suite, "TLS13_AES_256_GCM_SHA384");
            assert_eq!(negotiated.key_exchange, Some(expected_kx));
            assert!(
                peer_msg.starts_with("openssl-client-hello:")
                    && peer_msg.contains("\"TLSv1.3\"")
                    && peer_msg.contains("\"TLS_AES_256_GCM_SHA384\""),
                "unexpected OpenSSL 3.5 client message for {group_name}: {peer_msg:?}"
            );
            assert!(
                stdout.contains("CLIENT_OK="),
                "OpenSSL 3.5 client did not complete round-trip for {group_name}: {stdout:?}"
            );
            // Node 24+ populates `{type:"KEM",name:"..."}` in getEphemeralKeyInfo();
            // when present, verify it agrees with Rust's negotiated group.
            if stdout.contains("\"name\":") {
                assert!(
                    stdout.contains(group_name),
                    "OpenSSL 3.5 client reported different group than {group_name}: {stdout:?}"
                );
            }
        }
    }
}
