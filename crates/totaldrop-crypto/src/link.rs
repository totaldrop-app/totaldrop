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
}

impl core::fmt::Display for PowError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            PowError::InvalidDifficulty => "proof-of-work difficulty exceeds maximum",
            PowError::Exhausted => "proof-of-work attempt budget exhausted",
        })
    }
}

impl std::error::Error for PowError {}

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
        let (_, cnt_part) = prefix.split_at_mut(23 + POW_NONCE_SIZE + 1 + 8 + POW_MAC_SIZE);
        cnt_part.copy_from_slice(&counter.to_be_bytes());
        let digest: [u8; 32] = Sha256::digest(prefix.as_slice()).into();
        if leading_zero_bits(&digest) >= target {
            return Ok(counter);
        }
    }
    Err(PowError::Exhausted)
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
#[path = "link_tests.rs"]
mod tests;
