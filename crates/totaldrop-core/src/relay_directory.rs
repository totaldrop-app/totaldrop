// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Cryptographic verification and explicit selection for signed community relay
//! directories.
//!
//! Community relays are **off by default**: callers must explicitly supply a
//! signed directory, one or more pinned Ed25519 [`TrustedDirectoryKey`]s, and
//! the specific community relay identifier chosen by the user.

use totaldrop_crypto::identity::{DeviceKeys, verify_signature};
use totaldrop_proto::relay_directory::{
    CommunityRelay, RELAY_DIRECTORY_VERSION, RelayDirectory, RelayDirectoryError,
};

/// Domain-separated 8-byte identifier derived from a directory signing key's
/// 32-byte Ed25519 public key.
#[must_use]
pub fn directory_key_id(public_key: &[u8; 32]) -> [u8; 8] {
    let digest = blake3::derive_key("totaldrop relay directory key id v1", public_key);
    let mut id = [0u8; 8];
    id.copy_from_slice(digest.get(..8).unwrap_or(&[0u8; 8]));
    id
}

/// A pinned Ed25519 public key trusted to sign a community relay directory.
///
/// Multiple [`TrustedDirectoryKey`] entries may be passed to
/// [`verify_relay_directory`] simultaneously to support seamless key rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustedDirectoryKey {
    /// 8-byte key identifier matched against [`RelayDirectory::signer_key_id`].
    pub key_id: [u8; 8],
    /// 32-byte Ed25519 public verifying key.
    pub public_key: [u8; 32],
}

impl TrustedDirectoryKey {
    /// Construct a trusted key whose `key_id` is the canonical
    /// [`directory_key_id`] derived from `public_key`.
    #[must_use]
    pub fn from_public_key(public_key: [u8; 32]) -> Self {
        Self {
            key_id: directory_key_id(&public_key),
            public_key,
        }
    }

    /// Parse a 64-character ASCII hex Ed25519 public key and derive its
    /// canonical [`directory_key_id`]. Returns `None` on wrong length or
    /// non-hex characters.
    #[must_use]
    pub fn from_hex(hex: &str) -> Option<Self> {
        let bytes = decode_hex_32(hex)?;
        Some(Self::from_public_key(bytes))
    }
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let start = i.checked_mul(2)?;
        let end = start.checked_add(2)?;
        *slot = u8::from_str_radix(hex.get(start..end)?, 16).ok()?;
    }
    Some(out)
}

/// Why verifying or querying a community relay directory failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayDirectoryVerifyError {
    /// The directory bytes failed CBOR decoding or structural validation.
    Decode(RelayDirectoryError),
    /// No trusted key matched the directory's `signer_key_id`.
    UnknownSigner([u8; 8]),
    /// Strict Ed25519 signature verification failed.
    InvalidSignature,
    /// `now_unix_secs` is strictly earlier than `issued_at`.
    NotYetValid,
    /// `now_unix_secs` is at or past `expires_at`.
    Expired,
    /// Directory sequence number is lower than the required minimum.
    Rollback {
        /// Sequence number found in the directory.
        got: u64,
        /// Minimum acceptable sequence number.
        min: u64,
    },
    /// The requested relay ID was not found in the verified directory.
    RelayNotFound(String),
}

fn format_key_id(id: &[u8; 8]) -> String {
    let mut out = String::with_capacity(16);
    for b in id {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn sanitize_for_display(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let code = u32::from(c);
        if c.is_control()
            || matches!(
                c,
                '\u{0080}'..='\u{009F}'
                    | '\u{00AD}'
                    | '\u{034F}'
                    | '\u{061C}'
                    | '\u{180E}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2060}'..='\u{2064}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{FEFF}'
                    | '\u{E0000}'..='\u{E007F}'
            )
            || (0xFDD0..=0xFDEF).contains(&code)
            || (code & 0xFFFE) == 0xFFFE
        {
            out.push_str(&format!("<U+{code:04X}>"));
        } else {
            out.push(c);
        }
    }
    out
}

impl core::fmt::Display for RelayDirectoryVerifyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RelayDirectoryVerifyError::Decode(e) => write!(f, "{e}"),
            RelayDirectoryVerifyError::UnknownSigner(id) => {
                write!(f, "unknown directory signing key {}", format_key_id(id))
            }
            RelayDirectoryVerifyError::InvalidSignature => {
                f.write_str("relay directory signature verification failed")
            }
            RelayDirectoryVerifyError::NotYetValid => {
                f.write_str("relay directory is not yet valid")
            }
            RelayDirectoryVerifyError::Expired => f.write_str("relay directory has expired"),
            RelayDirectoryVerifyError::Rollback { got, min } => write!(
                f,
                "relay directory sequence {got} is older than minimum {min}"
            ),
            RelayDirectoryVerifyError::RelayNotFound(id) => write!(
                f,
                "community relay '{}' not found in verified directory",
                sanitize_for_display(id)
            ),
        }
    }
}

impl std::error::Error for RelayDirectoryVerifyError {}

/// A community relay directory that has passed structural decoding, strict
/// Ed25519 signature verification, anti-rollback enforcement, and validity-window
/// verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedRelayDirectory {
    directory: RelayDirectory,
}

impl VerifiedRelayDirectory {
    /// Monotonically increasing sequence number of the verified directory.
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.directory.sequence
    }

    /// Issuance timestamp (Unix seconds).
    #[must_use]
    pub fn issued_at(&self) -> u64 {
        self.directory.issued_at
    }

    /// Expiration timestamp (Unix seconds).
    #[must_use]
    pub fn expires_at(&self) -> u64 {
        self.directory.expires_at
    }

    /// 8-byte key identifier of the trusted key that signed this directory.
    #[must_use]
    pub fn signer_key_id(&self) -> [u8; 8] {
        self.directory.signer_key_id
    }

    /// Verified community relays listed in this directory.
    #[must_use]
    pub fn relays(&self) -> &[CommunityRelay] {
        &self.directory.relays
    }

    /// Select a single community relay explicitly by its exact identifier.
    ///
    /// Community relays are never chosen automatically; callers pass the ID
    /// requested by the user.
    pub fn select(&self, id: &str) -> Result<&CommunityRelay, RelayDirectoryVerifyError> {
        self.directory
            .relays
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| RelayDirectoryVerifyError::RelayNotFound(id.to_owned()))
    }
}

/// Decode and cryptographically verify a signed CBOR community relay directory.
///
/// Verification fails closed in strict order:
/// 1. Decodes and structurally validates `raw` via [`RelayDirectory::decode`].
/// 2. Matches `signer_key_id` against `trusted_keys` (fails with
///    [`RelayDirectoryVerifyError::UnknownSigner`] if empty or absent).
/// 3. Strictly verifies the Ed25519 signature over [`RelayDirectory::signed_bytes`]
///    via [`totaldrop_crypto::identity::verify_signature`].
/// 4. Enforces `sequence >= min_sequence` (anti-rollback).
/// 5. Enforces the exact half-open validity window
///    `issued_at <= now_unix_secs < expires_at`.
pub fn verify_relay_directory(
    raw: &[u8],
    trusted_keys: &[TrustedDirectoryKey],
    now_unix_secs: u64,
    min_sequence: u64,
) -> Result<VerifiedRelayDirectory, RelayDirectoryVerifyError> {
    let dir = RelayDirectory::decode(raw).map_err(RelayDirectoryVerifyError::Decode)?;
    let matching: Vec<&TrustedDirectoryKey> = trusted_keys
        .iter()
        .filter(|k| k.key_id == dir.signer_key_id)
        .collect();
    if matching.is_empty() {
        return Err(RelayDirectoryVerifyError::UnknownSigner(dir.signer_key_id));
    }
    let signed = dir.signed_bytes();
    let authentic = matching
        .iter()
        .any(|k| verify_signature(&k.public_key, &signed, &dir.signature).is_ok());
    if !authentic {
        return Err(RelayDirectoryVerifyError::InvalidSignature);
    }
    if dir.sequence < min_sequence {
        return Err(RelayDirectoryVerifyError::Rollback {
            got: dir.sequence,
            min: min_sequence,
        });
    }
    if now_unix_secs < dir.issued_at {
        return Err(RelayDirectoryVerifyError::NotYetValid);
    }
    if now_unix_secs >= dir.expires_at {
        return Err(RelayDirectoryVerifyError::Expired);
    }
    Ok(VerifiedRelayDirectory { directory: dir })
}

/// Ed25519 signing key for generating signed community relay directories in
/// tests and release tooling. Secret key material is wiped on drop.
pub struct DirectorySigningKey {
    keys: DeviceKeys,
    key_id: [u8; 8],
}

impl Drop for DirectorySigningKey {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.key_id);
    }
}

impl zeroize::ZeroizeOnDrop for DirectorySigningKey {}

impl core::fmt::Debug for DirectorySigningKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DirectorySigningKey")
            .field("key_id", &format_key_id(&self.key_id))
            .finish_non_exhaustive()
    }
}

impl DirectorySigningKey {
    /// Generate a fresh Ed25519 directory signing key from the OS CSPRNG with
    /// its canonical [`directory_key_id`].
    pub fn generate() -> crate::Result<Self> {
        let keys = DeviceKeys::generate()?;
        let key_id = directory_key_id(&keys.signing_public());
        Ok(Self { keys, key_id })
    }

    /// Override the 8-byte key identifier carried in signed directories.
    #[must_use]
    pub fn with_key_id(mut self, key_id: [u8; 8]) -> Self {
        self.key_id = key_id;
        self
    }

    /// The 8-byte key identifier written to [`RelayDirectory::signer_key_id`].
    #[must_use]
    pub fn key_id(&self) -> [u8; 8] {
        self.key_id
    }

    /// The 32-byte Ed25519 public verifying key.
    #[must_use]
    pub fn public_key(&self) -> [u8; 32] {
        self.keys.signing_public()
    }

    /// The corresponding [`TrustedDirectoryKey`] for verifier pinning.
    #[must_use]
    pub fn trusted_key(&self) -> TrustedDirectoryKey {
        TrustedDirectoryKey {
            key_id: self.key_id,
            public_key: self.public_key(),
        }
    }

    /// Sign `message` with this directory signing key.
    #[must_use]
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.keys.sign(message)
    }
}

/// Validate and sign a community relay directory for tooling and tests.
///
/// Populates `version = RELAY_DIRECTORY_VERSION` and
/// `signer_key_id = signer.key_id()`, validates all metadata and relay entries
/// before signing, and signs [`RelayDirectory::signed_bytes`] with `signer`.
pub fn sign_relay_directory(
    signer: &DirectorySigningKey,
    sequence: u64,
    issued_at: u64,
    expires_at: u64,
    relays: Vec<CommunityRelay>,
) -> Result<RelayDirectory, RelayDirectoryError> {
    let mut dir = RelayDirectory {
        version: RELAY_DIRECTORY_VERSION,
        sequence,
        issued_at,
        expires_at,
        relays,
        signer_key_id: signer.key_id(),
        signature: [0u8; 64],
    };
    dir.validate()?;
    dir.signature = signer.sign(&dir.signed_bytes());
    Ok(dir)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;

    fn sample_relays() -> Vec<CommunityRelay> {
        vec![
            CommunityRelay {
                id: "eu-fra-1".to_owned(),
                url: "wss://fra1.relay.example.org/v0/relay".to_owned(),
                region: "EU Central (Frankfurt)".to_owned(),
                operator: "Example Civic Relay".to_owned(),
            },
            CommunityRelay {
                id: "us-nyc-1".to_owned(),
                url: "wss://nyc1.relay.example.org:8443/v0/relay".to_owned(),
                region: "US East (New York)".to_owned(),
                operator: "North America Community".to_owned(),
            },
        ]
    }

    fn hex_encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn valid_directory_verifies_and_selects_explicit_relay() {
        let signer = DirectorySigningKey::generate().unwrap();
        let issued = 1_770_000_000;
        let expires = issued + 86_400;
        let dir = sign_relay_directory(&signer, 42, issued, expires, sample_relays()).unwrap();
        let raw = dir.encode();

        // Exact start boundary (`now == issued_at`) and end boundary (`now == expires_at - 1`).
        for now in [issued, issued + 1_000, expires - 1] {
            let verified = verify_relay_directory(&raw, &[signer.trusted_key()], now, 42).unwrap();
            assert_eq!(verified.sequence(), 42);
            assert_eq!(verified.issued_at(), issued);
            assert_eq!(verified.expires_at(), expires);
            assert_eq!(verified.signer_key_id(), signer.key_id());
            assert_eq!(verified.relays().len(), 2);

            let selected = verified.select("us-nyc-1").unwrap();
            assert_eq!(selected.url, "wss://nyc1.relay.example.org:8443/v0/relay");
            assert!(crate::relay::check_url(&selected.url).is_ok());
        }
    }

    #[test]
    fn key_rotation_accepts_directory_signed_by_second_pinned_key() {
        let old_key = DirectorySigningKey::generate().unwrap();
        let new_key = DirectorySigningKey::generate().unwrap();
        let pinned = [old_key.trusted_key(), new_key.trusted_key()];

        let dir = sign_relay_directory(&new_key, 10, 1_000, 2_000, sample_relays()).unwrap();
        let verified = verify_relay_directory(&dir.encode(), &pinned, 1_500, 1).unwrap();
        assert_eq!(verified.signer_key_id(), new_key.key_id());
        assert_eq!(
            verified.select("eu-fra-1").unwrap().url,
            "wss://fra1.relay.example.org/v0/relay"
        );
    }

    #[test]
    fn duplicate_key_id_tries_all_matching_trusted_keys() {
        let shared_id = [0x42; 8];
        let wrong_key = DirectorySigningKey::generate()
            .unwrap()
            .with_key_id(shared_id);
        let real_key = DirectorySigningKey::generate()
            .unwrap()
            .with_key_id(shared_id);
        let pinned = [wrong_key.trusted_key(), real_key.trusted_key()];

        let dir = sign_relay_directory(&real_key, 1, 1_000, 2_000, sample_relays()).unwrap();
        let verified = verify_relay_directory(&dir.encode(), &pinned, 1_500, 1).unwrap();
        assert_eq!(verified.signer_key_id(), shared_id);
    }

    #[test]
    fn directory_signing_key_zeroizes_on_drop() {
        fn assert_zeroize_on_drop<T: zeroize::ZeroizeOnDrop>() {}
        assert_zeroize_on_drop::<DirectorySigningKey>();
    }

    #[test]
    fn rejects_unknown_signer_and_empty_trusted_key_set() {
        let signer = DirectorySigningKey::generate()
            .unwrap()
            .with_key_id([0x11; 8]);
        let other = DirectorySigningKey::generate()
            .unwrap()
            .with_key_id([0x22; 8]);
        let dir = sign_relay_directory(&signer, 1, 1_000, 2_000, sample_relays()).unwrap();
        let raw = dir.encode();

        assert_eq!(
            verify_relay_directory(&raw, &[], 1_500, 0),
            Err(RelayDirectoryVerifyError::UnknownSigner([0x11; 8]))
        );
        assert_eq!(
            verify_relay_directory(&raw, &[other.trusted_key()], 1_500, 0),
            Err(RelayDirectoryVerifyError::UnknownSigner([0x11; 8]))
        );
    }

    #[test]
    fn rejects_tampered_fields_and_invalid_signatures() {
        let signer = DirectorySigningKey::generate().unwrap();
        let dir = sign_relay_directory(&signer, 5, 1_000, 2_000, sample_relays()).unwrap();
        let trusted = [signer.trusted_key()];

        // Tampered URL.
        let mut bad_url = dir.clone();
        bad_url.relays[0].url = "wss://evil.relay.example.org/v0/relay".to_owned();
        assert_eq!(
            verify_relay_directory(&bad_url.encode(), &trusted, 1_500, 0),
            Err(RelayDirectoryVerifyError::InvalidSignature)
        );

        // Tampered sequence.
        let mut bad_seq = dir.clone();
        bad_seq.sequence = 6;
        assert_eq!(
            verify_relay_directory(&bad_seq.encode(), &trusted, 1_500, 0),
            Err(RelayDirectoryVerifyError::InvalidSignature)
        );

        // Tampered expiry.
        let mut bad_exp = dir.clone();
        bad_exp.expires_at = 9_999;
        assert_eq!(
            verify_relay_directory(&bad_exp.encode(), &trusted, 1_500, 0),
            Err(RelayDirectoryVerifyError::InvalidSignature)
        );

        // Tampered signature byte.
        let mut bad_sig = dir.clone();
        bad_sig.signature[0] ^= 0x01;
        assert_eq!(
            verify_relay_directory(&bad_sig.encode(), &trusted, 1_500, 0),
            Err(RelayDirectoryVerifyError::InvalidSignature)
        );

        // Wrong public key pinned under the same key_id.
        let wrong_signer = DirectorySigningKey::generate().unwrap();
        let spoofed_pin = TrustedDirectoryKey {
            key_id: signer.key_id(),
            public_key: wrong_signer.public_key(),
        };
        assert_eq!(
            verify_relay_directory(&dir.encode(), &[spoofed_pin], 1_500, 0),
            Err(RelayDirectoryVerifyError::InvalidSignature)
        );
    }

    #[test]
    fn rejects_not_yet_valid_expired_rollback_decode_and_missing_relay() {
        let signer = DirectorySigningKey::generate().unwrap();
        let dir = sign_relay_directory(&signer, 10, 1_000, 2_000, sample_relays()).unwrap();
        let raw = dir.encode();
        let trusted = [signer.trusted_key()];

        assert_eq!(
            verify_relay_directory(&raw, &trusted, 999, 0),
            Err(RelayDirectoryVerifyError::NotYetValid)
        );
        assert_eq!(
            verify_relay_directory(&raw, &trusted, 2_000, 0),
            Err(RelayDirectoryVerifyError::Expired)
        );
        assert_eq!(
            verify_relay_directory(&raw, &trusted, 3_000, 0),
            Err(RelayDirectoryVerifyError::Expired)
        );
        assert_eq!(
            verify_relay_directory(&raw, &trusted, 1_500, 11),
            Err(RelayDirectoryVerifyError::Rollback { got: 10, min: 11 })
        );
        assert_eq!(
            verify_relay_directory(&[0xFF], &trusted, 1_500, 0),
            Err(RelayDirectoryVerifyError::Decode(RelayDirectoryError::Cbor))
        );

        let verified = verify_relay_directory(&raw, &trusted, 1_500, 10).unwrap();
        assert_eq!(
            verified.select("nonexistent"),
            Err(RelayDirectoryVerifyError::RelayNotFound(
                "nonexistent".to_owned()
            ))
        );
    }

    #[test]
    fn hex_key_parsing_and_safe_error_display() {
        let signer = DirectorySigningKey::generate().unwrap();
        let lower = hex_encode(&signer.public_key());
        let upper = lower.to_uppercase();
        assert_eq!(
            TrustedDirectoryKey::from_hex(&lower),
            Some(signer.trusted_key())
        );
        assert_eq!(
            TrustedDirectoryKey::from_hex(&upper),
            Some(signer.trusted_key())
        );
        assert_eq!(TrustedDirectoryKey::from_hex(""), None);
        assert_eq!(TrustedDirectoryKey::from_hex(&format!("0x{lower}")), None);
        assert_eq!(TrustedDirectoryKey::from_hex(&"z".repeat(64)), None);

        // Debug redacts signing key secrets.
        let dbg = format!("{signer:?}");
        assert!(dbg.contains("DirectorySigningKey"));
        assert!(!dbg.contains(&lower));

        // Display covers every error variant and sanitizes control/Bidi chars.
        let errors = [
            RelayDirectoryVerifyError::Decode(RelayDirectoryError::InvalidUrl),
            RelayDirectoryVerifyError::UnknownSigner([1, 2, 3, 4, 5, 6, 7, 8]),
            RelayDirectoryVerifyError::InvalidSignature,
            RelayDirectoryVerifyError::NotYetValid,
            RelayDirectoryVerifyError::Expired,
            RelayDirectoryVerifyError::Rollback { got: 2, min: 5 },
            RelayDirectoryVerifyError::RelayNotFound(
                "evil\x1b[31m\u{00AD}\u{200B}\u{202E}\u{2060}\u{FDD0}\u{FEFF}\u{E0041}id"
                    .to_owned(),
            ),
        ];
        for err in &errors {
            let msg = err.to_string();
            assert!(!msg.is_empty());
            assert!(!msg.chars().any(char::is_control), "{msg:?}");
        }
        let not_found_msg = errors[6].to_string();
        for expected in [
            "<U+001B>",
            "<U+00AD>",
            "<U+200B>",
            "<U+202E>",
            "<U+2060>",
            "<U+FDD0>",
            "<U+FEFF>",
            "<U+E0041>",
        ] {
            assert!(
                not_found_msg.contains(expected),
                "missing {expected} in {not_found_msg:?}"
            );
        }
        for forbidden in [
            '\u{00AD}',
            '\u{200B}',
            '\u{202E}',
            '\u{2060}',
            '\u{FEFF}',
            '\u{E0041}',
        ] {
            assert!(
                !not_found_msg.contains(forbidden),
                "raw forbidden char {forbidden:?} in {not_found_msg:?}"
            );
        }
    }

    #[test]
    fn sign_relay_directory_rejects_invalid_inputs_before_signing() {
        let signer = DirectorySigningKey::generate().unwrap();
        assert_eq!(
            sign_relay_directory(&signer, 1, 2_000, 1_000, sample_relays()),
            Err(RelayDirectoryError::InvalidWindow)
        );
    }
}
