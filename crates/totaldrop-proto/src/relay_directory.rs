// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Signed community relay directory wire format (deterministic CBOR).
//!
//! Community relays are strictly opt-in: this module parses and structurally
//! validates a signed directory without performing cryptography. Signature,
//! key-rotation, anti-rollback, and expiration checks live in
//! `totaldrop_core::relay_directory`.
//!
//! Wire layout (deterministic CBOR map with ascending unsigned integer keys):
//!
//! | Key | Field | Type |
//! | --- | --- | --- |
//! | `1` | `version` | unsigned integer (`1`) |
//! | `2` | `sequence` | unsigned integer (monotonically increasing) |
//! | `3` | `issued_at` | unsigned integer (Unix seconds) |
//! | `4` | `expires_at` | unsigned integer (Unix seconds, `> issued_at`) |
//! | `5` | `relays` | array of relay maps (`<= 64`) |
//! | `6` | `signer_key_id` | byte string (8 bytes) |
//! | `7` | `signature` | byte string (64 bytes, Ed25519) |
//!
//! Each entry in `relays` is a deterministic CBOR map:
//!
//! | Key | Field | Type |
//! | --- | --- | --- |
//! | `1` | `id` | text (`[a-z0-9-]`, 1..=32 bytes, no leading/trailing `-`) |
//! | `2` | `url` | text (public `wss://` endpoint URL) |
//! | `3` | `region` | text (1..=64 bytes, no control or Bidi characters) |
//! | `4` | `operator` | text (1..=64 bytes, no control or Bidi characters) |

use std::collections::HashSet;
use std::net::IpAddr;

use ciborium::Value;

/// Maximum encoded size of a community relay directory, in bytes (64 KiB).
pub const MAX_RELAY_DIRECTORY_BYTES: usize = 65_536;

/// Maximum number of community relays accepted in a single directory.
pub const MAX_COMMUNITY_RELAYS: usize = 64;

/// Supported community relay directory wire version.
pub const RELAY_DIRECTORY_VERSION: u64 = 1;

/// Domain-separation prefix prepended to the canonical payload before signing
/// and verifying [`RelayDirectory::signature`].
pub const RELAY_DIRECTORY_DOMAIN: &[u8] = b"totaldrop-relay-directory-v1\0";

/// Maximum length of a community relay identifier, in ASCII bytes.
pub const MAX_RELAY_ID_BYTES: usize = 32;

/// Maximum length of a community relay `region` or `operator` label, in UTF-8 bytes.
pub const MAX_RELAY_LABEL_BYTES: usize = 64;

/// Maximum length of a community relay `wss://` URL, in ASCII bytes.
pub const MAX_RELAY_URL_BYTES: usize = 256;

/// Maximum number of keys accepted in any CBOR map inside a directory.
const MAX_MAP_KEYS: usize = 64;

/// Maximum CBOR nesting depth accepted when decoding a directory.
const RECURSION_LIMIT: usize = 8;

/// Why a community relay directory could not be decoded or validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayDirectoryError {
    /// Input exceeds [`MAX_RELAY_DIRECTORY_BYTES`].
    TooLarge,
    /// Not well-formed CBOR, nested too deeply, or followed by trailing bytes.
    Cbor,
    /// Expected a CBOR map with unique keys within the map key limit.
    Shape,
    /// A required integer-keyed field is missing.
    Missing(u64),
    /// A field has the wrong CBOR type or byte length.
    Field(u64),
    /// Directory version does not equal [`RELAY_DIRECTORY_VERSION`].
    UnsupportedVersion(u64),
    /// Validity window is empty or inverted (`expires_at <= issued_at`).
    InvalidWindow,
    /// Directory lists more than [`MAX_COMMUNITY_RELAYS`] relays.
    TooManyRelays,
    /// A relay identifier is empty, too long, or outside `[a-z0-9-]` without leading/trailing `-`.
    InvalidId,
    /// Two relay entries share the same identifier.
    DuplicateId,
    /// A relay URL is not a valid public `wss://` endpoint.
    InvalidUrl,
    /// A relay `region` or `operator` label is empty, too long, or contains control/Bidi chars.
    InvalidLabel,
}

impl core::fmt::Display for RelayDirectoryError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RelayDirectoryError::TooLarge => write!(
                f,
                "relay directory exceeds {MAX_RELAY_DIRECTORY_BYTES} bytes"
            ),
            RelayDirectoryError::Cbor => f.write_str("malformed CBOR in relay directory"),
            RelayDirectoryError::Shape => {
                f.write_str("relay directory map has invalid structure or duplicate keys")
            }
            RelayDirectoryError::Missing(k) => {
                write!(f, "required relay directory field {k} is missing")
            }
            RelayDirectoryError::Field(k) => {
                write!(f, "relay directory field {k} has an invalid type or length")
            }
            RelayDirectoryError::UnsupportedVersion(v) => {
                write!(f, "unsupported relay directory version {v}")
            }
            RelayDirectoryError::InvalidWindow => {
                f.write_str("relay directory expires_at must be strictly greater than issued_at")
            }
            RelayDirectoryError::TooManyRelays => write!(
                f,
                "relay directory exceeds {MAX_COMMUNITY_RELAYS} community relays"
            ),
            RelayDirectoryError::InvalidId => f.write_str("community relay identifier is invalid"),
            RelayDirectoryError::DuplicateId => {
                f.write_str("relay directory contains duplicate relay identifiers")
            }
            RelayDirectoryError::InvalidUrl => {
                f.write_str("community relay URL must be a valid public wss:// address")
            }
            RelayDirectoryError::InvalidLabel => {
                f.write_str("community relay region or operator label is invalid")
            }
        }
    }
}

impl std::error::Error for RelayDirectoryError {}

/// A single community-operated relay entry inside a [`RelayDirectory`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunityRelay {
    /// Field 1: stable lowercase ASCII identifier (`[a-z0-9-]`, 1..=32 bytes).
    pub id: String,
    /// Field 2: canonical public `wss://` relay endpoint URL.
    pub url: String,
    /// Field 3: human-readable geographic region label (1..=64 UTF-8 bytes).
    pub region: String,
    /// Field 4: human-readable operator label (1..=64 UTF-8 bytes).
    pub operator: String,
}

impl CommunityRelay {
    fn to_value(&self) -> Value {
        let fields = vec![
            (1, text(&self.id)),
            (2, text(&self.url)),
            (3, text(&self.region)),
            (4, text(&self.operator)),
        ];
        Value::Map(fields.into_iter().map(|(k, v)| (int(k), v)).collect())
    }

    fn from_value(value: Value) -> Result<Self, RelayDirectoryError> {
        let f = value_to_map(value)?;
        let id = f.text(1)?.to_owned();
        let url = f.text(2)?.to_owned();
        let region = f.text(3)?.to_owned();
        let operator = f.text(4)?.to_owned();
        let relay = Self {
            id,
            url,
            region,
            operator,
        };
        relay.validate()?;
        Ok(relay)
    }

    /// Validate all fields of this relay entry against directory rules.
    pub fn validate(&self) -> Result<(), RelayDirectoryError> {
        validate_relay_id(&self.id)?;
        validate_relay_url(&self.url)?;
        validate_label(&self.region)?;
        validate_label(&self.operator)?;
        Ok(())
    }
}

/// A signed directory of community-operated relays.
///
/// [`RelayDirectory::decode`] enforces wire limits, canonical structure, unique
/// identifiers, public `wss://` URLs, and sanitized labels, but does not verify
/// [`RelayDirectory::signature`]. Callers must verify the signature, sequence
/// number, and validity window via `totaldrop_core::relay_directory`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayDirectory {
    /// Field 1: directory format version; must equal [`RELAY_DIRECTORY_VERSION`].
    pub version: u64,
    /// Field 2: monotonically increasing sequence number for anti-rollback.
    pub sequence: u64,
    /// Field 3: issuance time, seconds since the Unix epoch.
    pub issued_at: u64,
    /// Field 4: expiration time, seconds since the Unix epoch (`> issued_at`).
    pub expires_at: u64,
    /// Field 5: community relay entries (at most [`MAX_COMMUNITY_RELAYS`]).
    pub relays: Vec<CommunityRelay>,
    /// Field 6: 8-byte identifier of the Ed25519 directory signing key.
    pub signer_key_id: [u8; 8],
    /// Field 7: 64-byte Ed25519 signature over [`RelayDirectory::signed_bytes`].
    pub signature: [u8; 64],
}

impl RelayDirectory {
    fn body_fields(&self) -> Vec<(u64, Value)> {
        vec![
            (1, int(self.version)),
            (2, int(self.sequence)),
            (3, int(self.issued_at)),
            (4, int(self.expires_at)),
            (
                5,
                Value::Array(self.relays.iter().map(CommunityRelay::to_value).collect()),
            ),
            (6, bytes(&self.signer_key_id)),
        ]
    }

    /// Validate directory metadata and all relay entries (everything except the
    /// cryptographic signature and wall-clock time).
    pub fn validate(&self) -> Result<(), RelayDirectoryError> {
        if self.version != RELAY_DIRECTORY_VERSION {
            return Err(RelayDirectoryError::UnsupportedVersion(self.version));
        }
        if self.expires_at <= self.issued_at {
            return Err(RelayDirectoryError::InvalidWindow);
        }
        if self.relays.len() > MAX_COMMUNITY_RELAYS {
            return Err(RelayDirectoryError::TooManyRelays);
        }
        let mut seen_ids = HashSet::with_capacity(self.relays.len());
        for relay in &self.relays {
            relay.validate()?;
            if !seen_ids.insert(relay.id.as_str()) {
                return Err(RelayDirectoryError::DuplicateId);
            }
        }
        Ok(())
    }

    /// Domain-separated canonical bytes covered by [`RelayDirectory::signature`]:
    /// [`RELAY_DIRECTORY_DOMAIN`] followed by the deterministic CBOR map of
    /// fields 1–6 (every field except `signature`).
    ///
    /// Recomputed from parsed fields so non-canonical wire encodings or ignored
    /// unknown keys cannot affect signature verification.
    pub fn signed_bytes(&self) -> Vec<u8> {
        let payload = encode_map(self.body_fields());
        let mut out =
            Vec::with_capacity(RELAY_DIRECTORY_DOMAIN.len().saturating_add(payload.len()));
        out.extend_from_slice(RELAY_DIRECTORY_DOMAIN);
        out.extend_from_slice(&payload);
        out
    }

    /// Deterministic CBOR encoding of all seven fields in ascending integer-key order.
    pub fn encode(&self) -> Vec<u8> {
        let mut fields = self.body_fields();
        fields.push((7, bytes(&self.signature)));
        encode_map(fields)
    }

    /// Strict decoding and structural validation. Does not verify the signature.
    pub fn decode(input: &[u8]) -> Result<Self, RelayDirectoryError> {
        if input.len() > MAX_RELAY_DIRECTORY_BYTES {
            return Err(RelayDirectoryError::TooLarge);
        }
        let mut f = decode_map(input)?;
        let version = f.u64(1)?;
        if version != RELAY_DIRECTORY_VERSION {
            return Err(RelayDirectoryError::UnsupportedVersion(version));
        }
        let sequence = f.u64(2)?;
        let issued_at = f.u64(3)?;
        let expires_at = f.u64(4)?;
        if expires_at <= issued_at {
            return Err(RelayDirectoryError::InvalidWindow);
        }
        let raw_relays = f.list(5)?;
        if raw_relays.len() > MAX_COMMUNITY_RELAYS {
            return Err(RelayDirectoryError::TooManyRelays);
        }
        let mut relays = Vec::with_capacity(raw_relays.len());
        let mut seen_ids = HashSet::with_capacity(raw_relays.len());
        for raw_relay in raw_relays {
            let relay = CommunityRelay::from_value(raw_relay)?;
            if !seen_ids.insert(relay.id.clone()) {
                return Err(RelayDirectoryError::DuplicateId);
            }
            relays.push(relay);
        }
        let signer_key_id = f.array(6)?;
        let signature = f.array(7)?;
        Ok(Self {
            version,
            sequence,
            issued_at,
            expires_at,
            relays,
            signer_key_id,
            signature,
        })
    }
}

// ---------------------------------------------------------------------------
// CBOR helpers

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

fn decode_map(input: &[u8]) -> Result<Fields, RelayDirectoryError> {
    let mut reader = input;
    let value: Value = ciborium::de::from_reader_with_recursion_limit(&mut reader, RECURSION_LIMIT)
        .map_err(|_| RelayDirectoryError::Cbor)?;
    if !reader.is_empty() {
        return Err(RelayDirectoryError::Cbor);
    }
    value_to_map(value)
}

fn value_to_map(value: Value) -> Result<Fields, RelayDirectoryError> {
    let Value::Map(entries) = value else {
        return Err(RelayDirectoryError::Shape);
    };
    if entries.len() > MAX_MAP_KEYS {
        return Err(RelayDirectoryError::Shape);
    }
    let mut fields: Vec<(u64, Value)> = Vec::with_capacity(entries.len());
    let mut seen_u64 = HashSet::with_capacity(entries.len());
    let mut seen_other: HashSet<Vec<u8>> = HashSet::new();
    for (k, v) in entries {
        if let Value::Integer(i) = k
            && let Ok(key) = u64::try_from(i)
        {
            if !seen_u64.insert(key) {
                return Err(RelayDirectoryError::Shape);
            }
            fields.push((key, v));
        } else {
            // Unknown non-integer (or negative integer) keys are ignored safely,
            // while duplicate keys are still rejected.
            let mut key_bytes = Vec::new();
            ciborium::into_writer(&k, &mut key_bytes).map_err(|_| RelayDirectoryError::Cbor)?;
            if !seen_other.insert(key_bytes) {
                return Err(RelayDirectoryError::Shape);
            }
        }
    }
    Ok(Fields(fields))
}

struct Fields(Vec<(u64, Value)>);

impl Fields {
    fn get(&self, key: u64) -> Option<&Value> {
        self.0.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    fn take(&mut self, key: u64) -> Option<Value> {
        let pos = self.0.iter().position(|(k, _)| *k == key)?;
        Some(self.0.swap_remove(pos).1)
    }

    fn u64(&self, key: u64) -> Result<u64, RelayDirectoryError> {
        match self.get(key) {
            None => Err(RelayDirectoryError::Missing(key)),
            Some(Value::Integer(i)) => {
                u64::try_from(*i).map_err(|_| RelayDirectoryError::Field(key))
            }
            Some(_) => Err(RelayDirectoryError::Field(key)),
        }
    }

    fn text(&self, key: u64) -> Result<&str, RelayDirectoryError> {
        match self.get(key) {
            None => Err(RelayDirectoryError::Missing(key)),
            Some(Value::Text(t)) => Ok(t),
            Some(_) => Err(RelayDirectoryError::Field(key)),
        }
    }

    fn bytes(&self, key: u64) -> Result<&[u8], RelayDirectoryError> {
        match self.get(key) {
            None => Err(RelayDirectoryError::Missing(key)),
            Some(Value::Bytes(b)) => Ok(b),
            Some(_) => Err(RelayDirectoryError::Field(key)),
        }
    }

    fn array<const N: usize>(&self, key: u64) -> Result<[u8; N], RelayDirectoryError> {
        self.bytes(key)?
            .try_into()
            .map_err(|_| RelayDirectoryError::Field(key))
    }

    fn list(&mut self, key: u64) -> Result<Vec<Value>, RelayDirectoryError> {
        match self.take(key) {
            None => Err(RelayDirectoryError::Missing(key)),
            Some(Value::Array(a)) => Ok(a),
            Some(_) => Err(RelayDirectoryError::Field(key)),
        }
    }
}

// ---------------------------------------------------------------------------
// Field validation

fn validate_relay_id(id: &str) -> Result<(), RelayDirectoryError> {
    if id.is_empty()
        || id.len() > MAX_RELAY_ID_BYTES
        || id.starts_with('-')
        || id.ends_with('-')
        || !id
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
    {
        return Err(RelayDirectoryError::InvalidId);
    }
    Ok(())
}

fn is_forbidden_label_char(c: char) -> bool {
    if c.is_control() {
        return true;
    }
    let code = u32::from(c);
    matches!(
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
    ) || (0xFDD0..=0xFDEF).contains(&code)
        || (code & 0xFFFE) == 0xFFFE
}

fn validate_label(label: &str) -> Result<(), RelayDirectoryError> {
    if label.is_empty()
        || label.len() > MAX_RELAY_LABEL_BYTES
        || label.trim().is_empty()
        || label.chars().any(is_forbidden_label_char)
    {
        return Err(RelayDirectoryError::InvalidLabel);
    }
    Ok(())
}

/// Validate a public community relay endpoint URL.
///
/// Requires exact lowercase `wss://`, a canonical lowercase public FQDN
/// (no raw IP literals, no `localhost`, `.localhost`, `.local`, `.internal`,
/// `.localdomain`, or `.arpa` hostnames), optional non-zero port without
/// leading zeros, optional clean path segments without dot-segments or empty
/// segments, and no userinfo, query string, fragment, or backslashes.
pub fn validate_relay_url(url: &str) -> Result<(), RelayDirectoryError> {
    if url.is_empty()
        || url.len() > MAX_RELAY_URL_BYTES
        || !url.bytes().all(|b| (0x21..=0x7E).contains(&b))
    {
        return Err(RelayDirectoryError::InvalidUrl);
    }
    let rest = url
        .strip_prefix("wss://")
        .ok_or(RelayDirectoryError::InvalidUrl)?;
    if rest.contains('?') || rest.contains('#') || rest.contains('\\') {
        return Err(RelayDirectoryError::InvalidUrl);
    }
    let (authority, path) = match rest.find('/') {
        Some(idx) => {
            let (a, p) = rest.split_at(idx);
            (a, p)
        }
        None => (rest, ""),
    };
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains('[')
        || authority.contains(']')
    {
        return Err(RelayDirectoryError::InvalidUrl);
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => {
            if p.contains(':') {
                return Err(RelayDirectoryError::InvalidUrl);
            }
            (h, Some(p))
        }
        None => (authority, None),
    };
    if let Some(p) = port {
        validate_port(p)?;
    }
    validate_public_hostname(host)?;
    validate_url_path(path)?;
    Ok(())
}

fn validate_port(port: &str) -> Result<(), RelayDirectoryError> {
    if port.is_empty()
        || port.starts_with('0')
        || !port.bytes().all(|b| b.is_ascii_digit())
        || port.parse::<u16>().ok().filter(|p| *p > 0).is_none()
    {
        return Err(RelayDirectoryError::InvalidUrl);
    }
    Ok(())
}

fn validate_public_hostname(host: &str) -> Result<(), RelayDirectoryError> {
    if host.is_empty()
        || host.len() > 253
        || host.starts_with('.')
        || host.ends_with('.')
        || host.parse::<IpAddr>().is_ok()
    {
        return Err(RelayDirectoryError::InvalidUrl);
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return Err(RelayDirectoryError::InvalidUrl);
    }
    for label in &labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
        {
            return Err(RelayDirectoryError::InvalidUrl);
        }
    }
    let tld = labels.last().copied().unwrap_or("");
    let valid_tld = (tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_lowercase()))
        || (tld.starts_with("xn--") && tld.len() > 4);
    if !valid_tld {
        return Err(RelayDirectoryError::InvalidUrl);
    }
    if matches!(
        tld,
        "localhost" | "local" | "internal" | "localdomain" | "arpa"
    ) {
        return Err(RelayDirectoryError::InvalidUrl);
    }
    Ok(())
}

fn validate_url_path(path: &str) -> Result<(), RelayDirectoryError> {
    if path.is_empty() {
        return Ok(());
    }
    let rest = path
        .strip_prefix('/')
        .ok_or(RelayDirectoryError::InvalidUrl)?;
    if rest.is_empty() {
        return Err(RelayDirectoryError::InvalidUrl);
    }
    for segment in rest.split('/') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || !segment.bytes().all(|b| {
                matches!(
                    b,
                    b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~'
                )
            })
        {
            return Err(RelayDirectoryError::InvalidUrl);
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;

    fn sample_relay(id: &str) -> CommunityRelay {
        CommunityRelay {
            id: id.to_owned(),
            url: format!("wss://{id}.relay.example.org/v0/relay"),
            region: "EU Central (Frankfurt)".to_owned(),
            operator: "Example Foundation".to_owned(),
        }
    }

    fn sample_directory() -> RelayDirectory {
        RelayDirectory {
            version: RELAY_DIRECTORY_VERSION,
            sequence: 7,
            issued_at: 1_770_000_000,
            expires_at: 1_770_086_400,
            relays: vec![sample_relay("eu-fra-1"), sample_relay("us-nyc-2")],
            signer_key_id: [1, 2, 3, 4, 5, 6, 7, 8],
            signature: [0xAB; 64],
        }
    }

    fn raw_encode(value: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        ciborium::into_writer(value, &mut out).unwrap();
        out
    }

    #[test]
    fn valid_directory_round_trips_deterministically() {
        let dir = sample_directory();
        let bytes = dir.encode();
        let decoded = RelayDirectory::decode(&bytes).unwrap();
        assert_eq!(decoded, dir);
        assert_eq!(decoded.encode(), bytes);
        assert!(decoded.signed_bytes().starts_with(RELAY_DIRECTORY_DOMAIN));
        assert_eq!(decoded.signed_bytes(), dir.signed_bytes());
        assert!(decoded.validate().is_ok());

        // Changing signature does not change signed_bytes; changing any other field does.
        let mut other_sig = dir.clone();
        other_sig.signature = [0xCD; 64];
        assert_eq!(other_sig.signed_bytes(), dir.signed_bytes());

        let mut other_seq = dir.clone();
        other_seq.sequence = 8;
        assert_ne!(other_seq.signed_bytes(), dir.signed_bytes());

        let mut other_key_id = dir.clone();
        other_key_id.signer_key_id = [9; 8];
        assert_ne!(other_key_id.signed_bytes(), dir.signed_bytes());
    }

    #[test]
    fn empty_relay_list_and_optional_port_or_bare_host_url_are_valid() {
        let mut dir = sample_directory();
        dir.relays = vec![
            CommunityRelay {
                id: "a".to_owned(),
                url: "wss://relay.example.org".to_owned(),
                region: "Zürich".to_owned(),
                operator: "Örnek Topluluk".to_owned(),
            },
            CommunityRelay {
                id: "jp-tok-1".to_owned(),
                url: "wss://relay.xn--p1ai:8443/v0/relay_1.0~beta".to_owned(),
                region: "東京".to_owned(),
                operator: "Community Ops".to_owned(),
            },
        ];
        assert_eq!(RelayDirectory::decode(&dir.encode()), Ok(dir.clone()));

        dir.relays.clear();
        assert_eq!(RelayDirectory::decode(&dir.encode()), Ok(dir));
    }

    #[test]
    fn rejects_too_large_before_parsing() {
        let huge = vec![0u8; MAX_RELAY_DIRECTORY_BYTES + 1];
        assert_eq!(
            RelayDirectory::decode(&huge),
            Err(RelayDirectoryError::TooLarge)
        );
    }

    #[test]
    fn rejects_malformed_cbor_trailing_bytes_and_excessive_recursion() {
        // Malformed CBOR.
        assert_eq!(
            RelayDirectory::decode(&[0xFF]),
            Err(RelayDirectoryError::Cbor)
        );
        // Trailing byte after valid directory.
        let mut trailing = sample_directory().encode();
        trailing.push(0x00);
        assert_eq!(
            RelayDirectory::decode(&trailing),
            Err(RelayDirectoryError::Cbor)
        );
        // Deeply nested CBOR exceeds RECURSION_LIMIT.
        let mut nested = vec![0x81; RECURSION_LIMIT + 4];
        nested.push(0x00);
        assert_eq!(
            RelayDirectory::decode(&nested),
            Err(RelayDirectoryError::Cbor)
        );
    }

    #[test]
    fn rejects_bad_shape_duplicate_keys_and_map_key_limit() {
        // Top level is an array, not a map.
        let not_map = raw_encode(&Value::Array(vec![]));
        assert_eq!(
            RelayDirectory::decode(&not_map),
            Err(RelayDirectoryError::Shape)
        );

        // Duplicate integer key (key 1 twice).
        let dup_int = raw_encode(&Value::Map(vec![
            (int(1), int(1)),
            (int(1), int(1)),
            (int(2), int(1)),
            (int(3), int(10)),
            (int(4), int(20)),
            (int(5), Value::Array(vec![])),
            (int(6), bytes(&[0u8; 8])),
            (int(7), bytes(&[0u8; 64])),
        ]));
        assert_eq!(
            RelayDirectory::decode(&dup_int),
            Err(RelayDirectoryError::Shape)
        );

        // Duplicate non-integer key is rejected.
        let dup_text = raw_encode(&Value::Map(vec![
            (int(1), int(1)),
            (int(2), int(1)),
            (int(3), int(10)),
            (int(4), int(20)),
            (int(5), Value::Array(vec![])),
            (int(6), bytes(&[0u8; 8])),
            (int(7), bytes(&[0u8; 64])),
            (text("extra"), int(1)),
            (text("extra"), int(2)),
        ]));
        assert_eq!(
            RelayDirectory::decode(&dup_text),
            Err(RelayDirectoryError::Shape)
        );

        // Single unknown non-integer and negative-integer keys are ignored safely.
        let with_unknown = raw_encode(&Value::Map(vec![
            (int(1), int(1)),
            (int(2), int(1)),
            (int(3), int(10)),
            (int(4), int(20)),
            (int(5), Value::Array(vec![])),
            (int(6), bytes(&[0u8; 8])),
            (int(7), bytes(&[0u8; 64])),
            (text("future_ext"), text("ignored")),
            (Value::Integer((-1).into()), int(99)),
        ]));
        let decoded = RelayDirectory::decode(&with_unknown).unwrap();
        assert_eq!(decoded.sequence, 1);

        // Too many map keys (> MAX_MAP_KEYS).
        let too_many_keys: Vec<(Value, Value)> = (1..=(MAX_MAP_KEYS as u64 + 1))
            .map(|k| (int(k), int(0)))
            .collect();
        assert_eq!(
            RelayDirectory::decode(&raw_encode(&Value::Map(too_many_keys))),
            Err(RelayDirectoryError::Shape)
        );

        // Relay entry is not a map.
        let bad_relay_shape = raw_encode(&Value::Map(vec![
            (int(1), int(1)),
            (int(2), int(1)),
            (int(3), int(10)),
            (int(4), int(20)),
            (int(5), Value::Array(vec![text("not-a-map")])),
            (int(6), bytes(&[0u8; 8])),
            (int(7), bytes(&[0u8; 64])),
        ]));
        assert_eq!(
            RelayDirectory::decode(&bad_relay_shape),
            Err(RelayDirectoryError::Shape)
        );
    }

    #[test]
    fn rejects_missing_and_wrongly_typed_fields() {
        let base_fields = || {
            vec![
                (1u64, int(1)),
                (2, int(1)),
                (3, int(100)),
                (4, int(200)),
                (5, Value::Array(vec![])),
                (6, bytes(&[0u8; 8])),
                (7, bytes(&[0u8; 64])),
            ]
        };

        for missing in 1u64..=7 {
            let entries: Vec<(Value, Value)> = base_fields()
                .into_iter()
                .filter(|(k, _)| *k != missing)
                .map(|(k, v)| (int(k), v))
                .collect();
            assert_eq!(
                RelayDirectory::decode(&raw_encode(&Value::Map(entries))),
                Err(RelayDirectoryError::Missing(missing)),
                "missing field {missing}"
            );
        }

        // Wrong types or wrong fixed byte lengths.
        let bad_cases: Vec<(u64, Value)> = vec![
            (1, text("one")),
            (2, Value::Integer((-5).into())),
            (3, text("now")),
            (4, Value::Bool(true)),
            (5, text("not-an-array")),
            (6, bytes(&[0u8; 7])),
            (6, text("not-bytes")),
            (7, bytes(&[0u8; 63])),
        ];
        for (key, bad_val) in bad_cases {
            let entries: Vec<(Value, Value)> = base_fields()
                .into_iter()
                .map(|(k, v)| (int(k), if k == key { bad_val.clone() } else { v }))
                .collect();
            assert_eq!(
                RelayDirectory::decode(&raw_encode(&Value::Map(entries))),
                Err(RelayDirectoryError::Field(key)),
                "bad field {key}"
            );
        }

        // Missing relay entry field.
        let incomplete_relay = Value::Map(vec![
            (int(1), text("eu-1")),
            (int(2), text("wss://relay.example.org/v0/relay")),
            (int(3), text("EU")),
        ]);
        let entries: Vec<(Value, Value)> = base_fields()
            .into_iter()
            .map(|(k, v)| {
                (
                    int(k),
                    if k == 5 {
                        Value::Array(vec![incomplete_relay.clone()])
                    } else {
                        v
                    },
                )
            })
            .collect();
        assert_eq!(
            RelayDirectory::decode(&raw_encode(&Value::Map(entries))),
            Err(RelayDirectoryError::Missing(4))
        );

        // Wrong type inside relay entry.
        let bad_relay_type = Value::Map(vec![
            (int(1), int(42)),
            (int(2), text("wss://relay.example.org/v0/relay")),
            (int(3), text("EU")),
            (int(4), text("Op")),
        ]);
        let entries: Vec<(Value, Value)> = base_fields()
            .into_iter()
            .map(|(k, v)| {
                (
                    int(k),
                    if k == 5 {
                        Value::Array(vec![bad_relay_type.clone()])
                    } else {
                        v
                    },
                )
            })
            .collect();
        assert_eq!(
            RelayDirectory::decode(&raw_encode(&Value::Map(entries))),
            Err(RelayDirectoryError::Field(1))
        );
    }

    #[test]
    fn rejects_unsupported_version() {
        for v in [0u64, 2, 99] {
            let mut dir = sample_directory();
            dir.version = v;
            assert_eq!(
                dir.validate(),
                Err(RelayDirectoryError::UnsupportedVersion(v))
            );
            assert_eq!(
                RelayDirectory::decode(&dir.encode()),
                Err(RelayDirectoryError::UnsupportedVersion(v))
            );
        }
    }

    #[test]
    fn rejects_invalid_validity_window() {
        let mut equal = sample_directory();
        equal.expires_at = equal.issued_at;
        assert_eq!(equal.validate(), Err(RelayDirectoryError::InvalidWindow));
        assert_eq!(
            RelayDirectory::decode(&equal.encode()),
            Err(RelayDirectoryError::InvalidWindow)
        );

        let mut inverted = sample_directory();
        inverted.expires_at = inverted.issued_at - 1;
        assert_eq!(
            RelayDirectory::decode(&inverted.encode()),
            Err(RelayDirectoryError::InvalidWindow)
        );
    }

    #[test]
    fn rejects_too_many_relays() {
        let mut dir = sample_directory();
        dir.relays = (0..=MAX_COMMUNITY_RELAYS)
            .map(|i| sample_relay(&format!("relay-{i}")))
            .collect();
        assert_eq!(dir.validate(), Err(RelayDirectoryError::TooManyRelays));
        assert_eq!(
            RelayDirectory::decode(&dir.encode()),
            Err(RelayDirectoryError::TooManyRelays)
        );
    }

    #[test]
    fn rejects_invalid_and_duplicate_relay_ids() {
        let long_id = "a".repeat(MAX_RELAY_ID_BYTES + 1);
        for bad in [
            "",
            "-leading",
            "trailing-",
            "UpperCase",
            "bad_underscore",
            "bad.dot",
            "bad space",
            "bad/slash",
            "bad\u{202E}id",
            long_id.as_str(),
        ] {
            let mut dir = sample_directory();
            dir.relays = vec![CommunityRelay {
                id: bad.to_owned(),
                ..sample_relay("ok")
            }];
            assert_eq!(
                RelayDirectory::decode(&dir.encode()),
                Err(RelayDirectoryError::InvalidId),
                "id {bad:?}"
            );
        }

        let mut dup = sample_directory();
        dup.relays = vec![sample_relay("eu-fra-1"), sample_relay("eu-fra-1")];
        assert_eq!(dup.validate(), Err(RelayDirectoryError::DuplicateId));
        assert_eq!(
            RelayDirectory::decode(&dup.encode()),
            Err(RelayDirectoryError::DuplicateId)
        );
    }

    #[test]
    fn rejects_invalid_and_non_public_relay_urls() {
        let long_url = format!(
            "wss://relay.example.org/{}",
            "a".repeat(MAX_RELAY_URL_BYTES)
        );
        let long_label = format!("wss://{}.example.org/v0/relay", "a".repeat(64));
        for bad in [
            "",
            "ws://relay.example.org/v0/relay",
            "https://relay.example.org/v0/relay",
            "WSS://relay.example.org/v0/relay",
            "wss://",
            "wss:///v0/relay",
            "wss://user@relay.example.org/v0/relay",
            "wss://user:pass@relay.example.org/v0/relay",
            "wss://relay.example.org/v0/relay?token=1",
            "wss://relay.example.org/v0/relay#frag",
            "wss://relay.example.org\\@evil.org/v0/relay",
            "wss://127.0.0.1/v0/relay",
            "wss://192.0.2.10:443/v0/relay",
            "wss://[::1]/v0/relay",
            "wss://[2001:db8::1]:443/v0/relay",
            "wss://2130706433/v0/relay",
            "wss://127.1/v0/relay",
            "wss://0x7f.0.0.1/v0/relay",
            "wss://localhost/v0/relay",
            "wss://relay.localhost/v0/relay",
            "wss://relay.local/v0/relay",
            "wss://relay.internal/v0/relay",
            "wss://relay.localdomain/v0/relay",
            "wss://relay.home.arpa/v0/relay",
            "wss://intranet/v0/relay",
            "wss://relay.example.org./v0/relay",
            "wss://.relay.example.org/v0/relay",
            "wss://Relay.Example.org/v0/relay",
            "wss://-bad.example.org/v0/relay",
            "wss://bad-.example.org/v0/relay",
            "wss://relay.example.org:0/v0/relay",
            "wss://relay.example.org:0443/v0/relay",
            "wss://relay.example.org:65536/v0/relay",
            "wss://relay.example.org:/v0/relay",
            "wss://relay.example.org:443:443/v0/relay",
            "wss://relay.example.org/",
            "wss://relay.example.org/v0/relay/",
            "wss://relay.example.org//v0/relay",
            "wss://relay.example.org/v0/./relay",
            "wss://relay.example.org/v0/../relay",
            "wss://relay.example.org/v0/rel%20ay",
            "wss://relay.example.org/v0/relay\n",
            "wss://relay.example.org/v0/relay with space",
            long_url.as_str(),
            long_label.as_str(),
        ] {
            let mut dir = sample_directory();
            dir.relays = vec![CommunityRelay {
                url: bad.to_owned(),
                ..sample_relay("eu-1")
            }];
            assert_eq!(
                RelayDirectory::decode(&dir.encode()),
                Err(RelayDirectoryError::InvalidUrl),
                "url {bad:?}"
            );
        }
    }

    #[test]
    fn rejects_invalid_control_and_bidi_labels() {
        let too_long = "x".repeat(MAX_RELAY_LABEL_BYTES + 1);
        for bad in [
            "",
            "   ",
            too_long.as_str(),
            "EU\x00Central",
            "EU\nCentral",
            "EU\x1b[31mRed",
            "EU\x7fDel",
            "EU\u{0085}Nel",
            "EU\u{009B}Csi",
            "EU\u{00AD}SoftHyphen",
            "EU\u{034F}CgJ",
            "EU\u{061C}Alm",
            "EU\u{180E}Mvs",
            "EU\u{200B}Zwsp",
            "EU\u{200C}Zwnj",
            "EU\u{200D}Zwj",
            "EU\u{200E}Lrm",
            "EU\u{200F}Rlm",
            "EU\u{2028}LineSep",
            "EU\u{2029}ParaSep",
            "EU\u{202A}Lre",
            "EU\u{202E}Rlo",
            "EU\u{2060}WordJoiner",
            "EU\u{2064}InvisiblePlus",
            "EU\u{2066}Lri",
            "EU\u{2069}Pdi",
            "EU\u{FDD0}Nonchar",
            "EU\u{FEFF}Bom",
            "EU\u{FFFF}Nonchar",
            "EU\u{E0041}TagA",
        ] {
            let mut dir_region = sample_directory();
            dir_region.relays[0].region = bad.to_owned();
            assert_eq!(
                RelayDirectory::decode(&dir_region.encode()),
                Err(RelayDirectoryError::InvalidLabel),
                "region {bad:?}"
            );

            let mut dir_op = sample_directory();
            dir_op.relays[0].operator = bad.to_owned();
            assert_eq!(
                RelayDirectory::decode(&dir_op.encode()),
                Err(RelayDirectoryError::InvalidLabel),
                "operator {bad:?}"
            );
        }
    }

    #[test]
    fn error_display_messages_are_non_empty_and_clean() {
        let all = [
            RelayDirectoryError::TooLarge,
            RelayDirectoryError::Cbor,
            RelayDirectoryError::Shape,
            RelayDirectoryError::Missing(1),
            RelayDirectoryError::Field(2),
            RelayDirectoryError::UnsupportedVersion(9),
            RelayDirectoryError::InvalidWindow,
            RelayDirectoryError::TooManyRelays,
            RelayDirectoryError::InvalidId,
            RelayDirectoryError::DuplicateId,
            RelayDirectoryError::InvalidUrl,
            RelayDirectoryError::InvalidLabel,
        ];
        for err in all {
            let msg = err.to_string();
            assert!(!msg.is_empty(), "{err:?}");
            assert!(!msg.chars().any(char::is_control), "{msg:?}");
        }
    }
}
