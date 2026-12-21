// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Cryptographic primitives for saved contacts (`#38`): shared contact
//! secrets, daily rotating inbox derivation ([`Purpose::Inbox`]), AEAD sealing
//! and opening of single-use `"meet"` envelopes, and encrypted local contact
//! store persistence.
//!
//! All secret material implements [`Zeroize`] and [`ZeroizeOnDrop`].

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::identity::KEM_PUBLIC_SIZE;
use crate::{Error, Purpose, TAG_SIZE, derive_key};

/// Size of the random per-envelope / per-save key-derivation salt in bytes.
pub const ENVELOPE_SALT_SIZE: usize = 16;

/// Largest plaintext accepted for a single-use `"meet"` envelope (4 KiB).
pub const MAX_MEET_PLAINTEXT_BYTES: usize = 4096;

/// Largest plaintext accepted for an encrypted local contact store (4 MiB).
pub const MAX_STORE_PLAINTEXT_BYTES: usize = 4 * 1024 * 1024;

const CONTACT_ID_CONTEXT: &str = "totaldrop TD0 contact id v0";
const CONTACT_SECRET_CONTEXT: &str = "totaldrop TD0 contact secret v0";
const MEET_KEY_CONTEXT: &str = "totaldrop TD0 contact meet key v0";
const MEET_AAD_DOMAIN: &[u8] = b"totaldrop TD0 contact meet aad v0";
const STORE_KEY_CONTEXT: &str = "totaldrop TD0 contact store key v0";
const STORE_AAD_DOMAIN: &[u8] = b"totaldrop TD0 contact store aad v0";

/// A 32-byte shared secret established when two devices pair as saved
/// contacts. Wiped from memory on drop.
///
/// Deliberately does not implement `Clone` so callers cannot accidentally
/// leave extra copies of the secret in memory.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct ContactSecret([u8; 32]);

impl ContactSecret {
    /// Generate a fresh random 32-byte contact secret from the OS CSPRNG.
    pub fn generate() -> Result<Self, Error> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
        Ok(Self(bytes))
    }

    /// Wrap existing 32-byte contact secret bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Borrow the raw 32-byte secret.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl core::fmt::Debug for ContactSecret {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ContactSecret(..)")
    }
}

/// A 32-byte symmetric key encrypting the local saved-contacts store on disk.
/// Wiped from memory on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct StoreKey([u8; 32]);

impl StoreKey {
    /// Generate a fresh random 32-byte store encryption key from the OS CSPRNG.
    pub fn generate() -> Result<Self, Error> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| Error::Random)?;
        Ok(Self(bytes))
    }

    /// Wrap existing 32-byte store key bytes.
    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Borrow the raw 32-byte store key.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl core::fmt::Debug for StoreKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("StoreKey(..)")
    }
}

/// Directional binding `(sender_id -> recipient_id)` for a daily rotating
/// contact inbox slot.
///
/// Swapping sender and recipient always yields a distinct inbox address and
/// AEAD associated data, so two saved contacts never collide on the same
/// daily slot and neither side needs to record who originally initiated
/// pairing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InboxDirection {
    /// 32-byte identifier of the contact sending the `"meet"` envelope.
    pub sender_id: [u8; 32],
    /// 32-byte identifier of the contact polling the inbox slot.
    pub recipient_id: [u8; 32],
}

impl InboxDirection {
    /// Construct a directional tag from `sender_id` to `recipient_id`.
    #[must_use]
    pub const fn new(sender_id: [u8; 32], recipient_id: [u8; 32]) -> Self {
        Self {
            sender_id,
            recipient_id,
        }
    }

    fn write_to(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.sender_id);
        out.extend_from_slice(&self.recipient_id);
    }
}

/// Generate a fresh random 16-byte salt for AEAD envelope or store sealing.
pub fn random_salt() -> Result<[u8; ENVELOPE_SALT_SIZE], Error> {
    let mut salt = [0u8; ENVELOPE_SALT_SIZE];
    getrandom::fill(&mut salt).map_err(|_| Error::Random)?;
    Ok(salt)
}

/// Deterministically derive a 32-byte pinned contact identifier from a
/// device's public keys (`static_x25519 || verifying_key || ml_kem_ek`).
///
/// Rejects `ml_kem_ek` values whose length does not match [`KEM_PUBLIC_SIZE`].
pub fn derive_contact_id(
    static_x25519: &[u8; 32],
    verifying_key: &[u8; 32],
    ml_kem_ek: &[u8],
) -> Result<[u8; 32], Error> {
    if ml_kem_ek.len() != KEM_PUBLIC_SIZE {
        return Err(Error::Malformed);
    }
    let mut material = Vec::with_capacity(32 + 32 + KEM_PUBLIC_SIZE);
    material.extend_from_slice(static_x25519);
    material.extend_from_slice(verifying_key);
    material.extend_from_slice(ml_kem_ek);
    Ok(blake3::derive_key(CONTACT_ID_CONTEXT, &material))
}

/// Derive a 32-byte shared [`ContactSecret`] from a completed pairing
/// handshake's transcript hash and ML-KEM-768 shared secret.
#[must_use]
pub fn derive_contact_secret(handshake_hash: &[u8], kem_secret: &[u8; 32]) -> ContactSecret {
    let mut material = Vec::with_capacity(handshake_hash.len().saturating_add(32));
    material.extend_from_slice(handshake_hash);
    material.extend_from_slice(kem_secret);
    let secret = ContactSecret(blake3::derive_key(CONTACT_SECRET_CONTEXT, &material));
    material.zeroize();
    secret
}

/// Derive the daily rotating 32-byte inbox identifier for `direction` on
/// UTC day `utc_day` (days since Unix epoch `1970-01-01`), using
/// [`Purpose::Inbox`].
#[must_use]
pub fn derive_inbox_id(
    secret: &ContactSecret,
    direction: InboxDirection,
    utc_day: u64,
) -> [u8; 32] {
    let mut material = Vec::with_capacity(32 + 32 + 32 + 8);
    material.extend_from_slice(&secret.0);
    direction.write_to(&mut material);
    material.extend_from_slice(&utc_day.to_be_bytes());
    let inbox_id = derive_key(Purpose::Inbox, &material);
    material.zeroize();
    inbox_id
}

fn meet_cipher_and_aad(
    secret: &ContactSecret,
    inbox_id: &[u8; 32],
    direction: InboxDirection,
    utc_day: u64,
    salt: &[u8; ENVELOPE_SALT_SIZE],
) -> (ChaCha20Poly1305, Vec<u8>) {
    let mut key_material = Vec::with_capacity(32 + 32 + 64 + 8 + ENVELOPE_SALT_SIZE);
    key_material.extend_from_slice(&secret.0);
    key_material.extend_from_slice(inbox_id);
    direction.write_to(&mut key_material);
    key_material.extend_from_slice(&utc_day.to_be_bytes());
    key_material.extend_from_slice(salt);
    let mut derived = blake3::derive_key(MEET_KEY_CONTEXT, &key_material);
    key_material.zeroize();

    let cipher = ChaCha20Poly1305::new(&Key::from(derived));
    derived.zeroize();

    let mut aad = Vec::with_capacity(
        MEET_AAD_DOMAIN
            .len()
            .saturating_add(32 + 64 + 8 + ENVELOPE_SALT_SIZE),
    );
    aad.extend_from_slice(MEET_AAD_DOMAIN);
    aad.extend_from_slice(inbox_id);
    direction.write_to(&mut aad);
    aad.extend_from_slice(&utc_day.to_be_bytes());
    aad.extend_from_slice(salt);

    (cipher, aad)
}

/// Encrypt and authenticate a single-use `"meet"` envelope bound to
/// `(inbox_id, direction, utc_day, salt)`.
///
/// Each call derives a fresh 256-bit ChaCha20-Poly1305 subkey from `secret`
/// and the random 16-byte `salt`, avoiding 96-bit random-nonce collisions.
pub fn seal_meet_envelope(
    secret: &ContactSecret,
    inbox_id: &[u8; 32],
    direction: InboxDirection,
    utc_day: u64,
    salt: &[u8; ENVELOPE_SALT_SIZE],
    plaintext: &[u8],
) -> Result<Vec<u8>, Error> {
    if plaintext.len() > MAX_MEET_PLAINTEXT_BYTES {
        return Err(Error::Malformed);
    }
    let (cipher, aad) = meet_cipher_and_aad(secret, inbox_id, direction, utc_day, salt);
    cipher
        .encrypt(
            &Nonce::from([0u8; 12]),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Malformed)
}

/// Decrypt and authenticate a single-use `"meet"` envelope bound to
/// `(inbox_id, direction, utc_day, salt)`.
pub fn open_meet_envelope(
    secret: &ContactSecret,
    inbox_id: &[u8; 32],
    direction: InboxDirection,
    utc_day: u64,
    salt: &[u8; ENVELOPE_SALT_SIZE],
    ciphertext: &[u8],
) -> Result<Vec<u8>, Error> {
    if ciphertext.len() < TAG_SIZE
        || ciphertext.len() > MAX_MEET_PLAINTEXT_BYTES.saturating_add(TAG_SIZE)
    {
        return Err(Error::Malformed);
    }
    let (cipher, aad) = meet_cipher_and_aad(secret, inbox_id, direction, utc_day, salt);
    cipher
        .decrypt(
            &Nonce::from([0u8; 12]),
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Inauthentic)
}

fn store_cipher_and_aad(
    key: &StoreKey,
    salt: &[u8; ENVELOPE_SALT_SIZE],
) -> (ChaCha20Poly1305, Vec<u8>) {
    let mut key_material = [0u8; 32 + ENVELOPE_SALT_SIZE];
    let (k_part, s_part) = key_material.split_at_mut(32);
    k_part.copy_from_slice(&key.0);
    s_part.copy_from_slice(salt);
    let mut derived = blake3::derive_key(STORE_KEY_CONTEXT, &key_material);
    key_material.zeroize();

    let cipher = ChaCha20Poly1305::new(&Key::from(derived));
    derived.zeroize();

    let mut aad = Vec::with_capacity(STORE_AAD_DOMAIN.len().saturating_add(ENVELOPE_SALT_SIZE));
    aad.extend_from_slice(STORE_AAD_DOMAIN);
    aad.extend_from_slice(salt);

    (cipher, aad)
}

/// Encrypt and authenticate a serialized local contact store under `key` and
/// a fresh random 16-byte `salt`.
pub fn seal_contact_store(
    key: &StoreKey,
    salt: &[u8; ENVELOPE_SALT_SIZE],
    plaintext: &[u8],
) -> Result<Vec<u8>, Error> {
    if plaintext.len() > MAX_STORE_PLAINTEXT_BYTES {
        return Err(Error::Malformed);
    }
    let (cipher, aad) = store_cipher_and_aad(key, salt);
    cipher
        .encrypt(
            &Nonce::from([0u8; 12]),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Malformed)
}

/// Decrypt and authenticate an encrypted local contact store under `key` and
/// `salt`.
pub fn open_contact_store(
    key: &StoreKey,
    salt: &[u8; ENVELOPE_SALT_SIZE],
    ciphertext: &[u8],
) -> Result<Vec<u8>, Error> {
    if ciphertext.len() < TAG_SIZE
        || ciphertext.len() > MAX_STORE_PLAINTEXT_BYTES.saturating_add(TAG_SIZE)
    {
        return Err(Error::Malformed);
    }
    let (cipher, aad) = store_cipher_and_aad(key, salt);
    cipher
        .decrypt(
            &Nonce::from([0u8; 12]),
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| Error::Inauthentic)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::identity::DeviceKeys;

    #[test]
    fn contact_secret_and_store_key_redacted_and_zeroize_on_drop() {
        fn assert_zeroize_on_drop<T: ZeroizeOnDrop>() {}
        assert_zeroize_on_drop::<ContactSecret>();
        assert_zeroize_on_drop::<StoreKey>();

        let s1 = ContactSecret::generate().unwrap();
        let s2 = ContactSecret::generate().unwrap();
        assert_ne!(s1.as_bytes(), s2.as_bytes());
        assert_eq!(format!("{s1:?}"), "ContactSecret(..)");

        let k1 = StoreKey::generate().unwrap();
        let k2 = StoreKey::generate().unwrap();
        assert_ne!(k1.as_bytes(), k2.as_bytes());
        assert_eq!(format!("{k1:?}"), "StoreKey(..)");
        assert_eq!(
            StoreKey::from_bytes(*k1.as_bytes()).as_bytes(),
            k1.as_bytes()
        );
    }

    #[test]
    fn derive_contact_id_is_deterministic_and_validates_kem_length() {
        let keys = DeviceKeys::generate().unwrap();
        let ek = keys.kem_public();
        let id1 = derive_contact_id(&keys.static_public(), &keys.signing_public(), &ek).unwrap();
        let id2 = derive_contact_id(&keys.static_public(), &keys.signing_public(), &ek).unwrap();
        assert_eq!(id1, id2);

        // Changing any key changes the derived ID.
        let mut flipped_static = keys.static_public();
        flipped_static[0] ^= 1;
        assert_ne!(
            id1,
            derive_contact_id(&flipped_static, &keys.signing_public(), &ek).unwrap()
        );
        assert_eq!(
            derive_contact_id(&keys.static_public(), &keys.signing_public(), &[0u8; 10]),
            Err(Error::Malformed)
        );
    }

    #[test]
    fn derive_contact_secret_depends_on_both_transcript_and_kem() {
        let a = derive_contact_secret(&[1u8; 64], &[2u8; 32]);
        let b = derive_contact_secret(&[1u8; 64], &[2u8; 32]);
        let c = derive_contact_secret(&[1u8; 64], &[3u8; 32]);
        let d = derive_contact_secret(&[9u8; 64], &[2u8; 32]);
        assert_eq!(a.as_bytes(), b.as_bytes());
        assert_ne!(a.as_bytes(), c.as_bytes());
        assert_ne!(a.as_bytes(), d.as_bytes());
    }

    #[test]
    fn inbox_id_rotates_daily_and_separates_directions() {
        let secret = ContactSecret::from_bytes([0x42u8; 32]);
        let alice = [0xAAu8; 32];
        let bob = [0xBBu8; 32];
        let a_to_b = InboxDirection::new(alice, bob);
        let b_to_a = InboxDirection::new(bob, alice);

        let day_1 = derive_inbox_id(&secret, a_to_b, 20_500);
        let day_2 = derive_inbox_id(&secret, a_to_b, 20_501);
        let reverse = derive_inbox_id(&secret, b_to_a, 20_500);

        assert_eq!(day_1, derive_inbox_id(&secret, a_to_b, 20_500));
        assert_ne!(day_1, day_2, "inbox slot must rotate each UTC day");
        assert_ne!(day_1, reverse, "opposite directions must not collide");
    }

    #[test]
    fn meet_envelope_round_trip_and_aad_binding() {
        let secret = ContactSecret::from_bytes([0x11u8; 32]);
        let wrong_secret = ContactSecret::from_bytes([0x22u8; 32]);
        let dir = InboxDirection::new([0xAAu8; 32], [0xBBu8; 32]);
        let rev = InboxDirection::new([0xBBu8; 32], [0xAAu8; 32]);
        let day = 20_500;
        let inbox = derive_inbox_id(&secret, dir, day);
        let salt = random_salt().unwrap();

        let ct = seal_meet_envelope(&secret, &inbox, dir, day, &salt, b"meet payload").unwrap();
        let pt = open_meet_envelope(&secret, &inbox, dir, day, &salt, &ct).unwrap();
        assert_eq!(pt, b"meet payload");

        // Wrong secret, direction, day, inbox, salt, or bit-flip must fail closed.
        assert_eq!(
            open_meet_envelope(&wrong_secret, &inbox, dir, day, &salt, &ct),
            Err(Error::Inauthentic)
        );
        assert_eq!(
            open_meet_envelope(&secret, &inbox, rev, day, &salt, &ct),
            Err(Error::Inauthentic)
        );
        assert_eq!(
            open_meet_envelope(&secret, &inbox, dir, day + 1, &salt, &ct),
            Err(Error::Inauthentic)
        );
        let mut wrong_inbox = inbox;
        wrong_inbox[0] ^= 1;
        assert_eq!(
            open_meet_envelope(&secret, &wrong_inbox, dir, day, &salt, &ct),
            Err(Error::Inauthentic)
        );
        let mut wrong_salt = salt;
        wrong_salt[0] ^= 1;
        assert_eq!(
            open_meet_envelope(&secret, &inbox, dir, day, &wrong_salt, &ct),
            Err(Error::Inauthentic)
        );
        let mut tampered = ct.clone();
        tampered[0] ^= 1;
        assert_eq!(
            open_meet_envelope(&secret, &inbox, dir, day, &salt, &tampered),
            Err(Error::Inauthentic)
        );

        // Size bounds enforced before crypto.
        let big = vec![0u8; MAX_MEET_PLAINTEXT_BYTES + 1];
        assert_eq!(
            seal_meet_envelope(&secret, &inbox, dir, day, &salt, &big),
            Err(Error::Malformed)
        );
        assert_eq!(
            open_meet_envelope(&secret, &inbox, dir, day, &salt, &[0u8; 4]),
            Err(Error::Malformed)
        );
        let big_ct = vec![0u8; MAX_MEET_PLAINTEXT_BYTES + TAG_SIZE + 1];
        assert_eq!(
            open_meet_envelope(&secret, &inbox, dir, day, &salt, &big_ct),
            Err(Error::Malformed)
        );
    }

    #[test]
    fn contact_store_round_trip_and_tamper_rejection() {
        let key = StoreKey::generate().unwrap();
        let wrong_key = StoreKey::generate().unwrap();
        let salt = random_salt().unwrap();

        let ct = seal_contact_store(&key, &salt, b"store-bytes").unwrap();
        assert_eq!(
            open_contact_store(&key, &salt, &ct).unwrap(),
            b"store-bytes"
        );
        assert_eq!(
            open_contact_store(&wrong_key, &salt, &ct),
            Err(Error::Inauthentic)
        );

        let mut wrong_salt = salt;
        wrong_salt[0] ^= 0xff;
        assert_eq!(
            open_contact_store(&key, &wrong_salt, &ct),
            Err(Error::Inauthentic)
        );

        let mut tampered = ct.clone();
        tampered[0] ^= 0x80;
        assert_eq!(
            open_contact_store(&key, &salt, &tampered),
            Err(Error::Inauthentic)
        );

        assert_eq!(
            open_contact_store(&key, &salt, &[0u8; 3]),
            Err(Error::Malformed)
        );
        let too_big = vec![0u8; MAX_STORE_PLAINTEXT_BYTES + 1];
        assert_eq!(
            seal_contact_store(&key, &salt, &too_big),
            Err(Error::Malformed)
        );
        let too_big_ct = vec![0u8; MAX_STORE_PLAINTEXT_BYTES + TAG_SIZE + 1];
        assert_eq!(
            open_contact_store(&key, &salt, &too_big_ct),
            Err(Error::Malformed)
        );
    }
}
