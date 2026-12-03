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
//! The encrypted manifest is sealed with ChaCha20-Poly1305 under `K_manifest`,
//! nonce `[0u8; 12]` (unique per random `(link_key, container_id)`), and
//! `AAD = "totaldrop TD0 link manifest" || container_id`. File chunks reuse
//! [`crate::EntryCipher`] with `K_content` and `container_id`.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use zeroize::{Zeroize, ZeroizeOnDrop};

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

/// AAD prefix for offline link manifest encryption (27 bytes).
pub const LINK_MANIFEST_AAD_PREFIX: &[u8; 27] = b"totaldrop TD0 link manifest";

/// Domain separator for stateless store PoW challenge MACs (29 bytes).
pub const POW_CHALLENGE_DOMAIN: &[u8; 29] = b"totaldrop TD0 store challenge";

/// Domain separator for store PoW digest verification (23 bytes).
pub const POW_DOMAIN: &[u8; 23] = b"totaldrop TD0 store pow";

/// Domain separator for hashing store delete tokens (26 bytes).
pub const DELETE_TOKEN_DOMAIN: &[u8; 26] = b"totaldrop TD0 store delete";

/// Fixed all-zero 12-byte nonce for manifest encryption under a single-use
/// derived `K_manifest`.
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
        blake3::Hash::from(self.0) == other.0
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

    /// Compute the domain-separated BLAKE3 commitment stored by the server.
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
        blake3::Hash::from(self.0) == other.0
    }
}

impl Eq for DeleteToken {}

/// The derived 32-byte key `K_manifest` used to seal and open an offline
/// container's encrypted manifest. Wiped from memory on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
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
        blake3::Hash::from(self.0) == other.0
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

fn manifest_aad(container_id: &[u8; CONTAINER_ID_SIZE]) -> [u8; 27 + CONTAINER_ID_SIZE] {
    let mut aad = [0u8; 27 + CONTAINER_ID_SIZE];
    let (prefix, id) = aad.split_at_mut(27);
    prefix.copy_from_slice(LINK_MANIFEST_AAD_PREFIX);
    id.copy_from_slice(container_id);
    aad
}

/// Seal an encoded offline link manifest with ChaCha20-Poly1305.
///
/// Uses `key` (`K_manifest`), nonce `[0u8; 12]`, and
/// `AAD = "totaldrop TD0 link manifest" || container_id`.
pub fn seal_link_manifest(
    key: &LinkManifestKey,
    container_id: &[u8; CONTAINER_ID_SIZE],
    plaintext: &[u8],
) -> Result<Vec<u8>, Error> {
    if plaintext.len() > MAX_LINK_MANIFEST_PLAINTEXT {
        return Err(Error::Malformed);
    }
    let aad = manifest_aad(container_id);
    let cipher = ChaCha20Poly1305::new(&Key::from(*key.as_bytes()));
    let nonce = Nonce::from(MANIFEST_NONCE);
    cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Malformed)
}

/// Open and authenticate an encrypted offline link manifest.
///
/// Returns [`Error::Malformed`] if the ciphertext is shorter than the Poly1305
/// tag or larger than `MAX_LINK_MANIFEST_PLAINTEXT + TAG_SIZE`, and
/// [`Error::Inauthentic`] if authentication fails.
pub fn open_link_manifest(
    key: &LinkManifestKey,
    container_id: &[u8; CONTAINER_ID_SIZE],
    ciphertext: &[u8],
) -> Result<Vec<u8>, Error> {
    let max_ct = MAX_LINK_MANIFEST_PLAINTEXT.saturating_add(TAG_SIZE);
    if ciphertext.len() < TAG_SIZE || ciphertext.len() > max_ct {
        return Err(Error::Malformed);
    }
    let aad = manifest_aad(container_id);
    let cipher = ChaCha20Poly1305::new(&Key::from(*key.as_bytes()));
    let nonce = Nonce::from(MANIFEST_NONCE);
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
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

/// Compute the keyed BLAKE3 MAC authenticating a stateless store PoW
/// challenge.
pub fn compute_pow_mac(
    server_secret: &[u8; 32],
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
) -> [u8; POW_MAC_SIZE] {
    let input = challenge_mac_input(nonce, difficulty_bits, expires_at);
    *blake3::keyed_hash(server_secret, &input).as_bytes()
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
    blake3::keyed_hash(server_secret, &input) == *mac
}

/// Compute the BLAKE3 digest for a candidate store PoW counter.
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
    *blake3::hash(&buf).as_bytes()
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

/// Find a `counter` in `0..max_attempts` that satisfies `difficulty_bits`
/// leading zero bits for the given PoW challenge.
///
/// Returns [`Error::Malformed`] if `difficulty_bits > MAX_POW_DIFFICULTY` or
/// no solution is found within `max_attempts` iterations.
pub fn solve_pow(
    nonce: &[u8; POW_NONCE_SIZE],
    difficulty_bits: u8,
    expires_at: u64,
    mac: &[u8; POW_MAC_SIZE],
    max_attempts: u64,
) -> Result<u64, Error> {
    if difficulty_bits > MAX_POW_DIFFICULTY {
        return Err(Error::Malformed);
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
        let digest = blake3::hash(&prefix);
        if leading_zero_bits(digest.as_bytes()) >= target {
            return Ok(counter);
        }
    }
    Err(Error::Malformed)
}

/// Compute the domain-separated BLAKE3 hash of a 32-byte container delete
/// token (`BLAKE3("totaldrop TD0 store delete" || token)`).
pub fn hash_delete_token(token: &[u8; DELETE_TOKEN_SIZE]) -> [u8; 32] {
    let mut buf = [0u8; 26 + DELETE_TOKEN_SIZE];
    let (domain, tok) = buf.split_at_mut(26);
    domain.copy_from_slice(DELETE_TOKEN_DOMAIN);
    tok.copy_from_slice(token);
    let hash = *blake3::hash(&buf).as_bytes();
    buf.zeroize();
    hash
}

/// Verify a raw delete token against its stored hash in constant time.
pub fn verify_delete_token(token: &[u8; DELETE_TOKEN_SIZE], expected_hash: &[u8; 32]) -> bool {
    let computed = hash_delete_token(token);
    blake3::Hash::from(computed) == *expected_hash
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
        let keys = derive_link_keys(&key, &id);
        let other_keys = derive_link_keys(&LinkKey::from_bytes([0x99; 32]), &id);

        let pt = b"deterministic CBOR manifest bytes";
        let ct = seal_link_manifest(&keys.manifest, &id, pt).unwrap();
        assert_eq!(ct.len(), pt.len() + TAG_SIZE);

        let opened = open_link_manifest(&keys.manifest, &id, &ct).unwrap();
        assert_eq!(opened, pt);

        // Wrong container ID fails AAD authentication.
        assert_eq!(
            open_link_manifest(&keys.manifest, &other_id, &ct),
            Err(Error::Inauthentic)
        );
        // Wrong key fails authentication.
        assert_eq!(
            open_link_manifest(&other_keys.manifest, &id, &ct),
            Err(Error::Inauthentic)
        );
        // Flipped bit fails authentication.
        let mut tampered = ct.clone();
        tampered[0] ^= 0x01;
        assert_eq!(
            open_link_manifest(&keys.manifest, &id, &tampered),
            Err(Error::Inauthentic)
        );
        // Truncated below tag size is Malformed.
        assert_eq!(
            open_link_manifest(&keys.manifest, &id, &ct[..TAG_SIZE - 1]),
            Err(Error::Malformed)
        );
        // Empty plaintext seals and opens cleanly.
        let empty_ct = seal_link_manifest(&keys.manifest, &id, b"").unwrap();
        assert_eq!(
            open_link_manifest(&keys.manifest, &id, &empty_ct).unwrap(),
            b""
        );
    }

    #[test]
    fn link_manifest_rejects_oversized_inputs() {
        let key = LinkManifestKey::from_bytes([0x55; 32]);
        let id = [0x10; 16];
        let huge_pt = vec![0u8; MAX_LINK_MANIFEST_PLAINTEXT + 1];
        assert_eq!(
            seal_link_manifest(&key, &id, &huge_pt),
            Err(Error::Malformed)
        );
        let huge_ct = vec![0u8; MAX_LINK_MANIFEST_PLAINTEXT + TAG_SIZE + 1];
        assert_eq!(
            open_link_manifest(&key, &id, &huge_ct),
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

        // Difficulty 0 succeeds on counter 0 immediately.
        let mac0 = compute_pow_mac(&secret, &nonce, 0, expires_at);
        assert_eq!(solve_pow(&nonce, 0, expires_at, &mac0, 1).unwrap(), 0);
        assert!(verify_pow(&nonce, 0, expires_at, &mac0, 0));

        // Exhausted attempts fails with Malformed.
        assert_eq!(
            solve_pow(&nonce, difficulty, expires_at, &mac, 0),
            Err(Error::Malformed)
        );
        // Excessive difficulty fails closed.
        assert!(!verify_pow(
            &nonce,
            MAX_POW_DIFFICULTY + 1,
            expires_at,
            &mac,
            0
        ));
        assert_eq!(
            solve_pow(&nonce, MAX_POW_DIFFICULTY + 1, expires_at, &mac, 10),
            Err(Error::Malformed)
        );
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

        // Sanity checks against independently computed BLAKE3 invocations.
        let mut raw_mac_in = Vec::new();
        raw_mac_in.extend_from_slice(b"totaldrop TD0 store challenge");
        raw_mac_in.extend_from_slice(&nonce);
        raw_mac_in.push(difficulty);
        raw_mac_in.extend_from_slice(&expires_at.to_be_bytes());
        assert_eq!(raw_mac_in.len(), 70);
        assert_eq!(mac, *blake3::keyed_hash(&secret, &raw_mac_in).as_bytes());

        let mut raw_pow_in = Vec::new();
        raw_pow_in.extend_from_slice(b"totaldrop TD0 store pow");
        raw_pow_in.extend_from_slice(&nonce);
        raw_pow_in.push(difficulty);
        raw_pow_in.extend_from_slice(&expires_at.to_be_bytes());
        raw_pow_in.extend_from_slice(&mac);
        raw_pow_in.extend_from_slice(&counter.to_be_bytes());
        assert_eq!(raw_pow_in.len(), 104);
        assert_eq!(digest, *blake3::hash(&raw_pow_in).as_bytes());

        let mut raw_del_in = Vec::new();
        raw_del_in.extend_from_slice(b"totaldrop TD0 store delete");
        raw_del_in.extend_from_slice(&delete_token);
        assert_eq!(raw_del_in.len(), 58);
        assert_eq!(del_hash, *blake3::hash(&raw_del_in).as_bytes());

        // Exact golden vectors shared verbatim with server/store-worker/test/{blake3,pow}.test.ts.
        assert_eq!(
            hex(&mac),
            "6cbe40bd0d4f6375681c44754fe48077f846b95dda3e3cc53ffc491bc70fe0b5"
        );
        assert_eq!(
            hex(&digest),
            "26ea66554b5f2423cc45d4588bccbc8752218271e4e2e21e9a44f246534d8bc9"
        );
        assert_eq!(
            hex(&del_hash),
            "aba0dc66f55893259a2a12785e86364c847d6728849a5bb497168f4aeb3f3bb2"
        );

        // Multi-chunk and keyed_hash cross-implementation parity vectors.
        let pat = |n: usize| -> Vec<u8> { (0..n).map(|i| (i % 251) as u8).collect() };
        assert_eq!(
            hex(blake3::hash(&pat(2048)).as_bytes()),
            "e776b6028c7cd22a4d0ba182a8bf62205d2ef576467e838ed6f2529b85fba24a"
        );
        assert_eq!(
            hex(blake3::hash(&pat(4096)).as_bytes()),
            "015094013f57a5277b59d8475c0501042c0b642e531b0a1c8f58d2163229e969"
        );
        let official_key: [u8; 32] = *b"whats the Elvish word for friend";
        assert_eq!(
            hex(blake3::keyed_hash(&official_key, &pat(0)).as_bytes()),
            "92b2b75604ed3c761f9d6f62392c8a9227ad0ea3f09573e783f1498a4ed60d26"
        );
        assert_eq!(
            hex(blake3::keyed_hash(&official_key, &pat(64)).as_bytes()),
            "ba8ced36f327700d213f120b1a207a3b8c04330528586f414d09f2f7d9ccb7e6"
        );
        assert_eq!(
            hex(blake3::keyed_hash(&official_key, &pat(1025)).as_bytes()),
            "357dc55de0c7e382c900fd6e320acc04146be01db6a8ce7210b7189bd664ea69"
        );
    }
}
