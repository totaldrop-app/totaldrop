// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Saved-contact wire formats, pinned peer identities, single-use `"meet"`
//! envelopes, and local petname validation (`#38`).
//!
//! All CBOR messages in this module use deterministic encoding (RFC 8949
//! section 4.2.1): maps with small unsigned integer keys in strictly ascending
//! numeric order, definite lengths, strict pre-parse size limits, bounded
//! recursion depth, and zero trailing bytes.

use ciborium::Value;
use unicode_normalization::UnicodeNormalization;

use crate::wire::{Certificate, KEM_KEY_SIZE};

/// Wire format version for saved-contact messages in v0.
pub const CONTACT_VERSION: u8 = 0;

/// Single-use anti-replay nonce size in a [`MeetEnvelope`] (256 bits).
pub const MEET_NONCE_SIZE: usize = 32;

/// Random key-derivation salt size carried in an [`EncryptedMeetEnvelope`].
pub const ENVELOPE_SALT_SIZE: usize = 16;

/// Poly1305 authentication tag length expected on encrypted meet envelopes.
pub const MEET_TAG_SIZE: usize = 16;

/// Maximum encoded size of a plaintext [`MeetEnvelope`] in bytes.
pub const MAX_MEET_ENVELOPE_BYTES: usize = 4096;

/// Maximum encoded size of an [`EncryptedMeetEnvelope`] in bytes (pre-parse cap).
pub const MAX_ENCRYPTED_MEET_BYTES: usize = 4096 + 256;

/// Fixed padded plaintext size for sealed `"meet"` envelopes (bytes), hiding
/// optional `relay_url` presence and `room_hint` length from servers and observers.
pub const PADDED_MEET_PLAINTEXT_BYTES: usize = 1024;

/// Pad a canonical [`MeetEnvelope`] CBOR payload to [`PADDED_MEET_PLAINTEXT_BYTES`]
/// as `u16_be(len) || cbor || 0x00*`.
pub fn pad_meet_plaintext(cbor: &[u8]) -> Result<Vec<u8>, ContactWireError> {
    if cbor.is_empty() {
        return Err(ContactWireError::Shape);
    }
    let max_body = PADDED_MEET_PLAINTEXT_BYTES.saturating_sub(2);
    if cbor.len() > max_body {
        return Err(ContactWireError::TooLarge("meet envelope"));
    }
    let len_be = u16::try_from(cbor.len())
        .map_err(|_| ContactWireError::TooLarge("meet envelope"))?
        .to_be_bytes();
    let mut buf = vec![0u8; PADDED_MEET_PLAINTEXT_BYTES];
    if let Some(hdr) = buf.get_mut(..2) {
        hdr.copy_from_slice(&len_be);
    } else {
        return Err(ContactWireError::Shape);
    }
    let end = 2usize.saturating_add(cbor.len());
    if let Some(body) = buf.get_mut(2..end) {
        body.copy_from_slice(cbor);
    } else {
        return Err(ContactWireError::Shape);
    }
    Ok(buf)
}

/// Remove fixed-bucket padding from a decrypted `"meet"` plaintext, requiring
/// exact length [`PADDED_MEET_PLAINTEXT_BYTES`] and all-zero trailing bytes.
pub fn unpad_meet_plaintext(padded: &[u8]) -> Result<&[u8], ContactWireError> {
    if padded.len() != PADDED_MEET_PLAINTEXT_BYTES {
        return Err(ContactWireError::Shape);
    }
    let b0 = *padded.first().ok_or(ContactWireError::Shape)?;
    let b1 = *padded.get(1).ok_or(ContactWireError::Shape)?;
    let len = usize::from(u16::from_be_bytes([b0, b1]));
    let end = 2usize.checked_add(len).ok_or(ContactWireError::Shape)?;
    if len == 0 || end > PADDED_MEET_PLAINTEXT_BYTES {
        return Err(ContactWireError::Shape);
    }
    let trailing = padded.get(end..).ok_or(ContactWireError::Shape)?;
    if !trailing.iter().all(|&b| b == 0) {
        return Err(ContactWireError::Shape);
    }
    padded.get(2..end).ok_or(ContactWireError::Shape)
}

/// Maximum encoded size of a [`ContactRecord`] in bytes (pre-parse cap).
pub const MAX_CONTACT_RECORD_BYTES: usize = 4096;

/// Maximum UTF-8 byte length of a [`MeetEnvelope::room_hint`].
pub const MAX_ROOM_HINT_BYTES: usize = 128;

/// Maximum UTF-8 byte length of an optional [`MeetEnvelope::relay_url`].
pub const MAX_RELAY_URL_BYTES: usize = 512;

/// Maximum lifetime of a single-use `"meet"` envelope (48 hours, matching
/// the daily rotating inbox window).
pub const MAX_MEET_TTL_SECS: u64 = 48 * 3600;

/// Maximum Unicode scalar count of a validated local petname.
pub const MAX_PETNAME_CHARS: usize = 64;

/// Maximum UTF-8 byte length of a validated local petname.
pub const MAX_PETNAME_BYTES: usize = 128;

/// Maximum number of entries allowed in any decoded CBOR map.
const MAX_MAP_KEYS: usize = 64;

/// Deepest CBOR nesting accepted when decoding contact wire objects.
const RECURSION_LIMIT: usize = 16;

/// A 32-byte immutable contact identifier derived from a peer's pinned keys.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContactId(pub [u8; 32]);

impl ContactId {
    /// Encode all 32 bytes as 64 lowercase ASCII hexadecimal characters.
    #[must_use]
    pub fn to_hex(&self) -> String {
        let mut out = String::with_capacity(64);
        for &byte in &self.0 {
            out.push(hex_char(byte >> 4));
            out.push(hex_char(byte & 0x0f));
        }
        out
    }

    /// First 8 lowercase hex characters, suitable for compact CLI display.
    #[must_use]
    pub fn short_hex(&self) -> String {
        self.to_hex().chars().take(8).collect()
    }

    /// Decode a 64-character ASCII hexadecimal string (case-insensitive).
    #[must_use]
    pub fn from_hex(s: &str) -> Option<Self> {
        let bytes = s.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, slot) in out.iter_mut().enumerate() {
            let hi = hex_nibble(*bytes.get(i.checked_mul(2)?)?)?;
            let lo = hex_nibble(*bytes.get(i.checked_mul(2)?.checked_add(1)?)?)?;
            *slot = (hi << 4) | lo;
        }
        Some(Self(out))
    }
}

fn hex_char(nibble: u8) -> char {
    match nibble & 0x0f {
        n @ 0..=9 => char::from(b'0'.wrapping_add(n)),
        n => char::from(b'a'.wrapping_add(n.wrapping_sub(10))),
    }
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b.wrapping_sub(b'0')),
        b'a'..=b'f' => Some(b.wrapping_sub(b'a').wrapping_add(10)),
        b'A'..=b'F' => Some(b.wrapping_sub(b'A').wrapping_add(10)),
        _ => None,
    }
}

impl core::fmt::Display for ContactId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl core::fmt::Debug for ContactId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "ContactId({})", self.short_hex())
    }
}

/// Pinned cryptographic identity of a saved contact.
///
/// Designed as a versioned enum so a Ghost Ring variant can be added once
/// ADR 0013 (`#37`) completes independent human cryptography review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContactIdentity {
    /// A single pinned device: Noise static X25519 key, Ed25519 verifying key,
    /// and ML-KEM-768 encapsulation key.
    Device {
        /// Pinned 32-byte X25519 static public key for `Noise_KK`.
        static_x25519: [u8; 32],
        /// Pinned 32-byte Ed25519 verifying key for offer signature checks.
        verifying_key: [u8; 32],
        /// Pinned 1184-byte ML-KEM-768 encapsulation key.
        ml_kem_ek: Vec<u8>,
    },
}

impl ContactIdentity {
    /// Return the pinned Noise static X25519 public key.
    #[must_use]
    pub fn static_x25519(&self) -> &[u8; 32] {
        match self {
            ContactIdentity::Device { static_x25519, .. } => static_x25519,
        }
    }

    /// Return the pinned Ed25519 verifying key.
    #[must_use]
    pub fn verifying_key(&self) -> &[u8; 32] {
        match self {
            ContactIdentity::Device { verifying_key, .. } => verifying_key,
        }
    }

    /// Return the pinned ML-KEM-768 encapsulation key bytes.
    #[must_use]
    pub fn ml_kem_ek(&self) -> &[u8] {
        match self {
            ContactIdentity::Device { ml_kem_ek, .. } => ml_kem_ek,
        }
    }

    /// Build a pinned [`Certificate`] view for transfer offer verification.
    ///
    /// The pinned keys were already authenticated when the contact was paired;
    /// `transfer::receive_offer` uses `signing_key` to verify the offer
    /// manifest signature without modifying `transfer.rs`.
    ///
    /// Note: v0 `ContactIdentity::Device` pins Ed25519 + X25519 + ML-KEM-768
    /// from v0 certificates (`pq_signing_key: None`), so `Control::Offer`
    /// verifies with Ed25519 inside the `ML-KEM-768`-authenticated channel
    /// until v1 hybrid `ML-DSA-65` certificates/offers ship before `1.0`
    /// (see `docs/protocol-v0.1-notes.md`, Section 10, item 30).
    #[must_use]
    pub fn to_pinned_certificate(&self, created: u64) -> Certificate {
        match self {
            ContactIdentity::Device {
                static_x25519,
                verifying_key,
                ml_kem_ek,
            } => Certificate {
                version: 0,
                signing_key: *verifying_key,
                static_key: *static_x25519,
                kem_key: ml_kem_ek.clone(),
                created,
                signature: [0u8; 64],
                pq_signing_key: None,
                pq_signature: None,
            },
        }
    }
}

/// How incoming transfers from a saved contact are handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustPolicy {
    /// Ask the user before accepting each transfer (default).
    Ask,
    /// Accept transfers from this contact automatically.
    AutoAccept,
}

impl TrustPolicy {
    /// Stable text label for CLI output and CBOR encoding.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            TrustPolicy::Ask => "ask",
            TrustPolicy::AutoAccept => "auto_accept",
        }
    }

    fn parse(s: &str, key: u64) -> Result<Self, ContactWireError> {
        match s {
            "ask" => Ok(TrustPolicy::Ask),
            "auto_accept" => Ok(TrustPolicy::AutoAccept),
            _ => Err(ContactWireError::Field(key)),
        }
    }
}

/// Why a local contact petname was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PetnameError {
    /// The name is empty or consists only of whitespace.
    Empty,
    /// The name exceeds [`MAX_PETNAME_CHARS`] characters or
    /// [`MAX_PETNAME_BYTES`] UTF-8 bytes.
    TooLong,
    /// The name starts or ends with whitespace.
    LeadingOrTrailingWhitespace,
    /// The name contains an ASCII or Unicode control character.
    ControlChar,
    /// The name contains a Unicode bidirectional formatting character
    /// (`U+202A..=U+202E`, `U+2066..=U+2069`, `U+200E`, `U+200F`, `U+061C`).
    BidiControl,
    /// The name contains a zero-width, noncharacter, non-ASCII whitespace,
    /// variation-selector, tag, or invisible formatting character.
    InvisibleFormat,
}

impl core::fmt::Display for PetnameError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            PetnameError::Empty => "contact name must not be empty",
            PetnameError::TooLong => "contact name is too long",
            PetnameError::LeadingOrTrailingWhitespace => {
                "contact name must not start or end with whitespace"
            }
            PetnameError::ControlChar => "contact name contains a control character",
            PetnameError::BidiControl => "contact name contains a bidirectional control character",
            PetnameError::InvisibleFormat => {
                "contact name contains an invisible formatting character"
            }
        })
    }
}

impl std::error::Error for PetnameError {}

fn is_bidi_char(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{061C}'
    )
}

fn is_noncharacter(c: char) -> bool {
    let n = u32::from(c);
    (0xFDD0..=0xFDEF).contains(&n) || (n & 0xFFFE) == 0xFFFE
}

fn is_invisible_spoof_char(c: char) -> bool {
    is_noncharacter(c)
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{0600}'..='\u{0605}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08E2}'
                | '\u{115F}'..='\u{1160}'
                | '\u{17B4}'..='\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200D}'
                | '\u{2060}'..='\u{2065}'
                | '\u{206A}'..='\u{206F}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFF8}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

/// Validate and NFC-normalize a local saved-contact petname.
///
/// Rejects empty or whitespace-only names, leading or trailing whitespace,
/// overlong names, ANY ASCII/Unicode control or line/paragraph separator
/// character, ANY bidirectional formatting character, Unicode noncharacters,
/// invisible format/joiner/tag/variation-selector/blank spoofing characters,
/// and non-ASCII whitespace.
pub fn validate_petname(raw: &str) -> Result<String, PetnameError> {
    for c in raw.chars() {
        if is_bidi_char(c) {
            return Err(PetnameError::BidiControl);
        }
        if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            return Err(PetnameError::ControlChar);
        }
        if is_invisible_spoof_char(c) || (c.is_whitespace() && c != ' ') {
            return Err(PetnameError::InvisibleFormat);
        }
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PetnameError::Empty);
    }
    if trimmed.len() != raw.len() {
        return Err(PetnameError::LeadingOrTrailingWhitespace);
    }
    let normalized: String = raw.nfc().collect();
    if normalized.chars().count() > MAX_PETNAME_CHARS || normalized.len() > MAX_PETNAME_BYTES {
        return Err(PetnameError::TooLong);
    }
    Ok(normalized)
}

/// Map visually confusable Cyrillic, Greek, and digit/letter characters onto
/// a normalized ASCII-like skeleton for duplicate & homoglyph detection.
fn map_confusable_char(c: char) -> Option<char> {
    // Handle uppercase Greek/Cyrillic whose uppercase visual shape differs from
    // their lowercase letter before case folding.
    match c {
        // Greek uppercase homoglyphs
        '\u{0391}' => return Some('a'), // Α
        '\u{0392}' => return Some('b'), // Β
        '\u{0395}' => return Some('e'), // Ε
        '\u{0396}' => return Some('z'), // Ζ
        '\u{0397}' => return Some('h'), // Η
        '\u{0399}' => return Some('l'), // Ι (looks like I/l)
        '\u{039A}' => return Some('k'), // Κ
        '\u{039C}' => return Some('m'), // Μ
        '\u{039D}' => return Some('n'), // Ν
        '\u{039F}' => return Some('o'), // Ο
        '\u{03A1}' => return Some('p'), // Ρ
        '\u{03A4}' => return Some('t'), // Τ
        '\u{03A5}' => return Some('y'), // Υ
        '\u{03A7}' => return Some('x'), // Χ
        // Cyrillic uppercase homoglyphs
        '\u{0410}' => return Some('a'), // А
        '\u{0412}' => return Some('b'), // В
        '\u{0415}' => return Some('e'), // Е
        '\u{041A}' => return Some('k'), // К
        '\u{041C}' => return Some('m'), // М
        '\u{041D}' => return Some('h'), // Н
        '\u{041E}' => return Some('o'), // О
        '\u{0420}' => return Some('p'), // Р
        '\u{0421}' => return Some('c'), // С
        '\u{0422}' => return Some('t'), // Т
        '\u{0423}' => return Some('y'), // У
        '\u{0425}' => return Some('x'), // Х
        '\u{0406}' => return Some('l'), // І
        '\u{0408}' => return Some('j'), // Ј
        '\u{0405}' => return Some('s'), // Ѕ
        '\u{0474}' => return Some('v'), // Ѵ
        '\u{04AE}' => return Some('y'), // Ү
        '\u{04BA}' => return Some('h'), // Һ
        '\u{051A}' => return Some('q'), // Ԛ
        '\u{051C}' => return Some('w'), // Ԝ
        '\u{0555}' => return Some('o'), // Armenian Օ
        _ => {}
    }
    None
}

fn map_confusable_lower(c: char) -> char {
    match c {
        // Cyrillic & Armenian lowercase homoglyphs
        '\u{0430}' => 'a',              // а
        '\u{0432}' => 'b',              // в
        '\u{0435}' | '\u{0451}' => 'e', // е, ё
        '\u{043A}' => 'k',              // к
        '\u{043C}' => 'm',              // м
        '\u{043D}' | '\u{04BB}' => 'h', // н, һ
        '\u{043E}' | '\u{0585}' => 'o', // о, Armenian օ
        '\u{0440}' => 'p',              // р
        '\u{0441}' => 'c',              // с
        '\u{0442}' => 't',              // т
        '\u{0443}' | '\u{04AF}' => 'y', // у, ү
        '\u{0445}' => 'x',              // х
        '\u{0456}' | '\u{04CF}' => 'l', // і, ӏ
        '\u{0458}' => 'j',              // ј
        '\u{0455}' => 's',              // ѕ
        '\u{0475}' => 'v',              // ѵ
        '\u{0501}' => 'd',              // ԁ
        '\u{051B}' => 'q',              // ԛ
        '\u{051D}' => 'w',              // ԝ
        '\u{0261}' => 'g',              // ɡ
        '\u{0578}' => 'n',              // Armenian ո
        // Greek lowercase homoglyphs
        '\u{03B1}' => 'a', // α
        '\u{03B2}' => 'b', // β
        '\u{03B5}' => 'e', // ε
        '\u{03B6}' => 'z', // ζ
        '\u{03B7}' => 'n', // η
        '\u{03B9}' => 'l', // ι
        '\u{03BA}' => 'k', // κ
        '\u{03BC}' => 'u', // μ
        '\u{03BD}' => 'v', // ν
        '\u{03BF}' => 'o', // ο
        '\u{03C1}' => 'p', // ρ
        '\u{03C4}' => 't', // τ
        '\u{03C5}' => 'u', // υ
        '\u{03C7}' => 'x', // χ
        '\u{03C9}' => 'w', // ω
        // Latin & digit lookalikes (1/l/I -> l, 0/O -> o)
        '0' => 'o',
        '1' | 'l' | 'i' | '\u{0131}' | '|' => 'l',
        other => other,
    }
}

/// Compute a canonical confusable skeleton for `name`:
/// NFKC + invisible/control stripping + NFD diacritic stripping +
/// uppercase/lowercase Cyrillic/Greek/Armenian/Latin homoglyph folding +
/// separator collapsing + `"rn"` -> `"m"` folding.
#[must_use]
pub fn confusable_skeleton(name: &str) -> String {
    let mut folded = String::with_capacity(name.len());
    for c in name.nfkc() {
        if c.is_whitespace()
            || matches!(c, '-' | '_' | '.' | '\u{2028}' | '\u{2029}')
            || c.is_control()
            || is_bidi_char(c)
            || is_invisible_spoof_char(c)
        {
            continue;
        }
        if let Some(mapped) = map_confusable_char(c) {
            folded.push(mapped);
            continue;
        }
        for d in c.to_string().nfd() {
            if matches!(d, '\u{0300}'..='\u{036F}') {
                continue;
            }
            for lower in d.to_lowercase() {
                folded.push(map_confusable_lower(lower));
            }
        }
    }
    folded.replace("rn", "m")
}

fn nfkc_case_folded(name: &str) -> String {
    name.nfkc()
        .filter(|&c| {
            !c.is_control()
                && !matches!(c, '\u{2028}' | '\u{2029}')
                && !is_bidi_char(c)
                && !is_invisible_spoof_char(c)
        })
        .collect::<String>()
        .to_lowercase()
}

/// Return `(nfkc_case_folded, confusable_skeleton)` keys for `name` so bulk
/// loaders can check duplicates and confusables in O(N) time.
#[must_use]
pub fn petname_keys(name: &str) -> (String, String) {
    (nfkc_case_folded(name), confusable_skeleton(name))
}

/// Check whether `candidate` is identical to, a case-folded duplicate of, or
/// visually confusable with any name in `existing`.
///
/// Returns the first conflicting existing petname when a match is found.
#[must_use]
pub fn check_petname_confusable<'a>(candidate: &str, existing: &'a [String]) -> Option<&'a str> {
    let (cand_lower, cand_skel) = petname_keys(candidate);
    existing
        .iter()
        .find(|name| {
            let (lower, skel) = petname_keys(name);
            cand_lower == lower || (!cand_skel.is_empty() && skel == cand_skel)
        })
        .map(String::as_str)
}

/// Why a saved-contact wire message could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContactWireError {
    /// Encoded payload exceeded its pre-parse byte limit.
    TooLarge(&'static str),
    /// Malformed CBOR, recursion limit exceeded, or trailing bytes present.
    Cbor,
    /// Top level is not a map, map exceeds key limit, or keys are non-integer,
    /// duplicated, or not in strictly ascending canonical order.
    Shape,
    /// A required integer field is missing.
    Missing(u64),
    /// A field has the wrong CBOR type, wrong length, or an invalid value.
    Field(u64),
    /// Field `0` carries an unexpected message type tag.
    UnknownType(String),
    /// Field `1` carries an unsupported format version.
    UnsupportedVersion(u64),
    /// `expires_at_utc <= sent_at_utc` or exceeds [`MAX_MEET_TTL_SECS`].
    InvalidExpiry,
    /// Contact identity variant is unknown or carries invalid key lengths.
    InvalidIdentity,
    /// A petname inside a [`ContactRecord`] failed [`validate_petname`].
    InvalidPetname(PetnameError),
    /// `room_hint` is empty, overlong, or contains non-printable/control chars.
    InvalidRoomHint,
    /// Optional `relay_url` is empty, overlong, lacks `wss://` (or loopback
    /// `ws://`), carries userinfo/backslashes, has an invalid host or port, or
    /// contains control/non-ASCII characters.
    InvalidRelayUrl,
}

impl core::fmt::Display for ContactWireError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ContactWireError::TooLarge(what) => write!(f, "payload too large: {what}"),
            ContactWireError::Cbor => f.write_str("malformed CBOR"),
            ContactWireError::Shape => {
                f.write_str("message is not a canonical integer-keyed CBOR map")
            }
            ContactWireError::Missing(k) => write!(f, "required field {k} is missing"),
            ContactWireError::Field(k) => write!(f, "field {k} has an invalid value"),
            ContactWireError::UnknownType(t) => write!(f, "unexpected message type {t:?}"),
            ContactWireError::UnsupportedVersion(v) => {
                write!(f, "unsupported contact format version {v}")
            }
            ContactWireError::InvalidExpiry => f.write_str("invalid meet envelope expiry"),
            ContactWireError::InvalidIdentity => f.write_str("invalid contact identity"),
            ContactWireError::InvalidPetname(e) => write!(f, "invalid petname: {e}"),
            ContactWireError::InvalidRoomHint => f.write_str("invalid meet room hint"),
            ContactWireError::InvalidRelayUrl => f.write_str("invalid meet relay URL"),
        }
    }
}

impl std::error::Error for ContactWireError {}

/// Single-use `"meet"` envelope delivered through a contact's daily rotating
/// inbox to initiate a live `Noise_KK` + `ML-KEM-768` transfer session.
///
/// Security invariant: a `MeetEnvelope` **never** carries a file content key
/// (`CK`); it carries only single-use session coordination hints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetEnvelope {
    /// Format version (always [`CONTACT_VERSION`]).
    pub version: u8,
    /// Single-use 256-bit anti-replay nonce bound into the `Noise_KK` prologue.
    pub nonce: [u8; MEET_NONCE_SIZE],
    /// Pinned [`ContactId`] of the sender.
    pub sender_id: ContactId,
    /// UTC Unix timestamp (seconds) when the envelope was created.
    pub sent_at_utc: u64,
    /// UTC Unix timestamp (seconds) after which the envelope must be rejected.
    pub expires_at_utc: u64,
    /// Ephemeral rendezvous/relay room hint (printable ASCII, bounded).
    pub room_hint: String,
    /// Single-use Ed25519 QUIC endpoint key for pinning the live QUIC link.
    pub endpoint_key: [u8; 32],
    /// Optional relay WebSocket URL (`wss://` or loopback `ws://`).
    pub relay_url: Option<String>,
}

/// Encrypted wrapper stored inside a daily rotating inbox slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedMeetEnvelope {
    /// Format version (always [`CONTACT_VERSION`]).
    pub version: u8,
    /// 32-byte daily rotating inbox identifier (`Purpose::Inbox`).
    pub inbox_id: [u8; 32],
    /// UTC day number (`floor(unix_secs / 86400)`) bound in AEAD AAD.
    pub utc_day: u64,
    /// Fresh 16-byte random per-envelope KDF salt.
    pub salt: [u8; ENVELOPE_SALT_SIZE],
    /// ChaCha20-Poly1305 ciphertext authenticating the serialized [`MeetEnvelope`].
    pub ciphertext: Vec<u8>,
}

/// Metadata record for one saved contact (paired with its secret inside the
/// encrypted local store).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactRecord {
    /// Pinned 32-byte identifier derived from [`ContactRecord::identity`].
    pub id: ContactId,
    /// Validated local petname chosen by the user.
    pub petname: String,
    /// Pinned cryptographic identity of the peer.
    pub identity: ContactIdentity,
    /// Per-contact incoming transfer policy.
    pub trust_policy: TrustPolicy,
    /// UTC Unix timestamp when the contact was first saved.
    pub created_at_utc: u64,
    /// UTC Unix timestamp when SAS verification completed (`0` if unverified).
    pub verified_at_utc: u64,
    /// Whether this contact has been locally blocked.
    pub blocked: bool,
}

// ---------------------------------------------------------------------------
// Strict deterministic CBOR helpers

fn int(v: u64) -> Value {
    Value::Integer(v.into())
}

fn bytes(v: &[u8]) -> Value {
    Value::Bytes(v.to_vec())
}

fn text(v: &str) -> Value {
    Value::Text(v.to_owned())
}

fn encode_map(mut fields: Vec<(u64, Value)>) -> Vec<u8> {
    fields.sort_by_key(|(k, _)| *k);
    let map = Value::Map(fields.into_iter().map(|(k, v)| (int(k), v)).collect());
    let mut out = Vec::new();
    let _ = ciborium::into_writer(&map, &mut out);
    out
}

struct Fields(Vec<(u64, Value)>);

fn value_to_canonical_map(value: Value) -> Result<Fields, ContactWireError> {
    let Value::Map(entries) = value else {
        return Err(ContactWireError::Shape);
    };
    if entries.len() > MAX_MAP_KEYS {
        return Err(ContactWireError::Shape);
    }
    let mut fields = Vec::with_capacity(entries.len());
    let mut last_key: Option<u64> = None;
    for (k, v) in entries {
        let Value::Integer(i) = k else {
            return Err(ContactWireError::Shape);
        };
        let key = u64::try_from(i).map_err(|_| ContactWireError::Shape)?;
        if let Some(prev) = last_key
            && key <= prev
        {
            // Reject duplicate or out-of-order (non-canonical) keys.
            return Err(ContactWireError::Shape);
        }
        last_key = Some(key);
        fields.push((key, v));
    }
    Ok(Fields(fields))
}

fn decode_canonical_map(
    input: &[u8],
    max_bytes: usize,
    limit_name: &'static str,
) -> Result<Fields, ContactWireError> {
    if input.len() > max_bytes {
        return Err(ContactWireError::TooLarge(limit_name));
    }
    let mut reader = input;
    let value: Value = ciborium::de::from_reader_with_recursion_limit(&mut reader, RECURSION_LIMIT)
        .map_err(|_| ContactWireError::Cbor)?;
    if !reader.is_empty() {
        return Err(ContactWireError::Cbor);
    }
    value_to_canonical_map(value)
}

impl Fields {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn get(&self, key: u64) -> Option<&Value> {
        self.0.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    fn take(&mut self, key: u64) -> Option<Value> {
        let pos = self.0.iter().position(|(k, _)| *k == key)?;
        Some(self.0.swap_remove(pos).1)
    }

    fn text(&self, key: u64) -> Result<&str, ContactWireError> {
        match self.get(key) {
            None => Err(ContactWireError::Missing(key)),
            Some(Value::Text(s)) => Ok(s),
            Some(_) => Err(ContactWireError::Field(key)),
        }
    }

    fn opt_text(&self, key: u64) -> Result<Option<&str>, ContactWireError> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Text(s)) => Ok(Some(s)),
            Some(_) => Err(ContactWireError::Field(key)),
        }
    }

    fn u64(&self, key: u64) -> Result<u64, ContactWireError> {
        match self.get(key) {
            None => Err(ContactWireError::Missing(key)),
            Some(Value::Integer(i)) => u64::try_from(*i).map_err(|_| ContactWireError::Field(key)),
            Some(_) => Err(ContactWireError::Field(key)),
        }
    }

    fn bool(&self, key: u64) -> Result<bool, ContactWireError> {
        match self.get(key) {
            None => Err(ContactWireError::Missing(key)),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(ContactWireError::Field(key)),
        }
    }

    fn bytes(&self, key: u64) -> Result<&[u8], ContactWireError> {
        match self.get(key) {
            None => Err(ContactWireError::Missing(key)),
            Some(Value::Bytes(b)) => Ok(b),
            Some(_) => Err(ContactWireError::Field(key)),
        }
    }

    fn array<const N: usize>(&self, key: u64) -> Result<[u8; N], ContactWireError> {
        let b = self.bytes(key)?;
        <[u8; N]>::try_from(b).map_err(|_| ContactWireError::Field(key))
    }

    fn expect_type(&self, expected: &str) -> Result<(), ContactWireError> {
        let got = self.text(0)?;
        if got != expected {
            return Err(ContactWireError::UnknownType(got.to_owned()));
        }
        Ok(())
    }

    fn expect_version(&self) -> Result<u8, ContactWireError> {
        let v = self.u64(1)?;
        if v != u64::from(CONTACT_VERSION) {
            return Err(ContactWireError::UnsupportedVersion(v));
        }
        Ok(CONTACT_VERSION)
    }
}

fn validate_room_hint(hint: &str) -> Result<(), ContactWireError> {
    if hint.is_empty()
        || hint.len() > MAX_ROOM_HINT_BYTES
        || !hint.bytes().all(|b| (0x21..=0x7E).contains(&b))
    {
        return Err(ContactWireError::InvalidRoomHint);
    }
    Ok(())
}

fn parse_relay_port(port: &str) -> Result<(), ContactWireError> {
    if port.is_empty()
        || !port.bytes().all(|b| b.is_ascii_digit())
        || port.parse::<u16>().ok().filter(|&p| p != 0).is_none()
    {
        return Err(ContactWireError::InvalidRelayUrl);
    }
    Ok(())
}

fn validate_relay_url(url: &str) -> Result<(), ContactWireError> {
    if url.is_empty()
        || url.len() > MAX_RELAY_URL_BYTES
        || !url.bytes().all(|b| (0x21..=0x7E).contains(&b))
    {
        return Err(ContactWireError::InvalidRelayUrl);
    }
    let (is_plaintext_ws, rest) = if let Some(rest) = url.strip_prefix("wss://") {
        (false, rest)
    } else if let Some(rest) = url.strip_prefix("ws://") {
        (true, rest)
    } else {
        return Err(ContactWireError::InvalidRelayUrl);
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || url.contains('\\') {
        return Err(ContactWireError::InvalidRelayUrl);
    }
    let host = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, tail)) = after_open.split_once(']') else {
            return Err(ContactWireError::InvalidRelayUrl);
        };
        if ipv6.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(ContactWireError::InvalidRelayUrl);
        }
        if !tail.is_empty() {
            let Some(port) = tail.strip_prefix(':') else {
                return Err(ContactWireError::InvalidRelayUrl);
            };
            parse_relay_port(port)?;
        }
        ipv6
    } else {
        let h = match authority.split_once(':') {
            Some((h, port)) => {
                parse_relay_port(port)?;
                h
            }
            None => authority,
        };
        if h.is_empty()
            || h.starts_with('.')
            || h.ends_with('.')
            || h.contains("..")
            || h.split('.').any(|label| {
                label.is_empty()
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(ContactWireError::InvalidRelayUrl);
        }
        h
    };
    if is_plaintext_ws
        && !matches!(
            host.to_ascii_lowercase().as_str(),
            "localhost" | "127.0.0.1" | "::1"
        )
    {
        return Err(ContactWireError::InvalidRelayUrl);
    }
    Ok(())
}

fn encode_identity(identity: &ContactIdentity) -> Value {
    match identity {
        ContactIdentity::Device {
            static_x25519,
            verifying_key,
            ml_kem_ek,
        } => Value::Map(vec![
            (int(1), text("device")),
            (int(2), bytes(static_x25519)),
            (int(3), bytes(verifying_key)),
            (int(4), bytes(ml_kem_ek)),
        ]),
    }
}

fn decode_identity(value: Value) -> Result<ContactIdentity, ContactWireError> {
    let f = value_to_canonical_map(value).map_err(|_| ContactWireError::InvalidIdentity)?;
    let kind = f.text(1).map_err(|_| ContactWireError::InvalidIdentity)?;
    match kind {
        "device" => {
            let static_x25519 = f
                .array::<32>(2)
                .map_err(|_| ContactWireError::InvalidIdentity)?;
            let verifying_key = f
                .array::<32>(3)
                .map_err(|_| ContactWireError::InvalidIdentity)?;
            let ml_kem_ek = f.bytes(4).map_err(|_| ContactWireError::InvalidIdentity)?;
            if ml_kem_ek.len() != KEM_KEY_SIZE || f.len() != 4 {
                return Err(ContactWireError::InvalidIdentity);
            }
            Ok(ContactIdentity::Device {
                static_x25519,
                verifying_key,
                ml_kem_ek: ml_kem_ek.to_vec(),
            })
        }
        _ => Err(ContactWireError::InvalidIdentity),
    }
}

impl MeetEnvelope {
    /// Validate semantic invariants of a [`MeetEnvelope`].
    pub fn validate(&self) -> Result<(), ContactWireError> {
        if self.version != CONTACT_VERSION {
            return Err(ContactWireError::UnsupportedVersion(u64::from(
                self.version,
            )));
        }
        let Some(ttl) = self.expires_at_utc.checked_sub(self.sent_at_utc) else {
            return Err(ContactWireError::InvalidExpiry);
        };
        if ttl == 0 || ttl > MAX_MEET_TTL_SECS {
            return Err(ContactWireError::InvalidExpiry);
        }
        validate_room_hint(&self.room_hint)?;
        if let Some(ref url) = self.relay_url {
            validate_relay_url(url)?;
        }
        Ok(())
    }

    /// Deterministically encode this `"meet"` envelope to CBOR.
    #[must_use]
    pub fn to_cbor(&self) -> Vec<u8> {
        let mut fields = vec![
            (0, text("meet")),
            (1, int(u64::from(self.version))),
            (2, bytes(&self.nonce)),
            (3, bytes(&self.sender_id.0)),
            (4, int(self.sent_at_utc)),
            (5, int(self.expires_at_utc)),
            (6, text(&self.room_hint)),
            (7, bytes(&self.endpoint_key)),
        ];
        if let Some(ref url) = self.relay_url {
            fields.push((8, text(url)));
        }
        encode_map(fields)
    }

    /// Strictly decode and validate a [`MeetEnvelope`] from deterministic CBOR.
    pub fn from_cbor(input: &[u8]) -> Result<Self, ContactWireError> {
        let f = decode_canonical_map(input, MAX_MEET_ENVELOPE_BYTES, "meet envelope")?;
        f.expect_type("meet")?;
        let version = f.expect_version()?;
        let nonce = f.array::<MEET_NONCE_SIZE>(2)?;
        let sender_id = ContactId(f.array::<32>(3)?);
        let sent_at_utc = f.u64(4)?;
        let expires_at_utc = f.u64(5)?;
        let room_hint = f.text(6)?.to_owned();
        let endpoint_key = f.array::<32>(7)?;
        let relay_url = f.opt_text(8)?.map(str::to_owned);
        let expected_keys = if relay_url.is_some() { 9 } else { 8 };
        if f.len() != expected_keys {
            return Err(ContactWireError::Shape);
        }
        let env = Self {
            version,
            nonce,
            sender_id,
            sent_at_utc,
            expires_at_utc,
            room_hint,
            endpoint_key,
            relay_url,
        };
        env.validate()?;
        if env.to_cbor() != input {
            return Err(ContactWireError::Cbor);
        }
        Ok(env)
    }
}

impl EncryptedMeetEnvelope {
    /// Deterministically encode this encrypted `"meet"` envelope wrapper.
    #[must_use]
    pub fn to_cbor(&self) -> Vec<u8> {
        encode_map(vec![
            (0, text("enc_meet")),
            (1, int(u64::from(self.version))),
            (2, bytes(&self.inbox_id)),
            (3, int(self.utc_day)),
            (4, bytes(&self.salt)),
            (5, bytes(&self.ciphertext)),
        ])
    }

    /// Strictly decode an [`EncryptedMeetEnvelope`] enforcing pre-parse limits.
    pub fn from_cbor(input: &[u8]) -> Result<Self, ContactWireError> {
        let f = decode_canonical_map(input, MAX_ENCRYPTED_MEET_BYTES, "encrypted meet envelope")?;
        f.expect_type("enc_meet")?;
        let version = f.expect_version()?;
        let inbox_id = f.array::<32>(2)?;
        let utc_day = f.u64(3)?;
        let salt = f.array::<ENVELOPE_SALT_SIZE>(4)?;
        let ciphertext = f.bytes(5)?;
        if ciphertext.len() < MEET_TAG_SIZE
            || ciphertext.len() > MAX_MEET_ENVELOPE_BYTES.saturating_add(MEET_TAG_SIZE)
        {
            return Err(ContactWireError::Field(5));
        }
        if f.len() != 6 {
            return Err(ContactWireError::Shape);
        }
        let env = Self {
            version,
            inbox_id,
            utc_day,
            salt,
            ciphertext: ciphertext.to_vec(),
        };
        if env.to_cbor() != input {
            return Err(ContactWireError::Cbor);
        }
        Ok(env)
    }
}

impl ContactRecord {
    /// Deterministically encode this contact record to CBOR.
    #[must_use]
    pub fn to_cbor(&self) -> Vec<u8> {
        encode_map(vec![
            (0, text("contact")),
            (1, int(u64::from(CONTACT_VERSION))),
            (2, bytes(&self.id.0)),
            (3, text(&self.petname)),
            (4, encode_identity(&self.identity)),
            (5, text(self.trust_policy.as_str())),
            (6, int(self.created_at_utc)),
            (7, int(self.verified_at_utc)),
            (8, Value::Bool(self.blocked)),
        ])
    }

    /// Strictly decode and validate a [`ContactRecord`] from deterministic CBOR.
    pub fn from_cbor(input: &[u8]) -> Result<Self, ContactWireError> {
        let mut f = decode_canonical_map(input, MAX_CONTACT_RECORD_BYTES, "contact record")?;
        let total_keys = f.len();
        f.expect_type("contact")?;
        let _ = f.expect_version()?;
        let id = ContactId(f.array::<32>(2)?);
        let raw_petname = f.text(3)?;
        let petname = validate_petname(raw_petname).map_err(ContactWireError::InvalidPetname)?;
        let identity_val = f.take(4).ok_or(ContactWireError::Missing(4))?;
        let identity = decode_identity(identity_val)?;
        let trust_policy = TrustPolicy::parse(f.text(5)?, 5)?;
        let created_at_utc = f.u64(6)?;
        let verified_at_utc = f.u64(7)?;
        let blocked = f.bool(8)?;
        if total_keys != 9 {
            return Err(ContactWireError::Shape);
        }
        let rec = Self {
            id,
            petname,
            identity,
            trust_policy,
            created_at_utc,
            verified_at_utc,
            blocked,
        };
        if rec.to_cbor() != input {
            return Err(ContactWireError::Cbor);
        }
        Ok(rec)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn sample_identity() -> ContactIdentity {
        ContactIdentity::Device {
            static_x25519: [0x11; 32],
            verifying_key: [0x22; 32],
            ml_kem_ek: vec![0x33; KEM_KEY_SIZE],
        }
    }

    fn sample_meet() -> MeetEnvelope {
        MeetEnvelope {
            version: CONTACT_VERSION,
            nonce: [0x44; MEET_NONCE_SIZE],
            sender_id: ContactId([0x55; 32]),
            sent_at_utc: 1_760_000_000,
            expires_at_utc: 1_760_003_600,
            room_hint: "room-abc123".into(),
            endpoint_key: [0x66; 32],
            relay_url: Some("wss://relay.example/v0/relay".into()),
        }
    }

    fn sample_enc_meet() -> EncryptedMeetEnvelope {
        EncryptedMeetEnvelope {
            version: CONTACT_VERSION,
            inbox_id: [0x77; 32],
            utc_day: 20_500,
            salt: [0x88; ENVELOPE_SALT_SIZE],
            ciphertext: vec![0x99; 64],
        }
    }

    fn sample_record() -> ContactRecord {
        ContactRecord {
            id: ContactId([0xAA; 32]),
            petname: "Mum".into(),
            identity: sample_identity(),
            trust_policy: TrustPolicy::Ask,
            created_at_utc: 1_760_000_000,
            verified_at_utc: 1_760_000_010,
            blocked: false,
        }
    }

    #[test]
    fn contact_id_hex_round_trip_and_errors() {
        let id = ContactId([0xAB; 32]);
        let hex = id.to_hex();
        assert_eq!(hex.len(), 64);
        assert_eq!(id.to_string(), hex);
        assert_eq!(id.short_hex(), "abababab");
        assert_eq!(format!("{id:?}"), "ContactId(abababab)");
        assert_eq!(ContactId::from_hex(&hex), Some(id));
        assert_eq!(ContactId::from_hex(&hex.to_uppercase()), Some(id));
        assert_eq!(ContactId::from_hex("abcd"), None);
        assert_eq!(ContactId::from_hex(&"z".repeat(64)), None);
    }

    #[test]
    fn contact_identity_accessors_and_pinned_certificate() {
        let id = sample_identity();
        assert_eq!(id.static_x25519(), &[0x11; 32]);
        assert_eq!(id.verifying_key(), &[0x22; 32]);
        assert_eq!(id.ml_kem_ek().len(), KEM_KEY_SIZE);
        let cert = id.to_pinned_certificate(1234);
        assert_eq!(cert.version, 0);
        assert_eq!(cert.static_key, [0x11; 32]);
        assert_eq!(cert.signing_key, [0x22; 32]);
        assert_eq!(cert.kem_key.len(), KEM_KEY_SIZE);
        assert_eq!(cert.created, 1234);
    }

    #[test]
    fn meet_envelope_round_trip_with_and_without_relay() {
        let env = sample_meet();
        let raw = env.to_cbor();
        assert_eq!(MeetEnvelope::from_cbor(&raw), Ok(env.clone()));

        let mut no_relay = env;
        no_relay.relay_url = None;
        let raw2 = no_relay.to_cbor();
        assert_eq!(MeetEnvelope::from_cbor(&raw2), Ok(no_relay));
    }

    #[test]
    fn encrypted_meet_envelope_round_trip() {
        let env = sample_enc_meet();
        let raw = env.to_cbor();
        assert_eq!(EncryptedMeetEnvelope::from_cbor(&raw), Ok(env));
    }

    #[test]
    fn contact_record_round_trip_both_policies() {
        let rec = sample_record();
        assert_eq!(ContactRecord::from_cbor(&rec.to_cbor()), Ok(rec.clone()));

        let mut auto = rec;
        auto.trust_policy = TrustPolicy::AutoAccept;
        auto.blocked = true;
        assert_eq!(ContactRecord::from_cbor(&auto.to_cbor()), Ok(auto));
    }

    #[test]
    fn every_contact_wire_error_variant_is_tested() {
        // 1. TooLarge
        let oversized = vec![0u8; MAX_MEET_ENVELOPE_BYTES + 1];
        assert_eq!(
            MeetEnvelope::from_cbor(&oversized),
            Err(ContactWireError::TooLarge("meet envelope"))
        );
        let oversized_enc = vec![0u8; MAX_ENCRYPTED_MEET_BYTES + 1];
        assert_eq!(
            EncryptedMeetEnvelope::from_cbor(&oversized_enc),
            Err(ContactWireError::TooLarge("encrypted meet envelope"))
        );
        let oversized_rec = vec![0u8; MAX_CONTACT_RECORD_BYTES + 1];
        assert_eq!(
            ContactRecord::from_cbor(&oversized_rec),
            Err(ContactWireError::TooLarge("contact record"))
        );

        // 2. Cbor (truncated + trailing bytes)
        assert_eq!(
            MeetEnvelope::from_cbor(&[0xff]),
            Err(ContactWireError::Cbor)
        );
        let mut with_trailing = sample_meet().to_cbor();
        with_trailing.push(0x00);
        assert_eq!(
            MeetEnvelope::from_cbor(&with_trailing),
            Err(ContactWireError::Cbor)
        );

        // 3. Shape (non-map, duplicate key, out-of-order key, non-integer key, too many keys)
        let mut non_map = Vec::new();
        ciborium::into_writer(&Value::Integer(5.into()), &mut non_map).unwrap();
        assert_eq!(
            MeetEnvelope::from_cbor(&non_map),
            Err(ContactWireError::Shape)
        );

        let mut dup_key = Vec::new();
        ciborium::into_writer(
            &Value::Map(vec![(int(0), text("meet")), (int(0), text("meet"))]),
            &mut dup_key,
        )
        .unwrap();
        assert_eq!(
            MeetEnvelope::from_cbor(&dup_key),
            Err(ContactWireError::Shape)
        );

        let mut out_of_order = Vec::new();
        ciborium::into_writer(
            &Value::Map(vec![(int(1), int(0)), (int(0), text("meet"))]),
            &mut out_of_order,
        )
        .unwrap();
        assert_eq!(
            MeetEnvelope::from_cbor(&out_of_order),
            Err(ContactWireError::Shape)
        );

        let mut non_int_key = Vec::new();
        ciborium::into_writer(&Value::Map(vec![(text("k"), text("v"))]), &mut non_int_key).unwrap();
        assert_eq!(
            MeetEnvelope::from_cbor(&non_int_key),
            Err(ContactWireError::Shape)
        );

        let mut too_many = Vec::new();
        let entries: Vec<(Value, Value)> = (0..=MAX_MAP_KEYS)
            .map(|k| (int(k as u64), int(0)))
            .collect();
        ciborium::into_writer(&Value::Map(entries), &mut too_many).unwrap();
        assert_eq!(
            MeetEnvelope::from_cbor(&too_many),
            Err(ContactWireError::Shape)
        );

        // 4. Missing
        let only_type = encode_map(vec![(0, text("meet"))]);
        assert_eq!(
            MeetEnvelope::from_cbor(&only_type),
            Err(ContactWireError::Missing(1))
        );
        let rec_no_ident = encode_map(vec![
            (0, text("contact")),
            (1, int(0)),
            (2, bytes(&[1; 32])),
            (3, text("Alice")),
        ]);
        assert_eq!(
            ContactRecord::from_cbor(&rec_no_ident),
            Err(ContactWireError::Missing(4))
        );

        // 5. Field (wrong length / wrong type / short ciphertext / bad policy)
        let bad_nonce = encode_map(vec![(0, text("meet")), (1, int(0)), (2, bytes(&[1; 5]))]);
        assert_eq!(
            MeetEnvelope::from_cbor(&bad_nonce),
            Err(ContactWireError::Field(2))
        );
        let short_ct = EncryptedMeetEnvelope {
            ciphertext: vec![0u8; MEET_TAG_SIZE - 1],
            ..sample_enc_meet()
        };
        assert_eq!(
            EncryptedMeetEnvelope::from_cbor(&short_ct.to_cbor()),
            Err(ContactWireError::Field(5))
        );
        let bad_policy = encode_map(vec![
            (0, text("contact")),
            (1, int(0)),
            (2, bytes(&[1; 32])),
            (3, text("Alice")),
            (4, encode_identity(&sample_identity())),
            (5, text("always")),
            (6, int(1)),
            (7, int(1)),
            (8, Value::Bool(false)),
        ]);
        assert_eq!(
            ContactRecord::from_cbor(&bad_policy),
            Err(ContactWireError::Field(5))
        );

        // 6. UnknownType
        let wrong_type = encode_map(vec![(0, text("offer")), (1, int(0))]);
        assert_eq!(
            MeetEnvelope::from_cbor(&wrong_type),
            Err(ContactWireError::UnknownType("offer".into()))
        );

        // 7. UnsupportedVersion
        let mut bad_ver = sample_meet();
        bad_ver.version = 2;
        assert_eq!(
            MeetEnvelope::from_cbor(&bad_ver.to_cbor()),
            Err(ContactWireError::UnsupportedVersion(2))
        );
        assert_eq!(
            bad_ver.validate(),
            Err(ContactWireError::UnsupportedVersion(2))
        );

        // 8. InvalidExpiry (zero, reversed, > 48h)
        let mut rev_exp = sample_meet();
        rev_exp.expires_at_utc = rev_exp.sent_at_utc;
        assert_eq!(
            MeetEnvelope::from_cbor(&rev_exp.to_cbor()),
            Err(ContactWireError::InvalidExpiry)
        );
        rev_exp.expires_at_utc = rev_exp.sent_at_utc - 10;
        assert_eq!(
            MeetEnvelope::from_cbor(&rev_exp.to_cbor()),
            Err(ContactWireError::InvalidExpiry)
        );
        rev_exp.expires_at_utc = rev_exp.sent_at_utc + MAX_MEET_TTL_SECS + 1;
        assert_eq!(
            MeetEnvelope::from_cbor(&rev_exp.to_cbor()),
            Err(ContactWireError::InvalidExpiry)
        );

        // 9. InvalidIdentity (unknown kind, bad KEM size)
        let bad_ident_kind = encode_map(vec![
            (0, text("contact")),
            (1, int(0)),
            (2, bytes(&[1; 32])),
            (3, text("Alice")),
            (4, Value::Map(vec![(int(1), text("future_ring"))])),
            (5, text("ask")),
            (6, int(1)),
            (7, int(1)),
            (8, Value::Bool(false)),
        ]);
        assert_eq!(
            ContactRecord::from_cbor(&bad_ident_kind),
            Err(ContactWireError::InvalidIdentity)
        );
        let mut bad_kem = sample_record();
        bad_kem.identity = ContactIdentity::Device {
            static_x25519: [1; 32],
            verifying_key: [2; 32],
            ml_kem_ek: vec![3; 10],
        };
        assert_eq!(
            ContactRecord::from_cbor(&bad_kem.to_cbor()),
            Err(ContactWireError::InvalidIdentity)
        );

        // 10. InvalidPetname
        let mut bad_name = sample_record();
        bad_name.petname = "Alice\u{202E}Bob".into();
        assert_eq!(
            ContactRecord::from_cbor(&bad_name.to_cbor()),
            Err(ContactWireError::InvalidPetname(PetnameError::BidiControl))
        );

        // 11. InvalidRoomHint
        let mut bad_room = sample_meet();
        bad_room.room_hint = "has space".into();
        assert_eq!(
            MeetEnvelope::from_cbor(&bad_room.to_cbor()),
            Err(ContactWireError::InvalidRoomHint)
        );
        bad_room.room_hint = String::new();
        assert_eq!(
            MeetEnvelope::from_cbor(&bad_room.to_cbor()),
            Err(ContactWireError::InvalidRoomHint)
        );

        // 12. InvalidRelayUrl
        let mut bad_url = sample_meet();
        bad_url.relay_url = Some("https://not-ws.example".into());
        assert_eq!(
            MeetEnvelope::from_cbor(&bad_url.to_cbor()),
            Err(ContactWireError::InvalidRelayUrl)
        );
        bad_url.relay_url = Some("wss://evil\u{202E}.example".into());
        assert_eq!(
            MeetEnvelope::from_cbor(&bad_url.to_cbor()),
            Err(ContactWireError::InvalidRelayUrl)
        );

        // Exercise Display formatting for every error variant.
        let all_wire_errors = [
            ContactWireError::TooLarge("x"),
            ContactWireError::Cbor,
            ContactWireError::Shape,
            ContactWireError::Missing(1),
            ContactWireError::Field(2),
            ContactWireError::UnknownType("bad".into()),
            ContactWireError::UnsupportedVersion(9),
            ContactWireError::InvalidExpiry,
            ContactWireError::InvalidIdentity,
            ContactWireError::InvalidPetname(PetnameError::Empty),
            ContactWireError::InvalidRoomHint,
            ContactWireError::InvalidRelayUrl,
        ];
        for err in all_wire_errors {
            assert!(!err.to_string().is_empty());
        }
    }

    #[test]
    fn petname_validation_rejects_every_forbidden_class() {
        assert_eq!(validate_petname("Mum"), Ok("Mum".into()));
        // NFD e + combining acute normalizes to NFC é.
        assert_eq!(
            validate_petname("Ren\u{0065}\u{0301}"),
            Ok("Ren\u{00E9}".into())
        );
        assert_eq!(validate_petname(""), Err(PetnameError::Empty));
        assert_eq!(validate_petname("   "), Err(PetnameError::Empty));
        assert_eq!(
            validate_petname(" Alice"),
            Err(PetnameError::LeadingOrTrailingWhitespace)
        );
        assert_eq!(
            validate_petname("Alice "),
            Err(PetnameError::LeadingOrTrailingWhitespace)
        );
        assert_eq!(
            validate_petname(&"a".repeat(MAX_PETNAME_CHARS + 1)),
            Err(PetnameError::TooLong)
        );
        // 40 four-byte emoji = 40 chars <= 64, 160 bytes > 128.
        assert_eq!(
            validate_petname(&"\u{1F600}".repeat(40)),
            Err(PetnameError::TooLong)
        );
        for ctrl in ["a\0b", "a\nb", "a\rb", "a\tb", "a\x1b[31mb", "a\u{007F}b"] {
            assert_eq!(
                validate_petname(ctrl),
                Err(PetnameError::ControlChar),
                "{ctrl:?}"
            );
        }
        for bidi in [
            "a\u{202A}b",
            "a\u{202E}b",
            "a\u{2066}b",
            "a\u{2069}b",
            "a\u{200E}b",
            "a\u{200F}b",
            "a\u{061C}b",
        ] {
            assert_eq!(
                validate_petname(bidi),
                Err(PetnameError::BidiControl),
                "{bidi:?}"
            );
        }
        for inv in [
            "a\u{200B}b",
            "a\u{200C}b",
            "a\u{200D}b",
            "a\u{FEFF}b",
            "a\u{2060}b",
        ] {
            assert_eq!(
                validate_petname(inv),
                Err(PetnameError::InvisibleFormat),
                "{inv:?}"
            );
        }
        for err in [
            PetnameError::Empty,
            PetnameError::TooLong,
            PetnameError::LeadingOrTrailingWhitespace,
            PetnameError::ControlChar,
            PetnameError::BidiControl,
            PetnameError::InvisibleFormat,
        ] {
            assert!(!err.to_string().is_empty());
        }
    }

    #[test]
    fn petname_confusable_catches_case_cyrillic_greek_and_digits() {
        let existing = vec![
            "Alice".to_owned(),
            "Mum".to_owned(),
            "Bob".to_owned(),
            "Hello".to_owned(),
        ];
        // Case-folded duplicate
        assert_eq!(check_petname_confusable("alice", &existing), Some("Alice"));
        assert_eq!(check_petname_confusable("ALICE", &existing), Some("Alice"));
        // Cyrillic homoglyphs (А = U+0410, а = U+0430, е = U+0435, о = U+043E)
        assert_eq!(
            check_petname_confusable("\u{0410}lice", &existing),
            Some("Alice")
        );
        assert_eq!(
            check_petname_confusable("B\u{043E}b", &existing),
            Some("Bob")
        );
        // Greek uppercase homoglyphs (Μ = U+039C, Η = U+0397, Ο = U+039F)
        assert_eq!(
            check_petname_confusable("\u{039C}um", &existing),
            Some("Mum")
        );
        assert_eq!(
            check_petname_confusable("\u{0397}ell\u{03BF}", &existing),
            Some("Hello")
        );
        // Digit/letter and rn->m lookalikes
        assert_eq!(check_petname_confusable("A1ice", &existing), Some("Alice"));
        assert_eq!(check_petname_confusable("B0b", &existing), Some("Bob"));
        assert_eq!(check_petname_confusable("rnum", &existing), Some("Mum"));
        // Diacritics & separators
        assert_eq!(
            check_petname_confusable("A\u{0301}l-i_c.e", &existing),
            Some("Alice")
        );
        // Distinct name passes
        assert_eq!(check_petname_confusable("Charlie", &existing), None);
        assert_eq!(check_petname_confusable("---", &existing), None);
    }

    #[test]
    fn canonical_cbor_rejects_indefinite_overlong_unknown_keys_and_nfd_wire() {
        // 1. Indefinite-length map (0xBF ... 0xFF) rejected on MeetEnvelope and EncryptedMeetEnvelope.
        let enc_canon = sample_enc_meet().to_cbor();
        assert_eq!(enc_canon[0], 0xA6);
        let mut enc_indef_map = Vec::with_capacity(enc_canon.len() + 1);
        enc_indef_map.push(0xBF);
        enc_indef_map.extend_from_slice(&enc_canon[1..]);
        enc_indef_map.push(0xFF);
        assert_eq!(
            EncryptedMeetEnvelope::from_cbor(&enc_indef_map),
            Err(ContactWireError::Cbor)
        );

        let meet_canon = sample_meet().to_cbor();
        assert_eq!(meet_canon[0], 0xA9);
        let mut meet_indef_map = Vec::with_capacity(meet_canon.len() + 1);
        meet_indef_map.push(0xBF);
        meet_indef_map.extend_from_slice(&meet_canon[1..]);
        meet_indef_map.push(0xFF);
        assert_eq!(
            MeetEnvelope::from_cbor(&meet_indef_map),
            Err(ContactWireError::Cbor)
        );

        // 2. Indefinite-length chunked text string (0x7F "enc_" "meet" 0xFF) rejected.
        // Replace key 0's definite text `0x68 "enc_meet"` (9 bytes at index 2..11).
        assert_eq!(&enc_canon[1..11], b"\x00\x68enc_meet");
        let mut enc_indef_text = Vec::new();
        enc_indef_text.push(0xA6);
        enc_indef_text.push(0x00);
        enc_indef_text.extend_from_slice(b"\x7f\x64enc_\x64meet\xff");
        enc_indef_text.extend_from_slice(&enc_canon[11..]);
        assert_eq!(
            EncryptedMeetEnvelope::from_cbor(&enc_indef_text),
            Err(ContactWireError::Cbor)
        );

        // 3. Overlong map header (0xB8 0x06), overlong int key (0x18 0x00), overlong text len (0x78 0x08).
        let mut enc_overlong_map = vec![0xB8, 0x06];
        enc_overlong_map.extend_from_slice(&enc_canon[1..]);
        assert_eq!(
            EncryptedMeetEnvelope::from_cbor(&enc_overlong_map),
            Err(ContactWireError::Cbor)
        );

        let mut enc_overlong_key = vec![0xA6, 0x18, 0x00];
        enc_overlong_key.extend_from_slice(&enc_canon[2..]);
        assert_eq!(
            EncryptedMeetEnvelope::from_cbor(&enc_overlong_key),
            Err(ContactWireError::Cbor)
        );

        let mut enc_overlong_text = vec![0xA6, 0x00, 0x78, 0x08];
        enc_overlong_text.extend_from_slice(b"enc_meet");
        enc_overlong_text.extend_from_slice(&enc_canon[11..]);
        assert_eq!(
            EncryptedMeetEnvelope::from_cbor(&enc_overlong_text),
            Err(ContactWireError::Cbor)
        );

        // 4. Unknown extra keys (99 on top-level structs, 5 on ContactIdentity) rejected.
        let extra_meet = encode_map(vec![
            (0, text("meet")),
            (1, int(0)),
            (2, bytes(&[0x44; MEET_NONCE_SIZE])),
            (3, bytes(&[0x55; 32])),
            (4, int(1_760_000_000)),
            (5, int(1_760_003_600)),
            (6, text("room-abc123")),
            (7, bytes(&[0x66; 32])),
            (99, int(1)),
        ]);
        assert_eq!(
            MeetEnvelope::from_cbor(&extra_meet),
            Err(ContactWireError::Shape)
        );

        let extra_enc = encode_map(vec![
            (0, text("enc_meet")),
            (1, int(0)),
            (2, bytes(&[0x77; 32])),
            (3, int(20_500)),
            (4, bytes(&[0x88; ENVELOPE_SALT_SIZE])),
            (5, bytes(&[0x99; 64])),
            (99, text("junk")),
        ]);
        assert_eq!(
            EncryptedMeetEnvelope::from_cbor(&extra_enc),
            Err(ContactWireError::Shape)
        );

        let extra_rec = encode_map(vec![
            (0, text("contact")),
            (1, int(0)),
            (2, bytes(&[0xAA; 32])),
            (3, text("Mum")),
            (4, encode_identity(&sample_identity())),
            (5, text("ask")),
            (6, int(1)),
            (7, int(1)),
            (8, Value::Bool(false)),
            (99, int(7)),
        ]);
        assert_eq!(
            ContactRecord::from_cbor(&extra_rec),
            Err(ContactWireError::Shape)
        );

        let extra_ident = encode_map(vec![
            (0, text("contact")),
            (1, int(0)),
            (2, bytes(&[0xAA; 32])),
            (3, text("Mum")),
            (
                4,
                Value::Map(vec![
                    (int(1), text("device")),
                    (int(2), bytes(&[0x11; 32])),
                    (int(3), bytes(&[0x22; 32])),
                    (int(4), bytes(&[0x33; KEM_KEY_SIZE])),
                    (int(5), int(42)),
                ]),
            ),
            (5, text("ask")),
            (6, int(1)),
            (7, int(1)),
            (8, Value::Bool(false)),
        ]);
        assert_eq!(
            ContactRecord::from_cbor(&extra_ident),
            Err(ContactWireError::InvalidIdentity)
        );

        // 5. Non-NFC petname on wire ContactRecord is rejected as non-canonical CBOR,
        // while validate_petname still normalizes user input to NFC.
        let mut nfd_rec = sample_record();
        nfd_rec.petname = "Ren\u{0065}\u{0301}".into();
        assert_eq!(
            ContactRecord::from_cbor(&nfd_rec.to_cbor()),
            Err(ContactWireError::Cbor)
        );
    }

    #[test]
    fn hardened_relay_url_rejects_empty_hosts_and_invisible_unicode() {
        for bad in [
            "wss://",
            "ws://",
            "wss:///path",
            "ws://?q=1",
            "wss://#frag",
            "wss://:443",
            "wss://:443/v0/relay",
            "wss://[]/v0/relay",
            "wss://[::1/v0/relay",
            "wss://[not-an-ipv6!]/v0",
            "wss://[::1]junk/v0",
            "wss://[::1]:0/v0",
            "wss://[::1]:99999/v0",
            "wss://relay.example:abc/v0/relay",
            "wss://relay.example:+443/v0",
            "wss://relay.example:443:8443/v0",
            "wss://relay.example:99999/v0",
            "wss://relay.example:0/v0",
            "ws://localhost@evil.example/v0",
            "wss://user:pass@relay.example/v0",
            "wss://trusted.example\\@evil.example/v0",
            "wss://trusted.example\\evil.example/v0",
            "ws://evil.example/v0",
            "wss://-bad.example/v0",
            "wss://bad-.example/v0",
            "wss://a..b.example/v0",
            "wss://evil\u{2063}.example/relay",
            "wss://evil\u{FE00}.example/relay",
        ] {
            let mut m = sample_meet();
            m.relay_url = Some(bad.into());
            assert_eq!(
                m.validate(),
                Err(ContactWireError::InvalidRelayUrl),
                "{bad:?}"
            );
        }
        for good in [
            "wss://relay.example/v0/relay",
            "wss://relay.example:8443/v0",
            "wss://[::1]:8443/v0",
            "wss://[::1]/v0/relay",
            "ws://127.0.0.1:8080",
            "ws://127.0.0.1:8080/v0/relay",
            "ws://localhost:8080/v0",
            "ws://[::1]:8080/v0",
            "ws://[::1]:8080/v0/relay",
        ] {
            let mut m = sample_meet();
            m.relay_url = Some(good.into());
            assert_eq!(m.validate(), Ok(()), "{good:?}");
        }
    }

    #[test]
    fn petname_hardening_invisible_separators_nonchars_duplicates_and_homoglyphs() {
        // Line and paragraph separators (Zl/Zp)
        for sep in ["Ali\u{2028}ce", "Ali\u{2029}ce"] {
            assert_eq!(
                validate_petname(sep),
                Err(PetnameError::ControlChar),
                "{sep:?}"
            );
        }
        // Invisible format/joiner/variation-selector/tag/noncharacter/blank/non-ASCII space
        // including all Unicode Default_Ignorable_Code_Point ranges.
        for inv in [
            "Alice\u{17B4}",
            "Alice\u{17B5}",
            "Alice\u{180B}",
            "Alice\u{180C}",
            "Alice\u{180D}",
            "Alice\u{180E}",
            "Alice\u{180F}",
            "Alice\u{2061}",
            "Alice\u{2062}",
            "Alice\u{2063}",
            "Alice\u{2064}",
            "Alice\u{2065}",
            "Ali\u{034F}ce",
            "Alice\u{FE00}",
            "Alice\u{FE0F}",
            "Alice\u{FFF0}",
            "Alice\u{FFF8}",
            "Alice\u{E0020}",
            "Alice\u{E0080}",
            "Alice\u{E0100}",
            "Alice\u{E01F0}",
            "Bob\u{FDD0}",
            "Bob\u{FFFE}",
            "Bob\u{2800}",
            "Bob\u{3164}",
            "Bob\u{115F}",
            "Bob\u{FFA0}",
            "Bob\u{FFF9}",
            "Bob\u{00A0}Smith",
        ] {
            assert_eq!(
                validate_petname(inv),
                Err(PetnameError::InvisibleFormat),
                "{inv:?}"
            );
        }

        // Empty-skeleton exact and NFKC-equivalent duplicate rejection
        assert_eq!(
            check_petname_confusable("...", &["...".into()]),
            Some("...")
        );
        assert_eq!(
            check_petname_confusable("---", &["---".into()]),
            Some("---")
        );
        assert_eq!(
            check_petname_confusable("___", &["___".into()]),
            Some("___")
        );
        assert_eq!(
            check_petname_confusable("\u{2026}", &["...".into()]),
            Some("...")
        );
        assert_eq!(
            check_petname_confusable("\u{FF0D}\u{FF0D}\u{FF0D}", &["---".into()]),
            Some("---")
        );
        // Distinct separator-only names do not false-positive against each other.
        assert_eq!(check_petname_confusable("...", &["---".into()]), None);
        assert_eq!(check_petname_confusable("\u{2026}", &["---".into()]), None);

        // Defense-in-depth stripping inside confusable_skeleton even if called directly.
        for inv_alice in [
            "Alice\u{17B4}",
            "Alice\u{17B5}",
            "Alice\u{180B}",
            "Alice\u{180C}",
            "Alice\u{180D}",
            "Alice\u{180F}",
        ] {
            assert_eq!(
                check_petname_confusable(inv_alice, &["Alice".into()]),
                Some("Alice"),
                "{inv_alice:?}"
            );
        }
        assert_eq!(
            check_petname_confusable("Bob\u{2061}", &["Bob".into()]),
            Some("Bob")
        );

        // Newly added Cyrillic and Armenian homoglyphs
        let names = vec![
            "Charlie".to_owned(),
            "Will".to_owned(),
            "Yes".to_owned(),
            "Bob".to_owned(),
            "Quick".to_owned(),
            "Victor".to_owned(),
        ];
        assert_eq!(
            check_petname_confusable("C\u{04BB}arlie", &names),
            Some("Charlie")
        );
        assert_eq!(
            check_petname_confusable("\u{051D}ill", &names),
            Some("Will")
        );
        assert_eq!(check_petname_confusable("\u{04AF}es", &names), Some("Yes"));
        assert_eq!(check_petname_confusable("B\u{0585}b", &names), Some("Bob"));
        assert_eq!(
            check_petname_confusable("\u{051B}uick", &names),
            Some("Quick")
        );
        assert_eq!(
            check_petname_confusable("\u{0475}ictor", &names),
            Some("Victor")
        );
    }

    #[test]
    fn pad_and_unpad_meet_plaintext_round_trip_and_rejects_malformed() {
        let cbor = sample_meet().to_cbor();
        let padded = pad_meet_plaintext(&cbor).unwrap();
        assert_eq!(padded.len(), PADDED_MEET_PLAINTEXT_BYTES);
        assert_eq!(unpad_meet_plaintext(&padded), Ok(cbor.as_slice()));

        // Maximum allowed payload length (PADDED_MEET_PLAINTEXT_BYTES - 2 = 1022).
        let max_body = vec![0xAB; PADDED_MEET_PLAINTEXT_BYTES - 2];
        let max_padded = pad_meet_plaintext(&max_body).unwrap();
        assert_eq!(max_padded.len(), PADDED_MEET_PLAINTEXT_BYTES);
        assert_eq!(unpad_meet_plaintext(&max_padded), Ok(max_body.as_slice()));

        // Empty input rejected.
        assert_eq!(pad_meet_plaintext(&[]), Err(ContactWireError::Shape));

        // Oversized input (> 1022 B) rejected.
        let too_big = vec![0xCD; PADDED_MEET_PLAINTEXT_BYTES - 1];
        assert_eq!(
            pad_meet_plaintext(&too_big),
            Err(ContactWireError::TooLarge("meet envelope"))
        );

        // Wrong padded length rejected.
        assert_eq!(
            unpad_meet_plaintext(&padded[..PADDED_MEET_PLAINTEXT_BYTES - 1]),
            Err(ContactWireError::Shape)
        );
        let mut too_long_padded = padded.clone();
        too_long_padded.push(0);
        assert_eq!(
            unpad_meet_plaintext(&too_long_padded),
            Err(ContactWireError::Shape)
        );

        // Zero length prefix rejected.
        let zero_len = vec![0u8; PADDED_MEET_PLAINTEXT_BYTES];
        assert_eq!(
            unpad_meet_plaintext(&zero_len),
            Err(ContactWireError::Shape)
        );

        // Length prefix exceeding max body (> 1022) rejected.
        let mut overflow_len = vec![0u8; PADDED_MEET_PLAINTEXT_BYTES];
        let bad_len = u16::try_from(PADDED_MEET_PLAINTEXT_BYTES - 1)
            .unwrap()
            .to_be_bytes();
        overflow_len[..2].copy_from_slice(&bad_len);
        assert_eq!(
            unpad_meet_plaintext(&overflow_len),
            Err(ContactWireError::Shape)
        );

        // Non-zero trailing padding byte rejected.
        let mut dirty_pad = padded;
        dirty_pad[PADDED_MEET_PLAINTEXT_BYTES - 1] = 1;
        assert_eq!(
            unpad_meet_plaintext(&dirty_pad),
            Err(ContactWireError::Shape)
        );
    }
}
