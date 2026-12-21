// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Saved contacts (`#38`): pairing with 4-word SAS ([`totaldrop_crypto::Purpose::Sas`]),
//! daily rotating inbox slots ([`totaldrop_crypto::Purpose::Inbox`]),
//! single-use `"meet"` envelopes with replay protection, encrypted local
//! persistence (`0600` atomic temp-rename), and silent zeroized deletion/blocking.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use totaldrop_crypto::channel::verification_indices;
pub use totaldrop_crypto::contact::StoreKey;
use totaldrop_crypto::contact::{
    ContactSecret, ENVELOPE_SALT_SIZE, InboxDirection, MAX_STORE_PLAINTEXT_BYTES,
    derive_contact_id, derive_contact_secret, derive_inbox_id, open_contact_store,
    open_meet_envelope as crypto_open_meet, random_salt, seal_contact_store,
    seal_meet_envelope as crypto_seal_meet,
};
use totaldrop_crypto::identity::{DeviceKeys, DeviceSeeds};
use totaldrop_proto::contact::{
    CONTACT_VERSION, ContactId, ContactIdentity, ContactRecord, ContactWireError,
    EncryptedMeetEnvelope, MeetEnvelope, PetnameError, TrustPolicy, check_petname_confusable,
    pad_meet_plaintext, petname_keys, unpad_meet_plaintext, validate_petname,
};
use totaldrop_proto::english_word;
use totaldrop_proto::wire::Certificate;
use zeroize::{Zeroize, Zeroizing};

/// Seconds in one UTC day (`86_400`).
pub const SECONDS_PER_DAY: u64 = 86_400;

/// Daily rotating inbox TTL (48 hours).
pub const INBOX_TTL_SECS: u64 = 48 * 3600;

/// Default maximum number of single-use `"meet"` nonces retained by [`MeetReplayGuard`].
pub const DEFAULT_REPLAY_CAPACITY: usize = 4096;

/// Default maximum number of unexpired single-use `"meet"` nonces retained per
/// contact by [`MeetReplayGuard`], preventing one sender from exhausting the
/// global replay cache for other contacts.
pub const DEFAULT_PER_CONTACT_REPLAY_QUOTA: usize = 64;

/// Maximum number of saved contacts or blocked IDs accepted when loading a store.
const MAX_STORE_ENTRIES: usize = 10_000;

/// Binary magic prefix for encrypted on-disk contact stores (`TDCS0\0`).
const STORE_MAGIC: &[u8; 6] = b"TDCS0\0";

/// Errors returned by saved-contact pairing, inbox, meet, and store operations.
#[derive(Debug)]
pub enum ContactError {
    /// Local petname failed validation rules.
    Petname(PetnameError),
    /// Local petname is identical to or visually confusable with an existing contact.
    ConfusablePetname(String),
    /// No saved contact matched the requested identifier or petname.
    NotFound,
    /// More than one saved contact matched an ID prefix.
    Ambiguous,
    /// The contact is locally blocked.
    Blocked,
    /// A contact with this pinned identity is already saved.
    DuplicateContact,
    /// The `"meet"` envelope has expired or carries a far-future timestamp.
    EnvelopeExpired,
    /// The `"meet"` envelope's single-use nonce was already consumed.
    EnvelopeReplayed,
    /// The `"meet"` replay cache reached its per-contact or global unexpired limit.
    ReplayCapacityExceeded,
    /// The `"meet"` envelope failed AEAD authentication or sender-ID binding.
    EnvelopeInauthentic,
    /// The peer's pinned identity did not match its [`ContactId`] or key sizes.
    InvalidIdentity,
    /// The peer's device certificate signature failed strict verification.
    InvalidSignature,
    /// The encrypted contact store file is malformed or failed authentication.
    StoreCorrupted,
    /// A contact CBOR wire message failed decoding or validation.
    Wire(ContactWireError),
    /// An underlying cryptographic operation failed.
    Crypto(totaldrop_crypto::Error),
    /// A local filesystem operation failed.
    Io(std::io::Error),
}

impl core::fmt::Display for ContactError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ContactError::Petname(e) => write!(f, "invalid contact name: {e}"),
            ContactError::ConfusablePetname(existing) => {
                write!(
                    f,
                    "contact name is too similar to existing contact {existing:?}"
                )
            }
            ContactError::NotFound => f.write_str("saved contact not found"),
            ContactError::Ambiguous => {
                f.write_str("more than one saved contact matches that ID prefix")
            }
            ContactError::Blocked => f.write_str("contact is blocked"),
            ContactError::DuplicateContact => f.write_str("contact is already saved"),
            ContactError::EnvelopeExpired => f.write_str("meet envelope expired"),
            ContactError::EnvelopeReplayed => f.write_str("meet envelope nonce already used"),
            ContactError::ReplayCapacityExceeded => {
                f.write_str("meet envelope replay cache is full")
            }
            ContactError::EnvelopeInauthentic => f.write_str("meet envelope failed authentication"),
            ContactError::InvalidIdentity => f.write_str("invalid contact identity"),
            ContactError::InvalidSignature => f.write_str("contact certificate signature invalid"),
            ContactError::StoreCorrupted => {
                f.write_str("encrypted contact store could not be opened")
            }
            ContactError::Wire(e) => write!(f, "contact wire error: {e}"),
            ContactError::Crypto(e) => write!(f, "contact crypto error: {e}"),
            ContactError::Io(e) => write!(f, "contact storage I/O error: {e}"),
        }
    }
}

impl std::error::Error for ContactError {}

impl From<PetnameError> for ContactError {
    fn from(e: PetnameError) -> Self {
        ContactError::Petname(e)
    }
}

impl From<ContactWireError> for ContactError {
    fn from(e: ContactWireError) -> Self {
        ContactError::Wire(e)
    }
}

impl From<totaldrop_crypto::Error> for ContactError {
    fn from(e: totaldrop_crypto::Error) -> Self {
        ContactError::Crypto(e)
    }
}

impl From<std::io::Error> for ContactError {
    fn from(e: std::io::Error) -> Self {
        ContactError::Io(e)
    }
}

/// Build the public [`ContactIdentity`] corresponding to `keys`.
#[must_use]
pub fn identity_from_keys(keys: &DeviceKeys) -> ContactIdentity {
    ContactIdentity::Device {
        static_x25519: keys.static_public(),
        verifying_key: keys.signing_public(),
        ml_kem_ek: keys.kem_public(),
    }
}

/// Derive the deterministic [`ContactId`] pinned to `identity`.
pub fn contact_id_for_identity(identity: &ContactIdentity) -> Result<ContactId, ContactError> {
    let raw = derive_contact_id(
        identity.static_x25519(),
        identity.verifying_key(),
        identity.ml_kem_ek(),
    )
    .map_err(|_| ContactError::InvalidIdentity)?;
    Ok(ContactId(raw))
}

/// Derive this device's own [`ContactId`] from its [`DeviceKeys`].
pub fn own_contact_id(keys: &DeviceKeys) -> Result<ContactId, ContactError> {
    let ek = keys.kem_public();
    let raw = derive_contact_id(&keys.static_public(), &keys.signing_public(), &ek)
        .map_err(|_| ContactError::InvalidIdentity)?;
    Ok(ContactId(raw))
}

/// Derive the 4 English verification words (`Purpose::Sas`) from a pairing or
/// contact handshake's transcript hash and ML-KEM shared secret.
pub fn sas_words(
    handshake_hash: &[u8],
    kem_secret: &[u8; 32],
) -> Result<[String; 4], ContactError> {
    let [i0, i1, i2, i3] = verification_indices(handshake_hash, kem_secret);
    let w0 = english_word(i0).ok_or(ContactError::InvalidIdentity)?;
    let w1 = english_word(i1).ok_or(ContactError::InvalidIdentity)?;
    let w2 = english_word(i2).ok_or(ContactError::InvalidIdentity)?;
    let w3 = english_word(i3).ok_or(ContactError::InvalidIdentity)?;
    Ok([w0.to_owned(), w1.to_owned(), w2.to_owned(), w3.to_owned()])
}

/// One saved contact: its public record paired with its shared 32-byte
/// [`ContactSecret`]. Secret bytes are explicitly zeroized on drop and
/// intentionally do not implement `Clone`.
pub struct SavedContact {
    record: ContactRecord,
    secret: ContactSecret,
}

impl SavedContact {
    /// Construct a [`SavedContact`] after validating its record and ID binding.
    pub fn new(record: ContactRecord, secret: ContactSecret) -> Result<Self, ContactError> {
        let _ = validate_petname(&record.petname)?;
        if contact_id_for_identity(&record.identity)? != record.id {
            return Err(ContactError::InvalidIdentity);
        }
        Ok(Self { record, secret })
    }

    /// Borrow the contact's metadata record.
    #[must_use]
    pub fn record(&self) -> &ContactRecord {
        &self.record
    }

    /// Borrow the contact's shared secret.
    #[must_use]
    pub fn secret(&self) -> &ContactSecret {
        &self.secret
    }

    /// Zeroize secret material and identity bytes immediately.
    fn erase_secrets(&mut self) {
        self.secret.zeroize();
        match &mut self.record.identity {
            ContactIdentity::Device {
                static_x25519,
                verifying_key,
                ml_kem_ek,
            } => {
                static_x25519.zeroize();
                verifying_key.zeroize();
                ml_kem_ek.zeroize();
            }
        }
    }
}

impl Drop for SavedContact {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

impl core::fmt::Debug for SavedContact {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SavedContact")
            .field("id", &self.record.id)
            .field("petname", &self.record.petname)
            .field("trust_policy", &self.record.trust_policy)
            .field("secret", &"..")
            .finish()
    }
}

/// Pair a peer as a saved contact from a verified device [`Certificate`] and
/// completed handshake transcript, deriving the shared [`ContactSecret`] and
/// 4-word SAS (`Purpose::Sas`).
pub fn pair_contact(
    peer_cert: &Certificate,
    handshake_hash: &[u8],
    kem_secret: &[u8; 32],
    petname: &str,
    trust_policy: TrustPolicy,
    now_utc: u64,
    existing_petnames: &[String],
) -> Result<(SavedContact, [String; 4]), ContactError> {
    crate::pairing::verify_certificate(peer_cert).map_err(|_| ContactError::InvalidSignature)?;
    let clean_name = validate_petname(petname)?;
    if let Some(conflict) = check_petname_confusable(&clean_name, existing_petnames) {
        return Err(ContactError::ConfusablePetname(conflict.to_owned()));
    }
    let identity = ContactIdentity::Device {
        static_x25519: peer_cert.static_key,
        verifying_key: peer_cert.signing_key,
        ml_kem_ek: peer_cert.kem_key.clone(),
    };
    let id = contact_id_for_identity(&identity)?;
    let secret = derive_contact_secret(handshake_hash, kem_secret);
    let words = sas_words(handshake_hash, kem_secret)?;
    let record = ContactRecord {
        id,
        petname: clean_name,
        identity,
        trust_policy,
        created_at_utc: now_utc,
        verified_at_utc: now_utc,
        blocked: false,
    };
    Ok((SavedContact { record, secret }, words))
}

/// Generate a fresh random 32-byte single-use nonce for a [`MeetEnvelope`].
pub fn random_meet_nonce() -> Result<[u8; 32], ContactError> {
    let mut nonce = [0u8; 32];
    getrandom::fill(&mut nonce).map_err(|_| totaldrop_crypto::Error::Random)?;
    Ok(nonce)
}

/// Generate a fresh 128-bit CSPRNG rendezvous room hint (`"meet-<32-hex>"`)
/// that never discloses the recipient's permanent [`ContactId`] (#38).
pub fn random_room_hint() -> Result<String, ContactError> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(|_| totaldrop_crypto::Error::Random)?;
    let mut out = String::with_capacity(5 + 32);
    out.push_str("meet-");
    for b in raw {
        use core::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

/// Convert a Unix UTC timestamp (seconds) into a UTC day number.
#[must_use]
pub const fn utc_day(unix_secs: u64) -> u64 {
    unix_secs / SECONDS_PER_DAY
}

/// Return the three UTC days `{day - 1, day, day + 1}` polled for a 48-hour
/// daily rotating inbox with `±1 day` clock-skew tolerance.
#[must_use]
pub const fn poll_inbox_days(now_utc: u64) -> [u64; 3] {
    let day = utc_day(now_utc);
    [day.saturating_sub(1), day, day.saturating_add(1)]
}

/// Derive the daily rotating 32-byte inbox address (`Purpose::Inbox`) for
/// envelopes sent from `sender_id` to `recipient_id` on UTC day `day`.
#[must_use]
pub fn derive_inbox_slot(
    secret: &ContactSecret,
    sender_id: &ContactId,
    recipient_id: &ContactId,
    day: u64,
) -> [u8; 32] {
    derive_inbox_id(
        secret,
        InboxDirection::new(sender_id.0, recipient_id.0),
        day,
    )
}

/// Derive the three daily rotating inbox slots (`day - 1`, `day`, `day + 1`
/// UTC) that `own_id` polls to receive `"meet"` envelopes from `contact`.
#[must_use]
pub fn poll_inbox_slots(
    contact: &SavedContact,
    own_id: &ContactId,
    now_utc: u64,
) -> [(u64, [u8; 32]); 3] {
    let [d0, d1, d2] = poll_inbox_days(now_utc);
    [
        (
            d0,
            derive_inbox_slot(&contact.secret, &contact.record.id, own_id, d0),
        ),
        (
            d1,
            derive_inbox_slot(&contact.secret, &contact.record.id, own_id, d1),
        ),
        (
            d2,
            derive_inbox_slot(&contact.secret, &contact.record.id, own_id, d2),
        ),
    ]
}

/// Bounded fail-closed anti-replay cache tracking consumed single-use `"meet"`
/// nonces, ordered by expiry so expired entries are always purged before
/// capacity checks. Unexpired nonces are never evicted, and each sender is
/// capped by a per-contact quota so one contact cannot starve others.
#[derive(Debug)]
pub struct MeetReplayGuard {
    capacity: usize,
    per_contact_quota: usize,
    by_expiry: BTreeSet<(u64, [u8; 32], ContactId)>,
    seen: HashSet<[u8; 32]>,
    per_sender: HashMap<ContactId, usize>,
}

impl MeetReplayGuard {
    /// Create a replay guard retaining up to `capacity` nonces globally and
    /// `per_contact_quota` unexpired nonces per sender (each at least 1).
    #[must_use]
    pub fn with_quotas(capacity: usize, per_contact_quota: usize) -> Self {
        let cap = capacity.max(1);
        let quota = per_contact_quota.max(1).min(cap);
        Self {
            capacity: cap,
            per_contact_quota: quota,
            by_expiry: BTreeSet::new(),
            seen: HashSet::with_capacity(cap.min(256)),
            per_sender: HashMap::new(),
        }
    }

    /// Create a replay guard retaining up to `capacity` nonces (at least 1)
    /// with the per-contact quota equal to `capacity`.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self::with_quotas(cap, cap)
    }

    /// Create a replay guard with [`DEFAULT_REPLAY_CAPACITY`] and
    /// [`DEFAULT_PER_CONTACT_REPLAY_QUOTA`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_quotas(DEFAULT_REPLAY_CAPACITY, DEFAULT_PER_CONTACT_REPLAY_QUOTA)
    }

    /// Purge every entry whose expiry is at or before `now_utc`.
    pub fn prune_expired(&mut self, now_utc: u64) {
        while let Some(&(exp, _, _)) = self.by_expiry.first() {
            if exp <= now_utc {
                if let Some((_, old_nonce, old_sender)) = self.by_expiry.pop_first() {
                    self.seen.remove(&old_nonce);
                    if let Some(count) = self.per_sender.get_mut(&old_sender) {
                        if *count <= 1 {
                            self.per_sender.remove(&old_sender);
                        } else {
                            *count = count.saturating_sub(1);
                        }
                    }
                }
            } else {
                break;
            }
        }
    }

    /// Return the currently tracked `(expires_at_utc, nonce, sender_id)`
    /// entries in ascending expiry order for encrypted store persistence.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = &(u64, [u8; 32], ContactId)> {
        self.by_expiry.iter()
    }

    /// Reconstruct a replay guard from persisted `(expires_at_utc, nonce, sender_id)`
    /// entries, failing with [`ContactError::StoreCorrupted`] on duplicate
    /// nonces, per-contact overflow, or global capacity overflow.
    pub fn from_entries_with_quotas(
        capacity: usize,
        per_contact_quota: usize,
        entries: impl IntoIterator<Item = (u64, [u8; 32], ContactId)>,
    ) -> Result<Self, ContactError> {
        let mut guard = Self::with_quotas(capacity, per_contact_quota);
        for (exp, nonce, sender_id) in entries {
            let sender_count = guard.per_sender.get(&sender_id).copied().unwrap_or(0);
            if guard.by_expiry.len() >= guard.capacity
                || sender_count >= guard.per_contact_quota
                || !guard.seen.insert(nonce)
            {
                return Err(ContactError::StoreCorrupted);
            }
            guard.by_expiry.insert((exp, nonce, sender_id));
            guard
                .per_sender
                .insert(sender_id, sender_count.saturating_add(1));
        }
        Ok(guard)
    }

    /// Reconstruct a replay guard from persisted `(expires_at_utc, nonce, sender_id)`
    /// entries with the per-contact quota equal to `capacity`.
    pub fn from_entries(
        capacity: usize,
        entries: impl IntoIterator<Item = (u64, [u8; 32], ContactId)>,
    ) -> Result<Self, ContactError> {
        let cap = capacity.max(1);
        Self::from_entries_with_quotas(cap, cap, entries)
    }

    /// Check and atomically consume `nonce` for `sender_id`. Returns
    /// `Err(EnvelopeReplayed)` if `nonce` was already consumed or
    /// `Err(ReplayCapacityExceeded)` if the per-contact quota or global
    /// capacity is full of unexpired nonces (failing closed instead of
    /// evicting unexpired replay records).
    pub fn check_and_record(
        &mut self,
        sender_id: ContactId,
        nonce: [u8; 32],
        expires_at_utc: u64,
        now_utc: u64,
    ) -> Result<(), ContactError> {
        self.prune_expired(now_utc);
        if self.seen.contains(&nonce) {
            return Err(ContactError::EnvelopeReplayed);
        }
        let sender_count = self.per_sender.get(&sender_id).copied().unwrap_or(0);
        if sender_count >= self.per_contact_quota || self.by_expiry.len() >= self.capacity {
            return Err(ContactError::ReplayCapacityExceeded);
        }
        self.seen.insert(nonce);
        self.by_expiry.insert((expires_at_utc, nonce, sender_id));
        self.per_sender
            .insert(sender_id, sender_count.saturating_add(1));
        Ok(())
    }

    fn rollback_nonce(&mut self, sender_id: ContactId, nonce: [u8; 32], expires_at_utc: u64) {
        if self.by_expiry.remove(&(expires_at_utc, nonce, sender_id)) {
            self.seen.remove(&nonce);
            if let Some(count) = self.per_sender.get_mut(&sender_id) {
                if *count <= 1 {
                    self.per_sender.remove(&sender_id);
                } else {
                    *count = count.saturating_sub(1);
                }
            }
        }
    }
}

impl Default for MeetReplayGuard {
    fn default() -> Self {
        Self::new()
    }
}

/// Seal a validated single-use [`MeetEnvelope`] into a fixed-size padded
/// [`EncryptedMeetEnvelope`] addressed to `recipient_id`'s daily rotating
/// inbox slot.
pub fn seal_meet_envelope(
    secret: &ContactSecret,
    recipient_id: &ContactId,
    envelope: &MeetEnvelope,
) -> Result<EncryptedMeetEnvelope, ContactError> {
    envelope.validate()?;
    let day = utc_day(envelope.sent_at_utc);
    let dir = InboxDirection::new(envelope.sender_id.0, recipient_id.0);
    let inbox_id = derive_inbox_id(secret, dir, day);
    let salt = random_salt()?;
    let raw_cbor = Zeroizing::new(envelope.to_cbor());
    let plain = Zeroizing::new(pad_meet_plaintext(&raw_cbor)?);
    let ciphertext = crypto_seal_meet(secret, &inbox_id, dir, day, &salt, &plain)?;
    Ok(EncryptedMeetEnvelope {
        version: envelope.version,
        inbox_id,
        utc_day: day,
        salt,
        ciphertext,
    })
}

/// Open, authenticate, validate expiry, and replay-check an incoming
/// [`EncryptedMeetEnvelope`] against `store`.
///
/// - Unknown, deleted, or locally blocked contacts (or inbox slots outside
///   `{day - 1, day, day + 1}` UTC) are **silently ignored** (`Ok(None)`),
///   revealing nothing to the sender or network.
/// - Matched active contacts enforce AEAD authentication, fixed-bucket
///   padding, sender-ID match, expiry bounds, and single-use nonce replay
///   rejection.
/// - **Caller invariant:** persist the updated replay guard to disk BEFORE
///   starting the live handshake so a crash cannot allow replaying the nonce.
///   Prefer [`ContactStore::accept_and_persist_meet_envelope`].
pub fn open_meet_envelope(
    store: &ContactStore,
    replay: &mut MeetReplayGuard,
    encrypted: &EncryptedMeetEnvelope,
    now_utc: u64,
) -> Result<Option<(ContactId, MeetEnvelope)>, ContactError> {
    if encrypted.version != CONTACT_VERSION {
        return Err(ContactError::Wire(ContactWireError::UnsupportedVersion(
            u64::from(encrypted.version),
        )));
    }
    let valid_days = poll_inbox_days(now_utc);
    if !valid_days.contains(&encrypted.utc_day) {
        return Ok(None);
    }
    let own_id = store.own_id();
    let matched = store.contacts().iter().find(|c| {
        !c.record.blocked
            && !store.is_blocked(&c.record.id)
            && derive_inbox_slot(&c.secret, &c.record.id, &own_id, encrypted.utc_day)
                == encrypted.inbox_id
    });
    let Some(contact) = matched else {
        return Ok(None);
    };

    let dir = InboxDirection::new(contact.record.id.0, own_id.0);
    let plain = Zeroizing::new(
        crypto_open_meet(
            &contact.secret,
            &encrypted.inbox_id,
            dir,
            encrypted.utc_day,
            &encrypted.salt,
            &encrypted.ciphertext,
        )
        .map_err(|_| ContactError::EnvelopeInauthentic)?,
    );
    let unpadded = unpad_meet_plaintext(&plain).map_err(|_| ContactError::EnvelopeInauthentic)?;
    let envelope = MeetEnvelope::from_cbor(unpadded)?;
    if envelope.sender_id != contact.record.id || utc_day(envelope.sent_at_utc) != encrypted.utc_day
    {
        return Err(ContactError::EnvelopeInauthentic);
    }
    if now_utc >= envelope.expires_at_utc
        || envelope.sent_at_utc > now_utc.saturating_add(SECONDS_PER_DAY)
    {
        return Err(ContactError::EnvelopeExpired);
    }
    replay.check_and_record(
        contact.record.id,
        envelope.nonce,
        envelope.expires_at_utc,
        now_utc,
    )?;
    Ok(Some((contact.record.id, envelope)))
}

/// Encrypted local saved-contacts store holding this device's persistent
/// [`DeviceKeys`], active [`SavedContact`]s, locally blocked [`ContactId`]s,
/// and persisted single-use `"meet"` replay records.
pub struct ContactStore {
    own_keys: DeviceKeys,
    own_id: ContactId,
    contacts: Vec<SavedContact>,
    blocked: BTreeSet<ContactId>,
    replay_guard: MeetReplayGuard,
}

impl core::fmt::Debug for ContactStore {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ContactStore")
            .field("own_id", &self.own_id)
            .field("contacts", &self.contacts.len())
            .field("blocked", &self.blocked.len())
            .field("replay_nonces", &self.replay_guard.entries().len())
            .finish()
    }
}

impl ContactStore {
    /// Create an empty store backed by `own_keys`.
    pub fn new(own_keys: DeviceKeys) -> Result<Self, ContactError> {
        let own_id = own_contact_id(&own_keys)?;
        Ok(Self {
            own_keys,
            own_id,
            contacts: Vec::new(),
            blocked: BTreeSet::new(),
            replay_guard: MeetReplayGuard::new(),
        })
    }

    /// Generate fresh [`DeviceKeys`] and create an empty store.
    pub fn generate() -> Result<Self, ContactError> {
        Self::new(DeviceKeys::generate()?)
    }

    /// Borrow this store's persistent anti-replay guard for `"meet"` envelopes.
    #[must_use]
    pub fn replay_guard(&self) -> &MeetReplayGuard {
        &self.replay_guard
    }

    /// Mutably borrow this store's persistent anti-replay guard.
    pub fn replay_guard_mut(&mut self) -> &mut MeetReplayGuard {
        &mut self.replay_guard
    }

    /// Open and authenticate an [`EncryptedMeetEnvelope`] against this store's
    /// contacts and persistent replay guard.
    ///
    /// **Caller invariant:** persist the store via [`ContactStore::save`]
    /// BEFORE starting the live handshake so a crash cannot allow replaying
    /// the nonce. Prefer [`ContactStore::accept_and_persist_meet_envelope`].
    pub fn open_meet_envelope(
        &mut self,
        encrypted: &EncryptedMeetEnvelope,
        now_utc: u64,
    ) -> Result<Option<(ContactId, MeetEnvelope)>, ContactError> {
        let mut guard = core::mem::take(&mut self.replay_guard);
        let res = open_meet_envelope(self, &mut guard, encrypted, now_utc);
        self.replay_guard = guard;
        res
    }

    /// Open, authenticate, replay-check, and durably persist the consumed
    /// nonce to `store_path` BEFORE returning `Ok(Some(...))`. Rolls back the
    /// in-memory nonce record if persisting fails.
    pub fn accept_and_persist_meet_envelope(
        &mut self,
        encrypted: &EncryptedMeetEnvelope,
        now_utc: u64,
        store_path: &Path,
        key: &StoreKey,
    ) -> Result<Option<(ContactId, MeetEnvelope)>, ContactError> {
        let Some((sender_id, envelope)) = self.open_meet_envelope(encrypted, now_utc)? else {
            return Ok(None);
        };
        if let Err(err) = self.save(store_path, key) {
            self.replay_guard
                .rollback_nonce(sender_id, envelope.nonce, envelope.expires_at_utc);
            return Err(err);
        }
        Ok(Some((sender_id, envelope)))
    }

    /// Borrow this device's long-term keys.
    #[must_use]
    pub fn own_keys(&self) -> &DeviceKeys {
        &self.own_keys
    }

    /// Return this device's pinned [`ContactId`].
    #[must_use]
    pub fn own_id(&self) -> ContactId {
        self.own_id
    }

    /// List all currently saved (non-deleted, non-blocked) contacts.
    #[must_use]
    pub fn contacts(&self) -> &[SavedContact] {
        &self.contacts
    }

    /// Return whether `id` is locally blocked.
    #[must_use]
    pub fn is_blocked(&self, id: &ContactId) -> bool {
        self.blocked.contains(id)
    }

    /// Return all locally blocked contact IDs.
    #[must_use]
    pub fn blocked_ids(&self) -> &BTreeSet<ContactId> {
        &self.blocked
    }

    /// Look up an active saved contact by exact [`ContactId`].
    #[must_use]
    pub fn get(&self, id: &ContactId) -> Option<&SavedContact> {
        self.contacts.iter().find(|c| c.record.id == *id)
    }

    /// Add a newly paired contact after enforcing petname, confusable,
    /// duplicate, blocked, and identity checks.
    pub fn add_contact(&mut self, mut contact: SavedContact) -> Result<(), ContactError> {
        if contact.record.id == self.own_id {
            contact.erase_secrets();
            return Err(ContactError::InvalidIdentity);
        }
        if self.blocked.contains(&contact.record.id) {
            contact.erase_secrets();
            return Err(ContactError::Blocked);
        }
        if self
            .contacts
            .iter()
            .any(|c| c.record.id == contact.record.id)
        {
            contact.erase_secrets();
            return Err(ContactError::DuplicateContact);
        }
        let clean = validate_petname(&contact.record.petname)?;
        let existing: Vec<String> = self
            .contacts
            .iter()
            .map(|c| c.record.petname.clone())
            .collect();
        if let Some(conflict) = check_petname_confusable(&clean, &existing) {
            contact.erase_secrets();
            return Err(ContactError::ConfusablePetname(conflict.to_owned()));
        }
        if contact_id_for_identity(&contact.record.identity)? != contact.record.id {
            contact.erase_secrets();
            return Err(ContactError::InvalidIdentity);
        }
        contact.record.petname = clean;
        contact.record.blocked = false;
        self.contacts.push(contact);
        Ok(())
    }

    /// Rename an existing saved contact after validating `new_name` and
    /// checking for confusable/homoglyph collisions against all other contacts.
    pub fn rename_contact(
        &mut self,
        id: &ContactId,
        new_name: &str,
    ) -> Result<String, ContactError> {
        let clean = validate_petname(new_name)?;
        let others: Vec<String> = self
            .contacts
            .iter()
            .filter(|c| c.record.id != *id)
            .map(|c| c.record.petname.clone())
            .collect();
        if let Some(conflict) = check_petname_confusable(&clean, &others) {
            return Err(ContactError::ConfusablePetname(conflict.to_owned()));
        }
        let Some(contact) = self.contacts.iter_mut().find(|c| c.record.id == *id) else {
            return Err(ContactError::NotFound);
        };
        contact.record.petname = clean.clone();
        Ok(clean)
    }

    /// Delete a saved contact and immediately erase & zeroize all of its keys.
    ///
    /// Emits **zero** network notification to the peer. Subsequent `"meet"`
    /// envelopes from the deleted peer are silently ignored.
    pub fn delete_contact(&mut self, id: &ContactId) -> bool {
        let Some(pos) = self.contacts.iter().position(|c| c.record.id == *id) else {
            return false;
        };
        let mut removed = self.contacts.swap_remove(pos);
        removed.erase_secrets();
        drop(removed);
        true
    }

    /// Block a saved contact, immediately erase & zeroize all of its keys,
    /// and remember only its public [`ContactId`] to refuse re-pairing and
    /// silently ignore future envelopes. Emits **zero** network notification.
    pub fn block_contact(&mut self, id: &ContactId) -> bool {
        let removed = self.delete_contact(id);
        let inserted = self.blocked.insert(*id);
        removed || inserted
    }

    /// Resolve a user-supplied query (exact petname or unique lowercase hex
    /// [`ContactId`] prefix of at least 4 characters) to an active contact.
    pub fn resolve_contact(&self, query: &str) -> Result<&SavedContact, ContactError> {
        if let Some(exact) = self.contacts.iter().find(|c| c.record.petname == query) {
            return Ok(exact);
        }
        let lower = query.to_ascii_lowercase();
        if lower.len() >= 4 && lower.bytes().all(|b| b.is_ascii_hexdigit()) {
            let mut matches = self
                .contacts
                .iter()
                .filter(|c| c.record.id.to_hex().starts_with(&lower));
            if let Some(first) = matches.next() {
                if matches.next().is_some() {
                    return Err(ContactError::Ambiguous);
                }
                return Ok(first);
            }
            if self.blocked.iter().any(|b| b.to_hex().starts_with(&lower)) {
                return Err(ContactError::Blocked);
            }
        }
        Err(ContactError::NotFound)
    }

    fn serialize_plaintext(&self) -> Result<Zeroizing<Vec<u8>>, ContactError> {
        let mut buf = Zeroizing::new(Vec::with_capacity(288));
        buf.push(1u8); // inner format version 1 (persisted replay guard + PQ signing seed)
        let seeds = self.own_keys.to_seeds();
        buf.extend_from_slice(&seeds.signing_seed);
        buf.extend_from_slice(&seeds.static_secret);
        buf.extend_from_slice(&seeds.kem_seed);
        buf.extend_from_slice(&seeds.pq_signing_seed);

        let count = u32::try_from(self.contacts.len()).map_err(|_| ContactError::StoreCorrupted)?;
        buf.extend_from_slice(&count.to_be_bytes());
        for c in &self.contacts {
            let rec_bytes = c.record.to_cbor();
            let len = u32::try_from(rec_bytes.len()).map_err(|_| ContactError::StoreCorrupted)?;
            buf.extend_from_slice(&len.to_be_bytes());
            buf.extend_from_slice(&rec_bytes);
            buf.extend_from_slice(c.secret.as_bytes());
        }

        let blocked_count =
            u32::try_from(self.blocked.len()).map_err(|_| ContactError::StoreCorrupted)?;
        buf.extend_from_slice(&blocked_count.to_be_bytes());
        for id in &self.blocked {
            buf.extend_from_slice(&id.0);
        }

        let replay_entries = self.replay_guard.entries();
        let replay_count =
            u32::try_from(replay_entries.len()).map_err(|_| ContactError::StoreCorrupted)?;
        buf.extend_from_slice(&replay_count.to_be_bytes());
        for &(exp, nonce, sender_id) in replay_entries {
            buf.extend_from_slice(&exp.to_be_bytes());
            buf.extend_from_slice(&nonce);
            buf.extend_from_slice(&sender_id.0);
        }
        Ok(buf)
    }

    fn deserialize_plaintext(plain: &[u8]) -> Result<Self, ContactError> {
        let mut cursor = SliceCursor::new(plain);
        let version = cursor.read_u8()?;
        if version != 1 {
            return Err(ContactError::StoreCorrupted);
        }
        let seeds = DeviceSeeds {
            signing_seed: cursor.read_array::<32>()?,
            static_secret: cursor.read_array::<32>()?,
            kem_seed: cursor.read_array::<64>()?,
            pq_signing_seed: cursor.read_array::<32>()?,
        };
        let own_keys = DeviceKeys::from_device_seeds(&seeds);

        let count =
            usize::try_from(cursor.read_u32()?).map_err(|_| ContactError::StoreCorrupted)?;
        if count > MAX_STORE_ENTRIES {
            return Err(ContactError::StoreCorrupted);
        }
        let mut raw_contacts = Vec::with_capacity(count);
        for _ in 0..count {
            let rec_len =
                usize::try_from(cursor.read_u32()?).map_err(|_| ContactError::StoreCorrupted)?;
            let rec_bytes = cursor.read_slice(rec_len)?;
            let record =
                ContactRecord::from_cbor(rec_bytes).map_err(|_| ContactError::StoreCorrupted)?;
            if record.blocked {
                return Err(ContactError::StoreCorrupted);
            }
            let secret = ContactSecret::from_bytes(cursor.read_array::<32>()?);
            let saved =
                SavedContact::new(record, secret).map_err(|_| ContactError::StoreCorrupted)?;
            raw_contacts.push(saved);
        }

        let blocked_count =
            usize::try_from(cursor.read_u32()?).map_err(|_| ContactError::StoreCorrupted)?;
        if blocked_count > MAX_STORE_ENTRIES {
            return Err(ContactError::StoreCorrupted);
        }
        let mut blocked = BTreeSet::new();
        for _ in 0..blocked_count {
            let id = ContactId(cursor.read_array::<32>()?);
            if !blocked.insert(id) {
                return Err(ContactError::StoreCorrupted);
            }
        }

        let replay_count =
            usize::try_from(cursor.read_u32()?).map_err(|_| ContactError::StoreCorrupted)?;
        if replay_count > DEFAULT_REPLAY_CAPACITY {
            return Err(ContactError::StoreCorrupted);
        }
        let mut entries = Vec::with_capacity(replay_count);
        for _ in 0..replay_count {
            let exp = cursor.read_u64()?;
            let nonce = cursor.read_array::<32>()?;
            let sender_id = ContactId(cursor.read_array::<32>()?);
            entries.push((exp, nonce, sender_id));
        }
        let replay_guard = MeetReplayGuard::from_entries_with_quotas(
            DEFAULT_REPLAY_CAPACITY,
            DEFAULT_PER_CONTACT_REPLAY_QUOTA,
            entries,
        )?;

        if !cursor.is_empty() {
            return Err(ContactError::StoreCorrupted);
        }

        // Enforce every ContactStore invariant in a single O(N) pass (no
        // self-contact, no duplicates, no active+blocked overlap, canonical
        // petnames, no case-folded or confusable petnames).
        let mut store = Self::new(own_keys).map_err(|_| ContactError::StoreCorrupted)?;
        if blocked.contains(&store.own_id) {
            return Err(ContactError::StoreCorrupted);
        }
        store.blocked = blocked;
        let mut seen_ids = HashSet::with_capacity(raw_contacts.len());
        let mut seen_lower = HashSet::with_capacity(raw_contacts.len());
        let mut seen_skel = HashSet::with_capacity(raw_contacts.len());
        for saved in raw_contacts {
            if saved.record.id == store.own_id
                || store.blocked.contains(&saved.record.id)
                || !seen_ids.insert(saved.record.id)
            {
                return Err(ContactError::StoreCorrupted);
            }
            let clean = validate_petname(&saved.record.petname)
                .map_err(|_| ContactError::StoreCorrupted)?;
            if clean != saved.record.petname {
                return Err(ContactError::StoreCorrupted);
            }
            let (lower, skel) = petname_keys(&clean);
            if !seen_lower.insert(lower) || (!skel.is_empty() && !seen_skel.insert(skel)) {
                return Err(ContactError::StoreCorrupted);
            }
            store.contacts.push(saved);
        }
        store.replay_guard = replay_guard;
        Ok(store)
    }

    /// Fuzz entry point exercising `deserialize_plaintext` and verifying
    /// round-trip consistency on accepted inputs.
    #[doc(hidden)]
    pub fn fuzz_deserialize_store_plaintext(plain: &[u8]) -> Result<(), &'static str> {
        if plain.first() != Some(&1) || plain.len() > 64 * 1024 {
            return Ok(());
        }
        if let Ok(store) = Self::deserialize_plaintext(plain)
            && let Ok(re_bytes) = store.serialize_plaintext()
        {
            let store2 = Self::deserialize_plaintext(&re_bytes)
                .map_err(|_| "re-serialized contact store failed to deserialize")?;
            if store2.own_id() != store.own_id()
                || store2.contacts().len() != store.contacts().len()
                || store2.blocked_ids() != store.blocked_ids()
                || store2.replay_guard().entries().len() != store.replay_guard().entries().len()
            {
                return Err("re-serialized contact store differed from original");
            }
        }
        Ok(())
    }

    /// Encrypt and atomically persist the contact store to `path` with `0600`
    /// permissions on Unix (write-to-sibling-temp + `sync_all` + rename +
    /// parent-directory `fsync`).
    pub fn save(&self, path: &Path, key: &StoreKey) -> Result<(), ContactError> {
        let plain = self.serialize_plaintext()?;
        let salt = random_salt()?;
        let ct = seal_contact_store(key, &salt, &plain)?;
        drop(plain);

        let mut blob = Vec::with_capacity(
            STORE_MAGIC
                .len()
                .saturating_add(ENVELOPE_SALT_SIZE)
                .saturating_add(ct.len()),
        );
        blob.extend_from_slice(STORE_MAGIC);
        blob.extend_from_slice(&salt);
        blob.extend_from_slice(&ct);
        atomic_write_private(path, &blob)
    }

    /// Load and decrypt an existing contact store from `path` under `key`.
    pub fn load(path: &Path, key: &StoreKey) -> Result<Self, ContactError> {
        let max_file = STORE_MAGIC
            .len()
            .saturating_add(ENVELOPE_SALT_SIZE)
            .saturating_add(MAX_STORE_PLAINTEXT_BYTES)
            .saturating_add(totaldrop_crypto::TAG_SIZE);
        let mut file = File::open(path)?;
        let mut raw = Vec::new();
        std::io::Read::by_ref(&mut file)
            .take(u64::try_from(max_file.saturating_add(1)).unwrap_or(u64::MAX))
            .read_to_end(&mut raw)?;
        if raw.len() > max_file || raw.len() < STORE_MAGIC.len().saturating_add(ENVELOPE_SALT_SIZE)
        {
            return Err(ContactError::StoreCorrupted);
        }
        if raw.get(..STORE_MAGIC.len()) != Some(&STORE_MAGIC[..]) {
            return Err(ContactError::StoreCorrupted);
        }
        let salt_start = STORE_MAGIC.len();
        let salt_end = salt_start.saturating_add(ENVELOPE_SALT_SIZE);
        let salt_slice = raw
            .get(salt_start..salt_end)
            .ok_or(ContactError::StoreCorrupted)?;
        let salt = <[u8; ENVELOPE_SALT_SIZE]>::try_from(salt_slice)
            .map_err(|_| ContactError::StoreCorrupted)?;
        let ct = raw.get(salt_end..).ok_or(ContactError::StoreCorrupted)?;
        let plain = Zeroizing::new(
            open_contact_store(key, &salt, ct).map_err(|_| ContactError::StoreCorrupted)?,
        );
        Self::deserialize_plaintext(&plain)
    }
}

/// Derive the default sibling key-file path for an encrypted store path
/// (for example, `contacts.tdc` -> `contacts.tdc.key`).
#[must_use]
pub fn default_key_path_for(store_path: &Path) -> PathBuf {
    let mut os = store_path.as_os_str().to_os_string();
    os.push(".key");
    PathBuf::from(os)
}

/// Load an existing 32-byte [`StoreKey`] from `key_path` strictly read-only.
///
/// Never creates a file on disk; maps missing (`NotFound`) or malformed
/// (length != 32) key files to [`ContactError::StoreCorrupted`].
pub fn load_store_key(key_path: &Path) -> Result<StoreKey, ContactError> {
    match File::open(key_path) {
        Ok(mut f) => {
            let mut buf = Zeroizing::new(Vec::with_capacity(33));
            std::io::Read::by_ref(&mut f)
                .take(33)
                .read_to_end(&mut buf)?;
            let raw =
                <[u8; 32]>::try_from(buf.as_slice()).map_err(|_| ContactError::StoreCorrupted)?;
            Ok(StoreKey::from_bytes(raw))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(ContactError::StoreCorrupted),
        Err(e) => Err(ContactError::Io(e)),
    }
}

/// Load a 32-byte [`StoreKey`] from `key_path`, or atomically generate and
/// persist a fresh `0600` key if `key_path` does not yet exist.
///
/// Concurrent first-run callers never clobber each other: creation uses an
/// exclusive link/create (`O_CREAT | O_EXCL` semantics with sibling `.lock`
/// fallback when hard links are unsupported) and loops to read the winner's
/// key on `AlreadyExists`. Short reads are briefly retried.
pub fn load_or_create_store_key(key_path: &Path) -> Result<StoreKey, ContactError> {
    load_or_create_store_key_with_link(key_path, |src, dst| fs::hard_link(src, dst))
}

fn load_or_create_store_key_with_link<F>(
    key_path: &Path,
    link_fn: F,
) -> Result<StoreKey, ContactError>
where
    F: Fn(&Path, &Path) -> std::io::Result<()>,
{
    for attempt in 0..8 {
        match File::open(key_path) {
            Ok(mut f) => {
                let mut buf = Zeroizing::new(Vec::with_capacity(33));
                std::io::Read::by_ref(&mut f)
                    .take(33)
                    .read_to_end(&mut buf)?;
                if buf.len() < 32 && attempt < 7 {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                }
                let raw = <[u8; 32]>::try_from(buf.as_slice())
                    .map_err(|_| ContactError::StoreCorrupted)?;
                return Ok(StoreKey::from_bytes(raw));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let key = StoreKey::generate()?;
                match create_private_exclusive_with_link(key_path, key.as_bytes(), &link_fn) {
                    Ok(()) => return Ok(key),
                    Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(err) => return Err(ContactError::Io(err)),
                }
            }
            Err(e) => return Err(ContactError::Io(e)),
        }
    }
    load_store_key(key_path)
}

fn ensure_private_dir(parent: &Path) -> std::io::Result<()> {
    let existed = parent.exists();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        if !existed {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = existed;
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn sync_parent_dir(parent: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        File::open(parent)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = parent;
    }
    Ok(())
}

fn lock_path_for(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".lock");
    PathBuf::from(os)
}

fn path_entry_exists(path: &Path) -> std::io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn lock_matches_path(lock_file: &File, lock_path: &Path) -> std::io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let fmeta = lock_file.metadata()?;
        match fs::symlink_metadata(lock_path) {
            Ok(pmeta) => Ok(!pmeta.file_type().is_symlink()
                && pmeta.dev() == fmeta.dev()
                && pmeta.ino() == fmeta.ino()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = lock_file;
        match fs::symlink_metadata(lock_path) {
            Ok(pmeta) => Ok(!pmeta.file_type().is_symlink()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
}

fn install_exclusive_with_lock(tmp_path: &Path, path: &Path, parent: &Path) -> std::io::Result<()> {
    let lock_path = lock_path_for(path);
    for _ in 0..32 {
        if path_entry_exists(path)? {
            return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
        }
        if let Ok(m) = fs::symlink_metadata(&lock_path)
            && m.file_type().is_symlink()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "contact key lock path must not be a symlink",
            ));
        }
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let lock_file = match opts.open(&lock_path) {
            Ok(f) => f,
            Err(e) => {
                if path_entry_exists(path)? {
                    return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
                }
                return Err(e);
            }
        };
        lock_file.lock()?;
        if !lock_matches_path(&lock_file, &lock_path)? {
            drop(lock_file);
            continue;
        }
        if path_entry_exists(path)? {
            #[cfg(unix)]
            {
                let _ = fs::remove_file(&lock_path);
                drop(lock_file);
            }
            #[cfg(not(unix))]
            {
                drop(lock_file);
                let _ = fs::remove_file(&lock_path);
            }
            return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
        }
        let install_res = fs::rename(tmp_path, path).and_then(|()| sync_parent_dir(parent));
        #[cfg(unix)]
        {
            let _ = fs::remove_file(&lock_path);
            drop(lock_file);
        }
        #[cfg(not(unix))]
        {
            drop(lock_file);
            let _ = fs::remove_file(&lock_path);
        }
        return install_res;
    }
    if path_entry_exists(path)? {
        return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        "timed out acquiring exclusive contact key lock",
    ))
}

fn random_tmp_path(parent: &Path) -> Result<PathBuf, ContactError> {
    let mut suffix_bytes = [0u8; 8];
    getrandom::fill(&mut suffix_bytes).map_err(|_| totaldrop_crypto::Error::Random)?;
    let mut hex = String::with_capacity(16);
    for b in suffix_bytes {
        use core::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(parent.join(format!(".totaldrop-contact-tmp-{hex}")))
}

fn create_private_exclusive_with_link<F>(
    path: &Path,
    bytes: &[u8],
    link_fn: &F,
) -> std::io::Result<()>
where
    F: Fn(&Path, &Path) -> std::io::Result<()>,
{
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure_private_dir(parent)?;

    let tmp_path = random_tmp_path(parent).map_err(|_| std::io::Error::other("random failed"))?;
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))?;
        }
        drop(f);
        match link_fn(&tmp_path, path) {
            Ok(()) => {
                let _ = fs::remove_file(&tmp_path);
                sync_parent_dir(parent)?;
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => {
                install_exclusive_with_lock(&tmp_path, path, parent)
            }
            Err(e) => Err(e),
        }
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<(), ContactError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure_private_dir(parent)?;

    let tmp_path = random_tmp_path(parent)?;
    let write_res = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp_path)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))?;
        }
        drop(f);
        fs::rename(&tmp_path, path)?;
        sync_parent_dir(parent)?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(ContactError::Io(err));
    }
    Ok(())
}

struct SliceCursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> SliceCursor<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn is_empty(&self) -> bool {
        self.pos == self.buf.len()
    }

    fn read_slice(&mut self, n: usize) -> Result<&'a [u8], ContactError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(ContactError::StoreCorrupted)?;
        let slice = self
            .buf
            .get(self.pos..end)
            .ok_or(ContactError::StoreCorrupted)?;
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, ContactError> {
        let s = self.read_slice(1)?;
        Ok(*s.first().ok_or(ContactError::StoreCorrupted)?)
    }

    fn read_u32(&mut self) -> Result<u32, ContactError> {
        let arr = self.read_array::<4>()?;
        Ok(u32::from_be_bytes(arr))
    }

    fn read_u64(&mut self) -> Result<u64, ContactError> {
        let arr = self.read_array::<8>()?;
        Ok(u64::from_be_bytes(arr))
    }

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N], ContactError> {
        let s = self.read_slice(N)?;
        <[u8; N]>::try_from(s).map_err(|_| ContactError::StoreCorrupted)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::pairing::issue_certificate;

    fn copy_contact_for_test(c: &SavedContact) -> SavedContact {
        SavedContact {
            record: c.record.clone(),
            secret: ContactSecret::from_bytes(*c.secret.as_bytes()),
        }
    }

    fn paired_stores() -> (ContactStore, ContactStore, [String; 4], u64) {
        let now = 1_760_000_000;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let cert_a = issue_certificate(&ka);
        let cert_b = issue_certificate(&kb);
        let h = [0x33u8; 64];
        let ss = [0x44u8; 32];

        let (c_bob, sas_a) =
            pair_contact(&cert_b, &h, &ss, "Bob", TrustPolicy::Ask, now, &[]).unwrap();
        let (c_alice, sas_b) =
            pair_contact(&cert_a, &h, &ss, "Alice", TrustPolicy::AutoAccept, now, &[]).unwrap();
        assert_eq!(sas_a, sas_b);

        let mut store_a = ContactStore::new(ka).unwrap();
        let mut store_b = ContactStore::new(kb).unwrap();
        store_a.add_contact(c_bob).unwrap();
        store_b.add_contact(c_alice).unwrap();
        (store_a, store_b, sas_a, now)
    }

    #[test]
    fn pairing_rejects_invalid_signature_and_confusable_petnames() {
        let now = 1_760_000_000;
        let kb = DeviceKeys::generate().unwrap();
        let mut bad_cert = issue_certificate(&kb);
        bad_cert.signature[0] ^= 1;
        assert!(matches!(
            pair_contact(
                &bad_cert,
                &[1; 64],
                &[2; 32],
                "Bob",
                TrustPolicy::Ask,
                now,
                &[]
            ),
            Err(ContactError::InvalidSignature)
        ));

        let good_cert = issue_certificate(&kb);
        let existing = vec!["Bob".to_owned()];
        assert!(matches!(
            pair_contact(
                &good_cert,
                &[1; 64],
                &[2; 32],
                "B\u{043E}b",
                TrustPolicy::Ask,
                now,
                &existing
            ),
            Err(ContactError::ConfusablePetname(ref s)) if s == "Bob"
        ));
    }

    #[test]
    fn daily_inbox_polls_three_days_safely_at_day_zero() {
        assert_eq!(poll_inbox_days(0), [0, 0, 1]);
        assert_eq!(poll_inbox_days(SECONDS_PER_DAY * 10), [9, 10, 11]);
    }

    #[test]
    fn meet_envelope_seal_open_replay_expiry_and_silent_drop() {
        let (store_a, mut store_b, _sas, now) = paired_stores();
        let bob = &store_a.contacts()[0];
        let alice_id = store_a.own_id();
        let bob_id = store_b.own_id();

        let env = MeetEnvelope {
            version: CONTACT_VERSION,
            nonce: [0x99; 32],
            sender_id: alice_id,
            sent_at_utc: now,
            expires_at_utc: now + 3600,
            room_hint: "room-42".into(),
            endpoint_key: [0xAA; 32],
            relay_url: None,
        };
        let enc = seal_meet_envelope(bob.secret(), &bob_id, &env).unwrap();

        // Bob's polled slots for Alice contain `enc.inbox_id`.
        let slots = poll_inbox_slots(&store_b.contacts()[0], &bob_id, now);
        assert!(slots.iter().any(|(_, id)| *id == enc.inbox_id));

        let mut replay = MeetReplayGuard::with_capacity(2);
        let opened = open_meet_envelope(&store_b, &mut replay, &enc, now + 60)
            .unwrap()
            .unwrap();
        assert_eq!(opened, (alice_id, env.clone()));

        // Replay is rejected!
        assert!(matches!(
            open_meet_envelope(&store_b, &mut replay, &enc, now + 61),
            Err(ContactError::EnvelopeReplayed)
        ));

        // Expired envelope is rejected!
        let mut fresh_replay = MeetReplayGuard::new();
        assert!(matches!(
            open_meet_envelope(&store_b, &mut fresh_replay, &enc, now + 3600),
            Err(ContactError::EnvelopeExpired)
        ));

        // Tampered ciphertext fails authentication.
        let mut tampered = enc.clone();
        tampered.ciphertext[0] ^= 1;
        assert!(matches!(
            open_meet_envelope(&store_b, &mut fresh_replay, &tampered, now + 10),
            Err(ContactError::EnvelopeInauthentic)
        ));

        // Slot outside {day-1, day, day+1} is silently ignored.
        assert_eq!(
            open_meet_envelope(&store_b, &mut fresh_replay, &enc, now + SECONDS_PER_DAY * 3)
                .unwrap(),
            None
        );

        // After Bob deletes Alice, future envelopes are silently ignored (Ok(None)).
        assert!(store_b.delete_contact(&alice_id));
        assert!(!store_b.delete_contact(&alice_id));
        assert_eq!(
            open_meet_envelope(&store_b, &mut fresh_replay, &enc, now + 10).unwrap(),
            None
        );
    }

    #[test]
    fn store_encryption_permissions_rename_block_and_resolve() {
        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("contacts.tdc");
        let key_path = default_key_path_for(&store_path);

        let key = load_or_create_store_key(&key_path).unwrap();
        let key2 = load_or_create_store_key(&key_path).unwrap();
        assert_eq!(key.as_bytes(), key2.as_bytes());

        let (mut store_a, _store_b, _sas, _now) = paired_stores();
        let bob_id = store_a.contacts()[0].record().id;
        assert_eq!(store_a.resolve_contact("Bob").unwrap().record().id, bob_id);
        assert_eq!(
            store_a
                .resolve_contact(&bob_id.short_hex())
                .unwrap()
                .record()
                .id,
            bob_id
        );

        // Rename rejects confusables & accepts clean names.
        assert_eq!(store_a.rename_contact(&bob_id, "Robert").unwrap(), "Robert");
        assert_eq!(store_a.get(&bob_id).unwrap().record().petname, "Robert");

        store_a.save(&store_path, &key).unwrap();

        // Ciphertext on disk must not expose plaintext petname or contact secret!
        let disk_bytes = fs::read(&store_path).unwrap();
        assert!(!disk_bytes.windows(6).any(|w| w == b"Robert"));
        assert!(
            !disk_bytes
                .windows(32)
                .any(|w| w == store_a.contacts()[0].secret().as_bytes())
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&store_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "store file must be 0600");
            let kmode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(kmode, 0o600, "store key file must be 0600");
        }

        // Reload succeeds with right key and fails with wrong key.
        let mut reloaded = ContactStore::load(&store_path, &key).unwrap();
        assert_eq!(reloaded.own_id(), store_a.own_id());
        assert_eq!(reloaded.contacts().len(), 1);
        assert_eq!(reloaded.contacts()[0].record().petname, "Robert");

        let wrong_key = StoreKey::generate().unwrap();
        assert!(matches!(
            ContactStore::load(&store_path, &wrong_key),
            Err(ContactError::StoreCorrupted)
        ));

        // Blocking removes & zeroizes contact and blocks re-adding.
        let saved_copy = copy_contact_for_test(&reloaded.contacts()[0]);
        assert!(reloaded.block_contact(&bob_id));
        assert!(reloaded.is_blocked(&bob_id));
        assert!(reloaded.contacts().is_empty());
        assert!(matches!(
            reloaded.resolve_contact(&bob_id.short_hex()),
            Err(ContactError::Blocked)
        ));
        assert!(matches!(
            reloaded.add_contact(saved_copy),
            Err(ContactError::Blocked)
        ));
        reloaded.save(&store_path, &key).unwrap();
        let reloaded2 = ContactStore::load(&store_path, &key).unwrap();
        assert!(reloaded2.is_blocked(&bob_id));
        assert!(reloaded2.contacts().is_empty());
    }

    #[test]
    fn contact_error_display_and_replay_pruning_and_eviction() {
        let sender = ContactId([0xAA; 32]);
        let mut guard = MeetReplayGuard::with_capacity(2);
        guard.check_and_record(sender, [1; 32], 100, 50).unwrap();
        guard.check_and_record(sender, [2; 32], 200, 50).unwrap();
        // Prunes expired [1; 32] at t=150 and accepts [3; 32].
        guard.check_and_record(sender, [3; 32], 300, 150).unwrap();
        // Capacity is full with unexpired [2; 32] and [3; 32]: fail closed.
        assert!(matches!(
            guard.check_and_record(sender, [4; 32], 400, 150),
            Err(ContactError::ReplayCapacityExceeded)
        ));
        // Once [2; 32] expires at t=200, [4; 32] is accepted and replay rejected.
        guard.check_and_record(sender, [4; 32], 400, 200).unwrap();
        assert!(matches!(
            guard.check_and_record(sender, [4; 32], 400, 200),
            Err(ContactError::EnvelopeReplayed)
        ));

        let errs = [
            ContactError::Petname(PetnameError::Empty),
            ContactError::ConfusablePetname("Bob".into()),
            ContactError::NotFound,
            ContactError::Ambiguous,
            ContactError::Blocked,
            ContactError::DuplicateContact,
            ContactError::EnvelopeExpired,
            ContactError::EnvelopeReplayed,
            ContactError::ReplayCapacityExceeded,
            ContactError::EnvelopeInauthentic,
            ContactError::InvalidIdentity,
            ContactError::InvalidSignature,
            ContactError::StoreCorrupted,
            ContactError::Wire(ContactWireError::Cbor),
            ContactError::Crypto(totaldrop_crypto::Error::Inauthentic),
            ContactError::Io(std::io::Error::other("io")),
        ];
        for e in errs {
            assert!(!e.to_string().is_empty());
        }
    }

    #[test]
    fn replay_guard_purges_expired_short_ttl_before_evicting_unexpired_long_ttl() {
        let now = 1_760_000_000u64;
        let sender = ContactId([0xBB; 32]);
        let mut guard = MeetReplayGuard::with_capacity(2);
        let e_long = [0x11; 32];
        let e_short1 = [0x22; 32];
        let e_short2 = [0x33; 32];

        // Insert 48h long-TTL nonce first, then 10s short-TTL nonce behind it.
        guard
            .check_and_record(sender, e_long, now + INBOX_TTL_SECS, now)
            .unwrap();
        guard
            .check_and_record(sender, e_short1, now + 10, now)
            .unwrap();

        // Advance to now + 20: e_short1 is expired, e_long still has ~48h left.
        // Inserting e_short2 must purge expired e_short1 and MUST NOT evict e_long.
        guard
            .check_and_record(sender, e_short2, now + 30, now + 20)
            .unwrap();

        // Replaying e_long at now + 21 must fail with EnvelopeReplayed!
        assert!(matches!(
            guard.check_and_record(sender, e_long, now + INBOX_TTL_SECS, now + 21),
            Err(ContactError::EnvelopeReplayed)
        ));
    }

    #[test]
    fn open_meet_envelope_rejects_version_mismatch_and_utc_day_divergence() {
        let (store_a, store_b, _sas, now) = paired_stores();
        let bob = &store_a.contacts()[0];
        let alice_id = store_a.own_id();
        let bob_id = store_b.own_id();

        let env = MeetEnvelope {
            version: CONTACT_VERSION,
            nonce: [0x51; 32],
            sender_id: alice_id,
            sent_at_utc: now,
            expires_at_utc: now + 3600,
            room_hint: "room-day-check".into(),
            endpoint_key: [0x52; 32],
            relay_url: None,
        };
        let mut bad_ver = seal_meet_envelope(bob.secret(), &bob_id, &env).unwrap();
        bad_ver.version = 99;
        let mut replay = MeetReplayGuard::new();
        assert!(matches!(
            open_meet_envelope(&store_b, &mut replay, &bad_ver, now + 10),
            Err(ContactError::Wire(ContactWireError::UnsupportedVersion(99)))
        ));

        // Craft an envelope validly sealed for outer day `day + 1` whose inner
        // `sent_at_utc` belongs to `day - 1` (2 days earlier): must fail inauthentic!
        let outer_day = utc_day(now) + 1;
        let inner_env = MeetEnvelope {
            version: CONTACT_VERSION,
            nonce: [0x53; 32],
            sender_id: alice_id,
            sent_at_utc: now - SECONDS_PER_DAY,
            expires_at_utc: now + 3600,
            room_hint: "room-mismatch".into(),
            endpoint_key: [0x54; 32],
            relay_url: None,
        };
        let dir = InboxDirection::new(alice_id.0, bob_id.0);
        let inbox_id = derive_inbox_id(bob.secret(), dir, outer_day);
        let salt = random_salt().unwrap();
        let padded_inner = pad_meet_plaintext(&inner_env.to_cbor()).unwrap();
        let ct = crypto_seal_meet(
            bob.secret(),
            &inbox_id,
            dir,
            outer_day,
            &salt,
            &padded_inner,
        )
        .unwrap();
        let mismatched = EncryptedMeetEnvelope {
            version: CONTACT_VERSION,
            inbox_id,
            utc_day: outer_day,
            salt,
            ciphertext: ct,
        };
        assert!(matches!(
            open_meet_envelope(&store_b, &mut replay, &mismatched, now + 10),
            Err(ContactError::EnvelopeInauthentic)
        ));
    }

    #[test]
    fn add_contact_rejects_self_contact_and_load_store_key_never_creates_file() {
        let mut store = ContactStore::generate().unwrap();
        let own_cert = issue_certificate(store.own_keys());
        let (self_contact, _) = pair_contact(
            &own_cert,
            &[0x11; 64],
            &[0x22; 32],
            "Myself",
            TrustPolicy::Ask,
            1_760_000_000,
            &[],
        )
        .unwrap();
        assert!(matches!(
            store.add_contact(self_contact),
            Err(ContactError::InvalidIdentity)
        ));
        assert!(store.contacts().is_empty());

        // Read-only load_store_key must return StoreCorrupted without creating the file.
        let dir = tempfile::tempdir().unwrap();
        let missing_key = dir.path().join("missing.tdc.key");
        assert!(matches!(
            load_store_key(&missing_key),
            Err(ContactError::StoreCorrupted)
        ));
        assert!(
            !missing_key.exists(),
            "load_store_key must never create a key file"
        );

        // Truncated key file also fails with StoreCorrupted.
        let bad_key = dir.path().join("short.tdc.key");
        fs::write(&bad_key, [0u8; 16]).unwrap();
        assert!(matches!(
            load_store_key(&bad_key),
            Err(ContactError::StoreCorrupted)
        ));
    }

    #[test]
    fn replay_guard_fails_closed_at_capacity_and_persists_across_store_restarts() {
        let now = 1_760_000_000u64;
        let sender = ContactId([0xCC; 32]);
        let mut guard = MeetReplayGuard::with_capacity(2);
        let n1 = [0x11u8; 32];
        let n2 = [0x22u8; 32];
        let n3 = [0x33u8; 32];
        guard.check_and_record(sender, n1, now + 3600, now).unwrap();
        guard.check_and_record(sender, n2, now + 3600, now).unwrap();
        // Full of unexpired nonces: must fail closed and NEVER evict n1!
        assert!(matches!(
            guard.check_and_record(sender, n3, now + 3600, now + 1),
            Err(ContactError::ReplayCapacityExceeded)
        ));
        assert!(matches!(
            guard.check_and_record(sender, n1, now + 3600, now + 1),
            Err(ContactError::EnvelopeReplayed)
        ));

        // Persistence across save() -> load():
        let (store_a, mut store_b, _sas, paired_now) = paired_stores();
        let bob = &store_a.contacts()[0];
        let env = MeetEnvelope {
            version: CONTACT_VERSION,
            nonce: [0x77; 32],
            sender_id: store_a.own_id(),
            sent_at_utc: paired_now,
            expires_at_utc: paired_now + 3600,
            room_hint: random_room_hint().unwrap(),
            endpoint_key: [0x88; 32],
            relay_url: None,
        };
        let sealed = seal_meet_envelope(bob.secret(), &store_b.own_id(), &env).unwrap();
        assert!(
            store_b
                .open_meet_envelope(&sealed, paired_now + 10)
                .unwrap()
                .is_some()
        );

        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("sub").join("contacts.tdc");
        let key_path = default_key_path_for(&store_path);
        let key = load_or_create_store_key(&key_path).unwrap();
        store_b.save(&store_path, &key).unwrap();

        let mut reloaded = ContactStore::load(&store_path, &key).unwrap();
        assert!(matches!(
            reloaded.open_meet_envelope(&sealed, paired_now + 20),
            Err(ContactError::EnvelopeReplayed)
        ));
    }

    #[test]
    fn load_or_create_store_key_is_race_free_and_sets_private_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let key_dir = dir.path().join("private-contacts");
        let key_path = key_dir.join("contacts.tdc.key");

        let mut handles = Vec::new();
        for _ in 0..8 {
            let p = key_path.clone();
            handles.push(std::thread::spawn(move || {
                load_or_create_store_key(&p).unwrap().as_bytes().to_vec()
            }));
        }
        let keys: Vec<Vec<u8>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        for k in &keys[1..] {
            assert_eq!(k, &keys[0], "concurrent key creation must converge");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let dir_mode = fs::metadata(&key_dir).unwrap().permissions().mode() & 0o777;
            let key_mode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(key_mode, 0o600);
        }
    }

    #[test]
    fn deserialize_plaintext_enforces_all_store_invariants() {
        let (store_a, _, _, now) = paired_stores();
        let bob = &store_a.contacts()[0];
        let mut store_dup = ContactStore::new(DeviceKeys::from_device_seeds(
            &store_a.own_keys().to_seeds(),
        ))
        .unwrap();
        store_dup.contacts.push(copy_contact_for_test(bob));
        store_dup.contacts.push(copy_contact_for_test(bob));
        let plain_dup = store_dup.serialize_plaintext().unwrap();
        assert!(matches!(
            ContactStore::deserialize_plaintext(&plain_dup),
            Err(ContactError::StoreCorrupted)
        ));

        // Self-contact rejected on deserialize.
        let mut store_self = ContactStore::new(DeviceKeys::from_device_seeds(
            &store_a.own_keys().to_seeds(),
        ))
        .unwrap();
        let own_cert = issue_certificate(store_self.own_keys());
        let (self_c, _) = pair_contact(
            &own_cert,
            &[1; 64],
            &[2; 32],
            "Self",
            TrustPolicy::Ask,
            now,
            &[],
        )
        .unwrap();
        store_self.contacts.push(self_c);
        let plain_self = store_self.serialize_plaintext().unwrap();
        assert!(matches!(
            ContactStore::deserialize_plaintext(&plain_self),
            Err(ContactError::StoreCorrupted)
        ));

        // Active + blocked overlap rejected on deserialize.
        let mut store_overlap = ContactStore::new(DeviceKeys::from_device_seeds(
            &store_a.own_keys().to_seeds(),
        ))
        .unwrap();
        store_overlap.contacts.push(copy_contact_for_test(bob));
        store_overlap.blocked.insert(bob.record().id);
        let plain_overlap = store_overlap.serialize_plaintext().unwrap();
        assert!(matches!(
            ContactStore::deserialize_plaintext(&plain_overlap),
            Err(ContactError::StoreCorrupted)
        ));

        // Confusable petname rejected on deserialize.
        let mut store_confusable = ContactStore::new(DeviceKeys::from_device_seeds(
            &store_a.own_keys().to_seeds(),
        ))
        .unwrap();
        let kc = DeviceKeys::generate().unwrap();
        let cert_c = issue_certificate(&kc);
        let (confusable, _) = pair_contact(
            &cert_c,
            &[3; 64],
            &[4; 32],
            "B\u{043E}b", // Cyrillic 'о' confusable with "Bob"
            TrustPolicy::Ask,
            now,
            &[],
        )
        .unwrap();
        store_confusable.contacts.push(copy_contact_for_test(bob));
        store_confusable.contacts.push(confusable);
        let plain_confusable = store_confusable.serialize_plaintext().unwrap();
        assert!(matches!(
            ContactStore::deserialize_plaintext(&plain_confusable),
            Err(ContactError::StoreCorrupted)
        ));
    }

    #[test]
    fn random_room_hint_is_fresh_and_high_entropy() {
        let h1 = random_room_hint().unwrap();
        let h2 = random_room_hint().unwrap();
        assert_ne!(h1, h2);
        assert!(h1.starts_with("meet-"));
        assert_eq!(h1.len(), 5 + 32);
    }

    #[test]
    fn per_contact_replay_quota_isolates_contacts_and_persists() {
        let now = 1_760_000_000u64;
        let alice = ContactId([0x01; 32]);
        let bob = ContactId([0x02; 32]);
        let mut guard = MeetReplayGuard::with_quotas(10, 2);
        guard
            .check_and_record(alice, [0xA1; 32], now + 100, now)
            .unwrap();
        guard
            .check_and_record(alice, [0xA2; 32], now + 100, now)
            .unwrap();
        assert!(matches!(
            guard.check_and_record(alice, [0xA3; 32], now + 100, now),
            Err(ContactError::ReplayCapacityExceeded)
        ));
        // Bob is unaffected by Alice exhausting her per-contact quota.
        guard
            .check_and_record(bob, [0xB1; 32], now + 100, now)
            .unwrap();
        guard
            .check_and_record(bob, [0xB2; 32], now + 100, now)
            .unwrap();

        // Persist and reload at DEFAULT_PER_CONTACT_REPLAY_QUOTA.
        let mut store = ContactStore::generate().unwrap();
        for i in 0..DEFAULT_PER_CONTACT_REPLAY_QUOTA {
            let mut nonce = [0u8; 32];
            nonce[0] = 0x01;
            nonce[1..9].copy_from_slice(&(i as u64).to_be_bytes());
            store
                .replay_guard_mut()
                .check_and_record(alice, nonce, now + 3600, now)
                .unwrap();
        }
        assert!(matches!(
            store
                .replay_guard_mut()
                .check_and_record(alice, [0xEE; 32], now + 3600, now),
            Err(ContactError::ReplayCapacityExceeded)
        ));
        // Bob can still record after Alice hits her default quota.
        store
            .replay_guard_mut()
            .check_and_record(bob, [0xBB; 32], now + 3600, now)
            .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("contacts.tdc");
        let key = StoreKey::generate().unwrap();
        store.save(&store_path, &key).unwrap();

        let mut reloaded = ContactStore::load(&store_path, &key).unwrap();
        assert!(matches!(
            reloaded
                .replay_guard_mut()
                .check_and_record(alice, [0xEF; 32], now + 3600, now + 1),
            Err(ContactError::ReplayCapacityExceeded)
        ));
        assert!(matches!(
            reloaded
                .replay_guard_mut()
                .check_and_record(bob, [0xBB; 32], now + 3600, now + 1),
            Err(ContactError::EnvelopeReplayed)
        ));
    }

    #[test]
    fn meet_envelope_ciphertext_has_constant_padded_size() {
        let (store_a, store_b, _sas, now) = paired_stores();
        let bob = &store_a.contacts()[0];
        let alice_id = store_a.own_id();
        let bob_id = store_b.own_id();

        let short_env = MeetEnvelope {
            version: CONTACT_VERSION,
            nonce: [0x11; 32],
            sender_id: alice_id,
            sent_at_utc: now,
            expires_at_utc: now + 3600,
            room_hint: "r".into(),
            endpoint_key: [0x22; 32],
            relay_url: None,
        };
        let long_env = MeetEnvelope {
            version: CONTACT_VERSION,
            nonce: [0x33; 32],
            sender_id: alice_id,
            sent_at_utc: now,
            expires_at_utc: now + 3600,
            room_hint: "a".repeat(totaldrop_proto::contact::MAX_ROOM_HINT_BYTES),
            endpoint_key: [0x44; 32],
            relay_url: Some("wss://relay.example.invalid/v0/relay/with/long/path".into()),
        };
        let enc_short = seal_meet_envelope(bob.secret(), &bob_id, &short_env).unwrap();
        let enc_long = seal_meet_envelope(bob.secret(), &bob_id, &long_env).unwrap();
        let expected_len =
            totaldrop_proto::contact::PADDED_MEET_PLAINTEXT_BYTES + totaldrop_crypto::TAG_SIZE;
        assert_eq!(expected_len, 1040);
        assert_eq!(enc_short.ciphertext.len(), expected_len);
        assert_eq!(enc_long.ciphertext.len(), expected_len);
    }

    #[test]
    fn create_private_exclusive_unsupported_hard_link_installs_complete_key() {
        let dir = tempfile::tempdir().unwrap();
        let key_dir = dir.path().join("nolink-contacts");
        let key_path = key_dir.join("contacts.tdc.key");

        let mut handles = Vec::new();
        for _ in 0..8 {
            let p = key_path.clone();
            handles.push(std::thread::spawn(move || {
                load_or_create_store_key_with_link(&p, |_, _| {
                    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
                })
                .unwrap()
                .as_bytes()
                .to_vec()
            }));
        }
        let keys: Vec<Vec<u8>> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(keys[0].len(), 32);
        for k in &keys[1..] {
            assert_eq!(k, &keys[0], "lock-fallback key creation must converge");
        }
        let entries: Vec<String> = fs::read_dir(&key_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["contacts.tdc.key".to_owned()]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let dir_mode = fs::metadata(&key_dir).unwrap().permissions().mode() & 0o777;
            let key_mode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(key_mode, 0o600);
        }

        // Orphan `.lock` file left by a crashed process is reclaimed immediately via OS advisory locking.
        let orphan_dir = dir.path().join("orphan-lock");
        fs::create_dir_all(&orphan_dir).unwrap();
        let orphan_key = orphan_dir.join("orphan.tdc.key");
        let orphan_lock = lock_path_for(&orphan_key);
        fs::write(&orphan_lock, b"").unwrap();
        let recovered = load_or_create_store_key_with_link(&orphan_key, |_, _| {
            Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
        })
        .unwrap();
        assert_eq!(recovered.as_bytes().len(), 32);
        assert!(!orphan_lock.exists(), "orphan lock file must be removed");
        assert_eq!(fs::read(&orphan_key).unwrap().len(), 32);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let orphan_mode = fs::metadata(&orphan_key).unwrap().permissions().mode() & 0o777;
            assert_eq!(orphan_mode, 0o600);
        }

        // Dangling symlink at target key path is preserved (never overwritten by rename).
        #[cfg(unix)]
        {
            let sym_dir = dir.path().join("symlink-key");
            fs::create_dir_all(&sym_dir).unwrap();
            let dangling_key = sym_dir.join("dangling.tdc.key");
            std::os::unix::fs::symlink("nonexistent-target", &dangling_key).unwrap();
            let res = load_or_create_store_key_with_link(&dangling_key, |_, _| {
                Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
            });
            assert!(matches!(res, Err(ContactError::StoreCorrupted)));
            assert!(
                fs::symlink_metadata(&dangling_key)
                    .unwrap()
                    .file_type()
                    .is_symlink(),
                "dangling symlink must not be replaced"
            );
        }
    }

    #[test]
    fn deserialize_plaintext_handles_hundreds_of_contacts_and_catches_duplicates() {
        let now = 1_760_000_000u64;
        let mut store = ContactStore::generate().unwrap();
        for i in 0..256u32 {
            let peer = DeviceKeys::generate().unwrap();
            let cert = issue_certificate(&peer);
            let name = format!("Peer{i:03}");
            let (contact, _) = pair_contact(
                &cert,
                &[0x10; 64],
                &[0x20; 32],
                &name,
                TrustPolicy::Ask,
                now,
                &[],
            )
            .unwrap();
            store.contacts.push(contact);
        }
        let plain = store.serialize_plaintext().unwrap();
        let reloaded = ContactStore::deserialize_plaintext(&plain).unwrap();
        assert_eq!(reloaded.contacts().len(), 256);

        // Append empty-skeleton duplicate "..." and NFKC-equivalent "\u{2026}".
        let mut dup_store = ContactStore::generate().unwrap();
        let p1 = DeviceKeys::generate().unwrap();
        let p2 = DeviceKeys::generate().unwrap();
        let (c1, _) = pair_contact(
            &issue_certificate(&p1),
            &[0x11; 64],
            &[0x21; 32],
            "...",
            TrustPolicy::Ask,
            now,
            &[],
        )
        .unwrap();
        let (c2, _) = pair_contact(
            &issue_certificate(&p2),
            &[0x12; 64],
            &[0x22; 32],
            "\u{2026}",
            TrustPolicy::Ask,
            now,
            &[],
        )
        .unwrap();
        dup_store.contacts.push(c1);
        dup_store.contacts.push(c2);
        let dup_plain = dup_store.serialize_plaintext().unwrap();
        assert!(matches!(
            ContactStore::deserialize_plaintext(&dup_plain),
            Err(ContactError::StoreCorrupted)
        ));
    }
}
