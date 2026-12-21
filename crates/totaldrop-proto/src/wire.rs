// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Wire formats: every protocol message is a CBOR map with small integer
//! keys in deterministic encoding (spec section 2). Receivers ignore unknown
//! keys, reject duplicate keys, and reject trailing bytes.
//!
//! Each message type here has `encode` (always deterministic) and `decode`
//! (strict about what it needs, lenient about what it does not know).

use zeroize::Zeroize;

use crate::cbor::{Decoder, Encoder, MapIndex, RECURSION_LIMIT};

/// Maximum encoded size of a [`Control`] message: 16 MiB manifest plus 1 KiB
/// envelope headroom, matching `totaldrop_crypto::channel::MAX_SESSION_MESSAGE` (#767).
pub const MAX_CONTROL_MESSAGE: usize = crate::limits::MAX_MANIFEST_BYTES + 1024;

/// Why a message could not be decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    /// Not well-formed CBOR, nested too deeply, or followed by extra bytes.
    Cbor,
    /// The top level is not a map, or a map key appeared twice.
    Shape,
    /// A required field is missing.
    Missing(u64),
    /// A field has the wrong type or an impossible value.
    Field(u64),
    /// The message type (key 0) is not one this side understands here.
    UnknownType(String),
    /// A protocol limit (spec section 11) was exceeded.
    Limit(&'static str),
}

impl core::fmt::Display for WireError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            WireError::Cbor => f.write_str("malformed CBOR"),
            WireError::Shape => f.write_str("message is not a map with unique keys"),
            WireError::Missing(k) => write!(f, "required field {k} is missing"),
            WireError::Field(k) => write!(f, "field {k} has an invalid value"),
            WireError::UnknownType(t) => write!(f, "unexpected message type {t:?}"),
            WireError::Limit(what) => write!(f, "limit exceeded: {what}"),
        }
    }
}

impl std::error::Error for WireError {}

// ---------------------------------------------------------------------------
// Rendezvous (spec section 5)

/// How a client leaves a mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    /// The transfer was set up.
    Happy,
    /// The other side never came.
    Lonely,
    /// Key confirmation failed: wrong code or an attack.
    Scary,
}

impl Mood {
    fn as_str(self) -> &'static str {
        match self {
            Mood::Happy => "happy",
            Mood::Lonely => "lonely",
            Mood::Scary => "scary",
        }
    }

    fn parse(s: &str, key: u64) -> Result<Self, WireError> {
        match s {
            "happy" => Ok(Mood::Happy),
            "lonely" => Ok(Mood::Lonely),
            "scary" => Ok(Mood::Scary),
            _ => Err(WireError::Field(key)),
        }
    }
}

/// A message from a client to the rendezvous server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientMessage {
    /// `ALLOCATE`: ask for a free nameplate.
    Allocate,
    /// `CLAIM(nameplate)`: join the mailbox.
    Claim {
        /// The nameplate from the code.
        nameplate: u32,
        /// The allocator token from `allocated`. Only the allocator has it,
        /// and the first claim must carry it.
        token: Option<[u8; 16]>,
    },
    /// `ADD(phase, body)`: post an opaque message to the other side.
    Add {
        /// Phase name, for example `pake`.
        phase: String,
        /// Opaque body; encrypted for every phase after `pake`.
        body: Vec<u8>,
    },
    /// `CLOSE(mood)`: leave the mailbox.
    Close {
        /// How the session ended.
        mood: Mood,
    },
}

/// Longest phase name accepted.
pub const MAX_PHASE: usize = 32;
/// Largest mailbox message body accepted by the server.
pub const MAX_MAILBOX_BODY: usize = 16 * 1024;

impl ClientMessage {
    /// Deterministic CBOR encoding.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            ClientMessage::Allocate => {
                let mut enc = Encoder::with_capacity(16);
                enc.write_map_len(1);
                enc.write_uint(0);
                enc.write_text("allocate");
                enc.into_vec()
            }
            ClientMessage::Claim { nameplate, token } => {
                let mut enc = Encoder::with_capacity(40);
                enc.write_map_len(if token.is_some() { 3 } else { 2 });
                enc.write_uint(0);
                enc.write_text("claim");
                enc.write_uint(1);
                enc.write_uint(u64::from(*nameplate));
                if let Some(t) = token {
                    enc.write_uint(2);
                    enc.write_bytes(t);
                }
                enc.into_vec()
            }
            ClientMessage::Add { phase, body } => {
                let cap = phase.len().saturating_add(body.len()).saturating_add(24);
                let mut enc = Encoder::with_capacity(cap);
                enc.write_map_len(3);
                enc.write_uint(0);
                enc.write_text("add");
                enc.write_uint(1);
                enc.write_text(phase);
                enc.write_uint(2);
                enc.write_bytes(body);
                enc.into_vec()
            }
            ClientMessage::Close { mood } => {
                let mut enc = Encoder::with_capacity(24);
                enc.write_map_len(2);
                enc.write_uint(0);
                enc.write_text("close");
                enc.write_uint(1);
                enc.write_text(mood.as_str());
                enc.into_vec()
            }
        }
    }

    /// Strict decoding.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        let f = MapIndex::decode_top(input)?;
        match f.kind()?.as_ref() {
            "allocate" => Ok(ClientMessage::Allocate),
            "claim" => Ok(ClientMessage::Claim {
                nameplate: u32::try_from(f.u64(1)?).map_err(|_| WireError::Field(1))?,
                token: match f.get(2) {
                    None => None,
                    Some(_) => Some(f.array(2)?),
                },
            }),
            "add" => {
                let phase = f.text(1)?;
                if phase.is_empty() || phase.len() > MAX_PHASE {
                    return Err(WireError::Field(1));
                }
                let body = f.bytes(2)?;
                if body.len() > MAX_MAILBOX_BODY {
                    return Err(WireError::Limit("mailbox body"));
                }
                Ok(ClientMessage::Add {
                    phase: phase.into_owned(),
                    body: body.into_owned(),
                })
            }
            "close" => Ok(ClientMessage::Close {
                mood: Mood::parse(&f.text(1)?, 1)?,
            }),
            other => Err(WireError::UnknownType(other.to_owned())),
        }
    }
}

/// A message from the rendezvous server to a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerMessage {
    /// Reply to `ALLOCATE`.
    Allocated {
        /// The nameplate reserved for this client.
        nameplate: u32,
        /// Secret that lets the allocator make the first claim.
        token: [u8; 16],
    },
    /// Reply to `CLAIM`.
    Claimed {
        /// Random 16-byte mailbox ID, the CPace session ID.
        mailbox: [u8; 16],
    },
    /// A message the other side posted with `ADD`.
    Message {
        /// Its phase.
        phase: String,
        /// Its body.
        body: Vec<u8>,
    },
    /// The other side closed the mailbox.
    PeerClosed {
        /// Its mood.
        mood: Mood,
    },
    /// The request was refused. The connection is closed afterwards.
    Error {
        /// A short reason, for example `nameplate taken`.
        reason: String,
    },
}

impl ServerMessage {
    /// Deterministic CBOR encoding.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            ServerMessage::Allocated { nameplate, token } => {
                let mut enc = Encoder::with_capacity(48);
                enc.write_map_len(3);
                enc.write_uint(0);
                enc.write_text("allocated");
                enc.write_uint(1);
                enc.write_uint(u64::from(*nameplate));
                enc.write_uint(2);
                enc.write_bytes(token);
                enc.into_vec()
            }
            ServerMessage::Claimed { mailbox } => {
                let mut enc = Encoder::with_capacity(32);
                enc.write_map_len(2);
                enc.write_uint(0);
                enc.write_text("claimed");
                enc.write_uint(1);
                enc.write_bytes(mailbox);
                enc.into_vec()
            }
            ServerMessage::Message { phase, body } => {
                let cap = phase.len().saturating_add(body.len()).saturating_add(24);
                let mut enc = Encoder::with_capacity(cap);
                enc.write_map_len(3);
                enc.write_uint(0);
                enc.write_text("message");
                enc.write_uint(1);
                enc.write_text(phase);
                enc.write_uint(2);
                enc.write_bytes(body);
                enc.into_vec()
            }
            ServerMessage::PeerClosed { mood } => {
                let mut enc = Encoder::with_capacity(32);
                enc.write_map_len(2);
                enc.write_uint(0);
                enc.write_text("peer_closed");
                enc.write_uint(1);
                enc.write_text(mood.as_str());
                enc.into_vec()
            }
            ServerMessage::Error { reason } => {
                let mut enc = Encoder::with_capacity(reason.len().saturating_add(20));
                enc.write_map_len(2);
                enc.write_uint(0);
                enc.write_text("error");
                enc.write_uint(1);
                enc.write_text(reason);
                enc.into_vec()
            }
        }
    }

    /// Strict decoding.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        let f = MapIndex::decode_top(input)?;
        match f.kind()?.as_ref() {
            "allocated" => Ok(ServerMessage::Allocated {
                nameplate: u32::try_from(f.u64(1)?).map_err(|_| WireError::Field(1))?,
                token: f.array(2)?,
            }),
            "claimed" => Ok(ServerMessage::Claimed {
                mailbox: f.array(1)?,
            }),
            "message" => {
                let body = f.bytes(2)?;
                if body.len() > MAX_MAILBOX_BODY {
                    return Err(WireError::Limit("mailbox body"));
                }
                Ok(ServerMessage::Message {
                    phase: f.text(1)?.into_owned(),
                    body: body.into_owned(),
                })
            }
            "peer_closed" => Ok(ServerMessage::PeerClosed {
                mood: Mood::parse(&f.text(1)?, 1)?,
            }),
            "error" => Ok(ServerMessage::Error {
                reason: f.text(1)?.chars().take(200).collect(),
            }),
            other => Err(WireError::UnknownType(other.to_owned())),
        }
    }
}

// ---------------------------------------------------------------------------
// Device certificate (spec section 4)

/// Size of the ML-KEM-768 encapsulation key in a certificate.
pub const KEM_KEY_SIZE: usize = 1184;

/// Size of the FIPS 204 ML-DSA-65 verifying key in a v1 hybrid certificate.
pub const PQ_SIGNING_KEY_SIZE: usize = 1952;

/// Size of the FIPS 204 ML-DSA-65 signature in a v1 hybrid certificate.
pub const PQ_SIGNATURE_SIZE: usize = 3309;

/// Classical Ed25519 device certificate version (v0).
pub const CERT_VERSION_V0: u64 = 0;

/// Post-quantum hybrid (`Ed25519 + ML-DSA-65`) device certificate version (v1).
pub const CERT_VERSION_V1: u64 = 1;

/// A device certificate: the device's public keys, signed by its identity
/// key(s). Version 0 carries Ed25519 only (fields 1–6); version 1 adds
/// ML-DSA-65 (`pq_signing_key` in field 7 and `pq_signature` in field 8).
/// Signature verification lives with the caller, which has the crypto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// Field 1: `0` for classical v0, `1` for hybrid `Ed25519 + ML-DSA-65` v1.
    pub version: u64,
    /// Field 2, Ed25519 public key.
    pub signing_key: [u8; 32],
    /// Field 3, X25519 public key (Noise static key).
    pub static_key: [u8; 32],
    /// Field 4, ML-KEM-768 encapsulation key.
    pub kem_key: Vec<u8>,
    /// Field 5, seconds since the Unix epoch.
    pub created: u64,
    /// Field 6, Ed25519 signature over [`Certificate::signed_bytes`] (raw in
    /// v0, hybrid domain-separated in v1).
    pub signature: [u8; 64],
    /// Field 7, ML-DSA-65 verifying key (`1952` bytes); absent in v0, required
    /// in v1.
    pub pq_signing_key: Option<Vec<u8>>,
    /// Field 8, ML-DSA-65 signature (`3309` bytes); absent in v0, required in
    /// v1.
    pub pq_signature: Option<Vec<u8>>,
}

impl Certificate {
    fn encode_core_fields(&self, enc: &mut Encoder) {
        enc.write_uint(1);
        enc.write_uint(self.version);
        enc.write_uint(2);
        enc.write_bytes(&self.signing_key);
        enc.write_uint(3);
        enc.write_bytes(&self.static_key);
        enc.write_uint(4);
        enc.write_bytes(&self.kem_key);
        enc.write_uint(5);
        enc.write_uint(self.created);
    }

    /// The bytes the signature(s) cover: the deterministic encoding of
    /// fields 1–5 (v0) or fields 1–5 and 7 (v1). Recomputed from the parsed
    /// fields, never taken from the wire, so a different encoding of the same
    /// values cannot slip through.
    pub fn signed_bytes(&self) -> Vec<u8> {
        let count = 5usize.saturating_add(usize::from(self.pq_signing_key.is_some()));
        let extra = self.pq_signing_key.as_ref().map_or(0, Vec::len);
        let mut enc =
            Encoder::with_capacity(self.kem_key.len().saturating_add(extra).saturating_add(110));
        enc.write_map_len(count);
        self.encode_core_fields(&mut enc);
        if let Some(pq_key) = &self.pq_signing_key {
            enc.write_uint(7);
            enc.write_bytes(pq_key);
        }
        enc.into_vec()
    }

    /// Deterministic CBOR encoding of all populated fields (fields 1–6 in v0,
    /// fields 1–8 in v1).
    pub fn encode(&self) -> Vec<u8> {
        let count = 6usize
            .saturating_add(usize::from(self.pq_signing_key.is_some()))
            .saturating_add(usize::from(self.pq_signature.is_some()));
        let extra = self
            .pq_signing_key
            .as_ref()
            .map_or(0, Vec::len)
            .saturating_add(self.pq_signature.as_ref().map_or(0, Vec::len));
        let mut enc =
            Encoder::with_capacity(self.kem_key.len().saturating_add(extra).saturating_add(180));
        enc.write_map_len(count);
        self.encode_core_fields(&mut enc);
        enc.write_uint(6);
        enc.write_bytes(&self.signature);
        if let Some(pq_key) = &self.pq_signing_key {
            enc.write_uint(7);
            enc.write_bytes(pq_key);
        }
        if let Some(pq_sig) = &self.pq_signature {
            enc.write_uint(8);
            enc.write_bytes(pq_sig);
        }
        enc.into_vec()
    }

    /// Strict decoding. Enforces per-version field presence and exact key and
    /// signature lengths; does not verify cryptographic signatures.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        if input.len() > MAX_MAILBOX_BODY {
            return Err(WireError::Limit("certificate size"));
        }
        let f = MapIndex::decode_top(input)?;
        let version = f.u64(1)?;
        let (pq_signing_key, pq_signature) = match version {
            CERT_VERSION_V0 => {
                if f.get(7).is_some() {
                    return Err(WireError::Field(7));
                }
                if f.get(8).is_some() {
                    return Err(WireError::Field(8));
                }
                (None, None)
            }
            CERT_VERSION_V1 => {
                let pq_key = f.bytes(7)?;
                if pq_key.len() != PQ_SIGNING_KEY_SIZE {
                    return Err(WireError::Field(7));
                }
                let pq_sig = f.bytes(8)?;
                if pq_sig.len() != PQ_SIGNATURE_SIZE {
                    return Err(WireError::Field(8));
                }
                (Some(pq_key.into_owned()), Some(pq_sig.into_owned()))
            }
            _ => return Err(WireError::Field(1)),
        };
        let kem_key = f.bytes(4)?;
        if kem_key.len() != KEM_KEY_SIZE {
            return Err(WireError::Field(4));
        }
        Ok(Certificate {
            version,
            signing_key: f.array(2)?,
            static_key: f.array(3)?,
            kem_key: kem_key.into_owned(),
            created: f.u64(5)?,
            signature: f.array(6)?,
            pq_signing_key,
            pq_signature,
        })
    }
}

// ---------------------------------------------------------------------------
// HINTS (spec section 6)

/// An IP address and UDP port where a device may be reachable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(pub std::net::SocketAddr);

fn encode_addr(enc: &mut Encoder, a: &Address) {
    enc.write_array_len(2);
    match a.0.ip() {
        std::net::IpAddr::V4(v4) => enc.write_bytes(&v4.octets()),
        std::net::IpAddr::V6(v6) => enc.write_bytes(&v6.octets()),
    }
    enc.write_uint(u64::from(a.0.port()));
}

fn decode_addr(dec: &mut Decoder<'_>, key: u64) -> Result<Address, WireError> {
    let header = dec.read_array_header(key)?;
    match header {
        Some(2) => {}
        Some(_) => return Err(WireError::Field(key)),
        None => {
            if dec.consume_break()? {
                return Err(WireError::Field(key));
            }
        }
    }
    let ip_bytes = dec.read_bytes(key)?;
    if header.is_none() && dec.consume_break()? {
        return Err(WireError::Field(key));
    }
    let port_u64 = dec.read_u64(key)?;
    if header.is_none() && !dec.consume_break()? {
        return Err(WireError::Field(key));
    }
    let port = u16::try_from(port_u64).map_err(|_| WireError::Field(key))?;
    let ip = match ip_bytes.len() {
        4 => {
            let o: [u8; 4] = ip_bytes
                .as_ref()
                .try_into()
                .map_err(|_| WireError::Field(key))?;
            std::net::IpAddr::from(o)
        }
        16 => {
            let o: [u8; 16] = ip_bytes
                .as_ref()
                .try_into()
                .map_err(|_| WireError::Field(key))?;
            std::net::IpAddr::from(o)
        }
        _ => return Err(WireError::Field(key)),
    };
    Ok(Address(std::net::SocketAddr::new(ip, port)))
}

/// Most addresses accepted in one list, so a peer cannot make us spray
/// packets at many hosts.
pub const MAX_HINT_ADDRESSES: usize = 8;

/// Connection hints, sent encrypted under `K_mailbox` after key confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hints {
    /// Field 1: protocol versions this side supports.
    pub versions: Vec<u64>,
    /// Field 2: the single-use Ed25519 endpoint key for this transfer.
    pub endpoint_key: [u8; 32],
    /// Field 3: public addresses observed via the relay.
    pub public: Vec<Address>,
    /// Field 4: local addresses.
    pub local: Vec<Address>,
    /// Field 5: home relay URL, if any.
    pub relay: Option<String>,
}

impl Hints {
    /// Deterministic CBOR encoding.
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::with_capacity(128);
        enc.write_map_len(if self.relay.is_some() { 5 } else { 4 });
        enc.write_uint(1);
        enc.write_array_len(self.versions.len());
        for v in &self.versions {
            enc.write_uint(*v);
        }
        enc.write_uint(2);
        enc.write_bytes(&self.endpoint_key);
        enc.write_uint(3);
        enc.write_array_len(self.public.len());
        for a in &self.public {
            encode_addr(&mut enc, a);
        }
        enc.write_uint(4);
        enc.write_array_len(self.local.len());
        for a in &self.local {
            encode_addr(&mut enc, a);
        }
        if let Some(r) = &self.relay {
            enc.write_uint(5);
            enc.write_text(r);
        }
        enc.into_vec()
    }

    /// Strict decoding.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        let f = MapIndex::decode_top(input)?;
        let mut v_dec = Decoder::new(f.require(1)?);
        let versions = match v_dec.read_array_header(1)? {
            Some(len) => {
                if len == 0 || len > 16 {
                    return Err(WireError::Field(1));
                }
                let mut out = Vec::with_capacity(len);
                for _ in 0..len {
                    out.push(v_dec.read_u64(1)?);
                }
                out
            }
            None => {
                let mut out = Vec::new();
                while !v_dec.consume_break()? {
                    if out.len() >= 16 {
                        return Err(WireError::Field(1));
                    }
                    out.push(v_dec.read_u64(1)?);
                }
                if out.is_empty() {
                    return Err(WireError::Field(1));
                }
                out
            }
        };
        let decode_addrs = |key: u64| -> Result<Vec<Address>, WireError> {
            let mut dec = Decoder::new(f.require(key)?);
            match dec.read_array_header(key)? {
                Some(len) => {
                    if len > MAX_HINT_ADDRESSES {
                        return Err(WireError::Limit("hint addresses"));
                    }
                    let mut out = Vec::with_capacity(len);
                    for _ in 0..len {
                        out.push(decode_addr(&mut dec, key)?);
                    }
                    Ok(out)
                }
                None => {
                    let mut out = Vec::new();
                    while !dec.consume_break()? {
                        if out.len() >= MAX_HINT_ADDRESSES {
                            return Err(WireError::Limit("hint addresses"));
                        }
                        out.push(decode_addr(&mut dec, key)?);
                    }
                    Ok(out)
                }
            }
        };
        let public = decode_addrs(3)?;
        let local = decode_addrs(4)?;
        Ok(Hints {
            versions,
            endpoint_key: f.array(2)?,
            public,
            local,
            relay: f.opt_text(5)?.map(std::borrow::Cow::into_owned),
        })
    }
}

// ---------------------------------------------------------------------------
// Transfer protocol (spec section 8)

/// Kind of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A directory.
    Dir,
}

/// One file or directory of a transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Field 1: path segments, validated by the receiver before use.
    pub path: Vec<String>,
    /// Field 2.
    pub kind: EntryKind,
    /// Field 3: size in bytes; 0 for directories.
    pub size: u64,
    /// Field 4: BLAKE3 hash of the plaintext; required for files.
    pub hash: Option<[u8; 32]>,
    /// Field 5: modification time, seconds since the Unix epoch.
    pub mtime: Option<u64>,
}

impl Entry {
    pub(crate) fn encode_into(&self, enc: &mut Encoder) {
        let len = 3usize
            .saturating_add(usize::from(self.hash.is_some()))
            .saturating_add(usize::from(self.mtime.is_some()));
        enc.write_map_len(len);
        enc.write_uint(1);
        enc.write_array_len(self.path.len());
        for seg in &self.path {
            enc.write_text(seg);
        }
        enc.write_uint(2);
        enc.write_text(match self.kind {
            EntryKind::File => "file",
            EntryKind::Dir => "dir",
        });
        enc.write_uint(3);
        enc.write_uint(self.size);
        if let Some(h) = &self.hash {
            enc.write_uint(4);
            enc.write_bytes(h);
        }
        if let Some(m) = self.mtime {
            enc.write_uint(5);
            enc.write_uint(m);
        }
    }

    pub(crate) fn decode_from(dec: &mut Decoder<'_>, depth: usize) -> Result<Self, WireError> {
        let f = MapIndex::decode_from(dec, depth)?;
        let mut p_dec = Decoder::new(f.require(1)?);
        let path = match p_dec.read_array_header(1)? {
            Some(len) => {
                if len > crate::limits::MAX_PATH_DEPTH {
                    return Err(WireError::Limit("path depth"));
                }
                let mut out = Vec::with_capacity(len);
                for _ in 0..len {
                    out.push(p_dec.read_text(1)?.into_owned());
                }
                out
            }
            None => {
                let mut out = Vec::new();
                while !p_dec.consume_break()? {
                    if out.len() >= crate::limits::MAX_PATH_DEPTH {
                        return Err(WireError::Limit("path depth"));
                    }
                    out.push(p_dec.read_text(1)?.into_owned());
                }
                out
            }
        };
        let kind = match f.text(2)?.as_ref() {
            "file" => EntryKind::File,
            "dir" => EntryKind::Dir,
            _ => return Err(WireError::Field(2)),
        };
        let size = f.u64(3)?;
        let hash = match f.get(4) {
            None => None,
            Some(_) => Some(f.array(4)?),
        };
        match kind {
            EntryKind::File if hash.is_none() => return Err(WireError::Missing(4)),
            EntryKind::Dir if size != 0 => return Err(WireError::Field(3)),
            EntryKind::Dir if hash.is_some() => return Err(WireError::Field(4)),
            _ => {}
        }
        if crate::chunk_count(size).is_none() {
            return Err(WireError::Limit("chunks per file"));
        }
        Ok(Entry {
            path,
            kind,
            size,
            hash,
            mtime: f.opt_u64(5)?,
        })
    }
}

/// Why a receiver turned an offer down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    /// The person said no.
    Declined,
    /// Bigger than the receiver accepts.
    TooLarge,
    /// Not enough disk space.
    NoSpace,
    /// The offer broke a rule (bad path, bad signature, over a limit).
    Invalid,
}

impl RejectReason {
    fn as_str(self) -> &'static str {
        match self {
            RejectReason::Declined => "declined",
            RejectReason::TooLarge => "too_large",
            RejectReason::NoSpace => "no_space",
            RejectReason::Invalid => "invalid",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "declined" => RejectReason::Declined,
            "too_large" => RejectReason::TooLarge,
            "no_space" => RejectReason::NoSpace,
            // Unknown reasons from newer versions read as "invalid".
            _ => RejectReason::Invalid,
        }
    }
}

/// The signed part of an offer (fields 1–4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Field 1: random transfer ID.
    pub transfer_id: [u8; 16],
    /// Field 2: entries.
    pub entries: Vec<Entry>,
    /// Field 3: total size of all files.
    pub total_size: u64,
    /// Field 4: chunk size, always 1 MiB in v0.
    pub chunk_size: u64,
}

impl Manifest {
    fn encode_body_into(&self, enc: &mut Encoder) {
        enc.write_uint(1);
        enc.write_bytes(&self.transfer_id);
        enc.write_uint(2);
        enc.write_array_len(self.entries.len());
        for entry in &self.entries {
            entry.encode_into(enc);
        }
        enc.write_uint(3);
        enc.write_uint(self.total_size);
        enc.write_uint(4);
        enc.write_uint(self.chunk_size);
    }

    /// Estimate the encoded byte size to avoid repeated `Vec` reallocations.
    fn estimated_bytes(&self) -> usize {
        let per_entry = 80usize;
        self.entries
            .len()
            .saturating_mul(per_entry)
            .saturating_add(160)
            .min(crate::limits::MAX_MANIFEST_BYTES)
    }

    /// Deterministic encoding of fields 1–4: what the sender signs.
    pub fn signed_bytes(&self) -> Vec<u8> {
        let mut enc = Encoder::with_capacity(self.estimated_bytes());
        enc.write_map_len(4);
        self.encode_body_into(&mut enc);
        enc.into_vec()
    }
}

fn decode_wanted_pair(dec: &mut Decoder<'_>) -> Result<(u64, Vec<u8>), WireError> {
    let header = dec.read_array_header(2)?;
    match header {
        Some(2) => {}
        Some(_) => return Err(WireError::Field(2)),
        None => {
            if dec.consume_break()? {
                return Err(WireError::Field(2));
            }
        }
    }
    let idx = dec.read_u64(2)?;
    if header.is_none() && dec.consume_break()? {
        return Err(WireError::Field(2));
    }
    let bm = dec.read_bytes(2)?.into_owned();
    if header.is_none() && !dec.consume_break()? {
        return Err(WireError::Field(2));
    }
    Ok((idx, bm))
}

/// A 32-byte wire key (`content_key` in [`Control::Offer`]) that zeroizes on
/// drop and redacts its bytes in [`core::fmt::Debug`] output (#767).
#[derive(Clone, PartialEq, Eq)]
pub struct WireKey([u8; 32]);

impl WireKey {
    /// Wrap a 32-byte key.
    #[must_use]
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Borrow the underlying 32-byte key.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Drop for WireKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl core::fmt::Debug for WireKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("WireKey(..)")
    }
}

impl From<[u8; 32]> for WireKey {
    fn from(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl core::ops::Deref for WireKey {
    type Target = [u8; 32];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<[u8]> for WireKey {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl PartialEq<[u8; 32]> for WireKey {
    fn eq(&self, other: &[u8; 32]) -> bool {
        self.0 == *other
    }
}

/// Granularity for privacy-mode `offer` padding (4 KiB, spec section 6, #39).
pub const MANIFEST_PAD_BYTES: usize = 4096;

/// Minimum bucket size for opt-in final-chunk padding (64 KiB,
/// `docs/protocol-v0.1-notes.md` item 31, #39).
///
/// Only the **final chunk** of each entry is rounded up to the next power of
/// two in `[MIN_PADDED_CHUNK, CHUNK_SIZE]` (`64 KiB`, `128 KiB`, `256 KiB`,
/// `512 KiB`, `1 MiB`). This cuts small-file padding overhead by 16x compared
/// to flat `1 MiB` padding, though a folder of tiny files (`< 64 KiB`) still
/// pads each file to the `64 KiB` minimum (for example, `1 KiB` -> `64 KiB`).
/// Entries `<= 64 KiB` hide exact lengths within the `64 KiB` bucket and
/// single-chunk entries `64 KiB..=1 MiB` reveal only their bucket class,
/// whereas multi-chunk entries (`> 1 MiB`) still reveal their total length to
/// `1 MiB` granularity (and the relay observes the frame count).
pub const MIN_PADDED_CHUNK: usize = 64 * 1024;

/// Deterministic padded wire length for a chunk whose plaintext length is
/// `want` bytes (`0..=CHUNK_SIZE`). Both sender and receiver know `want` from
/// the encrypted manifest, so no extra wire field is required.
#[must_use]
pub fn padded_chunk_len(want: u64) -> usize {
    let max_chunk = usize::try_from(crate::limits::CHUNK_SIZE).unwrap_or(1 << 20);
    let w = usize::try_from(want).unwrap_or(max_chunk).min(max_chunk);
    if w <= MIN_PADDED_CHUNK {
        MIN_PADDED_CHUNK
    } else {
        w.next_power_of_two().min(max_chunk)
    }
}

/// Compute the zero-padding byte count for Offer field 9 so that an unpadded
/// `Offer` of `unpadded` bytes encodes to a multiple of [`MANIFEST_PAD_BYTES`]
/// without exceeding [`crate::limits::MAX_MANIFEST_BYTES`].
///
/// With key 9 omitted when empty, adding key 9 (`0x09`) plus a CBOR byte
/// string of `P` bytes increases the encoded map length by `P + 2`
/// (`P in 1..=23`), `P + 3` (`P in 24..=255`), or `P + 4` (`P in 256..=65535`).
/// The four unrepresentable gaps (`1`, `2`, `26`, `259`) step up by one
/// [`MANIFEST_PAD_BYTES`] block; if that would exceed `MAX_MANIFEST_BYTES`,
/// this fails closed with `WireError::Limit("manifest size")`.
pub fn offer_padding_len(unpadded: usize) -> Result<usize, WireError> {
    if unpadded > crate::limits::MAX_MANIFEST_BYTES {
        return Err(WireError::Limit("manifest size"));
    }
    let rem = unpadded.checked_rem(MANIFEST_PAD_BYTES).unwrap_or(0);
    if rem == 0 {
        return Ok(0);
    }
    let need = MANIFEST_PAD_BYTES.saturating_sub(rem);
    let (added, pad_len) = match need {
        3..=25 => (need, need.saturating_sub(2)),
        27..=258 => (need, need.saturating_sub(3)),
        260..=4095 => (need, need.saturating_sub(4)),
        _ => {
            let added = need
                .checked_add(MANIFEST_PAD_BYTES)
                .ok_or(WireError::Limit("manifest size"))?;
            (added, added.saturating_sub(4))
        }
    };
    let total = unpadded
        .checked_add(added)
        .ok_or(WireError::Limit("manifest size"))?;
    if total > crate::limits::MAX_MANIFEST_BYTES {
        return Err(WireError::Limit("manifest size"));
    }
    Ok(pad_len)
}

/// A message on the control stream (spec section 8), plus the key
/// confirmation message of section 6.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// Key confirmation under the hybrid session keys.
    Confirm,
    /// `offer`, sender to receiver.
    Offer {
        /// Fields 1–4.
        manifest: Manifest,
        /// Field 5: content key `CK`.
        content_key: WireKey,
        /// Field 6: Ed25519 signature by the sender's device key over fields 1–4.
        signature: [u8; 64],
        /// Field 7: the sender understands `received` reports. Not signed;
        /// absent means false.
        progress: bool,
        /// Field 8: the one file of this offer is a text to show, not to
        /// save (protocol notes, item 25). Not signed, like field 7: it
        /// only says how to show what the signed manifest holds. Absent
        /// means false; a receiver that does not know it saves the file.
        text: bool,
        /// Field 9: zero-filled padding bytes rounding the encoded `offer` up
        /// to a multiple of [`MANIFEST_PAD_BYTES`] (spec section 6, #39).
        /// Outside the signature; omitted when empty.
        padding: Vec<u8>,
        /// Field 10: the sender can zero-pad the final chunk of every entry to
        /// [`padded_chunk_len`] (`64 KiB..1 MiB`, spec section 6, #39). Outside
        /// the signature; absent means false.
        padded_chunks: bool,
    },
    /// `accept`, receiver to sender.
    Accept {
        /// Field 1.
        transfer_id: [u8; 16],
        /// Field 2: wanted entries, each with a bitmap of chunks already held
        /// (bit `n` of byte `n / 8`, least significant bit first).
        wanted: Vec<(u64, Vec<u8>)>,
        /// Field 3: this receiver sends `received` reports. Absent means
        /// false.
        progress: bool,
        /// Field 4: this receiver expects [`padded_chunk_len`] zero-padded
        /// final chunks when the sender offered them (spec section 6, #39).
        /// Absent means false.
        padded_chunks: bool,
    },
    /// `reject`, receiver to sender.
    Reject {
        /// Field 1.
        transfer_id: [u8; 16],
        /// Field 2.
        reason: RejectReason,
    },
    /// `entry_done`, receiver to sender.
    EntryDone {
        /// Field 1.
        transfer_id: [u8; 16],
        /// Field 2.
        index: u64,
        /// Field 3: true for `ok`, false for `hash_mismatch`.
        ok: bool,
    },
    /// `received`, receiver to sender, only when both said so in `offer`
    /// and `accept` field 7 and 3.
    Received {
        /// Field 1.
        transfer_id: [u8; 16],
        /// Field 2: bytes written to disk so far, over all files.
        bytes: u64,
    },
    /// `cancel`, either side.
    Cancel {
        /// Field 1.
        transfer_id: [u8; 16],
        /// Field 2.
        reason: String,
    },
}

impl Control {
    /// Pad an `Offer` with zero bytes in field 9 so its encoded CBOR length is
    /// a multiple of [`MANIFEST_PAD_BYTES`] (4 KiB) without exceeding
    /// [`crate::limits::MAX_MANIFEST_BYTES`].
    ///
    /// Clears any existing padding first so repeated calls are idempotent.
    /// Does nothing on non-`Offer` control messages.
    pub fn pad_offer(&mut self) -> Result<(), WireError> {
        let Control::Offer { padding, .. } = self else {
            return Ok(());
        };
        padding.clear();
        let unpadded = self.encode().len();
        let pad_len = offer_padding_len(unpadded)?;
        let Control::Offer { padding, .. } = self else {
            return Ok(());
        };
        *padding = vec![0u8; pad_len];
        Ok(())
    }

    /// Deterministic CBOR encoding.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Control::Confirm => {
                let mut enc = Encoder::with_capacity(12);
                enc.write_map_len(1);
                enc.write_uint(0);
                enc.write_text("confirm");
                enc.into_vec()
            }
            Control::Offer {
                manifest,
                content_key,
                signature,
                progress,
                text: is_text,
                padding,
                padded_chunks,
            } => {
                let fields = 7usize
                    .saturating_add(usize::from(*progress))
                    .saturating_add(usize::from(*is_text))
                    .saturating_add(usize::from(!padding.is_empty()))
                    .saturating_add(usize::from(*padded_chunks));
                let mut enc = Encoder::with_capacity(
                    manifest
                        .estimated_bytes()
                        .saturating_add(padding.len())
                        .saturating_add(130),
                );
                enc.write_map_len(fields);
                enc.write_uint(0);
                enc.write_text("offer");
                manifest.encode_body_into(&mut enc);
                enc.write_uint(5);
                enc.write_bytes(content_key.as_bytes());
                enc.write_uint(6);
                enc.write_bytes(signature);
                if *progress {
                    enc.write_uint(7);
                    enc.write_bool(true);
                }
                if *is_text {
                    enc.write_uint(8);
                    enc.write_bool(true);
                }
                if !padding.is_empty() {
                    enc.write_uint(9);
                    enc.write_bytes(padding);
                }
                if *padded_chunks {
                    enc.write_uint(10);
                    enc.write_bool(true);
                }
                enc.into_vec()
            }
            Control::Accept {
                transfer_id,
                wanted,
                progress,
                padded_chunks,
            } => {
                let cap = wanted
                    .len()
                    .saturating_mul(8)
                    .saturating_add(44)
                    .min(crate::limits::MAX_MANIFEST_BYTES);
                let fields = 3usize
                    .saturating_add(usize::from(*progress))
                    .saturating_add(usize::from(*padded_chunks));
                let mut enc = Encoder::with_capacity(cap);
                enc.write_map_len(fields);
                enc.write_uint(0);
                enc.write_text("accept");
                enc.write_uint(1);
                enc.write_bytes(transfer_id);
                enc.write_uint(2);
                enc.write_array_len(wanted.len());
                for (i, bm) in wanted {
                    enc.write_array_len(2);
                    enc.write_uint(*i);
                    enc.write_bytes(bm);
                }
                if *progress {
                    enc.write_uint(3);
                    enc.write_bool(true);
                }
                if *padded_chunks {
                    enc.write_uint(4);
                    enc.write_bool(true);
                }
                enc.into_vec()
            }
            Control::Reject {
                transfer_id,
                reason,
            } => {
                let mut enc = Encoder::with_capacity(48);
                enc.write_map_len(3);
                enc.write_uint(0);
                enc.write_text("reject");
                enc.write_uint(1);
                enc.write_bytes(transfer_id);
                enc.write_uint(2);
                enc.write_text(reason.as_str());
                enc.into_vec()
            }
            Control::EntryDone {
                transfer_id,
                index,
                ok,
            } => {
                let mut enc = Encoder::with_capacity(56);
                enc.write_map_len(4);
                enc.write_uint(0);
                enc.write_text("entry_done");
                enc.write_uint(1);
                enc.write_bytes(transfer_id);
                enc.write_uint(2);
                enc.write_uint(*index);
                enc.write_uint(3);
                enc.write_text(if *ok { "ok" } else { "hash_mismatch" });
                enc.into_vec()
            }
            Control::Received {
                transfer_id,
                bytes: n,
            } => {
                let mut enc = Encoder::with_capacity(48);
                enc.write_map_len(3);
                enc.write_uint(0);
                enc.write_text("received");
                enc.write_uint(1);
                enc.write_bytes(transfer_id);
                enc.write_uint(2);
                enc.write_uint(*n);
                enc.into_vec()
            }
            Control::Cancel {
                transfer_id,
                reason,
            } => {
                let mut enc = Encoder::with_capacity(reason.len().saturating_add(40));
                enc.write_map_len(3);
                enc.write_uint(0);
                enc.write_text("cancel");
                enc.write_uint(1);
                enc.write_bytes(transfer_id);
                enc.write_uint(2);
                enc.write_text(reason);
                enc.into_vec()
            }
        }
    }

    /// Strict decoding, enforcing the limits of spec section 11 without
    /// allocating an intermediate CBOR value tree.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        if input.len() > MAX_CONTROL_MESSAGE {
            return Err(WireError::Limit("manifest size"));
        }
        let f = MapIndex::decode_top(input)?;
        let kind = f.kind()?;
        match kind.as_ref() {
            "confirm" => Ok(Control::Confirm),
            "offer" => {
                let mut e_dec = Decoder::new(f.require(2)?);
                let entry_depth = RECURSION_LIMIT.saturating_sub(2);
                let entries = match e_dec.read_array_header(2)? {
                    Some(len) => {
                        if len > crate::limits::MAX_ENTRIES {
                            return Err(WireError::Limit("entries per transfer"));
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
                            if out.len() >= crate::limits::MAX_ENTRIES {
                                return Err(WireError::Limit("entries per transfer"));
                            }
                            out.push(Entry::decode_from(&mut e_dec, entry_depth)?);
                        }
                        out
                    }
                };
                let chunk_size = f.u64(4)?;
                if chunk_size != crate::limits::CHUNK_SIZE {
                    return Err(WireError::Field(4));
                }
                let total_size = f.u64(3)?;
                let sum = entries
                    .iter()
                    .try_fold(0u64, |acc, e| acc.checked_add(e.size))
                    .ok_or(WireError::Field(3))?;
                if sum != total_size {
                    return Err(WireError::Field(3));
                }
                let padding = f.opt_zero_bytes(9)?;
                let padded_chunks = f.opt_bool(10)?;
                Ok(Control::Offer {
                    manifest: Manifest {
                        transfer_id: f.array(1)?,
                        entries,
                        total_size,
                        chunk_size,
                    },
                    content_key: f.array(5)?.into(),
                    signature: f.array(6)?,
                    progress: f.opt_bool(7)?,
                    text: f.opt_bool(8)?,
                    padding,
                    padded_chunks,
                })
            }
            "accept" => {
                let mut w_dec = Decoder::new(f.require(2)?);
                let wanted = match w_dec.read_array_header(2)? {
                    Some(len) => {
                        if len > crate::limits::MAX_ENTRIES {
                            return Err(WireError::Limit("entries per transfer"));
                        }
                        let mut out = Vec::with_capacity(len.min(4096));
                        for _ in 0..len {
                            out.push(decode_wanted_pair(&mut w_dec)?);
                        }
                        out
                    }
                    None => {
                        let mut out = Vec::new();
                        while !w_dec.consume_break()? {
                            if out.len() >= crate::limits::MAX_ENTRIES {
                                return Err(WireError::Limit("entries per transfer"));
                            }
                            out.push(decode_wanted_pair(&mut w_dec)?);
                        }
                        out
                    }
                };
                Ok(Control::Accept {
                    transfer_id: f.array(1)?,
                    wanted,
                    progress: f.opt_bool(3)?,
                    padded_chunks: f.opt_bool(4)?,
                })
            }
            "reject" => Ok(Control::Reject {
                transfer_id: f.array(1)?,
                reason: RejectReason::parse(&f.text(2)?),
            }),
            "entry_done" => Ok(Control::EntryDone {
                transfer_id: f.array(1)?,
                index: f.u64(2)?,
                ok: match f.text(3)?.as_ref() {
                    "ok" => true,
                    "hash_mismatch" => false,
                    _ => return Err(WireError::Field(3)),
                },
            }),
            "received" => Ok(Control::Received {
                transfer_id: f.array(1)?,
                bytes: f.u64(2)?,
            }),
            "cancel" => Ok(Control::Cancel {
                transfer_id: f.array(1)?,
                reason: f.text(2)?.chars().take(200).collect(),
            }),
            other => Err(WireError::UnknownType(other.to_owned())),
        }
    }
}

/// The header that opens every data stream (spec section 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataHeader {
    /// Field 1.
    pub transfer_id: [u8; 16],
    /// Field 2.
    pub entry: u64,
    /// Field 3.
    pub first_chunk: u64,
}

impl DataHeader {
    /// Deterministic CBOR encoding.
    pub fn encode(&self) -> Vec<u8> {
        let mut enc = Encoder::with_capacity(32);
        enc.write_map_len(3);
        enc.write_uint(1);
        enc.write_bytes(&self.transfer_id);
        enc.write_uint(2);
        enc.write_uint(self.entry);
        enc.write_uint(3);
        enc.write_uint(self.first_chunk);
        enc.into_vec()
    }

    /// Strict decoding.
    pub fn decode(input: &[u8]) -> Result<Self, WireError> {
        let f = MapIndex::decode_top(input)?;
        Ok(DataHeader {
            transfer_id: f.array(1)?,
            entry: f.u64(2)?,
            first_chunk: f.u64(3)?,
        })
    }
}

// ---------------------------------------------------------------------------
// Framing (spec section 2)

/// Largest framed message: 1 MiB plus 1 KiB of headroom.
pub const MAX_FRAME: usize = (1 << 20) + 1024;

/// Unsigned LEB128 encoding of a frame length.
pub fn encode_length(mut n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(4);
    loop {
        let low = u8::try_from(n & 0x7f).unwrap_or(0);
        n >>= 7;
        if n == 0 {
            out.push(low);
            return out;
        }
        out.push(low | 0x80);
    }
}

/// Incremental LEB128 length decoder, fed one byte at a time.
/// Rejects lengths above `max` and non-minimal encodings.
#[derive(Debug, Clone)]
pub struct LengthDecoder {
    value: u64,
    shift: u32,
    max: usize,
}

impl LengthDecoder {
    /// A decoder for frames of at most `max` bytes.
    pub fn new(max: usize) -> Self {
        Self {
            value: 0,
            shift: 0,
            max,
        }
    }

    /// Feed the next byte. Returns `Ok(Some(len))` when complete.
    pub fn push(&mut self, byte: u8) -> Result<Option<usize>, WireError> {
        if self.shift >= 35 {
            return Err(WireError::Limit("frame length"));
        }
        let part = u64::from(byte & 0x7f);
        if self.shift > 0 && byte == 0 {
            // A trailing zero byte would be a non-minimal encoding.
            return Err(WireError::Cbor);
        }
        self.value |= part.checked_shl(self.shift).ok_or(WireError::Cbor)?;
        self.shift = self.shift.saturating_add(7);
        if byte & 0x80 != 0 {
            return Ok(None);
        }
        let len = usize::try_from(self.value).map_err(|_| WireError::Limit("frame length"))?;
        if len > self.max {
            return Err(WireError::Limit("frame length"));
        }
        Ok(Some(len))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use ciborium::Value;

    use super::*;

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
        ciborium::into_writer(&map, &mut out).unwrap();
        out
    }

    fn entry_to_value(e: &Entry) -> Value {
        let mut fields = vec![
            (1, Value::Array(e.path.iter().map(|s| text(s)).collect())),
            (
                2,
                text(match e.kind {
                    EntryKind::File => "file",
                    EntryKind::Dir => "dir",
                }),
            ),
            (3, int(e.size)),
        ];
        if let Some(h) = &e.hash {
            fields.push((4, bytes(h)));
        }
        if let Some(m) = e.mtime {
            fields.push((5, int(m)));
        }
        Value::Map(fields.into_iter().map(|(k, v)| (int(k), v)).collect())
    }

    impl Manifest {
        fn fields(&self) -> Vec<(u64, Value)> {
            vec![
                (1, bytes(&self.transfer_id)),
                (
                    2,
                    Value::Array(self.entries.iter().map(entry_to_value).collect()),
                ),
                (3, int(self.total_size)),
                (4, int(self.chunk_size)),
            ]
        }
    }

    #[test]
    fn rendezvous_round_trip() {
        let msgs = [
            ClientMessage::Allocate,
            ClientMessage::Claim {
                nameplate: 7,
                token: None,
            },
            ClientMessage::Claim {
                nameplate: 8,
                token: Some([5; 16]),
            },
            ClientMessage::Add {
                phase: "pake".into(),
                body: vec![1, 2, 3],
            },
            ClientMessage::Close { mood: Mood::Scary },
        ];
        for m in msgs {
            assert_eq!(ClientMessage::decode(&m.encode()).unwrap(), m);
        }
        let msgs = [
            ServerMessage::Allocated {
                nameplate: 1,
                token: [6; 16],
            },
            ServerMessage::Claimed { mailbox: [9; 16] },
            ServerMessage::Message {
                phase: "hints".into(),
                body: vec![0; 40],
            },
            ServerMessage::PeerClosed { mood: Mood::Happy },
            ServerMessage::Error {
                reason: "nameplate taken".into(),
            },
        ];
        for m in msgs {
            assert_eq!(ServerMessage::decode(&m.encode()).unwrap(), m);
        }
    }

    #[test]
    fn unknown_keys_are_ignored_duplicates_and_trailing_bytes_are_not() {
        // {0: "claim", 1: 7, 99: "future"}
        let with_extra = encode_map(vec![(0, text("claim")), (1, int(7)), (99, text("future"))]);
        assert_eq!(
            ClientMessage::decode(&with_extra).unwrap(),
            ClientMessage::Claim {
                nameplate: 7,
                token: None
            }
        );
        // Duplicate key 1, written by hand: a3 00 65 "claim" 01 07 01 08
        let dup = [
            0xa3, 0x00, 0x65, b'c', b'l', b'a', b'i', b'm', 0x01, 0x07, 0x01, 0x08,
        ];
        assert_eq!(ClientMessage::decode(&dup).unwrap_err(), WireError::Shape);
        let mut trailing = ClientMessage::Allocate.encode();
        trailing.push(0);
        assert_eq!(
            ClientMessage::decode(&trailing).unwrap_err(),
            WireError::Cbor
        );
    }

    #[test]
    fn encoding_is_deterministic_and_sorted() {
        // Keys given out of order come out sorted: {0: "allocate"} is a1 00 68 ...
        let a = ClientMessage::Allocate.encode();
        assert_eq!(&a[..2], &[0xa1, 0x00]);
        let h = DataHeader {
            transfer_id: [1; 16],
            entry: 2,
            first_chunk: 3,
        };
        let e = h.encode();
        assert_eq!(e[0], 0xa3);
        assert_eq!(e[1], 0x01);
        assert_eq!(DataHeader::decode(&e).unwrap(), h);
    }

    fn sample_offer() -> Control {
        Control::Offer {
            manifest: Manifest {
                transfer_id: [4; 16],
                entries: vec![
                    Entry {
                        path: vec!["docs".into()],
                        kind: EntryKind::Dir,
                        size: 0,
                        hash: None,
                        mtime: None,
                    },
                    Entry {
                        path: vec!["docs".into(), "a.txt".into()],
                        kind: EntryKind::File,
                        size: 5,
                        hash: Some([7; 32]),
                        mtime: Some(1_700_000_000),
                    },
                ],
                total_size: 5,
                chunk_size: 1 << 20,
            },
            content_key: [8; 32].into(),
            signature: [9; 64],
            progress: true,
            text: false,
            padding: Vec::new(),
            padded_chunks: false,
        }
    }

    #[test]
    fn control_round_trip() {
        let msgs = [
            Control::Confirm,
            sample_offer(),
            Control::Accept {
                transfer_id: [1; 16],
                wanted: vec![(0, vec![]), (1, vec![0b101])],
                progress: true,
                padded_chunks: true,
            },
            Control::Accept {
                transfer_id: [1; 16],
                wanted: vec![],
                progress: false,
                padded_chunks: false,
            },
            Control::Received {
                transfer_id: [1; 16],
                bytes: 7 << 20,
            },
            Control::Reject {
                transfer_id: [1; 16],
                reason: RejectReason::NoSpace,
            },
            Control::EntryDone {
                transfer_id: [1; 16],
                index: 3,
                ok: false,
            },
            Control::Cancel {
                transfer_id: [1; 16],
                reason: "stopped".into(),
            },
        ];
        for m in msgs {
            assert_eq!(Control::decode(&m.encode()).unwrap(), m);
        }
    }

    #[test]
    fn offer_rules() {
        let Control::Offer {
            mut manifest,
            content_key,
            signature,
            ..
        } = sample_offer()
        else {
            unreachable!()
        };
        // Total size must match the sum of entries.
        manifest.total_size = 6;
        let bad = Control::Offer {
            manifest: manifest.clone(),
            content_key: content_key.clone(),
            signature,
            progress: false,
            text: false,
            padding: Vec::new(),
            padded_chunks: false,
        };
        assert_eq!(
            Control::decode(&bad.encode()).unwrap_err(),
            WireError::Field(3)
        );
        // Chunk size is fixed.
        manifest.total_size = 5;
        manifest.chunk_size = 4096;
        let bad = Control::Offer {
            manifest: manifest.clone(),
            content_key: content_key.clone(),
            signature,
            progress: false,
            text: false,
            padding: Vec::new(),
            padded_chunks: false,
        };
        assert_eq!(
            Control::decode(&bad.encode()).unwrap_err(),
            WireError::Field(4)
        );
        // Files need a hash.
        manifest.chunk_size = 1 << 20;
        manifest.entries[1].hash = None;
        let bad = Control::Offer {
            manifest,
            content_key,
            signature,
            progress: false,
            text: false,
            padding: Vec::new(),
            padded_chunks: false,
        };
        assert_eq!(
            Control::decode(&bad.encode()).unwrap_err(),
            WireError::Missing(4)
        );
    }

    /// Offers and accepts from versions before #211 have no progress
    /// field and read as not reporting; a field that is not a boolean is
    /// refused. The progress field is outside what the signature covers.
    #[test]
    fn progress_fields_are_optional() {
        let Control::Offer {
            manifest,
            content_key,
            signature,
            ..
        } = sample_offer()
        else {
            unreachable!()
        };
        let old = Control::Offer {
            manifest: manifest.clone(),
            content_key: content_key.clone(),
            signature,
            progress: false,
            text: false,
            padding: Vec::new(),
            padded_chunks: false,
        };
        let bytes_old = old.encode();
        assert!(!bytes_old.windows(2).any(|w| w == [0x07, 0xf5]));
        assert_eq!(Control::decode(&bytes_old).unwrap(), old);
        let new = sample_offer();
        assert_ne!(new.encode(), bytes_old);
        assert_eq!(Control::decode(&new.encode()).unwrap(), new);

        let mut fields = manifest.fields();
        fields.push((0, text("offer")));
        fields.push((5, bytes(content_key.as_bytes())));
        fields.push((6, bytes(&signature)));
        fields.push((7, int(1)));
        assert_eq!(
            Control::decode(&encode_map(fields)).unwrap_err(),
            WireError::Field(7)
        );

        let accept = encode_map(vec![
            (0, text("accept")),
            (1, bytes(&[1; 16])),
            (2, Value::Array(vec![])),
        ]);
        assert_eq!(
            Control::decode(&accept).unwrap(),
            Control::Accept {
                transfer_id: [1; 16],
                wanted: vec![],
                progress: false,
                padded_chunks: false,
            }
        );
        let bad = encode_map(vec![
            (0, text("accept")),
            (1, bytes(&[1; 16])),
            (2, Value::Array(vec![])),
            (3, text("yes")),
        ]);
        assert_eq!(Control::decode(&bad).unwrap_err(), WireError::Field(3));

        // An explicit false reads like an absent field, and is left out
        // again when encoded.
        let mut fields = manifest.fields();
        fields.push((0, text("offer")));
        fields.push((5, bytes(content_key.as_bytes())));
        fields.push((6, bytes(&signature)));
        fields.push((7, Value::Bool(false)));
        let decoded = Control::decode(&encode_map(fields)).unwrap();
        assert_eq!(decoded, old);
        assert_eq!(decoded.encode(), bytes_old);

        // A report needs its byte count.
        let short = encode_map(vec![(0, text("received")), (1, bytes(&[1; 16]))]);
        assert_eq!(Control::decode(&short).unwrap_err(), WireError::Missing(2));
    }

    /// Field 8 marks a text (#313). An offer without it reads as files, so
    /// an older sender's offers mean what they did; an older receiver
    /// ignores it and saves the file. It is outside the signature, so the
    /// signed bytes of a text offer are those of the same file offer.
    #[test]
    fn the_text_field_is_optional_and_unsigned() {
        let Control::Offer {
            manifest,
            content_key,
            signature,
            ..
        } = sample_offer()
        else {
            unreachable!()
        };
        let file = Control::Offer {
            manifest: manifest.clone(),
            content_key: content_key.clone(),
            signature,
            progress: true,
            text: false,
            padding: Vec::new(),
            padded_chunks: false,
        };
        let marked = Control::Offer {
            manifest: manifest.clone(),
            content_key: content_key.clone(),
            signature,
            progress: true,
            text: true,
            padding: Vec::new(),
            padded_chunks: false,
        };
        assert!(!file.encode().windows(2).any(|w| w == [0x08, 0xf5]));
        assert!(marked.encode().windows(2).any(|w| w == [0x08, 0xf5]));
        assert_eq!(Control::decode(&marked.encode()).unwrap(), marked);
        assert_eq!(Control::decode(&file.encode()).unwrap(), file);
        let Control::Offer { manifest: m, .. } = Control::decode(&marked.encode()).unwrap() else {
            unreachable!()
        };
        assert_eq!(m.signed_bytes(), manifest.signed_bytes());

        let mut fields = manifest.fields();
        fields.push((0, text("offer")));
        fields.push((5, bytes(content_key.as_bytes())));
        fields.push((6, bytes(&signature)));
        fields.push((8, text("yes")));
        assert_eq!(
            Control::decode(&encode_map(fields)).unwrap_err(),
            WireError::Field(8)
        );
    }

    #[test]
    fn offer_padding_len_covers_all_residues_gaps_and_max_boundaries() {
        let added_for = |pad_len: usize| -> usize {
            match pad_len {
                0 => 0,
                1..=23 => pad_len + 2,
                24..=255 => pad_len + 3,
                256..=65535 => pad_len + 4,
                _ => unreachable!(),
            }
        };

        for unpadded in 0..=8200 {
            let pad_len = offer_padding_len(unpadded).unwrap();
            let total = unpadded + added_for(pad_len);
            assert_eq!(total % MANIFEST_PAD_BYTES, 0, "unpadded={unpadded}");
            assert!(total <= crate::limits::MAX_MANIFEST_BYTES);
        }

        // Verify the exact 4 CBOR bstr gap boundaries around 4096.
        assert_eq!(offer_padding_len(3836), Ok(256));
        assert_eq!(offer_padding_len(3837), Ok(4351));
        assert_eq!(offer_padding_len(3838), Ok(255));
        assert_eq!(offer_padding_len(4069), Ok(24));
        assert_eq!(offer_padding_len(4070), Ok(4118));
        assert_eq!(offer_padding_len(4071), Ok(23));
        assert_eq!(offer_padding_len(4093), Ok(1));
        assert_eq!(offer_padding_len(4094), Ok(4094));
        assert_eq!(offer_padding_len(4095), Ok(4093));
        assert_eq!(offer_padding_len(4096), Ok(0));

        // Exhaustive check near MAX_MANIFEST_BYTES (16_777_216 = 4096 * 4096).
        let max = crate::limits::MAX_MANIFEST_BYTES;
        let overflow_gaps = [max - 259, max - 26, max - 2, max - 1];
        for unpadded in (max - MANIFEST_PAD_BYTES)..=(max + 4) {
            let res = offer_padding_len(unpadded);
            if unpadded > max || overflow_gaps.contains(&unpadded) {
                assert_eq!(res, Err(WireError::Limit("manifest size")), "u={unpadded}");
            } else {
                let pad_len = res.unwrap();
                let total = unpadded + added_for(pad_len);
                let expected = if unpadded == max - MANIFEST_PAD_BYTES {
                    unpadded
                } else {
                    max
                };
                assert_eq!(total, expected, "u={unpadded}");
            }
        }
    }

    #[test]
    fn padded_chunk_len_uses_power_of_two_buckets_64k_to_1m() {
        const KIB: u64 = 1024;
        assert_eq!(padded_chunk_len(0), 64 * 1024);
        assert_eq!(padded_chunk_len(1), 64 * 1024);
        assert_eq!(padded_chunk_len(64 * KIB - 1), 64 * 1024);
        assert_eq!(padded_chunk_len(64 * KIB), 64 * 1024);
        assert_eq!(padded_chunk_len(64 * KIB + 1), 128 * 1024);
        assert_eq!(padded_chunk_len(100 * KIB), 128 * 1024);
        assert_eq!(padded_chunk_len(128 * KIB), 128 * 1024);
        assert_eq!(padded_chunk_len(128 * KIB + 1), 256 * 1024);
        assert_eq!(padded_chunk_len(256 * KIB), 256 * 1024);
        assert_eq!(padded_chunk_len(256 * KIB + 1), 512 * 1024);
        assert_eq!(padded_chunk_len(512 * KIB), 512 * 1024);
        assert_eq!(padded_chunk_len(512 * KIB + 1), 1024 * 1024);
        assert_eq!(padded_chunk_len(1024 * KIB), 1024 * 1024);
        assert_eq!(padded_chunk_len(u64::MAX), 1024 * 1024);
    }

    #[test]
    fn pad_offer_hits_exact_4kib_across_all_4096_residue_classes() {
        let mut seen_residues = vec![false; MANIFEST_PAD_BYTES];
        // Start with 20 entries whose names are 24 bytes each (2-byte CBOR tstr
        // header) and grow one byte at a time up to 255 bytes per entry: every
        // step increases encoded Offer length by exactly 1 byte, exercising all
        // 4096 residue classes mod 4096 without skipping a single value.
        let mut lengths = [24usize; 20];
        let mut active = 0usize;
        for _ in 0..=4200 {
            let entries: Vec<Entry> = lengths
                .iter()
                .enumerate()
                .map(|(i, &len)| Entry {
                    path: vec![format!("f{i:02}_{}", "x".repeat(len - 4))],
                    kind: EntryKind::Dir,
                    size: 0,
                    hash: None,
                    mtime: None,
                })
                .collect();
            let manifest = Manifest {
                transfer_id: [4; 16],
                entries,
                total_size: 0,
                chunk_size: 1 << 20,
            };
            let signed_before = manifest.signed_bytes();
            let mut offer = Control::Offer {
                manifest,
                content_key: [8; 32].into(),
                signature: [9; 64],
                progress: true,
                text: false,
                padding: Vec::new(),
                padded_chunks: true,
            };
            let unpadded = offer.encode().len();
            seen_residues[unpadded % MANIFEST_PAD_BYTES] = true;

            offer.pad_offer().unwrap();
            let enc = offer.encode();
            assert_eq!(
                enc.len() % MANIFEST_PAD_BYTES,
                0,
                "unpadded={unpadded} enc={}",
                enc.len()
            );
            assert!(enc.len() <= crate::limits::MAX_MANIFEST_BYTES);
            let decoded = Control::decode(&enc).unwrap();
            assert_eq!(decoded, offer);

            // Idempotency: padding a second time yields identical bytes.
            let enc_first = enc.clone();
            offer.pad_offer().unwrap();
            assert_eq!(offer.encode(), enc_first);

            // Signed bytes are completely unaffected by padding or padded_chunks.
            let Control::Offer { manifest: m, .. } = decoded else {
                unreachable!()
            };
            assert_eq!(m.signed_bytes(), signed_before);

            if lengths[active] == 255 {
                active += 1;
            }
            if active < lengths.len() {
                lengths[active] += 1;
            }
        }

        // Also explicitly check a non-Offer message is a no-op.
        let mut confirm = Control::Confirm;
        assert_eq!(confirm.pad_offer(), Ok(()));
        assert_eq!(confirm, Control::Confirm);

        // Every single residue class 0..4096 (including all 4 CBOR bstr gaps) was tested.
        assert!(
            seen_residues.iter().all(|&hit| hit),
            "missed residue classes"
        );
    }

    #[test]
    fn padding_and_padded_chunks_fields_validate_strictly_and_stay_backwards_compatible() {
        let Control::Offer {
            manifest,
            content_key,
            signature,
            ..
        } = sample_offer()
        else {
            unreachable!()
        };

        let make_raw_offer = |extra: Vec<(u64, Value)>| {
            let mut fields = manifest.fields();
            fields.push((0, text("offer")));
            fields.push((5, bytes(content_key.as_ref())));
            fields.push((6, bytes(&signature)));
            fields.extend(extra);
            encode_map(fields)
        };

        // Non-bytes key 9 -> WireError::Field(9).
        assert_eq!(
            Control::decode(&make_raw_offer(vec![(9, text("zero"))])).unwrap_err(),
            WireError::Field(9)
        );
        // Non-zero padding byte at start, middle, and end -> WireError::Field(9).
        for bad_pad in [vec![1, 0, 0, 0], vec![0, 0, 0xff, 0], vec![0, 0, 0, 1]] {
            assert_eq!(
                Control::decode(&make_raw_offer(vec![(9, bytes(&bad_pad))])).unwrap_err(),
                WireError::Field(9)
            );
        }
        // Empty byte string in key 9 decodes to empty padding and omits key 9 on re-encode.
        let empty_pad_decoded = Control::decode(&make_raw_offer(vec![(9, bytes(&[]))])).unwrap();
        let baseline = Control::Offer {
            manifest: manifest.clone(),
            content_key: content_key.clone(),
            signature,
            progress: false,
            text: false,
            padding: Vec::new(),
            padded_chunks: false,
        };
        assert_eq!(empty_pad_decoded, baseline);
        assert_eq!(empty_pad_decoded.encode(), baseline.encode());

        // Non-bool key 10 -> WireError::Field(10); explicit false omits key 10.
        assert_eq!(
            Control::decode(&make_raw_offer(vec![(10, int(1))])).unwrap_err(),
            WireError::Field(10)
        );
        let false_flag = Control::decode(&make_raw_offer(vec![(10, Value::Bool(false))])).unwrap();
        assert_eq!(false_flag, baseline);
        assert_eq!(false_flag.encode(), baseline.encode());

        // Accept key 4: absent reads as false (old peer), non-bool rejected with Field(4),
        // explicit false normalizes to omitted.
        let accept_bad = encode_map(vec![
            (0, text("accept")),
            (1, bytes(&[1; 16])),
            (2, Value::Array(vec![])),
            (4, int(1)),
        ]);
        assert_eq!(
            Control::decode(&accept_bad).unwrap_err(),
            WireError::Field(4)
        );
        let accept_false = encode_map(vec![
            (0, text("accept")),
            (1, bytes(&[1; 16])),
            (2, Value::Array(vec![])),
            (4, Value::Bool(false)),
        ]);
        let decoded_accept = Control::decode(&accept_false).unwrap();
        assert_eq!(
            decoded_accept,
            Control::Accept {
                transfer_id: [1; 16],
                wanted: vec![],
                progress: false,
                padded_chunks: false,
            }
        );
        assert!(
            !decoded_accept
                .encode()
                .windows(2)
                .any(|w| w == [0x04, 0xf4])
        );

        // Oversized input (> MAX_CONTROL_MESSAGE) rejected before CBOR parse.
        let huge = vec![0u8; MAX_CONTROL_MESSAGE + 1];
        assert_eq!(
            Control::decode(&huge).unwrap_err(),
            WireError::Limit("manifest size")
        );
    }

    #[test]
    fn signed_bytes_exclude_the_content_key() {
        let Control::Offer { manifest, .. } = sample_offer() else {
            unreachable!()
        };
        let signed = manifest.signed_bytes();
        assert!(!signed.windows(32).any(|w| w == [8u8; 32]));
    }

    #[test]
    fn hints_round_trip_and_limits() {
        let h = Hints {
            versions: vec![0],
            endpoint_key: [3; 32],
            public: vec![],
            local: vec![
                Address("127.0.0.1:4000".parse().unwrap()),
                Address("[::1]:5000".parse().unwrap()),
            ],
            relay: None,
        };
        assert_eq!(Hints::decode(&h.encode()).unwrap(), h);
        let many = Hints {
            local: vec![Address("10.0.0.1:1".parse().unwrap()); MAX_HINT_ADDRESSES + 1],
            ..h
        };
        assert_eq!(
            Hints::decode(&many.encode()).unwrap_err(),
            WireError::Limit("hint addresses")
        );
    }

    #[test]
    fn certificate_round_trip_and_signed_bytes() {
        let c = Certificate {
            version: CERT_VERSION_V0,
            signing_key: [1; 32],
            static_key: [2; 32],
            kem_key: vec![3; KEM_KEY_SIZE],
            created: 1_800_000_000,
            signature: [4; 64],
            pq_signing_key: None,
            pq_signature: None,
        };
        let enc = c.encode();
        // v0 wire compatibility: exact 6-field map with no PQ fields.
        assert_eq!(enc[0], 0xa6);
        assert_eq!(Certificate::decode(&enc).unwrap(), c);
        assert!(!c.signed_bytes().windows(64).any(|w| w == [4u8; 64]));
        let bad = Certificate {
            kem_key: vec![3; 10],
            ..c
        };
        assert_eq!(
            Certificate::decode(&bad.encode()).unwrap_err(),
            WireError::Field(4)
        );
    }

    #[test]
    fn hybrid_certificate_v1_round_trip_and_error_variants() {
        let v1 = Certificate {
            version: CERT_VERSION_V1,
            signing_key: [1; 32],
            static_key: [2; 32],
            kem_key: vec![3; KEM_KEY_SIZE],
            created: 1_800_000_000,
            signature: [4; 64],
            pq_signing_key: Some(vec![5; PQ_SIGNING_KEY_SIZE]),
            pq_signature: Some(vec![6; PQ_SIGNATURE_SIZE]),
        };
        let enc = v1.encode();
        // 8-field canonical CBOR map that fits comfortably within the 16 KiB
        // mailbox body limit even with a 16-byte AEAD tag.
        assert_eq!(enc[0], 0xa8);
        assert!(enc.len() + 16 <= MAX_MAILBOX_BODY);
        assert_eq!(Certificate::decode(&enc).unwrap(), v1);

        // `signed_bytes` covers version and `pq_signing_key` (field 7) while
        // excluding both signatures (fields 6 and 8).
        let signed = v1.signed_bytes();
        assert_eq!(signed[0], 0xa6);
        assert!(
            signed
                .windows(PQ_SIGNING_KEY_SIZE)
                .any(|w| w == [5u8; PQ_SIGNING_KEY_SIZE])
        );
        assert!(!signed.windows(64).any(|w| w == [4u8; 64]));
        assert!(
            !signed
                .windows(PQ_SIGNATURE_SIZE)
                .any(|w| w == [6u8; PQ_SIGNATURE_SIZE])
        );

        let mut mutated_pq_key = v1.clone();
        mutated_pq_key.pq_signing_key = Some(vec![9; PQ_SIGNING_KEY_SIZE]);
        assert_ne!(mutated_pq_key.signed_bytes(), signed);

        // Missing PQ fields in v1 -> Missing(7) / Missing(8).
        let missing_pq_key = Certificate {
            pq_signing_key: None,
            ..v1.clone()
        };
        assert_eq!(
            Certificate::decode(&missing_pq_key.encode()).unwrap_err(),
            WireError::Missing(7)
        );
        let missing_pq_sig = Certificate {
            pq_signature: None,
            ..v1.clone()
        };
        assert_eq!(
            Certificate::decode(&missing_pq_sig.encode()).unwrap_err(),
            WireError::Missing(8)
        );

        // Wrong PQ key/signature lengths in v1 -> Field(7) / Field(8).
        for bad_len in [0usize, PQ_SIGNING_KEY_SIZE - 1, PQ_SIGNING_KEY_SIZE + 1] {
            let bad = Certificate {
                pq_signing_key: Some(vec![5; bad_len]),
                ..v1.clone()
            };
            assert_eq!(
                Certificate::decode(&bad.encode()).unwrap_err(),
                WireError::Field(7)
            );
        }
        for bad_len in [0usize, PQ_SIGNATURE_SIZE - 1, PQ_SIGNATURE_SIZE + 1] {
            let bad = Certificate {
                pq_signature: Some(vec![6; bad_len]),
                ..v1.clone()
            };
            assert_eq!(
                Certificate::decode(&bad.encode()).unwrap_err(),
                WireError::Field(8)
            );
        }

        // Wrong CBOR types for fields 7 and 8 -> Field(7) / Field(8).
        let bad_type_7 = encode_map(vec![
            (1, int(CERT_VERSION_V1)),
            (2, bytes(&[1; 32])),
            (3, bytes(&[2; 32])),
            (4, bytes(&[3; KEM_KEY_SIZE])),
            (5, int(1_800_000_000)),
            (6, bytes(&[4; 64])),
            (7, text("not-bytes")),
            (8, bytes(&[6; PQ_SIGNATURE_SIZE])),
        ]);
        assert_eq!(
            Certificate::decode(&bad_type_7).unwrap_err(),
            WireError::Field(7)
        );
        let bad_type_8 = encode_map(vec![
            (1, int(CERT_VERSION_V1)),
            (2, bytes(&[1; 32])),
            (3, bytes(&[2; 32])),
            (4, bytes(&[3; KEM_KEY_SIZE])),
            (5, int(1_800_000_000)),
            (6, bytes(&[4; 64])),
            (7, bytes(&[5; PQ_SIGNING_KEY_SIZE])),
            (8, int(42)),
        ]);
        assert_eq!(
            Certificate::decode(&bad_type_8).unwrap_err(),
            WireError::Field(8)
        );

        // v0 certificate smuggling PQ fields must be rejected.
        let v0_smuggle_key = encode_map(vec![
            (1, int(CERT_VERSION_V0)),
            (2, bytes(&[1; 32])),
            (3, bytes(&[2; 32])),
            (4, bytes(&[3; KEM_KEY_SIZE])),
            (5, int(1_800_000_000)),
            (6, bytes(&[4; 64])),
            (7, bytes(&[5; PQ_SIGNING_KEY_SIZE])),
        ]);
        assert_eq!(
            Certificate::decode(&v0_smuggle_key).unwrap_err(),
            WireError::Field(7)
        );
        let v0_smuggle_sig = encode_map(vec![
            (1, int(CERT_VERSION_V0)),
            (2, bytes(&[1; 32])),
            (3, bytes(&[2; 32])),
            (4, bytes(&[3; KEM_KEY_SIZE])),
            (5, int(1_800_000_000)),
            (6, bytes(&[4; 64])),
            (8, bytes(&[6; PQ_SIGNATURE_SIZE])),
        ]);
        assert_eq!(
            Certificate::decode(&v0_smuggle_sig).unwrap_err(),
            WireError::Field(8)
        );

        // Unsupported certificate versions -> Field(1).
        for bad_ver in [2u64, u64::MAX] {
            let bad = Certificate {
                version: bad_ver,
                ..v1.clone()
            };
            assert_eq!(
                Certificate::decode(&bad.encode()).unwrap_err(),
                WireError::Field(1)
            );
        }

        // Oversized certificate input is rejected before CBOR decoding.
        assert_eq!(
            Certificate::decode(&vec![0u8; MAX_MAILBOX_BODY + 1]).unwrap_err(),
            WireError::Limit("certificate size")
        );

        // Duplicate key -> Shape; trailing byte -> Cbor.
        let dup = [0xa2, 0x01, 0x01, 0x01, 0x01];
        assert_eq!(Certificate::decode(&dup).unwrap_err(), WireError::Shape);
        let mut trailing = enc.clone();
        trailing.push(0x00);
        assert_eq!(Certificate::decode(&trailing).unwrap_err(), WireError::Cbor);

        // Unknown extension key is ignored and stripped on re-encode.
        let with_unknown = encode_map(vec![
            (1, int(CERT_VERSION_V1)),
            (2, bytes(&[1; 32])),
            (3, bytes(&[2; 32])),
            (4, bytes(&[3; KEM_KEY_SIZE])),
            (5, int(1_800_000_000)),
            (6, bytes(&[4; 64])),
            (7, bytes(&[5; PQ_SIGNING_KEY_SIZE])),
            (8, bytes(&[6; PQ_SIGNATURE_SIZE])),
            (99, text("future")),
        ]);
        assert_eq!(Certificate::decode(&with_unknown).unwrap(), v1);
    }

    #[test]
    fn framing() {
        for n in [0usize, 1, 127, 128, 300, MAX_FRAME] {
            let enc = encode_length(n);
            let mut d = LengthDecoder::new(MAX_FRAME);
            let mut got = None;
            for b in enc {
                got = d.push(b).unwrap();
            }
            assert_eq!(got, Some(n));
        }
        let mut d = LengthDecoder::new(MAX_FRAME);
        let enc = encode_length(MAX_FRAME + 1);
        let mut res = Ok(None);
        for b in enc {
            res = d.push(b);
            if res.is_err() {
                break;
            }
        }
        assert!(res.is_err());
        // Non-minimal: 0x80 0x00 encodes 0 in two bytes.
        let mut d = LengthDecoder::new(MAX_FRAME);
        assert_eq!(d.push(0x80).unwrap(), None);
        assert!(d.push(0x00).is_err());
        // Endless continuation bytes are cut off.
        let mut d = LengthDecoder::new(usize::MAX);
        let mut failed = false;
        for _ in 0..10 {
            if d.push(0xff).is_err() {
                failed = true;
                break;
            }
        }
        assert!(failed);
    }

    /// A cheap, always-on stand-in for the fuzzers: every single-byte change
    /// and every truncation of valid messages must decode or fail cleanly,
    /// and whatever decodes must round-trip.
    #[test]
    fn mutations_never_panic_and_round_trip() {
        let samples = vec![
            sample_offer().encode(),
            ClientMessage::Add {
                phase: "hints".into(),
                body: vec![1; 20],
            }
            .encode(),
            Hints {
                versions: vec![0],
                endpoint_key: [3; 32],
                public: vec![Address("1.2.3.4:5".parse().unwrap())],
                local: vec![],
                relay: Some("wss://r".into()),
            }
            .encode(),
        ];
        for sample in samples {
            for cut in 0..sample.len() {
                check_all(&sample[..cut]);
            }
            for pos in 0..sample.len() {
                for delta in [1u8, 0x80, 0xff] {
                    let mut m = sample.clone();
                    m[pos] = m[pos].wrapping_add(delta);
                    check_all(&m);
                }
            }
        }
    }

    fn check_all(data: &[u8]) {
        if let Ok(m) = ClientMessage::decode(data) {
            assert_eq!(ClientMessage::decode(&m.encode()).unwrap(), m);
        }
        if let Ok(m) = ServerMessage::decode(data) {
            assert_eq!(ServerMessage::decode(&m.encode()).unwrap(), m);
        }
        if let Ok(m) = Control::decode(data) {
            assert_eq!(Control::decode(&m.encode()).unwrap(), m);
        }
        if let Ok(m) = Certificate::decode(data) {
            assert_eq!(Certificate::decode(&m.encode()).unwrap(), m);
        }
        if let Ok(m) = Hints::decode(data) {
            assert_eq!(Hints::decode(&m.encode()).unwrap(), m);
        }
        if let Ok(m) = DataHeader::decode(data) {
            assert_eq!(DataHeader::decode(&m.encode()).unwrap(), m);
        }
    }

    #[test]
    fn streaming_encoder_matches_ciborium_byte_for_byte() {
        let offer = sample_offer();
        let Control::Offer {
            ref manifest,
            ref content_key,
            signature,
            progress,
            text: is_text,
            ..
        } = offer
        else {
            unreachable!()
        };
        assert_eq!(manifest.signed_bytes(), encode_map(manifest.fields()));

        let mut offer_fields = manifest.fields();
        offer_fields.push((0, text("offer")));
        offer_fields.push((5, bytes(content_key.as_bytes())));
        offer_fields.push((6, bytes(&signature)));
        if progress {
            offer_fields.push((7, Value::Bool(true)));
        }
        if is_text {
            offer_fields.push((8, Value::Bool(true)));
        }
        assert_eq!(offer.encode(), encode_map(offer_fields));

        // Verify all unsigned integer encoding widths (0..=u64::MAX).
        for v in [
            0u64,
            23,
            24,
            255,
            256,
            65_535,
            65_536,
            u64::from(u32::MAX),
            u64::from(u32::MAX) + 1,
            u64::MAX,
        ] {
            let dh = DataHeader {
                transfer_id: [0xaa; 16],
                entry: v,
                first_chunk: v,
            };
            let ref_bytes = encode_map(vec![(1, bytes(&[0xaa; 16])), (2, int(v)), (3, int(v))]);
            assert_eq!(dh.encode(), ref_bytes);
            assert_eq!(DataHeader::decode(&ref_bytes).unwrap(), dh);
        }
    }

    #[test]
    fn streaming_decoder_handles_indefinite_containers_and_strings() {
        // Indefinite-length offer map with out-of-order keys, indefinite entries
        // array, indefinite entry map, indefinite path array, and indefinite
        // text/byte strings.
        let mut raw = Vec::new();
        raw.push(0xbf); // indefinite map
        // Key 4 before key 0 (out-of-order)
        raw.extend_from_slice(&[0x04, 0x1a, 0x00, 0x10, 0x00, 0x00]); // 4: 1 MiB
        raw.extend_from_slice(&[0x03, 0x05]); // 3: 5
        // Key 2: indefinite array of 1 indefinite entry map
        raw.extend_from_slice(&[0x02, 0x9f, 0xbf]);
        // Entry key 1: indefinite path array with indefinite text string "ab"
        raw.extend_from_slice(&[0x01, 0x9f, 0x7f, 0x61, b'a', 0x61, b'b', 0xff, 0xff]);
        // Entry key 2: "file"
        raw.extend_from_slice(&[0x02, 0x64, b'f', b'i', b'l', b'e']);
        // Entry key 3: size 5
        raw.extend_from_slice(&[0x03, 0x05]);
        // Entry key 4: indefinite 32-byte hash split across two chunks
        raw.push(0x04);
        raw.push(0x5f);
        raw.push(0x50);
        raw.extend_from_slice(&[0x77; 16]);
        raw.push(0x50);
        raw.extend_from_slice(&[0x88; 16]);
        raw.push(0xff);
        // End entry map and entries array
        raw.extend_from_slice(&[0xff, 0xff]);
        // Key 1: transfer_id
        raw.push(0x01);
        raw.push(0x50);
        raw.extend_from_slice(&[0x11; 16]);
        // Key 5: content_key
        raw.push(0x05);
        raw.extend_from_slice(&[0x58, 32]);
        raw.extend_from_slice(&[0x22; 32]);
        // Key 6: signature
        raw.push(0x06);
        raw.extend_from_slice(&[0x58, 64]);
        raw.extend_from_slice(&[0x33; 64]);
        // Key 0 last: "offer"
        raw.extend_from_slice(&[0x00, 0x65, b'o', b'f', b'f', b'e', b'r']);
        raw.push(0xff); // end top-level map

        let decoded = Control::decode(&raw).unwrap();
        let Control::Offer { manifest, .. } = decoded else {
            unreachable!()
        };
        assert_eq!(manifest.entries.len(), 1);
        assert_eq!(manifest.entries[0].path, vec!["ab".to_owned()]);
        let mut expected_hash = [0x77u8; 32];
        expected_hash[16..].fill(0x88);
        assert_eq!(manifest.entries[0].hash, Some(expected_hash));

        // Indefinite accept wanted array & pair
        let mut accept_raw = vec![0xbf, 0x00, 0x66];
        accept_raw.extend_from_slice(b"accept");
        accept_raw.push(0x01);
        accept_raw.push(0x50);
        accept_raw.extend_from_slice(&[0x44; 16]);
        accept_raw.extend_from_slice(&[0x02, 0x9f, 0x9f, 0x00, 0x41, 0x03, 0xff, 0xff, 0xff]);
        assert_eq!(
            Control::decode(&accept_raw).unwrap(),
            Control::Accept {
                transfer_id: [0x44; 16],
                wanted: vec![(0, vec![0x03])],
                progress: false,
                padded_chunks: false,
            }
        );

        // Indefinite hints arrays & addresses
        let mut hints_raw = vec![0xbf];
        hints_raw.extend_from_slice(&[0x01, 0x9f, 0x00, 0xff]);
        hints_raw.push(0x02);
        hints_raw.extend_from_slice(&[0x58, 32]);
        hints_raw.extend_from_slice(&[0x55; 32]);
        hints_raw.extend_from_slice(&[
            0x03, 0x9f, 0x9f, 0x44, 127, 0, 0, 1, 0x19, 0x10, 0x00, 0xff, 0xff,
        ]);
        hints_raw.extend_from_slice(&[0x04, 0x9f, 0xff]);
        hints_raw.push(0xff);
        let h = Hints::decode(&hints_raw).unwrap();
        assert_eq!(h.versions, vec![0]);
        assert_eq!(h.public, vec![Address("127.0.0.1:4096".parse().unwrap())]);
    }

    #[test]
    fn streaming_decoder_enforces_cbor_and_protocol_errors() {
        // Empty, bare break, reserved additional info, non-map vs malformed non-map.
        assert_eq!(Control::decode(&[]).unwrap_err(), WireError::Cbor);
        assert_eq!(Control::decode(&[0xff]).unwrap_err(), WireError::Cbor);
        assert_eq!(Control::decode(&[0x1c]).unwrap_err(), WireError::Cbor);
        assert_eq!(Control::decode(&[0x1f]).unwrap_err(), WireError::Cbor);
        assert_eq!(Control::decode(&[0x00]).unwrap_err(), WireError::Shape);
        assert_eq!(Control::decode(&[0x00, 0x00]).unwrap_err(), WireError::Cbor);

        // Unknown keys carrying negative ints, tags, floats, simple values, nested maps,
        // and non-u64 keys are skipped cleanly without allocating a DOM.
        let mut exotic = vec![0xa9]; // 9-entry map
        exotic.extend_from_slice(&[0x00, 0x67]);
        exotic.extend_from_slice(b"confirm");
        exotic.extend_from_slice(&[0x61, b'k', 0x20]); // "k": -1
        exotic.extend_from_slice(&[0x20, 0xc0, 0x61, b't']); // -1: tag(0, "t")
        exotic.extend_from_slice(&[0x18, 50, 0xf9, 0x3c, 0x00]); // 50: f16(1.0)
        exotic.extend_from_slice(&[0x18, 51, 0xfa, 0x00, 0x00, 0x00, 0x00]); // 51: f32
        exotic.extend_from_slice(&[0x18, 52, 0xfb, 0, 0, 0, 0, 0, 0, 0, 0]); // 52: f64
        exotic.extend_from_slice(&[0x18, 53, 0xf8, 0x20]); // 53: simple(32)
        exotic.extend_from_slice(&[0x18, 54, 0xf6]); // 54: null
        exotic.extend_from_slice(&[0x18, 55, 0xbf, 0x61, b'a', 0x01, 0xff]); // 55: indef map
        assert_eq!(Control::decode(&exotic).unwrap(), Control::Confirm);

        // Simple value < 32 in 1-byte form (RFC 8949 section 3.3) is malformed.
        let bad_simple = [
            0xa2, 0x00, 0x67, b'c', b'o', b'n', b'f', b'i', b'r', b'm', 0x09, 0xf8, 0x1f,
        ];
        assert_eq!(Control::decode(&bad_simple).unwrap_err(), WireError::Cbor);

        // Invalid UTF-8 in both definite and indefinite text strings is malformed.
        let bad_utf8 = [0xa1, 0x00, 0x62, 0xff, 0xfe];
        assert_eq!(Control::decode(&bad_utf8).unwrap_err(), WireError::Cbor);
        let bad_indef_utf8 = [0xa1, 0x00, 0x7f, 0x62, 0xff, 0xfe, 0xff];
        assert_eq!(
            Control::decode(&bad_indef_utf8).unwrap_err(),
            WireError::Cbor
        );

        // Nested indefinite byte string is malformed per RFC 8949 section 3.2.3.
        let nested_indef = [
            0xa2, 0x00, 0x67, b'c', b'o', b'n', b'f', b'i', b'r', b'm', 0x09, 0x5f, 0x5f, 0xff,
            0xff,
        ];
        assert_eq!(Control::decode(&nested_indef).unwrap_err(), WireError::Cbor);

        // Recursion limit: 17 nested arrays inside an unknown key must fail with Cbor.
        let mut deep = vec![0xa2, 0x00, 0x67];
        deep.extend_from_slice(b"confirm");
        deep.push(0x09);
        deep.extend(std::iter::repeat_n(0x81, 17));
        deep.push(0x00);
        assert_eq!(Control::decode(&deep).unwrap_err(), WireError::Cbor);

        // MAX_MAP_KEYS = 64 accepted, 65 rejected with Limit("map keys").
        let make_keys = |n: usize| {
            let mut fields: Vec<(u64, Value)> = (1..n).map(|i| (i as u64, int(0))).collect();
            fields.push((0, text("confirm")));
            encode_map(fields)
        };
        assert_eq!(Control::decode(&make_keys(64)).unwrap(), Control::Confirm);
        assert_eq!(
            Control::decode(&make_keys(65)).unwrap_err(),
            WireError::Limit("map keys")
        );

        // Indefinite map with > 64 entries also rejected with Limit("map keys").
        let mut indef_65 = vec![0xbf, 0x00, 0x67];
        indef_65.extend_from_slice(b"confirm");
        for i in 1u8..=64 {
            indef_65.extend_from_slice(&[0x18, i, 0x00]);
        }
        indef_65.push(0xff);
        assert_eq!(
            Control::decode(&indef_65).unwrap_err(),
            WireError::Limit("map keys")
        );

        // Unknown message type, missing key 0, negative int for u64 field, tagged field.
        let unknown_ctl = encode_map(vec![(0, text("future_msg"))]);
        assert_eq!(
            Control::decode(&unknown_ctl).unwrap_err(),
            WireError::UnknownType("future_msg".into())
        );
        let no_kind = encode_map(vec![(1, int(0))]);
        assert_eq!(
            Control::decode(&no_kind).unwrap_err(),
            WireError::Missing(0)
        );
        let neg_entry = [
            0xa3, 0x01, 0x50, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0x02, 0x20, 0x03,
            0x00,
        ];
        assert_eq!(
            DataHeader::decode(&neg_entry).unwrap_err(),
            WireError::Field(2)
        );

        // Display impl covers every WireError variant cleanly.
        for err in [
            WireError::Cbor,
            WireError::Shape,
            WireError::Missing(1),
            WireError::Field(2),
            WireError::UnknownType("x".into()),
            WireError::Limit("map keys"),
        ] {
            assert!(!err.to_string().is_empty());
        }
    }

    #[test]
    #[allow(clippy::arithmetic_side_effects)]
    fn streaming_codec_error_variants_and_cbor_edge_cases() {
        // Unknown-key skipping across all definite argument widths (u8, u16, u32, u64),
        // indefinite byte/text strings, and indefinite arrays.
        let mut skip_widths = vec![0xbf, 0x00, 0x67];
        skip_widths.extend_from_slice(b"confirm");
        skip_widths.extend_from_slice(&[0x18, 30, 0x38, 24]); // -25 (ai 24)
        skip_widths.extend_from_slice(&[0x18, 31, 0x39, 0x01, 0x00]); // -257 (ai 25)
        skip_widths.extend_from_slice(&[0x18, 32, 0x3a, 0x00, 0x01, 0x00, 0x00]); // ai 26
        skip_widths.extend_from_slice(&[0x18, 33, 0x3b, 0, 0, 0, 1, 0, 0, 0, 0]); // ai 27
        skip_widths.extend_from_slice(&[0x18, 34, 0x5f, 0x41, 0xaa, 0xff]); // indef bytes
        skip_widths.extend_from_slice(&[0x18, 35, 0x7f, 0x61, b'z', 0xff]); // indef text
        skip_widths.extend_from_slice(&[0x18, 36, 0x9f, 0x01, 0x02, 0xff]); // indef array
        skip_widths.push(0xff);
        assert_eq!(Control::decode(&skip_widths).unwrap(), Control::Confirm);

        // Malformed skip cases: reserved ai (28), indef tag (0xdf), wrong chunk major in
        // indef bytes, invalid UTF-8 inside skipped indef text, depth=0 indef string,
        // bogus map length, invalid major 7 ai=28, and invalid major 0 key ai=31.
        for bad in [
            vec![
                0xa2, 0x00, 0x67, b'c', b'o', b'n', b'f', b'i', b'r', b'm', 0x09, 0x3c,
            ],
            vec![
                0xa2, 0x00, 0x67, b'c', b'o', b'n', b'f', b'i', b'r', b'm', 0x09, 0xdf, 0x00,
            ],
            vec![
                0xa2, 0x00, 0x67, b'c', b'o', b'n', b'f', b'i', b'r', b'm', 0x09, 0x5f, 0x61, b'a',
                0xff,
            ],
            vec![
                0xa2, 0x00, 0x67, b'c', b'o', b'n', b'f', b'i', b'r', b'm', 0x09, 0x7f, 0x62, 0xff,
                0xfe, 0xff,
            ],
            vec![
                0xa2, 0x00, 0x67, b'c', b'o', b'n', b'f', b'i', b'r', b'm', 0x09, 0xba, 0xff, 0xff,
                0xff, 0xff,
            ],
            vec![
                0xa2, 0x00, 0x67, b'c', b'o', b'n', b'f', b'i', b'r', b'm', 0x09, 0xfc,
            ],
            vec![0xbf, 0x1f, 0x00, 0xff],
        ] {
            assert_eq!(Control::decode(&bad).unwrap_err(), WireError::Cbor);
        }

        // Depth exhaustion right at an indefinite string inside an unknown key.
        let mut deep_str = vec![0xa2, 0x00, 0x67];
        deep_str.extend_from_slice(b"confirm");
        deep_str.push(0x09);
        deep_str.extend(std::iter::repeat_n(0x81, 15));
        deep_str.extend_from_slice(&[0x5f, 0xff]);
        assert_eq!(Control::decode(&deep_str).unwrap_err(), WireError::Cbor);

        // Wrong field types for bytes, text, array header, and malformed indefinite chunk types.
        let bad_bytes_type = encode_map(vec![(1, int(5)), (2, int(0)), (3, int(0))]);
        assert_eq!(
            DataHeader::decode(&bad_bytes_type).unwrap_err(),
            WireError::Field(1)
        );
        let bad_text_type = encode_map(vec![(0, int(1))]);
        assert_eq!(
            ClientMessage::decode(&bad_text_type).unwrap_err(),
            WireError::Field(0)
        );
        let bad_indef_bytes_chunk = [0xa3, 0x01, 0x5f, 0x00, 0xff, 0x02, 0x00, 0x03, 0x00];
        assert_eq!(
            DataHeader::decode(&bad_indef_bytes_chunk).unwrap_err(),
            WireError::Cbor
        );
        let bad_indef_text_chunk = [0xa1, 0x00, 0x7f, 0x00, 0xff];
        assert_eq!(
            ClientMessage::decode(&bad_indef_text_chunk).unwrap_err(),
            WireError::Cbor
        );

        // ClientMessage error variants + Mood::Lonely.
        let lonely = ClientMessage::Close { mood: Mood::Lonely };
        assert_eq!(ClientMessage::decode(&lonely.encode()).unwrap(), lonely);
        assert_eq!(
            ClientMessage::decode(&encode_map(vec![(0, text("unknown"))])).unwrap_err(),
            WireError::UnknownType("unknown".into())
        );
        assert_eq!(
            ClientMessage::decode(&encode_map(vec![
                (0, text("claim")),
                (1, int(u64::from(u32::MAX) + 1)),
            ]))
            .unwrap_err(),
            WireError::Field(1)
        );
        assert_eq!(
            ClientMessage::decode(&encode_map(vec![
                (0, text("add")),
                (1, text("")),
                (2, bytes(&[])),
            ]))
            .unwrap_err(),
            WireError::Field(1)
        );
        assert_eq!(
            ClientMessage::decode(&encode_map(vec![
                (0, text("add")),
                (1, text(&"p".repeat(MAX_PHASE + 1))),
                (2, bytes(&[])),
            ]))
            .unwrap_err(),
            WireError::Field(1)
        );
        assert_eq!(
            ClientMessage::decode(&encode_map(vec![
                (0, text("add")),
                (1, text("pake")),
                (2, bytes(&vec![0u8; MAX_MAILBOX_BODY + 1])),
            ]))
            .unwrap_err(),
            WireError::Limit("mailbox body")
        );
        assert_eq!(
            ClientMessage::decode(&encode_map(vec![(0, text("close")), (1, text("angry"))]))
                .unwrap_err(),
            WireError::Field(1)
        );

        // ServerMessage error variants and long error truncation.
        assert_eq!(
            ServerMessage::decode(&encode_map(vec![(0, text("nope"))])).unwrap_err(),
            WireError::UnknownType("nope".into())
        );
        assert_eq!(
            ServerMessage::decode(&encode_map(vec![
                (0, text("allocated")),
                (1, int(u64::from(u32::MAX) + 1)),
                (2, bytes(&[0; 16])),
            ]))
            .unwrap_err(),
            WireError::Field(1)
        );
        assert_eq!(
            ServerMessage::decode(&encode_map(vec![
                (0, text("message")),
                (1, text("pake")),
                (2, bytes(&vec![0u8; MAX_MAILBOX_BODY + 1])),
            ]))
            .unwrap_err(),
            WireError::Limit("mailbox body")
        );
        assert_eq!(
            ServerMessage::decode(&encode_map(vec![
                (0, text("peer_closed")),
                (1, text("bad_mood")),
            ]))
            .unwrap_err(),
            WireError::Field(1)
        );
        let long_err = ServerMessage::Error {
            reason: "x".repeat(300),
        };
        assert_eq!(
            ServerMessage::decode(&long_err.encode()).unwrap(),
            ServerMessage::Error {
                reason: "x".repeat(200),
            }
        );

        // Unsupported certificate version (neither v0 nor v1).
        let bad_cert = Certificate {
            version: 2,
            signing_key: [1; 32],
            static_key: [2; 32],
            kem_key: vec![3; KEM_KEY_SIZE],
            created: 0,
            signature: [4; 64],
            pq_signing_key: None,
            pq_signature: None,
        };
        assert_eq!(
            Certificate::decode(&bad_cert.encode()).unwrap_err(),
            WireError::Field(1)
        );

        // Hints error variants: non-array versions, empty/over-16 versions (def & indef),
        // over-limit indefinite addrs, malformed addresses (wrong len, bad IP len, bad port,
        // indefinite 0/1/3 element addresses).
        let base_hints = |versions: Value, public: Value| {
            encode_map(vec![
                (1, versions),
                (2, bytes(&[3; 32])),
                (3, public),
                (4, Value::Array(vec![])),
            ])
        };
        assert_eq!(
            Hints::decode(&base_hints(int(0), Value::Array(vec![]))).unwrap_err(),
            WireError::Field(1)
        );
        assert_eq!(
            Hints::decode(&base_hints(Value::Array(vec![]), Value::Array(vec![]))).unwrap_err(),
            WireError::Field(1)
        );
        assert_eq!(
            Hints::decode(&base_hints(
                Value::Array((0..17).map(int).collect()),
                Value::Array(vec![]),
            ))
            .unwrap_err(),
            WireError::Field(1)
        );
        assert_eq!(
            Hints::decode(&base_hints(
                Value::Array(vec![int(0)]),
                Value::Array(vec![Value::Array(vec![bytes(&[1, 2, 3]), int(80)])]),
            ))
            .unwrap_err(),
            WireError::Field(3)
        );
        assert_eq!(
            Hints::decode(&base_hints(
                Value::Array(vec![int(0)]),
                Value::Array(vec![Value::Array(vec![bytes(&[1, 2, 3, 4]), int(70_000)])]),
            ))
            .unwrap_err(),
            WireError::Field(3)
        );
        assert_eq!(
            Hints::decode(&base_hints(
                Value::Array(vec![int(0)]),
                Value::Array(vec![Value::Array(vec![bytes(&[1, 2, 3, 4])])]),
            ))
            .unwrap_err(),
            WireError::Field(3)
        );
        // Indefinite Hints edge cases: empty versions, >16 versions, >8 public addrs,
        // and 0/1/3-element indefinite address arrays.
        let make_indef_hints = |v_raw: &[u8], p_raw: &[u8]| {
            let mut buf = vec![0xbf, 0x01];
            buf.extend_from_slice(v_raw);
            buf.extend_from_slice(&[0x02, 0x58, 32]);
            buf.extend_from_slice(&[3; 32]);
            buf.push(0x03);
            buf.extend_from_slice(p_raw);
            buf.extend_from_slice(&[0x04, 0x80, 0xff]);
            buf
        };
        assert_eq!(
            Hints::decode(&make_indef_hints(&[0x9f, 0xff], &[0x80])).unwrap_err(),
            WireError::Field(1)
        );
        let mut seventeen = vec![0x9f];
        seventeen.extend(std::iter::repeat_n(0x00, 17));
        seventeen.push(0xff);
        assert_eq!(
            Hints::decode(&make_indef_hints(&seventeen, &[0x80])).unwrap_err(),
            WireError::Field(1)
        );
        let mut nine_addrs = vec![0x9f];
        for _ in 0..=MAX_HINT_ADDRESSES {
            nine_addrs.extend_from_slice(&[0x82, 0x44, 127, 0, 0, 1, 0x01]);
        }
        nine_addrs.push(0xff);
        assert_eq!(
            Hints::decode(&make_indef_hints(&[0x81, 0x00], &nine_addrs)).unwrap_err(),
            WireError::Limit("hint addresses")
        );
        for bad_indef_addr in [
            vec![0x9f, 0x9f, 0xff, 0xff],
            vec![0x9f, 0x9f, 0x44, 1, 2, 3, 4, 0xff, 0xff],
            vec![0x9f, 0x9f, 0x44, 1, 2, 3, 4, 0x01, 0x02, 0xff, 0xff],
        ] {
            assert_eq!(
                Hints::decode(&make_indef_hints(&[0x81, 0x00], &bad_indef_addr)).unwrap_err(),
                WireError::Field(3)
            );
        }

        // Entry & Offer edge cases: non-map entry, bad entry kind, dir with size != 0,
        // over-MAX_PATH_DEPTH (def & indef), file exceeding MAX_CHUNKS, total_size overflow.
        let make_offer_entries = |entries_val: Value, total: u64| {
            encode_map(vec![
                (0, text("offer")),
                (1, bytes(&[1; 16])),
                (2, entries_val),
                (3, int(total)),
                (4, int(crate::limits::CHUNK_SIZE)),
                (5, bytes(&[2; 32])),
                (6, bytes(&[3; 64])),
            ])
        };
        assert_eq!(
            Control::decode(&make_offer_entries(Value::Array(vec![int(5)]), 0)).unwrap_err(),
            WireError::Shape
        );
        let bad_kind_entry = Value::Map(vec![
            (int(1), Value::Array(vec![text("a")])),
            (int(2), text("symlink")),
            (int(3), int(0)),
        ]);
        assert_eq!(
            Control::decode(&make_offer_entries(Value::Array(vec![bad_kind_entry]), 0))
                .unwrap_err(),
            WireError::Field(2)
        );
        let bad_dir_entry = Value::Map(vec![
            (int(1), Value::Array(vec![text("d")])),
            (int(2), text("dir")),
            (int(3), int(10)),
        ]);
        assert_eq!(
            Control::decode(&make_offer_entries(Value::Array(vec![bad_dir_entry]), 10))
                .unwrap_err(),
            WireError::Field(3)
        );
        let deep_path_entry = Value::Map(vec![
            (
                int(1),
                Value::Array(vec![text("x"); crate::limits::MAX_PATH_DEPTH + 1]),
            ),
            (int(2), text("dir")),
            (int(3), int(0)),
        ]);
        assert_eq!(
            Control::decode(&make_offer_entries(Value::Array(vec![deep_path_entry]), 0))
                .unwrap_err(),
            WireError::Limit("path depth")
        );
        let huge_file_entry = Value::Map(vec![
            (int(1), Value::Array(vec![text("big")])),
            (int(2), text("file")),
            (int(3), int(u64::MAX)),
            (int(4), bytes(&[7; 32])),
        ]);
        assert_eq!(
            Control::decode(&make_offer_entries(
                Value::Array(vec![huge_file_entry]),
                u64::MAX,
            ))
            .unwrap_err(),
            WireError::Limit("chunks per file")
        );
        // Indefinite entry path exceeding MAX_PATH_DEPTH.
        let mut indef_deep = vec![0xbf, 0x00, 0x65];
        indef_deep.extend_from_slice(b"offer");
        indef_deep.extend_from_slice(&[0x01, 0x50]);
        indef_deep.extend_from_slice(&[1; 16]);
        indef_deep.extend_from_slice(&[0x02, 0x9f, 0xbf, 0x01, 0x9f]);
        for _ in 0..=crate::limits::MAX_PATH_DEPTH {
            indef_deep.extend_from_slice(&[0x61, b'x']);
        }
        indef_deep.extend_from_slice(&[0xff, 0x02, 0x63, b'd', b'i', b'r', 0x03, 0x00, 0xff, 0xff]);
        indef_deep.extend_from_slice(&[0x03, 0x00, 0x04, 0x1a, 0x00, 0x10, 0x00, 0x00]);
        indef_deep.extend_from_slice(&[0x05, 0x58, 32]);
        indef_deep.extend_from_slice(&[2; 32]);
        indef_deep.extend_from_slice(&[0x06, 0x58, 64]);
        indef_deep.extend_from_slice(&[3; 64]);
        indef_deep.push(0xff);
        assert_eq!(
            Control::decode(&indef_deep).unwrap_err(),
            WireError::Limit("path depth")
        );

        // Accept malformed wanted pairs (definite wrong len, indefinite 0/1/3 elems).
        let bad_accept = encode_map(vec![
            (0, text("accept")),
            (1, bytes(&[1; 16])),
            (2, Value::Array(vec![Value::Array(vec![int(0)])])),
        ]);
        assert_eq!(
            Control::decode(&bad_accept).unwrap_err(),
            WireError::Field(2)
        );
        for bad_pair in [
            vec![0x9f, 0x9f, 0xff, 0xff],
            vec![0x9f, 0x9f, 0x00, 0xff, 0xff],
            vec![0x9f, 0x9f, 0x00, 0x41, 0x01, 0x02, 0xff, 0xff],
        ] {
            let mut raw = vec![0xbf, 0x00, 0x66];
            raw.extend_from_slice(b"accept");
            raw.extend_from_slice(&[0x01, 0x50]);
            raw.extend_from_slice(&[1; 16]);
            raw.push(0x02);
            raw.extend_from_slice(&bad_pair);
            raw.push(0xff);
            assert_eq!(Control::decode(&raw).unwrap_err(), WireError::Field(2));
        }

        // Reject reasons (all variants + unknown -> Invalid), EntryDone ok=true & bad status,
        // Cancel reason truncation.
        for (reason, raw_str) in [
            (RejectReason::Declined, "declined"),
            (RejectReason::TooLarge, "too_large"),
            (RejectReason::NoSpace, "no_space"),
            (RejectReason::Invalid, "invalid"),
        ] {
            let msg = Control::Reject {
                transfer_id: [2; 16],
                reason,
            };
            assert_eq!(Control::decode(&msg.encode()).unwrap(), msg);
            let manual = encode_map(vec![
                (0, text("reject")),
                (1, bytes(&[2; 16])),
                (2, text(raw_str)),
            ]);
            assert_eq!(Control::decode(&manual).unwrap(), msg);
        }
        let unknown_reject = encode_map(vec![
            (0, text("reject")),
            (1, bytes(&[2; 16])),
            (2, text("future_reason")),
        ]);
        assert_eq!(
            Control::decode(&unknown_reject).unwrap(),
            Control::Reject {
                transfer_id: [2; 16],
                reason: RejectReason::Invalid,
            }
        );
        let done_ok = Control::EntryDone {
            transfer_id: [2; 16],
            index: 0,
            ok: true,
        };
        assert_eq!(Control::decode(&done_ok.encode()).unwrap(), done_ok);
        let bad_done = encode_map(vec![
            (0, text("entry_done")),
            (1, bytes(&[2; 16])),
            (2, int(0)),
            (3, text("weird")),
        ]);
        assert_eq!(Control::decode(&bad_done).unwrap_err(), WireError::Field(3));
        let long_cancel = Control::Cancel {
            transfer_id: [2; 16],
            reason: "c".repeat(250),
        };
        assert_eq!(
            Control::decode(&long_cancel.encode()).unwrap(),
            Control::Cancel {
                transfer_id: [2; 16],
                reason: "c".repeat(200),
            }
        );
    }

    #[test]
    fn dir_entry_rejects_hash_and_control_decode_allows_manifest_envelope_headroom() {
        // Directory entry carrying a 32-byte hash (field 4) must fail with WireError::Field(4) (#767).
        let dir_with_hash = encode_map(vec![
            (1, Value::Array(vec![text("folder")])),
            (2, text("dir")),
            (3, int(0)),
            (4, bytes(&[0xab; 32])),
        ]);
        let mut dec = crate::cbor::Decoder::new(&dir_with_hash);
        assert_eq!(
            Entry::decode_from(&mut dec, crate::cbor::RECURSION_LIMIT).unwrap_err(),
            WireError::Field(4)
        );

        // Control::decode allows up to MAX_CONTROL_MESSAGE (MAX_MANIFEST_BYTES + 1024),
        // rejecting inputs strictly above it (#767).
        assert_eq!(
            MAX_CONTROL_MESSAGE,
            crate::limits::MAX_MANIFEST_BYTES + 1024
        );
        let too_big = vec![0xa0u8; MAX_CONTROL_MESSAGE + 1];
        assert_eq!(
            Control::decode(&too_big).unwrap_err(),
            WireError::Limit("manifest size")
        );
        // An input of size MAX_MANIFEST_BYTES + 128 passes the top-level size check
        // (failing only on CBOR shape, not the manifest size cap).
        let envelope_sized = vec![0xa0u8; crate::limits::MAX_MANIFEST_BYTES + 128];
        assert_ne!(
            Control::decode(&envelope_sized).unwrap_err(),
            WireError::Limit("manifest size")
        );

        let key = WireKey::new([0x5au8; 32]);
        assert_eq!(format!("{key:?}"), "WireKey(..)");
        assert_eq!(key.as_ref(), &[0x5au8; 32]);
        assert_eq!(key, [0x5au8; 32]);
    }
}
