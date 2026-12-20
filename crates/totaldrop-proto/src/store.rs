// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Offline link format, store server CBOR messages, and canonical HTTP routes
//! (spec section 9).
//!
//! This module contains no cryptography so that both clients and the AGPL
//! store server can share one exact wire and URL specification without pulling
//! cryptographic dependencies into `totaldrop-proto` or `fuzz/`. PoW and
//! delete-token byte layouts and digest verification live strictly in
//! `totaldrop-crypto::link`.

use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::cbor::{Decoder, Encoder, MapIndex, RECURSION_LIMIT};
use crate::limits;
use crate::wire::{Entry, WireError};

/// Size of a store container identifier, in bytes.
pub const CONTAINER_ID_BYTES: usize = 16;

/// Size of an offline link secret key, in bytes.
pub const LINK_KEY_BYTES: usize = 32;

/// Size of a store upload or delete token, in bytes.
pub const TOKEN_BYTES: usize = 32;

/// Size of a stateless proof-of-work challenge nonce, in bytes.
pub const NONCE_BYTES: usize = 32;

/// Size of a stateless proof-of-work challenge MAC, in bytes.
pub const MAC_BYTES: usize = 32;

/// Canonical unpadded base64url length of a 16-byte container ID.
pub const CONTAINER_ID_B64_LEN: usize = 22;

/// Canonical unpadded base64url length of a 32-byte key or token.
pub const TOKEN_B64_LEN: usize = 43;

/// Minimum container lifetime, in seconds (1 hour).
pub const MIN_TTL_SECS: u64 = 3_600;

/// Maximum container lifetime, in seconds (7 days).
pub const MAX_TTL_SECS: u64 = 604_800;

/// Default container lifetime, in seconds (7 days).
pub const DEFAULT_TTL_SECS: u64 = MAX_TTL_SECS;

/// Maximum declared container size accepted by the protocol, in bytes (1 GiB).
pub const MAX_CONTAINER_BYTES: u64 = 1 << 30;

/// Maximum proof-of-work difficulty, in leading zero bits (must match
/// `totaldrop_crypto::link::MAX_POW_DIFFICULTY`).
pub const MAX_POW_DIFFICULTY: u8 = 32;

/// Maximum length of an optional abuse report note, in bytes of UTF-8.
pub const MAX_ABUSE_NOTE_BYTES: usize = 512;

/// Maximum length of an error reason string returned by a store server.
pub const MAX_STORE_ERROR_BYTES: usize = 512;

/// Maximum encoded size of a store control CBOR message, in bytes (16 KiB).
pub const MAX_STORE_CONTROL_BYTES: usize = 16 * 1024;

/// Size of the per-seal random salt prefix on an encrypted manifest, in bytes
/// (must match `totaldrop_crypto::link::MANIFEST_SALT_SIZE`).
pub const ENCRYPTED_MANIFEST_SALT_BYTES: usize = 24;

/// Minimum size of an AEAD-encrypted manifest blob (24-byte salt + 16-byte tag).
pub const MIN_ENCRYPTED_MANIFEST_BYTES: usize = ENCRYPTED_MANIFEST_SALT_BYTES + 16;

/// Maximum size of an AEAD-encrypted manifest blob (16 MiB + 24-byte salt + 16-byte tag).
pub const MAX_ENCRYPTED_MANIFEST_BYTES: usize =
    limits::MAX_MANIFEST_BYTES + MIN_ENCRYPTED_MANIFEST_BYTES;

/// Minimum size of an AEAD-encrypted file chunk blob (16-byte tag).
pub const MIN_ENCRYPTED_BLOB_BYTES: usize = 16;

/// Maximum size of an AEAD-encrypted file chunk blob (1 MiB + 16-byte tag).
pub const MAX_ENCRYPTED_CHUNK_BYTES: usize = 1_048_576 + 16;

/// Web link prefix carrying `<container_id>.<link_key>` strictly in `#`.
pub const HTTPS_LINK_PREFIX: &str = "https://totaldrop.app/l#";

/// App custom-scheme prefix carrying `<container_id>.<link_key>`.
pub const SCHEME_LINK_PREFIX: &str = "totaldrop://l/";

/// HTTP route path for requesting a stateless PoW challenge.
pub const CHALLENGE_PATH: &str = "/v0/store/challenge";

/// HTTP route path for allocating a new encrypted container.
pub const ALLOC_PATH: &str = "/v0/store/alloc";

// ---------------------------------------------------------------------------
// Strict canonical unpadded RFC 4648 base64url (zero dependencies)

const B64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64url_val(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte.saturating_sub(b'A')),
        b'a'..=b'z' => Some(byte.saturating_sub(b'a').saturating_add(26)),
        b'0'..=b'9' => Some(byte.saturating_sub(b'0').saturating_add(52)),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

/// Encode bytes as canonical unpadded RFC 4648 base64url.
pub fn encode_b64url(input: &[u8]) -> String {
    let out_len = input
        .len()
        .saturating_mul(4)
        .saturating_add(2)
        .checked_div(3)
        .unwrap_or(0);
    let mut out = String::with_capacity(out_len);
    let (chunks, remainder) = input.as_chunks::<3>();
    for &[b0, b1, b2] in chunks {
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        let i0 = ((n >> 18) & 0x3f) as usize;
        let i1 = ((n >> 12) & 0x3f) as usize;
        let i2 = ((n >> 6) & 0x3f) as usize;
        let i3 = (n & 0x3f) as usize;
        if let (Some(&c0), Some(&c1), Some(&c2), Some(&c3)) = (
            B64URL_ALPHABET.get(i0),
            B64URL_ALPHABET.get(i1),
            B64URL_ALPHABET.get(i2),
            B64URL_ALPHABET.get(i3),
        ) {
            out.push(char::from(c0));
            out.push(char::from(c1));
            out.push(char::from(c2));
            out.push(char::from(c3));
        }
    }
    match remainder {
        [b0] => {
            let i0 = (b0 >> 2) as usize;
            let i1 = ((b0 & 0x03) << 4) as usize;
            if let (Some(&c0), Some(&c1)) = (B64URL_ALPHABET.get(i0), B64URL_ALPHABET.get(i1)) {
                out.push(char::from(c0));
                out.push(char::from(c1));
            }
        }
        [b0, b1] => {
            let i0 = (b0 >> 2) as usize;
            let i1 = (((b0 & 0x03) << 4) | (b1 >> 4)) as usize;
            let i2 = ((b1 & 0x0f) << 2) as usize;
            if let (Some(&c0), Some(&c1), Some(&c2)) = (
                B64URL_ALPHABET.get(i0),
                B64URL_ALPHABET.get(i1),
                B64URL_ALPHABET.get(i2),
            ) {
                out.push(char::from(c0));
                out.push(char::from(c1));
                out.push(char::from(c2));
            }
        }
        _ => {}
    }
    out
}

/// Decode canonical unpadded RFC 4648 base64url.
///
/// Rejects `=` padding, non-alphabet bytes, invalid lengths (`len % 4 == 1`),
/// and non-zero trailing unused bits.
pub fn decode_b64url(input: &str) -> Result<Vec<u8>, LinkError> {
    let bytes = input.as_bytes();
    let rem = bytes.len() % 4;
    if rem == 1 {
        return Err(LinkError::BadFormat);
    }
    let out_len = (bytes.len() / 4)
        .saturating_mul(3)
        .saturating_add(rem.saturating_sub(1));
    let mut out = Vec::with_capacity(out_len);
    let (chunks, remainder) = bytes.as_chunks::<4>();
    for &[a, b, c, d] in chunks {
        let v0 = b64url_val(a).ok_or(LinkError::BadFormat)?;
        let v1 = b64url_val(b).ok_or(LinkError::BadFormat)?;
        let v2 = b64url_val(c).ok_or(LinkError::BadFormat)?;
        let v3 = b64url_val(d).ok_or(LinkError::BadFormat)?;
        out.push((v0 << 2) | (v1 >> 4));
        out.push((v1 << 4) | (v2 >> 2));
        out.push((v2 << 6) | v3);
    }
    match remainder {
        [] => {}
        [a, b] => {
            let v0 = b64url_val(*a).ok_or(LinkError::BadFormat)?;
            let v1 = b64url_val(*b).ok_or(LinkError::BadFormat)?;
            if (v1 & 0x0f) != 0 {
                return Err(LinkError::BadFormat);
            }
            out.push((v0 << 2) | (v1 >> 4));
        }
        [a, b, c] => {
            let v0 = b64url_val(*a).ok_or(LinkError::BadFormat)?;
            let v1 = b64url_val(*b).ok_or(LinkError::BadFormat)?;
            let v2 = b64url_val(*c).ok_or(LinkError::BadFormat)?;
            if (v2 & 0x03) != 0 {
                return Err(LinkError::BadFormat);
            }
            out.push((v0 << 2) | (v1 >> 4));
            out.push((v1 << 4) | (v2 >> 2));
        }
        _ => return Err(LinkError::BadFormat),
    }
    Ok(out)
}

/// Encode a 32-byte upload or delete token for an `Authorization: Bearer` header.
pub fn encode_token_b64url(token: &[u8; TOKEN_BYTES]) -> String {
    encode_b64url(token)
}

/// Parse a 43-character canonical unpadded base64url 32-byte token.
pub fn parse_token_b64url(text: &str) -> Result<[u8; TOKEN_BYTES], LinkError> {
    if text.len() != TOKEN_B64_LEN {
        return Err(LinkError::BadKey);
    }
    let decoded = Zeroizing::new(decode_b64url(text).map_err(|_| LinkError::BadKey)?);
    <[u8; TOKEN_BYTES]>::try_from(decoded.as_slice()).map_err(|_| LinkError::BadKey)
}

// ---------------------------------------------------------------------------
// Offline link & container ID

/// Why an offline link or container identifier could not be parsed or generated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    /// Input exceeded [`crate::MAX_LINK_BYTES`].
    TooLong,
    /// Input contained a `?` query string, which could leak secrets to servers.
    QueryNotAllowed,
    /// Input did not begin with `https://totaldrop.app/l#` or `totaldrop://l/`.
    BadPrefix,
    /// Payload after the prefix did not have the `<id>.<key>` shape or valid
    /// canonical base64url encoding.
    BadFormat,
    /// The container ID segment was not 22 characters of canonical base64url
    /// decoding to 16 bytes.
    BadContainerId,
    /// The link key segment was not 43 characters of canonical base64url
    /// decoding to 32 bytes.
    BadKey,
    /// The operating system's random number generator failed.
    Random,
}

impl core::fmt::Display for LinkError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            LinkError::TooLong => "offline link exceeds the maximum allowed length",
            LinkError::QueryNotAllowed => "offline links must not contain query parameters",
            LinkError::BadPrefix => {
                "offline link must start with https://totaldrop.app/l# or totaldrop://l/"
            }
            LinkError::BadFormat => "offline link payload must have the form <id>.<key>",
            LinkError::BadContainerId => "offline link carries an invalid container identifier",
            LinkError::BadKey => "offline link carries an invalid secret key",
            LinkError::Random => "the random number generator failed",
        })
    }
}

impl std::error::Error for LinkError {}

/// An opaque 16-byte random identifier for an encrypted store container.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContainerId([u8; CONTAINER_ID_BYTES]);

impl ContainerId {
    /// Generate a fresh random container ID from the OS CSPRNG.
    pub fn generate() -> Result<Self, LinkError> {
        let mut bytes = [0u8; CONTAINER_ID_BYTES];
        getrandom::fill(&mut bytes).map_err(|_| LinkError::Random)?;
        Ok(Self(bytes))
    }

    /// Construct from raw 16 bytes.
    pub const fn from_bytes(bytes: [u8; CONTAINER_ID_BYTES]) -> Self {
        Self(bytes)
    }

    /// Raw 16-byte representation.
    pub const fn as_bytes(&self) -> &[u8; CONTAINER_ID_BYTES] {
        &self.0
    }

    /// Encode as a 22-character canonical unpadded base64url string.
    pub fn to_b64url(&self) -> String {
        encode_b64url(&self.0)
    }

    /// Parse a 22-character canonical unpadded base64url container ID.
    pub fn parse_b64url(text: &str) -> Result<Self, LinkError> {
        if text.len() != CONTAINER_ID_B64_LEN {
            return Err(LinkError::BadContainerId);
        }
        let decoded = decode_b64url(text).map_err(|_| LinkError::BadContainerId)?;
        let raw = <[u8; CONTAINER_ID_BYTES]>::try_from(decoded.as_slice())
            .map_err(|_| LinkError::BadContainerId)?;
        Ok(Self(raw))
    }
}

impl core::fmt::Display for ContainerId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.to_b64url())
    }
}

impl core::fmt::Debug for ContainerId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "ContainerId({})", self.to_b64url())
    }
}

/// A parsed offline delivery link carrying an opaque [`ContainerId`] and the
/// 32-byte secret key from the `#` fragment. Wiped from memory on drop.
///
/// Deliberately does not implement `Clone` or `PartialEq`/`Eq` so callers
/// cannot accidentally duplicate secret link keys or compare them in
/// non-constant time.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct OfflineLink {
    #[zeroize(skip)]
    container_id: ContainerId,
    key: [u8; LINK_KEY_BYTES],
}

impl OfflineLink {
    /// Construct an offline link from its container ID and 32-byte link key.
    pub const fn new(container_id: ContainerId, key: [u8; LINK_KEY_BYTES]) -> Self {
        Self { container_id, key }
    }

    /// The opaque container identifier sent in store HTTP paths.
    pub const fn container_id(&self) -> ContainerId {
        self.container_id
    }

    /// The 32-byte secret key used locally to derive manifest and content keys.
    pub const fn key(&self) -> &[u8; LINK_KEY_BYTES] {
        &self.key
    }

    /// Returns `true` if `text` starts with an offline-link URL prefix (even if
    /// malformed, `http://`, carrying `?`, or oversized), so callers can route
    /// it to [`OfflineLink::parse`] rather than a live transfer-code parser.
    pub fn looks_like_link(text: &str) -> bool {
        let prefix_slice = if text.len() > crate::MAX_LINK_BYTES {
            let mut end = crate::MAX_LINK_BYTES;
            while end > 0 && !text.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            text.get(..end).unwrap_or("")
        } else {
            text
        };
        let cleaned = Zeroizing::new(crate::strip_invisible_format(prefix_slice));
        let trimmed = cleaned.trim_start();
        let lower = Zeroizing::new(trimmed.to_ascii_lowercase());
        lower.starts_with("https://totaldrop.app/l#")
            || lower.starts_with("https://totaldrop.app/l/#")
            || lower.starts_with("https://totaldrop.app/l?")
            || lower.starts_with("http://totaldrop.app/l#")
            || lower.starts_with("http://totaldrop.app/l/#")
            || lower.starts_with("http://totaldrop.app/l?")
            || lower.starts_with("totaldrop://l/")
            || lower.starts_with("totaldrop://l?")
    }

    /// Parse an offline link strictly.
    ///
    /// Rejects inputs longer than [`crate::MAX_LINK_BYTES`] before allocating,
    /// strips [`crate::INVISIBLE_FORMAT`], trims whitespace, rejects `?`,
    /// rejects `http://`, matches the URL scheme and host ASCII
    /// case-insensitively while preserving the exact case-sensitive base64url
    /// payload, and verifies canonical unpadded base64url lengths and trailing
    /// bits.
    pub fn parse(text: &str) -> Result<Self, LinkError> {
        if text.len() > crate::MAX_LINK_BYTES {
            return Err(LinkError::TooLong);
        }
        let cleaned = Zeroizing::new(crate::strip_invisible_format(text));
        let trimmed = cleaned.trim();
        if trimmed.contains('?') {
            return Err(LinkError::QueryNotAllowed);
        }
        let payload = if let Some(rest) =
            crate::strip_prefix_ascii_case(trimmed, "https://totaldrop.app")
                .and_then(|after_host| after_host.strip_prefix("/l#"))
        {
            rest
        } else if let Some(rest) = crate::strip_prefix_ascii_case(trimmed, SCHEME_LINK_PREFIX) {
            rest
        } else {
            return Err(LinkError::BadPrefix);
        };
        let (id_part, key_part) = payload.split_once('.').ok_or(LinkError::BadFormat)?;
        if key_part.contains('.') {
            return Err(LinkError::BadFormat);
        }
        let container_id = ContainerId::parse_b64url(id_part)?;
        let key = parse_token_b64url(key_part)?;
        Ok(Self { container_id, key })
    }

    /// Format as `https://totaldrop.app/l#<id>.<key>`.
    pub fn to_https_url(&self) -> String {
        format!(
            "{HTTPS_LINK_PREFIX}{}.{}",
            self.container_id.to_b64url(),
            encode_b64url(&self.key)
        )
    }

    /// Format as `totaldrop://l/<id>.<key>`.
    pub fn to_scheme_url(&self) -> String {
        format!(
            "{SCHEME_LINK_PREFIX}{}.{}",
            self.container_id.to_b64url(),
            encode_b64url(&self.key)
        )
    }

    /// Returns `true` if `text` is a valid offline link.
    pub fn is_offline_link(text: &str) -> bool {
        Self::parse(text).is_ok()
    }
}

impl core::fmt::Debug for OfflineLink {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OfflineLink")
            .field("container_id", &self.container_id)
            .field("key", &"..")
            .finish()
    }
}

// ---------------------------------------------------------------------------
// Store HTTP path builders & strict route parser

/// Path for uploading or downloading a container's encrypted manifest.
pub fn manifest_path(id: ContainerId) -> String {
    format!("/v0/store/{}/manifest", id.to_b64url())
}

/// Path for uploading or downloading one encrypted file chunk.
pub fn chunk_path(id: ContainerId, entry: u32, index: u32) -> String {
    format!("/v0/store/{}/chunks/{entry}/{index}", id.to_b64url())
}

/// Path for finalizing an uploaded container.
pub fn finalize_path(id: ContainerId) -> String {
    format!("/v0/store/{}/finalize", id.to_b64url())
}

/// Path for deleting a container by ID.
pub fn container_path(id: ContainerId) -> String {
    format!("/v0/store/{}", id.to_b64url())
}

/// Path for reporting an abusive container by opaque ID.
pub fn report_path(id: ContainerId) -> String {
    format!("/v0/store/{}/report", id.to_b64url())
}

/// A validated store HTTP route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreRoute {
    /// `GET /` or `GET /v0`.
    Health,
    /// `GET /v0/store/challenge`.
    Challenge,
    /// `POST /v0/store/alloc`.
    Alloc,
    /// `DELETE /v0/store/<id>`.
    Container(ContainerId),
    /// `PUT` or `GET /v0/store/<id>/manifest`.
    Manifest(ContainerId),
    /// `PUT` or `GET /v0/store/<id>/chunks/<entry>/<idx>`.
    Chunk {
        /// Container identifier.
        container_id: ContainerId,
        /// Zero-based entry index (`< MAX_ENTRIES`).
        entry: u32,
        /// Zero-based chunk index (`< MAX_CHUNKS`).
        index: u32,
    },
    /// `POST /v0/store/<id>/finalize`.
    Finalize(ContainerId),
    /// `POST /v0/store/<id>/report`.
    Report(ContainerId),
}

fn parse_canonical_u32(segment: &str) -> Option<u32> {
    if segment.is_empty() || segment.len() > 10 {
        return None;
    }
    if segment.len() > 1 && segment.starts_with('0') {
        return None;
    }
    if !segment.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    segment.parse::<u32>().ok()
}

/// Parse an HTTP request target path strictly into a [`StoreRoute`].
///
/// Rejects query strings, fragments, duplicate slashes, non-canonical integers,
/// out-of-range entry indices, and non-canonical base64url container IDs.
pub fn parse_route(path: &str) -> Option<StoreRoute> {
    if path == "/" || path == "/v0" {
        return Some(StoreRoute::Health);
    }
    if path == CHALLENGE_PATH {
        return Some(StoreRoute::Challenge);
    }
    if path == ALLOC_PATH {
        return Some(StoreRoute::Alloc);
    }
    let rest = path.strip_prefix("/v0/store/")?;
    let mut parts = rest.split('/');
    let id_str = parts.next()?;
    let container_id = ContainerId::parse_b64url(id_str).ok()?;
    match parts.next() {
        None => Some(StoreRoute::Container(container_id)),
        Some("manifest") => parts
            .next()
            .is_none()
            .then_some(StoreRoute::Manifest(container_id)),
        Some("finalize") => parts
            .next()
            .is_none()
            .then_some(StoreRoute::Finalize(container_id)),
        Some("report") => parts
            .next()
            .is_none()
            .then_some(StoreRoute::Report(container_id)),
        Some("chunks") => {
            let entry_str = parts.next()?;
            let idx_str = parts.next()?;
            if parts.next().is_some() {
                return None;
            }
            let entry = parse_canonical_u32(entry_str)?;
            let index = parse_canonical_u32(idx_str)?;
            if usize::try_from(entry).ok()? >= limits::MAX_ENTRIES {
                return None;
            }
            // Explicit invariant guard in case `limits::MAX_CHUNKS` is ever
            // lowered below `u32::MAX + 1`.
            if u64::from(index) >= limits::MAX_CHUNKS {
                return None;
            }
            Some(StoreRoute::Chunk {
                container_id,
                entry,
                index,
            })
        }
        Some(_) => None,
    }
}

fn is_forbidden_note_char(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

/// Sanitize a user-supplied abuse note by stripping control and Bidi
/// formatting characters and truncating cleanly on a UTF-8 boundary to
/// [`MAX_ABUSE_NOTE_BYTES`].
pub fn sanitize_abuse_note(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if is_forbidden_note_char(ch) {
            continue;
        }
        let next_len = out.len().saturating_add(ch.len_utf8());
        if next_len > MAX_ABUSE_NOTE_BYTES {
            break;
        }
        out.push(ch);
    }
    out
}

// ---------------------------------------------------------------------------
// Store CBOR message types (zero-DOM streaming CBOR, matching wire.rs)

/// Decrypted manifest stored inside an encrypted offline link container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkManifest {
    /// Field 1: container identifier (must equal the link's `container_id`).
    pub container_id: ContainerId,
    /// Field 2: files and directories in the container.
    pub entries: Vec<Entry>,
    /// Field 3: sum of file sizes across all entries.
    pub total_size: u64,
    /// Field 4: chunk size, always 1 MiB (`limits::CHUNK_SIZE`) in v0.
    pub chunk_size: u64,
    /// Field 5: whether this container carries a single short text to display.
    pub text: bool,
}

impl LinkManifest {
    /// Encode deterministically as CBOR (ascending integer keys 1..=5).
    pub fn encode(&self) -> Vec<u8> {
        let cap = self
            .entries
            .len()
            .saturating_mul(80)
            .saturating_add(64)
            .min(limits::MAX_MANIFEST_BYTES);
        let mut enc = Encoder::with_capacity(cap);
        let fields = 4usize.saturating_add(usize::from(self.text));
        enc.write_map_len(fields);
        enc.write_uint(1);
        enc.write_bytes(self.container_id.as_bytes());
        enc.write_uint(2);
        enc.write_array_len(self.entries.len());
        for entry in &self.entries {
            entry.encode_into(&mut enc);
        }
        enc.write_uint(3);
        enc.write_uint(self.total_size);
        enc.write_uint(4);
        enc.write_uint(self.chunk_size);
        if self.text {
            enc.write_uint(5);
            enc.write_bool(true);
        }
        enc.into_vec()
    }

    /// Decode and validate a `LinkManifest` without building an intermediate
    /// CBOR DOM tree.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        if input.len() > limits::MAX_MANIFEST_BYTES {
            return Err(WireError::Limit("manifest size"));
        }
        let f = MapIndex::decode_top(input)?;
        let container_id = ContainerId::from_bytes(f.array::<CONTAINER_ID_BYTES>(1)?);
        let mut e_dec = Decoder::new(f.require(2)?);
        let entry_depth = RECURSION_LIMIT.saturating_sub(2);
        let entries = match e_dec.read_array_header(2)? {
            Some(len) => {
                if len > limits::MAX_ENTRIES {
                    return Err(WireError::Limit("entries"));
                }
                let mut out = Vec::with_capacity(len.min(4096));
                for _ in 0..len {
                    out.push(Entry::decode_from(&mut e_dec, entry_depth)?);
                }
                out
            }
            None => {
                let mut out = Vec::new();
                while !e_dec.consume_break()? {
                    if out.len() >= limits::MAX_ENTRIES {
                        return Err(WireError::Limit("entries"));
                    }
                    out.push(Entry::decode_from(&mut e_dec, entry_depth)?);
                }
                out
            }
        };
        let computed_total = entries
            .iter()
            .try_fold(0u64, |acc, entry| acc.checked_add(entry.size))
            .ok_or(WireError::Field(3))?;
        let total_size = f.u64(3)?;
        if total_size != computed_total {
            return Err(WireError::Field(3));
        }
        let chunk_size = f.u64(4)?;
        if chunk_size != limits::CHUNK_SIZE {
            return Err(WireError::Field(4));
        }
        let text = f.opt_bool(5)?;
        Ok(Self {
            container_id,
            entries,
            total_size,
            chunk_size,
            text,
        })
    }
}

/// A stateless HMAC-SHA-256 / SHA-256 proof-of-work challenge issued by the
/// store server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowChallenge {
    /// Field 1: 32-byte random single-use challenge nonce.
    pub nonce: [u8; NONCE_BYTES],
    /// Field 2: required leading zero bits (`0..=32`).
    pub difficulty_bits: u8,
    /// Field 3: Unix timestamp (seconds) after which the challenge is rejected.
    pub expires_at: u64,
    /// Field 4: 32-byte server HMAC-SHA-256 over `(domain || nonce || difficulty || expires_at)`.
    pub mac: [u8; MAC_BYTES],
}

impl PowChallenge {
    /// Encode deterministically as CBOR.
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::with_capacity(96);
        enc.write_map_len(4);
        enc.write_uint(1);
        enc.write_bytes(&self.nonce);
        enc.write_uint(2);
        enc.write_uint(u64::from(self.difficulty_bits));
        enc.write_uint(3);
        enc.write_uint(self.expires_at);
        enc.write_uint(4);
        enc.write_bytes(&self.mac);
        enc.into_vec()
    }

    /// Decode and validate a `PowChallenge`.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        if input.len() > MAX_STORE_CONTROL_BYTES {
            return Err(WireError::Limit("store message size"));
        }
        let f = MapIndex::decode_top(input)?;
        let nonce = f.array::<NONCE_BYTES>(1)?;
        let raw_diff = f.u64(2)?;
        let difficulty_bits = u8::try_from(raw_diff).map_err(|_| WireError::Field(2))?;
        if difficulty_bits > MAX_POW_DIFFICULTY {
            return Err(WireError::Field(2));
        }
        let expires_at = f.u64(3)?;
        let mac = f.array::<MAC_BYTES>(4)?;
        Ok(Self {
            nonce,
            difficulty_bits,
            expires_at,
            mac,
        })
    }
}

/// A solved proof-of-work challenge returned inside [`StoreAllocRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowSolution {
    /// Field 1: challenge nonce.
    pub nonce: [u8; NONCE_BYTES],
    /// Field 2: challenge difficulty in leading zero bits (`0..=32`).
    pub difficulty_bits: u8,
    /// Field 3: challenge expiration Unix timestamp (seconds).
    pub expires_at: u64,
    /// Field 4: challenge server MAC.
    pub mac: [u8; MAC_BYTES],
    /// Field 5: counter value whose SHA-256 PoW hash has at least `difficulty_bits` leading zeros.
    pub counter: u64,
}

impl PowSolution {
    fn encode_into(&self, enc: &mut Encoder) {
        enc.write_map_len(5);
        enc.write_uint(1);
        enc.write_bytes(&self.nonce);
        enc.write_uint(2);
        enc.write_uint(u64::from(self.difficulty_bits));
        enc.write_uint(3);
        enc.write_uint(self.expires_at);
        enc.write_uint(4);
        enc.write_bytes(&self.mac);
        enc.write_uint(5);
        enc.write_uint(self.counter);
    }

    fn decode_from_map(f: &MapIndex<'_>) -> Result<Self, WireError> {
        let nonce = f.array::<NONCE_BYTES>(1)?;
        let raw_diff = f.u64(2)?;
        let difficulty_bits = u8::try_from(raw_diff).map_err(|_| WireError::Field(2))?;
        if difficulty_bits > MAX_POW_DIFFICULTY {
            return Err(WireError::Field(2));
        }
        let expires_at = f.u64(3)?;
        let mac = f.array::<MAC_BYTES>(4)?;
        let counter = f.u64(5)?;
        Ok(Self {
            nonce,
            difficulty_bits,
            expires_at,
            mac,
            counter,
        })
    }

    /// Encode deterministically as CBOR.
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::with_capacity(112);
        self.encode_into(&mut enc);
        enc.into_vec()
    }

    /// Decode and validate a standalone `PowSolution`.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        if input.len() > MAX_STORE_CONTROL_BYTES {
            return Err(WireError::Limit("store message size"));
        }
        let f = MapIndex::decode_top(input)?;
        Self::decode_from_map(&f)
    }
}

/// Request body for `POST /v0/store/alloc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreAllocRequest {
    /// Field 1: solved proof-of-work challenge.
    pub pow: PowSolution,
    /// Field 2: requested lifetime in seconds (`MIN_TTL_SECS..=MAX_TTL_SECS`).
    pub ttl_secs: u64,
    /// Field 3: SHA-256 commitment of the sender's random 32-byte delete token.
    pub delete_token_hash: [u8; 32],
    /// Field 4: declared total encrypted chunk bytes (`<= MAX_CONTAINER_BYTES`).
    pub declared_bytes: u64,
    /// Field 5: exact encrypted manifest length (`MIN_ENCRYPTED_MANIFEST_BYTES..=MAX_ENCRYPTED_MANIFEST_BYTES`).
    pub manifest_bytes: u64,
}

impl StoreAllocRequest {
    /// Encode deterministically as CBOR.
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::with_capacity(192);
        enc.write_map_len(5);
        enc.write_uint(1);
        self.pow.encode_into(&mut enc);
        enc.write_uint(2);
        enc.write_uint(self.ttl_secs);
        enc.write_uint(3);
        enc.write_bytes(&self.delete_token_hash);
        enc.write_uint(4);
        enc.write_uint(self.declared_bytes);
        enc.write_uint(5);
        enc.write_uint(self.manifest_bytes);
        enc.into_vec()
    }

    /// Decode and validate a `StoreAllocRequest`.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        if input.len() > MAX_STORE_CONTROL_BYTES {
            return Err(WireError::Limit("store message size"));
        }
        let f = MapIndex::decode_top(input)?;
        let raw_pow = f.require(1)?;
        let mut p_dec = Decoder::new(raw_pow);
        let pow_map = MapIndex::decode_from(&mut p_dec, RECURSION_LIMIT.saturating_sub(1))
            .map_err(|_| WireError::Field(1))?;
        let pow = PowSolution::decode_from_map(&pow_map).map_err(|_| WireError::Field(1))?;
        let ttl_secs = f.u64(2)?;
        if !(MIN_TTL_SECS..=MAX_TTL_SECS).contains(&ttl_secs) {
            return Err(WireError::Field(2));
        }
        let delete_token_hash = f.array::<32>(3)?;
        let declared_bytes = f.u64(4)?;
        if declared_bytes > MAX_CONTAINER_BYTES {
            return Err(WireError::Limit("container size"));
        }
        let manifest_bytes = f.u64(5)?;
        let min_manifest = u64::try_from(MIN_ENCRYPTED_MANIFEST_BYTES).unwrap_or(40);
        let max_manifest = u64::try_from(MAX_ENCRYPTED_MANIFEST_BYTES).unwrap_or(u64::MAX);
        if manifest_bytes < min_manifest {
            return Err(WireError::Field(5));
        }
        if manifest_bytes > max_manifest {
            return Err(WireError::Limit("manifest size"));
        }
        Ok(Self {
            pow,
            ttl_secs,
            delete_token_hash,
            declared_bytes,
            manifest_bytes,
        })
    }
}

/// Response body for `POST /v0/store/alloc` (`201 Created`).
///
/// Wipes the 32-byte `upload_token` bearer secret on drop and deliberately does
/// not implement `PartialEq`/`Eq` so callers cannot compare secret tokens in
/// non-constant time.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct StoreAllocResponse {
    /// Field 1: allocated container identifier.
    #[zeroize(skip)]
    pub container_id: ContainerId,
    /// Field 2: single-container 32-byte upload authorization token.
    pub upload_token: [u8; TOKEN_BYTES],
    /// Field 3: Unix timestamp (seconds) when the container hard-expires.
    #[zeroize(skip)]
    pub expires_at: u64,
}

impl core::fmt::Debug for StoreAllocResponse {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("StoreAllocResponse")
            .field("container_id", &self.container_id)
            .field("upload_token", &"..")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl StoreAllocResponse {
    /// Encode deterministically as CBOR.
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::with_capacity(80);
        enc.write_map_len(3);
        enc.write_uint(1);
        enc.write_bytes(self.container_id.as_bytes());
        enc.write_uint(2);
        enc.write_bytes(&self.upload_token);
        enc.write_uint(3);
        enc.write_uint(self.expires_at);
        enc.into_vec()
    }

    /// Decode and validate a `StoreAllocResponse`.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        if input.len() > MAX_STORE_CONTROL_BYTES {
            return Err(WireError::Limit("store message size"));
        }
        let f = MapIndex::decode_top(input)?;
        let container_id = ContainerId::from_bytes(f.array::<CONTAINER_ID_BYTES>(1)?);
        let upload_token = f.array::<TOKEN_BYTES>(2)?;
        let expires_at = f.u64(3)?;
        Ok(Self {
            container_id,
            upload_token,
            expires_at,
        })
    }
}

/// Category of an opaque-ID abuse report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AbuseCategory {
    /// Malware, spyware, or phishing payload.
    Malware,
    /// Unlawful content requiring urgent takedown.
    IllegalContent,
    /// Harassment or non-consensual distribution.
    Harassment,
    /// Unsolicited spam or automated abuse.
    Spam,
    /// Any other abuse category.
    Other,
}

impl AbuseCategory {
    /// Wire string representation of the category.
    pub const fn as_str(self) -> &'static str {
        match self {
            AbuseCategory::Malware => "malware",
            AbuseCategory::IllegalContent => "illegal",
            AbuseCategory::Harassment => "harassment",
            AbuseCategory::Spam => "spam",
            AbuseCategory::Other => "other",
        }
    }

    /// Parse a wire or CLI abuse category string.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "malware" => Some(AbuseCategory::Malware),
            "illegal" => Some(AbuseCategory::IllegalContent),
            "harassment" => Some(AbuseCategory::Harassment),
            "spam" => Some(AbuseCategory::Spam),
            "other" => Some(AbuseCategory::Other),
            _ => None,
        }
    }
}

/// Request body for `POST /v0/store/<id>/report`.
///
/// Carries only the category and an optional sanitized note — NEVER the link
/// decryption key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbuseReport {
    /// Field 1: abuse category string.
    pub category: AbuseCategory,
    /// Field 2: optional short note (`<= MAX_ABUSE_NOTE_BYTES`, no control/Bidi chars).
    pub note: Option<String>,
}

impl AbuseReport {
    /// Encode deterministically as CBOR.
    pub fn encode(&self) -> Vec<u8> {
        let cap = self
            .note
            .as_ref()
            .map_or(24, |n| n.len().saturating_add(32));
        let mut enc = Encoder::with_capacity(cap);
        enc.write_map_len(if self.note.is_some() { 2 } else { 1 });
        enc.write_uint(1);
        enc.write_text(self.category.as_str());
        if let Some(note) = &self.note {
            enc.write_uint(2);
            enc.write_text(note);
        }
        enc.into_vec()
    }

    /// Decode and validate an `AbuseReport`.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        if input.len() > MAX_STORE_CONTROL_BYTES {
            return Err(WireError::Limit("store message size"));
        }
        let f = MapIndex::decode_top(input)?;
        let category = AbuseCategory::parse(f.text(1)?.as_ref()).ok_or(WireError::Field(1))?;
        let note = match f.opt_text(2)? {
            None => None,
            Some(raw) => {
                if raw.len() > MAX_ABUSE_NOTE_BYTES {
                    return Err(WireError::Limit("abuse note"));
                }
                if raw.chars().any(is_forbidden_note_char) {
                    return Err(WireError::Field(2));
                }
                Some(raw.into_owned())
            }
        };
        Ok(Self { category, note })
    }
}

/// Optional CBOR error body returned by store servers on `4xx`/`5xx` responses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreErrorBody {
    /// Field 1: short ASCII/UTF-8 error reason.
    pub reason: String,
}

impl StoreErrorBody {
    /// Encode deterministically as CBOR.
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::with_capacity(self.reason.len().saturating_add(16));
        enc.write_map_len(1);
        enc.write_uint(1);
        enc.write_text(&self.reason);
        enc.into_vec()
    }

    /// Decode and validate a `StoreErrorBody`.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        if input.len() > MAX_STORE_CONTROL_BYTES {
            return Err(WireError::Limit("store message size"));
        }
        let f = MapIndex::decode_top(input)?;
        let reason = f.text(1)?;
        if reason.len() > MAX_STORE_ERROR_BYTES {
            return Err(WireError::Limit("error reason"));
        }
        Ok(Self {
            reason: reason.into_owned(),
        })
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;
    use crate::wire::EntryKind;

    fn sample_id() -> ContainerId {
        ContainerId::from_bytes([
            0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0x10, 0x32, 0x54, 0x76, 0x98, 0xBA,
            0xDC, 0xFE,
        ])
    }

    fn sample_pow() -> PowSolution {
        PowSolution {
            nonce: [0x22; 32],
            difficulty_bits: 12,
            expires_at: 1_800_000_000,
            mac: [0x33; 32],
            counter: 42,
        }
    }

    #[test]
    fn b64url_round_trip_and_strict_canonical_rejection() {
        for len in 0..=48 {
            let data: Vec<u8> = (0..len).map(|i| (i * 37) as u8).collect();
            let enc = encode_b64url(&data);
            assert!(!enc.contains('='));
            assert!(!enc.contains('+'));
            assert!(!enc.contains('/'));
            assert_eq!(decode_b64url(&enc).unwrap(), data);
        }
        // Padding rejected.
        assert_eq!(decode_b64url("AA=="), Err(LinkError::BadFormat));
        // Standard base64 chars rejected.
        assert_eq!(decode_b64url("ab+c"), Err(LinkError::BadFormat));
        assert_eq!(decode_b64url("ab/c"), Err(LinkError::BadFormat));
        // Length mod 4 == 1 rejected.
        assert_eq!(decode_b64url("A"), Err(LinkError::BadFormat));
        assert_eq!(decode_b64url("AAAAA"), Err(LinkError::BadFormat));
        // Non-canonical trailing bits rejected (2-char remainder: low 4 bits != 0).
        assert_eq!(decode_b64url("AB"), Err(LinkError::BadFormat));
        assert_eq!(decode_b64url("AA").unwrap(), vec![0]);
        // Non-canonical trailing bits rejected (3-char remainder: low 2 bits != 0).
        assert_eq!(decode_b64url("AAB"), Err(LinkError::BadFormat));
        assert_eq!(decode_b64url("AAA").unwrap(), vec![0, 0]);
    }

    fn assert_link_eq(actual: &OfflineLink, expected: &OfflineLink) {
        assert_eq!(actual.container_id(), expected.container_id());
        assert_eq!(actual.key(), expected.key());
    }

    #[test]
    fn offline_link_parse_format_and_every_error_variant() {
        let id = sample_id();
        let key = [0x5A; 32];
        let link = OfflineLink::new(id, key);
        let https = link.to_https_url();
        let scheme = link.to_scheme_url();

        assert!(https.starts_with(HTTPS_LINK_PREFIX));
        assert!(scheme.starts_with(SCHEME_LINK_PREFIX));
        assert_link_eq(&OfflineLink::parse(&https).unwrap(), &link);
        assert_link_eq(&OfflineLink::parse(&scheme).unwrap(), &link);
        assert!(OfflineLink::is_offline_link(&https));
        assert!(OfflineLink::looks_like_link(&https));
        assert!(OfflineLink::looks_like_link(&scheme));
        assert!(!OfflineLink::looks_like_link("7-harbor-rocket"));
        assert!(!OfflineLink::looks_like_link("https://totaldrop.app/linux"));
        assert!(!OfflineLink::looks_like_link("https://totaldrop.app/legal"));
        assert!(!OfflineLink::looks_like_link("totaldrop://linux/abc"));

        // Case-insensitive ASCII scheme and host are accepted while preserving
        // exact case-sensitive base64url payloads.
        let mixed_https = format!(
            "HTTPS://TotalDrop.App/l#{}.{}",
            id.to_b64url(),
            encode_b64url(&key)
        );
        assert!(OfflineLink::looks_like_link(&mixed_https));
        assert_link_eq(&OfflineLink::parse(&mixed_https).unwrap(), &link);
        let mixed_scheme = format!("TOTALDROP://L/{}.{}", id.to_b64url(), encode_b64url(&key));
        assert!(OfflineLink::looks_like_link(&mixed_scheme));
        assert_link_eq(&OfflineLink::parse(&mixed_scheme).unwrap(), &link);

        // Invisible format marks & surrounding spaces stripped.
        let wrapped = format!(" \u{2068}{https}\u{2069}\u{200B}\n");
        assert_link_eq(&OfflineLink::parse(&wrapped).unwrap(), &link);

        // Regression: leading whitespace or invisible format chars > 128 bytes
        // (still <= MAX_LINK_BYTES) must satisfy both parse() and looks_like_link().
        let space_padded_https = format!("{}{https}", " ".repeat(120));
        assert_link_eq(&OfflineLink::parse(&space_padded_https).unwrap(), &link);
        assert!(OfflineLink::looks_like_link(&space_padded_https));

        let space_padded_scheme = format!("{}{scheme}", " ".repeat(120));
        assert_link_eq(&OfflineLink::parse(&space_padded_scheme).unwrap(), &link);
        assert!(OfflineLink::looks_like_link(&space_padded_scheme));

        let zwsp_padded_https = format!("{}{https}", "\u{200B}".repeat(45));
        assert_link_eq(&OfflineLink::parse(&zwsp_padded_https).unwrap(), &link);
        assert!(OfflineLink::looks_like_link(&zwsp_padded_https));

        let zwsp_padded_scheme = format!("{}{scheme}", "\u{200B}".repeat(45));
        assert_link_eq(&OfflineLink::parse(&zwsp_padded_scheme).unwrap(), &link);
        assert!(OfflineLink::looks_like_link(&zwsp_padded_scheme));

        let exact_max_padded =
            format!("{}{https}", " ".repeat(crate::MAX_LINK_BYTES - https.len()));
        assert_eq!(exact_max_padded.len(), crate::MAX_LINK_BYTES);
        assert_link_eq(&OfflineLink::parse(&exact_max_padded).unwrap(), &link);
        assert!(OfflineLink::looks_like_link(&exact_max_padded));

        // Multi-byte UTF-8 boundary right across MAX_LINK_BYTES does not panic.
        let oversized_utf8 = format!("{https}{}", "\u{200B}".repeat(400));
        assert_eq!(
            OfflineLink::parse(&oversized_utf8).unwrap_err(),
            LinkError::TooLong
        );
        assert!(OfflineLink::looks_like_link(&oversized_utf8));

        // Debug redacts key.
        let dbg = format!("{link:?}");
        assert!(dbg.contains(&id.to_b64url()));
        assert!(!dbg.contains(&encode_b64url(&key)));

        // TooLong
        let long = format!("{HTTPS_LINK_PREFIX}{}", "A".repeat(crate::MAX_LINK_BYTES));
        assert_eq!(OfflineLink::parse(&long).unwrap_err(), LinkError::TooLong);
        assert!(OfflineLink::looks_like_link(&long));

        // QueryNotAllowed
        assert_eq!(
            OfflineLink::parse(&format!(
                "https://totaldrop.app/l?k=1#{}.{}",
                id.to_b64url(),
                encode_b64url(&key)
            ))
            .unwrap_err(),
            LinkError::QueryNotAllowed
        );
        assert_eq!(
            OfflineLink::parse(&format!("{https}?extra=1")).unwrap_err(),
            LinkError::QueryNotAllowed
        );

        // BadPrefix (including http:// and /r#)
        assert_eq!(
            OfflineLink::parse(&format!(
                "http://totaldrop.app/l#{}.{}",
                id.to_b64url(),
                encode_b64url(&key)
            ))
            .unwrap_err(),
            LinkError::BadPrefix
        );
        assert_eq!(
            OfflineLink::parse("https://totaldrop.app/r#7-harbor-rocket").unwrap_err(),
            LinkError::BadPrefix
        );

        // BadFormat (missing dot or extra dot)
        assert_eq!(
            OfflineLink::parse(&format!("{HTTPS_LINK_PREFIX}{}", id.to_b64url())).unwrap_err(),
            LinkError::BadFormat
        );
        assert_eq!(
            OfflineLink::parse(&format!(
                "{HTTPS_LINK_PREFIX}{}.{}.extra",
                id.to_b64url(),
                encode_b64url(&key)
            ))
            .unwrap_err(),
            LinkError::BadFormat
        );

        // BadContainerId (wrong length, non-canonical trailing bit, padding)
        assert_eq!(
            OfflineLink::parse(&format!("{HTTPS_LINK_PREFIX}short.{}", encode_b64url(&key)))
                .unwrap_err(),
            LinkError::BadContainerId
        );
        assert_eq!(
            OfflineLink::parse(&format!(
                "{HTTPS_LINK_PREFIX}AAAAAAAAAAAAAAAAAAAAAB.{}",
                encode_b64url(&key)
            ))
            .unwrap_err(),
            LinkError::BadContainerId
        );
        assert_eq!(
            ContainerId::parse_b64url("AAAAAAAAAAAAAAAAAAAA=="),
            Err(LinkError::BadContainerId)
        );

        // BadKey (wrong length, non-canonical trailing bit)
        assert_eq!(
            OfflineLink::parse(&format!("{HTTPS_LINK_PREFIX}{}.short", id.to_b64url()))
                .unwrap_err(),
            LinkError::BadKey
        );
        let non_canonical_key = format!("{}B", "A".repeat(42));
        assert_eq!(
            OfflineLink::parse(&format!(
                "{HTTPS_LINK_PREFIX}{}.{non_canonical_key}",
                id.to_b64url()
            ))
            .unwrap_err(),
            LinkError::BadKey
        );

        // Display strings non-empty for every variant.
        for err in [
            LinkError::TooLong,
            LinkError::QueryNotAllowed,
            LinkError::BadPrefix,
            LinkError::BadFormat,
            LinkError::BadContainerId,
            LinkError::BadKey,
            LinkError::Random,
        ] {
            assert!(!err.to_string().is_empty());
        }
    }

    #[test]
    fn route_parser_and_builders_round_trip_and_reject_invalid() {
        let id = sample_id();
        assert_eq!(parse_route("/"), Some(StoreRoute::Health));
        assert_eq!(parse_route("/v0"), Some(StoreRoute::Health));
        assert_eq!(parse_route(CHALLENGE_PATH), Some(StoreRoute::Challenge));
        assert_eq!(parse_route(ALLOC_PATH), Some(StoreRoute::Alloc));
        assert_eq!(
            parse_route(&container_path(id)),
            Some(StoreRoute::Container(id))
        );
        assert_eq!(
            parse_route(&manifest_path(id)),
            Some(StoreRoute::Manifest(id))
        );
        assert_eq!(
            parse_route(&finalize_path(id)),
            Some(StoreRoute::Finalize(id))
        );
        assert_eq!(parse_route(&report_path(id)), Some(StoreRoute::Report(id)));
        assert_eq!(
            parse_route(&chunk_path(id, 0, 0)),
            Some(StoreRoute::Chunk {
                container_id: id,
                entry: 0,
                index: 0,
            })
        );
        assert_eq!(
            parse_route(&chunk_path(id, 99_999, 123_456)),
            Some(StoreRoute::Chunk {
                container_id: id,
                entry: 99_999,
                index: 123_456,
            })
        );

        // Reject malformed paths, leading zeros, extra segments, out-of-range entry, queries.
        assert_eq!(parse_route("/v0/store/"), None);
        assert_eq!(parse_route("/v0/store/badid/manifest"), None);
        assert_eq!(
            parse_route(&format!("/v0/store/{}/chunks/01/0", id.to_b64url())),
            None
        );
        assert_eq!(
            parse_route(&format!("/v0/store/{}/chunks/0/00", id.to_b64url())),
            None
        );
        assert_eq!(
            parse_route(&format!(
                "/v0/store/{}/chunks/{}/0",
                id.to_b64url(),
                limits::MAX_ENTRIES
            )),
            None
        );
        assert_eq!(
            parse_route(&format!("/v0/store/{}/chunks/0/0/extra", id.to_b64url())),
            None
        );
        assert_eq!(
            parse_route(&format!("/v0/store/{}/manifest?x=1", id.to_b64url())),
            None
        );
        assert_eq!(
            parse_route(&format!("/v0/store/{}/unknown", id.to_b64url())),
            None
        );
    }

    #[test]
    fn cbor_codecs_round_trip_and_reject_specific_errors() {
        // LinkManifest
        let manifest = LinkManifest {
            container_id: sample_id(),
            entries: vec![
                Entry {
                    path: vec!["docs".to_owned()],
                    kind: EntryKind::Dir,
                    size: 0,
                    hash: None,
                    mtime: Some(1_700_000_000),
                },
                Entry {
                    path: vec!["docs".to_owned(), "hello.txt".to_owned()],
                    kind: EntryKind::File,
                    size: 12,
                    hash: Some([0xAB; 32]),
                    mtime: Some(1_700_000_001),
                },
            ],
            total_size: 12,
            chunk_size: limits::CHUNK_SIZE,
            text: false,
        };
        let encoded = manifest.encode();
        assert_eq!(LinkManifest::decode(&encoded).unwrap(), manifest);

        // Text manifest sets field 5.
        let text_manifest = LinkManifest {
            text: true,
            ..manifest.clone()
        };
        assert_eq!(
            LinkManifest::decode(&text_manifest.encode()).unwrap(),
            text_manifest
        );

        // Total size mismatch -> Field(3).
        let bad_total = LinkManifest {
            total_size: 99,
            ..manifest.clone()
        };
        assert_eq!(
            LinkManifest::decode(&bad_total.encode()),
            Err(WireError::Field(3))
        );

        // Wrong chunk_size -> Field(4).
        let bad_chunk = LinkManifest {
            chunk_size: 4096,
            ..manifest.clone()
        };
        assert_eq!(
            LinkManifest::decode(&bad_chunk.encode()),
            Err(WireError::Field(4))
        );

        // PowChallenge
        let chal = PowChallenge {
            nonce: [0x11; 32],
            difficulty_bits: 16,
            expires_at: 1_800_000_000,
            mac: [0x22; 32],
        };
        assert_eq!(PowChallenge::decode(&chal.encode()).unwrap(), chal);
        let bad_chal = PowChallenge {
            difficulty_bits: MAX_POW_DIFFICULTY + 1,
            ..chal.clone()
        };
        assert_eq!(
            PowChallenge::decode(&bad_chal.encode()),
            Err(WireError::Field(2))
        );

        // PowSolution
        let sol = sample_pow();
        assert_eq!(PowSolution::decode(&sol.encode()).unwrap(), sol);

        // StoreAllocRequest
        let req = StoreAllocRequest {
            pow: sol.clone(),
            ttl_secs: DEFAULT_TTL_SECS,
            delete_token_hash: [0x44; 32],
            declared_bytes: 2048,
            manifest_bytes: 128,
        };
        assert_eq!(StoreAllocRequest::decode(&req.encode()).unwrap(), req);

        // TTL bounds -> Field(2).
        let low_ttl = StoreAllocRequest {
            ttl_secs: MIN_TTL_SECS - 1,
            ..req.clone()
        };
        assert_eq!(
            StoreAllocRequest::decode(&low_ttl.encode()),
            Err(WireError::Field(2))
        );
        let high_ttl = StoreAllocRequest {
            ttl_secs: MAX_TTL_SECS + 1,
            ..req.clone()
        };
        assert_eq!(
            StoreAllocRequest::decode(&high_ttl.encode()),
            Err(WireError::Field(2))
        );
        // Oversized container -> Limit.
        let huge_container = StoreAllocRequest {
            declared_bytes: MAX_CONTAINER_BYTES + 1,
            ..req.clone()
        };
        assert_eq!(
            StoreAllocRequest::decode(&huge_container.encode()),
            Err(WireError::Limit("container size"))
        );
        // Undersized / oversized manifest -> Field(5) / Limit.
        let tiny_manifest = StoreAllocRequest {
            manifest_bytes: (MIN_ENCRYPTED_MANIFEST_BYTES as u64) - 1,
            ..req.clone()
        };
        assert_eq!(
            StoreAllocRequest::decode(&tiny_manifest.encode()),
            Err(WireError::Field(5))
        );
        let huge_manifest = StoreAllocRequest {
            manifest_bytes: (MAX_ENCRYPTED_MANIFEST_BYTES as u64) + 1,
            ..req.clone()
        };
        assert_eq!(
            StoreAllocRequest::decode(&huge_manifest.encode()),
            Err(WireError::Limit("manifest size"))
        );

        // StoreAllocResponse
        let resp = StoreAllocResponse {
            container_id: sample_id(),
            upload_token: [0x55; 32],
            expires_at: 1_800_604_800,
        };
        let decoded_resp = StoreAllocResponse::decode(&resp.encode()).unwrap();
        assert_eq!(decoded_resp.container_id, resp.container_id);
        assert_eq!(decoded_resp.upload_token, resp.upload_token);
        assert_eq!(decoded_resp.expires_at, resp.expires_at);
        assert!(!format!("{resp:?}").contains("85"));

        // AbuseReport
        for cat in [
            AbuseCategory::Malware,
            AbuseCategory::IllegalContent,
            AbuseCategory::Harassment,
            AbuseCategory::Spam,
            AbuseCategory::Other,
        ] {
            assert_eq!(AbuseCategory::parse(cat.as_str()), Some(cat));
            let rep = AbuseReport {
                category: cat,
                note: Some("brief note".to_owned()),
            };
            assert_eq!(AbuseReport::decode(&rep.encode()).unwrap(), rep);
        }
        assert_eq!(AbuseCategory::parse("unknown"), None);
        let long_note = AbuseReport {
            category: AbuseCategory::Spam,
            note: Some("a".repeat(MAX_ABUSE_NOTE_BYTES + 1)),
        };
        assert_eq!(
            AbuseReport::decode(&long_note.encode()),
            Err(WireError::Limit("abuse note"))
        );
        for bad_ch in [
            '\u{202E}', '\u{2028}', '\u{2029}', '\u{200B}', '\u{2060}', '\u{FEFF}',
        ] {
            let ctrl_note = AbuseReport {
                category: AbuseCategory::Spam,
                note: Some(format!("evil{bad_ch}note")),
            };
            assert_eq!(
                AbuseReport::decode(&ctrl_note.encode()),
                Err(WireError::Field(2))
            );
        }
        assert_eq!(
            sanitize_abuse_note("ok\x1b[31m\u{202E}\u{2028}\u{2029}\u{200B}\u{2060}\u{FEFF}!"),
            "ok[31m!"
        );

        // StoreErrorBody
        let err_body = StoreErrorBody {
            reason: "too many requests".to_owned(),
        };
        assert_eq!(
            StoreErrorBody::decode(&err_body.encode()).unwrap(),
            err_body
        );
        let long_err = StoreErrorBody {
            reason: "x".repeat(MAX_STORE_ERROR_BYTES + 1),
        };
        assert_eq!(
            StoreErrorBody::decode(&long_err.encode()),
            Err(WireError::Limit("error reason"))
        );
    }

    #[test]
    fn cbor_rejects_trailing_bytes_duplicate_keys_and_ignores_unknown_keys() {
        let err_body = StoreErrorBody {
            reason: "bad".to_owned(),
        };
        let mut with_trailing = err_body.encode();
        with_trailing.push(0x00);
        assert_eq!(StoreErrorBody::decode(&with_trailing), Err(WireError::Cbor));

        // Duplicate integer key 1 in CBOR map: {1: "a", 1: "b"} = A2 01 61 61 01 61 62
        let dup_map = [0xA2, 0x01, 0x61, b'a', 0x01, 0x61, b'b'];
        assert_eq!(StoreErrorBody::decode(&dup_map), Err(WireError::Shape));

        // Unknown key 99 is ignored.
        let mut enc = Encoder::with_capacity(16);
        enc.write_map_len(2);
        enc.write_uint(1);
        enc.write_text("ok");
        enc.write_uint(99);
        enc.write_uint(7);
        let with_unknown = enc.into_vec();
        assert_eq!(
            StoreErrorBody::decode(&with_unknown).unwrap(),
            StoreErrorBody {
                reason: "ok".to_owned()
            }
        );

        // Oversized control frame rejected before decode.
        let huge = vec![0u8; MAX_STORE_CONTROL_BYTES + 1];
        assert_eq!(
            PowChallenge::decode(&huge),
            Err(WireError::Limit("store message size"))
        );
        assert_eq!(
            StoreAllocRequest::decode(&huge),
            Err(WireError::Limit("store message size"))
        );
        assert_eq!(
            StoreAllocResponse::decode(&huge).unwrap_err(),
            WireError::Limit("store message size")
        );
        assert_eq!(
            AbuseReport::decode(&huge),
            Err(WireError::Limit("store message size"))
        );
        assert_eq!(
            StoreErrorBody::decode(&huge),
            Err(WireError::Limit("store message size"))
        );
    }
}
