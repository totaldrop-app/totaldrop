// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Cryptographic primitives for offline links and encrypted store containers
//! (spec section 9).
//!
//! An offline link carries a random 32-byte [`LinkKey`] strictly inside the
//! URL `#` fragment alongside a 16-byte `container_id`. Both sides derive:
//!
//! ```text
//! K_manifest = derive_key("totaldrop TD0 link manifest", link_key || container_id)
//! K_content  = derive_key("totaldrop TD0 link content",  link_key || container_id)
//! ```
//!
//! Each call to [`seal_link_manifest`] draws a fresh 24-byte random `salt`
//! from the OS CSPRNG, derives a fresh per-seal 32-byte key:
//!
//! ```text
//! K_seal = blake3::derive_key("totaldrop TD0 link manifest seal", K_manifest || container_id || salt)
//! ```
//!
//! seals the manifest with ChaCha20-Poly1305 under `K_seal`, nonce `[0u8; 12]`,
//! and `AAD = "totaldrop TD0 link manifest" || container_id || salt`, and
//! prepends `salt` to the ciphertext (`salt[24] || ciphertext || tag[16]`).
//! Because every seal uses a fresh 192-bit random salt to derive an independent
//! AEAD key, repeated seals under the same `(link_key, container_id)` cannot
//! reuse a ChaCha20 keystream or Poly1305 one-time key. File chunks reuse
//! [`crate::EntryCipher`] with `K_content` and `container_id`.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hmac::{Hmac, Mac};
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use zeroize::{Zeroize, ZeroizeOnDrop};

type HmacSha256 = Hmac<Sha256>;

use crate::{ContentKey, Error, Purpose, TAG_SIZE, derive_key};

/// Length of an offline link secret key, in bytes.
pub const LINK_KEY_SIZE: usize = 32;

/// Length of a store container identifier, in bytes.
pub const CONTAINER_ID_SIZE: usize = 16;

/// Length of a store container delete token, in bytes.
pub const DELETE_TOKEN_SIZE: usize = 32;

/// Length of a stateless proof-of-work challenge nonce, in bytes.
pub const POW_NONCE_SIZE: usize = 32;

/// Length of a stateless proof-of-work challenge MAC, in bytes.
pub const POW_MAC_SIZE: usize = 32;

/// Maximum proof-of-work difficulty in leading zero bits accepted by clients
/// and servers.
pub const MAX_POW_DIFFICULTY: u8 = 32;

/// Maximum plaintext length of a link manifest, in bytes (16 MiB).
pub const MAX_LINK_MANIFEST_PLAINTEXT: usize = 16 * 1024 * 1024;

/// Length of the per-seal random salt prepended to an encrypted manifest, in
/// bytes (192 bits).
pub const MANIFEST_SALT_SIZE: usize = 24;

/// Total byte overhead of a sealed link manifest (`MANIFEST_SALT_SIZE + TAG_SIZE`
/// = 40 bytes).
pub const MANIFEST_OVERHEAD: usize = MANIFEST_SALT_SIZE + TAG_SIZE;

/// AAD prefix for offline link manifest encryption (27 bytes).
pub const LINK_MANIFEST_AAD_PREFIX: &[u8; 27] = b"totaldrop TD0 link manifest";

/// BLAKE3 `derive_key` context string for per-seal manifest subkeys.
pub const LINK_MANIFEST_SEAL_DOMAIN: &str = "totaldrop TD0 link manifest seal";

/// Domain separator for stateless store PoW challenge MACs (29 bytes).
pub const POW_CHALLENGE_DOMAIN: &[u8; 29] = b"totaldrop TD0 store challenge";

/// Domain separator for store PoW digest verification (23 bytes).
pub const POW_DOMAIN: &[u8; 23] = b"totaldrop TD0 store pow";

/// Domain separator for hashing store delete tokens (26 bytes).
pub const DELETE_TOKEN_DOMAIN: &[u8; 26] = b"totaldrop TD0 store delete";

/// Fixed all-zero 12-byte nonce used once under each fresh per-seal key
/// `K_seal` derived from `(K_manifest, container_id, salt)`.
const MANIFEST_NONCE: [u8; 12] = [0u8; 12];

/// The 32-byte secret key carried in the `#` fragment of an offline link.
/// Wiped from memory on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct LinkKey([u8; LINK_KEY_SIZE]);

impl LinkKey {
    /// Generate a fresh random link key from the operating system CSPRNG.
    pub fn generate() -> Result<Self, Error> {
        let mut bytes = [0u8; LINK_KEY_SIZE];
        getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
        Ok(Self(bytes))
    }

    /// Wrap raw 32-byte key material parsed from an offline link fragment.
    pub fn from_bytes(bytes: [u8; LINK_KEY_SIZE]) -> Self {
        Self(bytes)
    }

    /// Access the raw 32-byte key material.
    pub fn as_bytes(&self) -> &[u8; LINK_KEY_SIZE] {
        &self.0
    }
}

impl core::fmt::Debug for LinkKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("LinkKey(..)")
    }
}

impl PartialEq for LinkKey {
    fn eq(&self, other: &Self) -> bool {
        bool::from(self.0.ct_eq(&other.0))
    }
}

impl Eq for LinkKey {}

/// The 32-byte secret token that authorizes early deletion of a store
/// container. Wiped from memory on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct DeleteToken([u8; DELETE_TOKEN_SIZE]);

impl DeleteToken {
    /// Generate a fresh random delete token from the operating system CSPRNG.
    pub fn generate() -> Result<Self, Error> {
        let mut bytes = [0u8; DELETE_TOKEN_SIZE];
        getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
        Ok(Self(bytes))
    }

    /// Wrap an existing 32-byte delete token.
    pub fn from_bytes(bytes: [u8; DELETE_TOKEN_SIZE]) -> Self {
        Self(bytes)
    }

    /// Access the raw 32-byte token bytes.
    pub fn as_bytes(&self) -> &[u8; DELETE_TOKEN_SIZE] {
        &self.0
    }

    /// Compute the domain-separated SHA-256 commitment stored by the server.
    pub fn hash(&self) -> [u8; 32] {
        hash_delete_token(&self.0)
    }
}

impl core::fmt::Debug for DeleteToken {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("DeleteToken(..)")
    }
}

impl PartialEq for DeleteToken {
    fn eq(&self, other: &Self) -> bool {
        bool::from(self.0.ct_eq(&other.0))
    }
}

impl Eq for DeleteToken {}

/// The derived 32-byte key `K_manifest` used to seal and open an offline
/// container's encrypted manifest. Wiped from memory on drop.
///
/// [`seal_link_manifest`] derives a fresh per-seal ChaCha20-Poly1305 subkey
/// from `(K_manifest, container_id, random 24-byte salt)` on every call, so
/// sealing cannot repeat a keystream or Poly1305 one-time key even if a caller
/// retries under the same `(LinkKey, container_id)`.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct LinkManifestKey([u8; 32]);

impl LinkManifestKey {
    /// Wrap derived manifest key bytes.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Access the raw derived manifest key bytes.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl core::fmt::Debug for LinkManifestKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("LinkManifestKey(..)")
    }
}

impl PartialEq for LinkManifestKey {
    fn eq(&self, other: &Self) -> bool {
        bool::from(self.0.ct_eq(&other.0))
    }
}

impl Eq for LinkManifestKey {}

/// The pair of domain-separated keys derived from an offline link's
/// `(LinkKey, container_id)`.
pub struct LinkKeys {
    /// Key for ChaCha20-Poly1305 encryption of the container manifest.
    pub manifest: LinkManifestKey,
    /// Root content key passed to [`crate::EntryCipher`] for file chunks.
    pub content: ContentKey,
}

impl core::fmt::Debug for LinkKeys {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LinkKeys")
            .field("manifest", &self.manifest)
            .field("content", &self.content)
            .finish()
    }
}

/// Derive `K_manifest` and `K_content` for an offline container using BLAKE3
/// `derive_key` with [`Purpose::LinkManifest`] and [`Purpose::LinkContent`].
pub fn derive_link_keys(link_key: &LinkKey, container_id: &[u8; CONTAINER_ID_SIZE]) -> LinkKeys {
    let mut material = [0u8; LINK_KEY_SIZE + CONTAINER_ID_SIZE];
    let (key_part, id_part) = material.split_at_mut(LINK_KEY_SIZE);
    key_part.copy_from_slice(link_key.as_bytes());
    id_part.copy_from_slice(container_id);

    let manifest = LinkManifestKey::from_bytes(derive_key(Purpose::LinkManifest, &material));
    let content = ContentKey::from_bytes(derive_key(Purpose::LinkContent, &material));
    material.zeroize();

    LinkKeys { manifest, content }
}

fn derive_manifest_seal_key(
    key: &LinkManifestKey,
    container_id: &[u8; CONTAINER_ID_SIZE],
    salt: &[u8; MANIFEST_SALT_SIZE],
) -> [u8; 32] {
    let mut material = [0u8; 32 + CONTAINER_ID_SIZE + MANIFEST_SALT_SIZE];
    let (key_part, rest) = material.split_at_mut(32);
    let (id_part, salt_part) = rest.split_at_mut(CONTAINER_ID_SIZE);
    key_part.copy_from_slice(key.as_bytes());
    id_part.copy_from_slice(container_id);
    salt_part.copy_from_slice(salt);

    let seal_key = blake3::derive_key(LINK_MANIFEST_SEAL_DOMAIN, &material);
    material.zeroize();
    seal_key
}

fn manifest_aad(
    container_id: &[u8; CONTAINER_ID_SIZE],
    salt: &[u8; MANIFEST_SALT_SIZE],
) -> [u8; 27 + CONTAINER_ID_SIZE + MANIFEST_SALT_SIZE] {
    let mut aad = [0u8; 27 + CONTAINER_ID_SIZE + MANIFEST_SALT_SIZE];
    let (prefix, rest) = aad.split_at_mut(27);
    let (id, salt_part) = rest.split_at_mut(CONTAINER_ID_SIZE);
    prefix.copy_from_slice(LINK_MANIFEST_AAD_PREFIX);
    id.copy_from_slice(container_id);
    salt_part.copy_from_slice(salt);
    aad
}

fn seal_link_manifest_with_salt(
    key: &LinkManifestKey,
    container_id: &[u8; CONTAINER_ID_SIZE],
    salt: &[u8; MANIFEST_SALT_SIZE],
    plaintext: &[u8],
) -> Result<Vec<u8>, Error> {
    if plaintext.len() > MAX_LINK_MANIFEST_PLAINTEXT {
        return Err(Error::Malformed);
    }
    let aad = manifest_aad(container_id, salt);
    let mut seal_key = derive_manifest_seal_key(key, container_id, salt);
    let cipher = ChaCha20Poly1305::new(&Key::from(seal_key));
    seal_key.zeroize();
    let nonce = Nonce::from(MANIFEST_NONCE);
    let body = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Malformed)?;
    let mut out = Vec::with_capacity(MANIFEST_SALT_SIZE.saturating_add(body.len()));
    out.extend_from_slice(salt);
    out.extend_from_slice(&body);
    Ok(out)
}

/// Seal an encoded offline link manifest with ChaCha20-Poly1305.
///
/// Draws a fresh 24-byte random `salt` from the OS CSPRNG, derives a per-seal
/// subkey `K_seal = blake3::derive_key("totaldrop TD0 link manifest seal",
/// K_manifest || container_id || salt)`, seals `plaintext` with nonce
/// `[0u8; 12]` and `AAD = "totaldrop TD0 link manifest" || container_id ||
/// salt`, and returns `salt || ciphertext || tag`.
pub fn seal_link_manifest(
    key: &LinkManifestKey,
    container_id: &[u8; CONTAINER_ID_SIZE],
    plaintext: &[u8],
) -> Result<Vec<u8>, Error> {
    if plaintext.len() > MAX_LINK_MANIFEST_PLAINTEXT {
        return Err(Error::Malformed);
    }
    let mut salt = [0u8; MANIFEST_SALT_SIZE];
    getrandom::fill(&mut salt).map_err(|_| Error::Random)?;
    seal_link_manifest_with_salt(key, container_id, &salt, plaintext)
}

/// Open and authenticate an encrypted offline link manifest (`salt ||
/// ciphertext || tag`).
///
/// Returns [`Error::Malformed`] if the input is shorter than
/// [`MANIFEST_OVERHEAD`] (40 bytes) or larger than
/// `MAX_LINK_MANIFEST_PLAINTEXT + MANIFEST_OVERHEAD`, and
/// [`Error::Inauthentic`] if authentication fails.
pub fn open_link_manifest(
    key: &LinkManifestKey,
    container_id: &[u8; CONTAINER_ID_SIZE],
    ciphertext: &[u8],
) -> Result<Vec<u8>, Error> {
    let max_ct = MAX_LINK_MANIFEST_PLAINTEXT.saturating_add(MANIFEST_OVERHEAD);
    if ciphertext.len() < MANIFEST_OVERHEAD || ciphertext.len() > max_ct {
        return Err(Error::Malformed);
    }
    let (salt_slice, body) = ciphertext.split_at(MANIFEST_SALT_SIZE);
    let salt: &[u8; MANIFEST_SALT_SIZE] = salt_slice.try_into().map_err(|_| Error::Malformed)?;
    let aad = manifest_aad(container_id, salt);
    let mut seal_key = derive_manifest_seal_key(key, container_id, salt);
    let cipher = ChaCha20Poly1305::new(&Key::from(seal_key));
    seal_key.zeroize();
    let nonce = Nonce::from(MANIFEST_NONCE);
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: body,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Inauthentic)
}

/// Build the 70-byte input for a stateless PoW challenge MAC.
fn challenge_mac_input(
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
) -> [u8; 29 + POW_NONCE_SIZE + 1 + 8] {
    let mut buf = [0u8; 29 + POW_NONCE_SIZE + 1 + 8];
    let (domain, rest) = buf.split_at_mut(29);
    let (nonce_part, rest) = rest.split_at_mut(POW_NONCE_SIZE);
    let (diff_part, exp_part) = rest.split_at_mut(1);
    domain.copy_from_slice(POW_CHALLENGE_DOMAIN);
    nonce_part.copy_from_slice(nonce);
    diff_part.copy_from_slice(&[difficulty_bits]);
    exp_part.copy_from_slice(&expires_at.to_be_bytes());
    buf
}

/// Compute the HMAC-SHA-256 MAC authenticating a stateless store PoW
/// challenge (compatible with Cloudflare Workers WebCrypto `HMAC`/`SHA-256`).
pub fn compute_pow_mac(
    server_secret: &[u8; 32],
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
) -> [u8; POW_MAC_SIZE] {
    let input = challenge_mac_input(nonce, difficulty_bits, expires_at);
    // HMAC-SHA-256 accepts keys of any length; 32 bytes always succeeds.
    let Ok(mut mac) = HmacSha256::new_from_slice(server_secret) else {
        return [0u8; POW_MAC_SIZE];
    };
    mac.update(&input);
    mac.finalize().into_bytes().into()
}

/// Verify a stateless store PoW challenge MAC in constant time.
pub fn verify_pow_mac(
    server_secret: &[u8; 32],
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
    mac: &[u8; POW_MAC_SIZE],
) -> bool {
    let input = challenge_mac_input(nonce, difficulty_bits, expires_at);
    let Ok(mut expected) = HmacSha256::new_from_slice(server_secret) else {
        return false;
    };
    expected.update(&input);
    expected.verify_slice(mac).is_ok()
}

/// Compute the SHA-256 digest for a candidate store PoW counter.
pub fn pow_hash(
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
    mac: &[u8; POW_MAC_SIZE],
    counter: u64,
) -> [u8; 32] {
    let mut buf = [0u8; 23 + POW_NONCE_SIZE + 1 + 8 + POW_MAC_SIZE + 8];
    let (domain, rest) = buf.split_at_mut(23);
    let (nonce_part, rest) = rest.split_at_mut(POW_NONCE_SIZE);
    let (diff_part, rest) = rest.split_at_mut(1);
    let (exp_part, rest) = rest.split_at_mut(8);
    let (mac_part, cnt_part) = rest.split_at_mut(POW_MAC_SIZE);
    domain.copy_from_slice(POW_DOMAIN);
    nonce_part.copy_from_slice(nonce);
    diff_part.copy_from_slice(&[difficulty_bits]);
    exp_part.copy_from_slice(&expires_at.to_be_bytes());
    mac_part.copy_from_slice(mac);
    cnt_part.copy_from_slice(&counter.to_be_bytes());
    Sha256::digest(buf.as_slice()).into()
}

/// Count the leading zero bits of a 32-byte digest (`0..=256`).
pub fn leading_zero_bits(digest: &[u8; 32]) -> u32 {
    let mut total: u32 = 0;
    for &byte in digest {
        let zeros = byte.leading_zeros();
        total = total.saturating_add(zeros);
        if byte != 0 {
            break;
        }
    }
    total
}

/// Check whether `counter` satisfies the proof-of-work target for a challenge.
///
/// Rejects difficulties greater than [`MAX_POW_DIFFICULTY`].
///
/// # Security
///
/// This function checks **only** the SHA-256 difficulty condition; it does NOT
/// authenticate the server's challenge MAC or check `expires_at`. Store
/// servers accepting client PoW solutions MUST call [`verify_pow_solution`]
/// (which enforces expiry, [`verify_pow_mac`], and `verify_pow` together) and
/// record the accepted `nonce` in a single-use replay set.
pub fn verify_pow(
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
    mac: &[u8; POW_MAC_SIZE],
    counter: u64,
) -> bool {
    if difficulty_bits > MAX_POW_DIFFICULTY {
        return false;
    }
    let digest = pow_hash(nonce, difficulty_bits, expires_at, mac, counter);
    leading_zero_bits(&digest) >= u32::from(difficulty_bits)
}

/// Verify a complete stateless proof-of-work solution in one call:
///
/// 1. Rejects expired challenges (`now_unix_secs >= expires_at`).
/// 2. Authenticates `(nonce, difficulty_bits, expires_at)` against `secret`
///    in constant time via [`verify_pow_mac`].
/// 3. Verifies that `counter` meets `difficulty_bits` leading zero bits via
///    [`verify_pow`].
///
/// Callers must additionally track accepted `nonce` values in a single-use
/// replay cache until `expires_at`.
pub fn verify_pow_solution(
    server_secret: &[u8; 32],
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
    now_unix_secs: u64,
    mac: &[u8; POW_MAC_SIZE],
    counter: u64,
) -> bool {
    if now_unix_secs >= expires_at {
        return false;
    }
    if !verify_pow_mac(server_secret, nonce, difficulty_bits, expires_at, mac) {
        return false;
    }
    verify_pow(nonce, difficulty_bits, expires_at, mac, counter)
}

/// Why [`solve_pow`] could not return a solution counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowError {
    /// Requested difficulty exceeded [`MAX_POW_DIFFICULTY`].
    InvalidDifficulty,
    /// No counter in `0..max_attempts` met the target difficulty; callers can
    /// fetch a fresh challenge and retry.
    Exhausted,
    /// Solving was aborted because the caller's cancellation flag was set.
    Cancelled,
}

impl core::fmt::Display for PowError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            PowError::InvalidDifficulty => "proof-of-work difficulty exceeds maximum",
            PowError::Exhausted => "proof-of-work attempt budget exhausted",
            PowError::Cancelled => "proof-of-work solving cancelled",
        })
    }
}

impl std::error::Error for PowError {}

/// Find a `counter` in `0..max_attempts` that satisfies `difficulty_bits`
/// leading zero bits for the given PoW challenge, checking `cancel` every
/// 4096 iterations so callers can abort promptly.
pub fn solve_pow_cancellable(
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
    mac: &[u8; POW_MAC_SIZE],
    max_attempts: u64,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<u64, PowError> {
    use std::sync::atomic::Ordering;

    if difficulty_bits > MAX_POW_DIFFICULTY {
        return Err(PowError::InvalidDifficulty);
    }
    let target = u32::from(difficulty_bits);
    let mut prefix = [0u8; 23 + POW_NONCE_SIZE + 1 + 8 + POW_MAC_SIZE + 8];
    let (domain, rest) = prefix.split_at_mut(23);
    let (nonce_part, rest) = rest.split_at_mut(POW_NONCE_SIZE);
    let (diff_part, rest) = rest.split_at_mut(1);
    let (exp_part, rest) = rest.split_at_mut(8);
    let (mac_part, _) = rest.split_at_mut(POW_MAC_SIZE);
    domain.copy_from_slice(POW_DOMAIN);
    nonce_part.copy_from_slice(nonce);
    diff_part.copy_from_slice(&[difficulty_bits]);
    exp_part.copy_from_slice(&expires_at.to_be_bytes());
    mac_part.copy_from_slice(mac);

    for counter in 0..max_attempts {
        if (counter & 0xfff) == 0 && cancel.load(Ordering::Relaxed) {
            return Err(PowError::Cancelled);
        }
        let (_, cnt_part) = prefix.split_at_mut(23 + POW_NONCE_SIZE + 1 + 8 + POW_MAC_SIZE);
        cnt_part.copy_from_slice(&counter.to_be_bytes());
        let digest: [u8; 32] = Sha256::digest(prefix.as_slice()).into();
        if leading_zero_bits(&digest) >= target {
            return Ok(counter);
        }
    }
    Err(PowError::Exhausted)
}

/// Find a `counter` in `0..max_attempts` that satisfies `difficulty_bits`
/// leading zero bits for the given PoW challenge.
///
/// Returns [`PowError::InvalidDifficulty`] if
/// `difficulty_bits > MAX_POW_DIFFICULTY`, or [`PowError::Exhausted`] if no
/// solution is found within `max_attempts` iterations.
pub fn solve_pow(
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
    mac: &[u8; POW_MAC_SIZE],
    max_attempts: u64,
) -> Result<u64, PowError> {
    solve_pow_cancellable(
        nonce,
        difficulty_bits,
        expires_at,
        mac,
        max_attempts,
        &std::sync::atomic::AtomicBool::new(false),
    )
}

/// Compute the domain-separated SHA-256 hash of a 32-byte container delete
/// token (`SHA-256("totaldrop TD0 store delete" || token)`).
pub fn hash_delete_token(token: &[u8; DELETE_TOKEN_SIZE]) -> [u8; 32] {
    let mut buf = [0u8; 26 + DELETE_TOKEN_SIZE];
    let (domain, tok) = buf.split_at_mut(26);
    domain.copy_from_slice(DELETE_TOKEN_DOMAIN);
    tok.copy_from_slice(token);
    let hash: [u8; 32] = Sha256::digest(buf.as_slice()).into();
    buf.zeroize();
    hash
}

/// Verify a raw delete token against its stored hash in constant time.
pub fn verify_delete_token(token: &[u8; DELETE_TOKEN_SIZE], expected_hash: &[u8; 32]) -> bool {
    let computed = hash_delete_token(token);
    bool::from(computed.ct_eq(expected_hash))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;
    use crate::EntryCipher;

    fn hex(bytes: &[u8]) -> String {
        use core::fmt::Write;
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            let _ = write!(s, "{b:02x}");
        }
        s
    }

    #[test]
    fn key_derivation_separates_manifest_content_container_and_key() {
        let k1 = LinkKey::from_bytes([0x11; 32]);
        let k2 = LinkKey::from_bytes([0x22; 32]);
        let id1 = [0xAA; 16];
        let id2 = [0xBB; 16];

        let d1 = derive_link_keys(&k1, &id1);
        let d1_again = derive_link_keys(&k1, &id1);
        let d2 = derive_link_keys(&k1, &id2);
        let d3 = derive_link_keys(&k2, &id1);

        assert_eq!(d1.manifest, d1_again.manifest);
        assert_eq!(d1.content.as_bytes(), d1_again.content.as_bytes());
        assert_ne!(d1.manifest.as_bytes(), d1.content.as_bytes());
        assert_ne!(d1.manifest, d2.manifest);
        assert_ne!(d1.content.as_bytes(), d2.content.as_bytes());
        assert_ne!(d1.manifest, d3.manifest);
        assert_ne!(d1.content.as_bytes(), d3.content.as_bytes());
    }

    #[test]
    fn link_manifest_round_trip_and_authentication_failures() {
        let key = LinkKey::generate().unwrap();
        let id = [0x42; 16];
        let other_id = [0x43; 16];
        let sender_keys = derive_link_keys(&key, &id);
        let receiver_keys = derive_link_keys(&key, &id);
        let other_keys = derive_link_keys(&LinkKey::from_bytes([0x99; 32]), &id);

        let pt = b"deterministic CBOR manifest bytes";
        let ct = seal_link_manifest(&sender_keys.manifest, &id, pt).unwrap();
        assert_eq!(ct.len(), pt.len() + MANIFEST_OVERHEAD);

        // Sealing the same plaintext twice under the same (LinkKey, container_id)
        // draws a fresh random salt and produces a distinct ciphertext.
        let ct2 = seal_link_manifest(&sender_keys.manifest, &id, pt).unwrap();
        assert_ne!(&ct[..MANIFEST_SALT_SIZE], &ct2[..MANIFEST_SALT_SIZE]);
        assert_ne!(&ct[MANIFEST_SALT_SIZE..], &ct2[MANIFEST_SALT_SIZE..]);

        let opened = open_link_manifest(&receiver_keys.manifest, &id, &ct).unwrap();
        assert_eq!(opened, pt);
        let opened2 = open_link_manifest(&receiver_keys.manifest, &id, &ct2).unwrap();
        assert_eq!(opened2, pt);

        // Wrong container ID fails AAD authentication.
        assert_eq!(
            open_link_manifest(&receiver_keys.manifest, &other_id, &ct),
            Err(Error::Inauthentic)
        );
        // Wrong key fails authentication.
        assert_eq!(
            open_link_manifest(&other_keys.manifest, &id, &ct),
            Err(Error::Inauthentic)
        );
        // Flipped bit in salt prefix fails authentication.
        let mut tampered_salt = ct.clone();
        tampered_salt[0] ^= 0x01;
        assert_eq!(
            open_link_manifest(&receiver_keys.manifest, &id, &tampered_salt),
            Err(Error::Inauthentic)
        );
        // Flipped bit in ciphertext/tag body fails authentication.
        let mut tampered_body = ct.clone();
        tampered_body[MANIFEST_SALT_SIZE] ^= 0x01;
        assert_eq!(
            open_link_manifest(&receiver_keys.manifest, &id, &tampered_body),
            Err(Error::Inauthentic)
        );
        // Truncated below MANIFEST_OVERHEAD (salt + tag) is Malformed.
        assert_eq!(
            open_link_manifest(&receiver_keys.manifest, &id, &ct[..MANIFEST_OVERHEAD - 1]),
            Err(Error::Malformed)
        );
        // Empty plaintext seals and opens cleanly under a fresh key.
        let empty_key = LinkKey::generate().unwrap();
        let empty_id = [0x44; 16];
        let empty_sender = derive_link_keys(&empty_key, &empty_id);
        let empty_receiver = derive_link_keys(&empty_key, &empty_id);
        let empty_ct = seal_link_manifest(&empty_sender.manifest, &empty_id, b"").unwrap();
        assert_eq!(empty_ct.len(), MANIFEST_OVERHEAD);
        assert_eq!(
            open_link_manifest(&empty_receiver.manifest, &empty_id, &empty_ct).unwrap(),
            b""
        );
    }

    #[test]
    fn link_manifest_rejects_oversized_inputs() {
        let id = [0x10; 16];
        let seal_key = LinkManifestKey::from_bytes([0x55; 32]);
        let huge_pt = vec![0u8; MAX_LINK_MANIFEST_PLAINTEXT + 1];
        assert_eq!(
            seal_link_manifest(&seal_key, &id, &huge_pt),
            Err(Error::Malformed)
        );
        let open_key = LinkManifestKey::from_bytes([0x55; 32]);
        let huge_ct = vec![0u8; MAX_LINK_MANIFEST_PLAINTEXT + MANIFEST_OVERHEAD + 1];
        assert_eq!(
            open_link_manifest(&open_key, &id, &huge_ct),
            Err(Error::Malformed)
        );
    }

    #[test]
    fn derived_content_key_works_with_entry_cipher() {
        let link_key = LinkKey::from_bytes([0x77; 32]);
        let id = [0x01; 16];
        let keys = derive_link_keys(&link_key, &id);

        let sender = EntryCipher::new(&keys.content, &id, 0);
        let receiver = EntryCipher::new(&keys.content, &id, 0);
        let ct = sender.seal(0, true, b"offline file chunk").unwrap();
        let pt = receiver.open(0, true, &ct).unwrap();
        assert_eq!(pt, b"offline file chunk");
    }

    #[test]
    fn leading_zero_bits_handles_all_boundaries() {
        assert_eq!(leading_zero_bits(&[0u8; 32]), 256);
        let mut d = [0u8; 32];
        d[0] = 0x80;
        assert_eq!(leading_zero_bits(&d), 0);
        d[0] = 0x00;
        d[1] = 0x0F;
        assert_eq!(leading_zero_bits(&d), 12);
        let mut last_bit = [0u8; 32];
        last_bit[31] = 0x01;
        assert_eq!(leading_zero_bits(&last_bit), 255);
    }

    #[test]
    fn pow_mac_and_solve_verify_round_trip() {
        let secret = [0x33; 32];
        let nonce = [0x44; 32];
        let difficulty = 8;
        let expires_at = 1_800_000_000;

        let mac = compute_pow_mac(&secret, &nonce, difficulty, expires_at);
        assert!(verify_pow_mac(
            &secret, &nonce, difficulty, expires_at, &mac
        ));

        let mut bad_mac = mac;
        bad_mac[31] ^= 1;
        assert!(!verify_pow_mac(
            &secret, &nonce, difficulty, expires_at, &bad_mac
        ));
        assert!(!verify_pow_mac(
            &secret,
            &nonce,
            difficulty + 1,
            expires_at,
            &mac
        ));
        assert!(!verify_pow_mac(
            &secret,
            &nonce,
            difficulty,
            expires_at + 1,
            &mac
        ));

        let counter = solve_pow(&nonce, difficulty, expires_at, &mac, 100_000).unwrap();
        assert!(verify_pow(&nonce, difficulty, expires_at, &mac, counter));
        assert!(verify_pow_solution(
            &secret,
            &nonce,
            difficulty,
            expires_at,
            expires_at - 1,
            &mac,
            counter
        ));
        assert!(!verify_pow_solution(
            &secret, &nonce, difficulty, expires_at, expires_at, &mac, counter
        ));
        assert!(!verify_pow_solution(
            &secret,
            &nonce,
            difficulty,
            expires_at,
            expires_at + 1,
            &mac,
            counter
        ));
        assert!(!verify_pow_solution(
            &secret,
            &nonce,
            difficulty,
            expires_at,
            expires_at - 1,
            &bad_mac,
            counter
        ));
        let wrong_secret = [0x99; 32];
        assert!(!verify_pow_solution(
            &wrong_secret,
            &nonce,
            difficulty,
            expires_at,
            expires_at - 1,
            &mac,
            counter
        ));
        let wrong_counter = (1u64..)
            .map(|delta| counter.wrapping_add(delta))
            .find(|&c| !verify_pow(&nonce, difficulty, expires_at, &mac, c))
            .unwrap();
        assert!(!verify_pow_solution(
            &secret,
            &nonce,
            difficulty,
            expires_at,
            expires_at - 1,
            &mac,
            wrong_counter
        ));

        // Difficulty 0 succeeds on counter 0 immediately.
        let mac0 = compute_pow_mac(&secret, &nonce, 0, expires_at);
        assert_eq!(solve_pow(&nonce, 0, expires_at, &mac0, 1).unwrap(), 0);
        assert!(verify_pow(&nonce, 0, expires_at, &mac0, 0));

        // Exhausted attempts fails with PowError::Exhausted (distinct from InvalidDifficulty).
        assert_eq!(
            solve_pow(&nonce, difficulty, expires_at, &mac, 0),
            Err(PowError::Exhausted)
        );
        // Excessive difficulty fails closed with PowError::InvalidDifficulty.
        assert!(!verify_pow(
            &nonce,
            MAX_POW_DIFFICULTY + 1,
            expires_at,
            &mac,
            0
        ));
        assert_eq!(
            solve_pow(&nonce, MAX_POW_DIFFICULTY + 1, expires_at, &mac, 10),
            Err(PowError::InvalidDifficulty)
        );
        assert!(!PowError::Exhausted.to_string().is_empty());
        assert!(!PowError::InvalidDifficulty.to_string().is_empty());
    }

    #[test]
    fn delete_token_hash_and_constant_time_verify() {
        let token = DeleteToken::generate().unwrap();
        let hash = token.hash();
        assert!(verify_delete_token(token.as_bytes(), &hash));

        let mut wrong_token = *token.as_bytes();
        wrong_token[0] ^= 0x80;
        assert!(!verify_delete_token(&wrong_token, &hash));

        let mut wrong_hash = hash;
        wrong_hash[31] ^= 0x01;
        assert!(!verify_delete_token(token.as_bytes(), &wrong_hash));
    }

    #[test]
    fn debug_redacts_all_secret_types() {
        let link_key = LinkKey::from_bytes([0xAB; 32]);
        let delete_token = DeleteToken::from_bytes([0xCD; 32]);
        let keys = derive_link_keys(&link_key, &[0xEF; 16]);

        assert_eq!(format!("{link_key:?}"), "LinkKey(..)");
        assert_eq!(format!("{delete_token:?}"), "DeleteToken(..)");
        assert_eq!(format!("{:?}", keys.manifest), "LinkManifestKey(..)");
        let dbg = format!("{keys:?}");
        assert!(dbg.contains("LinkManifestKey(..)"));
        assert!(dbg.contains("ContentKey(..)"));
        assert!(!dbg.contains("171"));
        assert!(!dbg.contains("ab"));
        assert_eq!(link_key, LinkKey::from_bytes([0xAB; 32]));
        assert_ne!(link_key, LinkKey::from_bytes([0xAC; 32]));
        assert_eq!(delete_token, DeleteToken::from_bytes([0xCD; 32]));
        assert_ne!(delete_token, DeleteToken::from_bytes([0xCE; 32]));
    }

    #[test]
    fn golden_cross_implementation_vectors() {
        // Fixed inputs shared verbatim with server/store-worker/test/pow.test.ts.
        let secret = [0x11u8; 32];
        let nonce = [0x22u8; 32];
        let difficulty: u8 = 8;
        let expires_at: u64 = 1_700_000_000;
        let counter: u64 = 42;
        let delete_token = [0x33u8; 32];

        let mac = compute_pow_mac(&secret, &nonce, difficulty, expires_at);
        let digest = pow_hash(&nonce, difficulty, expires_at, &mac, counter);
        let del_hash = hash_delete_token(&delete_token);

        // Sanity checks against independent HMAC-SHA-256 / SHA-256 invocations.
        let mut raw_mac_in = Vec::new();
        raw_mac_in.extend_from_slice(b"totaldrop TD0 store challenge");
        raw_mac_in.extend_from_slice(&nonce);
        raw_mac_in.push(difficulty);
        raw_mac_in.extend_from_slice(&expires_at.to_be_bytes());
        assert_eq!(raw_mac_in.len(), 70);
        let mut h = HmacSha256::new_from_slice(&secret).unwrap();
        h.update(&raw_mac_in);
        let expected_mac: [u8; 32] = h.finalize().into_bytes().into();
        assert_eq!(mac, expected_mac);

        let mut raw_pow_in = Vec::new();
        raw_pow_in.extend_from_slice(b"totaldrop TD0 store pow");
        raw_pow_in.extend_from_slice(&nonce);
        raw_pow_in.push(difficulty);
        raw_pow_in.extend_from_slice(&expires_at.to_be_bytes());
        raw_pow_in.extend_from_slice(&mac);
        raw_pow_in.extend_from_slice(&counter.to_be_bytes());
        assert_eq!(raw_pow_in.len(), 104);
        assert_eq!(digest, <[u8; 32]>::from(Sha256::digest(&raw_pow_in)));

        let mut raw_del_in = Vec::new();
        raw_del_in.extend_from_slice(b"totaldrop TD0 store delete");
        raw_del_in.extend_from_slice(&delete_token);
        assert_eq!(raw_del_in.len(), 58);
        assert_eq!(del_hash, <[u8; 32]>::from(Sha256::digest(&raw_del_in)));

        // Exact golden vectors shared verbatim with Cloudflare Workers WebCrypto
        // (`server/store-worker/test/pow.test.ts`).
        assert_eq!(
            hex(&mac),
            "3f57564df7c38d37b6df8f14db9b40115a36f283b879bf2ac2ebdb0c06913801"
        );
        assert_eq!(
            hex(&digest),
            "11c19ca80400f0cd0ae41c9dc840b121ffc3bf4811662330a6216606512b9580"
        );
        assert_eq!(
            hex(&del_hash),
            "8eed23f9df90d6a18c2026645c5a7eb254bf2c7d0f79bfd41f8a26b12b46d742"
        );
    }

    #[test]
    fn golden_link_kdf_and_manifest_seal_vectors() {
        // Known-answer vectors for derive_link_keys, derive_manifest_seal_key,
        // and seal_link_manifest_with_salt, independently verified against the
        // BLAKE3 derive_key specification and OpenSSL RFC 8439 ChaCha20-Poly1305.
        let link_key = LinkKey::from_bytes([0x11u8; LINK_KEY_SIZE]);
        let container_id = [0x22u8; CONTAINER_ID_SIZE];
        let salt = [0x33u8; MANIFEST_SALT_SIZE];
        let plaintext = b"totaldrop link manifest vector";

        let sender_keys = derive_link_keys(&link_key, &container_id);
        assert_eq!(
            hex(sender_keys.manifest.as_bytes()),
            "5d28f1fae808773586e821088994ab5fd1abc68e7734abe8548ed5d28e5c1760"
        );
        assert_eq!(
            hex(sender_keys.content.as_bytes()),
            "3ff98d03a1b5bc586e79e408a7abf0c94d1717b2fc02ab8f679df5c8a0edfda3"
        );

        let seal_key = derive_manifest_seal_key(&sender_keys.manifest, &container_id, &salt);
        assert_eq!(
            hex(&seal_key),
            "77293502592de35d6e17b63bae1d3518a2e81c32bde9ac8f62a38ba3a88ee14b"
        );

        let sealed =
            seal_link_manifest_with_salt(&sender_keys.manifest, &container_id, &salt, plaintext)
                .unwrap();
        assert_eq!(
            hex(&sealed),
            "333333333333333333333333333333333333333333333333fffc6a6039d441961cbd8fe32f90988cb2fe70c023b8b5a8a409e413c07a90720e895ec098ea370430bd5991e6ad"
        );

        let receiver_keys = derive_link_keys(&link_key, &container_id);
        let opened = open_link_manifest(&receiver_keys.manifest, &container_id, &sealed).unwrap();
        assert_eq!(opened, plaintext);
    }

    #[test]
    fn solve_pow_cancellable_aborts_when_cancelled() {
        let cancel = std::sync::atomic::AtomicBool::new(true);
        let err = solve_pow_cancellable(
            &[0x11; 32],
            24,
            1_760_000_000,
            &[0x22; 32],
            1 << 28,
            &cancel,
        )
        .unwrap_err();
        assert_eq!(err, PowError::Cancelled);
        assert!(!err.to_string().is_empty());
    }
}
