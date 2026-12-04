// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Deterministic RFC 8949 CBOR encoder and zero-DOM streaming decoder.
//!
//! TotalDrop wire messages are small-integer-keyed CBOR maps. Previously,
//! decoding a 16 MiB offer manifest built a full `ciborium::Value` tree on the
//! heap (~1 GiB peak memory). This module encodes directly into a `Vec<u8>`
//! and decodes directly from `&[u8]` without allocating an intermediate value
//! tree, while enforcing the same RFC 8949 well-formedness, UTF-8, recursion
//! depth, map-key count, duplicate-key, and trailing-byte checks.

use std::borrow::Cow;

use crate::wire::WireError;

/// Most keys accepted in one map, known or unknown.
pub(crate) const MAX_MAP_KEYS: usize = 64;

/// Deepest nesting any v0 message needs (offer -> entries -> entry -> path).
pub(crate) const RECURSION_LIMIT: usize = 16;

/// Deterministic CBOR encoder (RFC 8949 section 4.2.1).
///
/// Callers write map keys in strictly ascending `u64` order, which matches
/// RFC 8949 section 4.2.1 bytewise deterministic order for unsigned integers.
pub(crate) struct Encoder {
    out: Vec<u8>,
}

impl Encoder {
    pub(crate) fn with_capacity(cap: usize) -> Self {
        Self {
            out: Vec::with_capacity(cap),
        }
    }

    pub(crate) fn into_vec(self) -> Vec<u8> {
        self.out
    }

    fn write_head(&mut self, major: u8, val: u64) {
        let prefix = major << 5;
        if val < 24 {
            self.out.push(prefix | u8::try_from(val).unwrap_or(0));
        } else if let Ok(v) = u8::try_from(val) {
            self.out.push(prefix | 24);
            self.out.push(v);
        } else if let Ok(v) = u16::try_from(val) {
            self.out.push(prefix | 25);
            self.out.extend_from_slice(&v.to_be_bytes());
        } else if let Ok(v) = u32::try_from(val) {
            self.out.push(prefix | 26);
            self.out.extend_from_slice(&v.to_be_bytes());
        } else {
            self.out.push(prefix | 27);
            self.out.extend_from_slice(&val.to_be_bytes());
        }
    }

    pub(crate) fn write_uint(&mut self, v: u64) {
        self.write_head(0, v);
    }

    pub(crate) fn write_bytes(&mut self, b: &[u8]) {
        self.write_head(2, u64::try_from(b.len()).unwrap_or(u64::MAX));
        self.out.extend_from_slice(b);
    }

    pub(crate) fn write_text(&mut self, s: &str) {
        self.write_head(3, u64::try_from(s.len()).unwrap_or(u64::MAX));
        self.out.extend_from_slice(s.as_bytes());
    }

    pub(crate) fn write_array_len(&mut self, len: usize) {
        self.write_head(4, u64::try_from(len).unwrap_or(u64::MAX));
    }

    pub(crate) fn write_map_len(&mut self, len: usize) {
        self.write_head(5, u64::try_from(len).unwrap_or(u64::MAX));
    }

    pub(crate) fn write_bool(&mut self, b: bool) {
        self.out.push(if b { 0xf5 } else { 0xf4 });
    }
}

/// Decoded CBOR item header (major type + argument or indefinite marker).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Head {
    Definite(u8, u64),
    Indefinite(u8),
}

/// Zero-copy, zero-DOM CBOR cursor over an input byte slice.
pub(crate) struct Decoder<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Decoder<'a> {
    pub(crate) fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub(crate) fn is_eof(&self) -> bool {
        self.pos == self.buf.len()
    }

    pub(crate) fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub(crate) fn peek(&self) -> Result<u8, WireError> {
        self.buf.get(self.pos).copied().ok_or(WireError::Cbor)
    }

    fn read_byte(&mut self) -> Result<u8, WireError> {
        let b = self.peek()?;
        self.pos = self.pos.checked_add(1).ok_or(WireError::Cbor)?;
        Ok(b)
    }

    fn read_exact(&mut self, len: usize) -> Result<&'a [u8], WireError> {
        let end = self.pos.checked_add(len).ok_or(WireError::Cbor)?;
        let slice = self.buf.get(self.pos..end).ok_or(WireError::Cbor)?;
        self.pos = end;
        Ok(slice)
    }

    /// Read a CBOR initial byte and its additional-information argument.
    ///
    /// Rejects reserved additional info (28..=30), indefinite length on major
    /// types 0, 1, 6, and bare break stop code (`0xff`).
    pub(crate) fn read_head(&mut self) -> Result<Head, WireError> {
        let initial = self.read_byte()?;
        let major = initial >> 5;
        let ai = initial & 0x1f;
        match ai {
            0..=23 => Ok(Head::Definite(major, u64::from(ai))),
            24 => {
                let v = self.read_byte()?;
                Ok(Head::Definite(major, u64::from(v)))
            }
            25 => {
                let b = self.read_exact(2)?;
                let arr: [u8; 2] = b.try_into().map_err(|_| WireError::Cbor)?;
                Ok(Head::Definite(major, u64::from(u16::from_be_bytes(arr))))
            }
            26 => {
                let b = self.read_exact(4)?;
                let arr: [u8; 4] = b.try_into().map_err(|_| WireError::Cbor)?;
                Ok(Head::Definite(major, u64::from(u32::from_be_bytes(arr))))
            }
            27 => {
                let b = self.read_exact(8)?;
                let arr: [u8; 8] = b.try_into().map_err(|_| WireError::Cbor)?;
                Ok(Head::Definite(major, u64::from_be_bytes(arr)))
            }
            31 => match major {
                2..=5 => Ok(Head::Indefinite(major)),
                _ => Err(WireError::Cbor),
            },
            _ => Err(WireError::Cbor),
        }
    }

    /// Consume a `0xff` break byte if present; return true if consumed.
    pub(crate) fn consume_break(&mut self) -> Result<bool, WireError> {
        if self.peek()? == 0xff {
            self.pos = self.pos.checked_add(1).ok_or(WireError::Cbor)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Skip one well-formed CBOR data item without allocating, enforcing
    /// `depth` recursion limit and UTF-8 validity on all text strings.
    pub(crate) fn skip_value(&mut self, depth: usize) -> Result<(), WireError> {
        let initial = self.read_byte()?;
        let major = initial >> 5;
        let ai = initial & 0x1f;
        match major {
            0 | 1 => {
                let _ = self.read_definite_arg(ai)?;
                Ok(())
            }
            2 | 3 => {
                if ai == 31 {
                    if depth == 0 {
                        return Err(WireError::Cbor);
                    }
                    loop {
                        if self.consume_break()? {
                            return Ok(());
                        }
                        let chunk_init = self.read_byte()?;
                        if (chunk_init >> 5) != major || (chunk_init & 0x1f) == 31 {
                            return Err(WireError::Cbor);
                        }
                        let len = self.read_definite_len(chunk_init & 0x1f)?;
                        let bytes = self.read_exact(len)?;
                        if major == 3 {
                            let _ = core::str::from_utf8(bytes).map_err(|_| WireError::Cbor)?;
                        }
                    }
                } else {
                    let len = self.read_definite_len(ai)?;
                    let bytes = self.read_exact(len)?;
                    if major == 3 {
                        let _ = core::str::from_utf8(bytes).map_err(|_| WireError::Cbor)?;
                    }
                    Ok(())
                }
            }
            4 => {
                let next_depth = depth.checked_sub(1).ok_or(WireError::Cbor)?;
                if ai == 31 {
                    while !self.consume_break()? {
                        self.skip_value(next_depth)?;
                    }
                    Ok(())
                } else {
                    let len = self.read_definite_len(ai)?;
                    if len > self.remaining() {
                        return Err(WireError::Cbor);
                    }
                    for _ in 0..len {
                        self.skip_value(next_depth)?;
                    }
                    Ok(())
                }
            }
            5 => {
                let next_depth = depth.checked_sub(1).ok_or(WireError::Cbor)?;
                if ai == 31 {
                    while !self.consume_break()? {
                        self.skip_value(next_depth)?;
                        self.skip_value(next_depth)?;
                    }
                    Ok(())
                } else {
                    let len = self.read_definite_len(ai)?;
                    if len
                        .checked_mul(2)
                        .is_none_or(|need| need > self.remaining())
                    {
                        return Err(WireError::Cbor);
                    }
                    for _ in 0..len {
                        self.skip_value(next_depth)?;
                        self.skip_value(next_depth)?;
                    }
                    Ok(())
                }
            }
            6 => {
                let next_depth = depth.checked_sub(1).ok_or(WireError::Cbor)?;
                let _ = self.read_definite_arg(ai)?;
                self.skip_value(next_depth)
            }
            7 => match ai {
                0..=23 => Ok(()),
                24 => {
                    // RFC 8949 section 3.3: simple values 0..=31 must not use 1-byte form.
                    let v = self.read_byte()?;
                    if v < 32 {
                        return Err(WireError::Cbor);
                    }
                    Ok(())
                }
                25 => {
                    let _ = self.read_exact(2)?;
                    Ok(())
                }
                26 => {
                    let _ = self.read_exact(4)?;
                    Ok(())
                }
                27 => {
                    let _ = self.read_exact(8)?;
                    Ok(())
                }
                _ => Err(WireError::Cbor),
            },
            _ => Err(WireError::Cbor),
        }
    }

    fn read_definite_arg(&mut self, ai: u8) -> Result<u64, WireError> {
        match ai {
            0..=23 => Ok(u64::from(ai)),
            24 => Ok(u64::from(self.read_byte()?)),
            25 => {
                let b = self.read_exact(2)?;
                let arr: [u8; 2] = b.try_into().map_err(|_| WireError::Cbor)?;
                Ok(u64::from(u16::from_be_bytes(arr)))
            }
            26 => {
                let b = self.read_exact(4)?;
                let arr: [u8; 4] = b.try_into().map_err(|_| WireError::Cbor)?;
                Ok(u64::from(u32::from_be_bytes(arr)))
            }
            27 => {
                let b = self.read_exact(8)?;
                let arr: [u8; 8] = b.try_into().map_err(|_| WireError::Cbor)?;
                Ok(u64::from_be_bytes(arr))
            }
            _ => Err(WireError::Cbor),
        }
    }

    fn read_definite_len(&mut self, ai: u8) -> Result<usize, WireError> {
        let arg = self.read_definite_arg(ai)?;
        usize::try_from(arg).map_err(|_| WireError::Cbor)
    }

    /// Read a `u64` (major type 0 only), mapping any other valid CBOR item to `WireError::Field(key)`.
    pub(crate) fn read_u64(&mut self, key: u64) -> Result<u64, WireError> {
        match self.read_head()? {
            Head::Definite(0, v) => Ok(v),
            _ => Err(WireError::Field(key)),
        }
    }

    /// Read a boolean (`0xf4` or `0xf5`), mapping any other CBOR item to `WireError::Field(key)`.
    pub(crate) fn read_bool(&mut self, key: u64) -> Result<bool, WireError> {
        match self.read_byte()? {
            0xf4 => Ok(false),
            0xf5 => Ok(true),
            _ => Err(WireError::Field(key)),
        }
    }

    /// Read a byte string (definite or indefinite), borrowing zero-copy when definite.
    pub(crate) fn read_bytes(&mut self, key: u64) -> Result<Cow<'a, [u8]>, WireError> {
        match self.read_head()? {
            Head::Definite(2, len) => {
                let len = usize::try_from(len).map_err(|_| WireError::Cbor)?;
                Ok(Cow::Borrowed(self.read_exact(len)?))
            }
            Head::Indefinite(2) => {
                let mut out = Vec::new();
                while !self.consume_break()? {
                    match self.read_head()? {
                        Head::Definite(2, len) => {
                            let len = usize::try_from(len).map_err(|_| WireError::Cbor)?;
                            out.extend_from_slice(self.read_exact(len)?);
                        }
                        _ => return Err(WireError::Cbor),
                    }
                }
                Ok(Cow::Owned(out))
            }
            _ => Err(WireError::Field(key)),
        }
    }

    /// Read a UTF-8 text string (definite or indefinite), borrowing zero-copy when definite.
    pub(crate) fn read_text(&mut self, key: u64) -> Result<Cow<'a, str>, WireError> {
        match self.read_head()? {
            Head::Definite(3, len) => {
                let len = usize::try_from(len).map_err(|_| WireError::Cbor)?;
                let bytes = self.read_exact(len)?;
                let s = core::str::from_utf8(bytes).map_err(|_| WireError::Cbor)?;
                Ok(Cow::Borrowed(s))
            }
            Head::Indefinite(3) => {
                let mut out = String::new();
                while !self.consume_break()? {
                    match self.read_head()? {
                        Head::Definite(3, len) => {
                            let len = usize::try_from(len).map_err(|_| WireError::Cbor)?;
                            let bytes = self.read_exact(len)?;
                            let s = core::str::from_utf8(bytes).map_err(|_| WireError::Cbor)?;
                            out.push_str(s);
                        }
                        _ => return Err(WireError::Cbor),
                    }
                }
                Ok(Cow::Owned(out))
            }
            _ => Err(WireError::Field(key)),
        }
    }

    /// Read an array header, returning `Some(len)` for definite arrays or `None` for indefinite.
    pub(crate) fn read_array_header(&mut self, key: u64) -> Result<Option<usize>, WireError> {
        match self.read_head()? {
            Head::Definite(4, len) => {
                let len = usize::try_from(len).map_err(|_| WireError::Cbor)?;
                if len > self.remaining() {
                    return Err(WireError::Cbor);
                }
                Ok(Some(len))
            }
            Head::Indefinite(4) => Ok(None),
            _ => Err(WireError::Field(key)),
        }
    }

    /// Advance past one CBOR value and return its raw byte slice.
    pub(crate) fn capture_value(&mut self, depth: usize) -> Result<&'a [u8], WireError> {
        let start = self.pos;
        self.skip_value(depth)?;
        self.buf.get(start..self.pos).ok_or(WireError::Cbor)
    }
}

/// Stack-allocated index of a CBOR map's `u64`-keyed entries.
///
/// Holds up to [`MAX_MAP_KEYS`] slices pointing directly into the input buffer
/// with zero heap allocation.
pub(crate) struct MapIndex<'a> {
    entries: [(u64, &'a [u8]); MAX_MAP_KEYS],
    len: usize,
}

impl<'a> MapIndex<'a> {
    /// Decode a complete CBOR buffer whose top-level item must be a map,
    /// rejecting malformed CBOR, deep nesting, trailing bytes, maps with more
    /// than [`MAX_MAP_KEYS`] entries, and duplicate `u64` keys.
    pub(crate) fn decode_top(input: &'a [u8]) -> Result<Self, WireError> {
        let first = input.first().copied().ok_or(WireError::Cbor)?;
        if (first >> 5) != 5 {
            // Distinguish malformed CBOR / trailing bytes from a well-formed non-map.
            let mut check = Decoder::new(input);
            check.skip_value(RECURSION_LIMIT)?;
            if !check.is_eof() {
                return Err(WireError::Cbor);
            }
            return Err(WireError::Shape);
        }
        let mut dec = Decoder::new(input);
        let map = Self::decode_from(&mut dec, RECURSION_LIMIT)?;
        if !dec.is_eof() {
            return Err(WireError::Cbor);
        }
        Ok(map)
    }

    /// Decode a CBOR map at the current cursor position (used for nested maps
    /// such as manifest `Entry` items).
    pub(crate) fn decode_from(dec: &mut Decoder<'a>, depth: usize) -> Result<Self, WireError> {
        let next_depth = depth.checked_sub(1).ok_or(WireError::Cbor)?;
        let count = match dec.read_head()? {
            Head::Definite(5, n) => {
                let n = usize::try_from(n).map_err(|_| WireError::Cbor)?;
                if n.checked_mul(2).is_none_or(|need| need > dec.remaining()) {
                    return Err(WireError::Cbor);
                }
                if n > MAX_MAP_KEYS {
                    return Err(WireError::Limit("map keys"));
                }
                Some(n)
            }
            Head::Indefinite(5) => None,
            _ => return Err(WireError::Shape),
        };

        let mut map = MapIndex {
            entries: [(0, &[]); MAX_MAP_KEYS],
            len: 0,
        };
        let mut total: usize = 0;

        loop {
            if let Some(expected) = count {
                if total == expected {
                    break;
                }
            } else if dec.consume_break()? {
                break;
            }
            total = total.checked_add(1).ok_or(WireError::Cbor)?;
            if total > MAX_MAP_KEYS {
                return Err(WireError::Limit("map keys"));
            }

            // Inspect the map key: unsigned integer keys are indexed and checked
            // for duplicates; non-u64 keys are skipped like any unknown key.
            let key_start = dec.pos;
            let key_initial = dec.peek()?;
            let key_opt = if (key_initial >> 5) == 0 {
                match dec.read_head()? {
                    Head::Definite(0, k) => Some(k),
                    _ => return Err(WireError::Cbor),
                }
            } else {
                dec.pos = key_start;
                dec.skip_value(next_depth)?;
                None
            };

            let val_slice = dec.capture_value(next_depth)?;
            if let Some(k) = key_opt {
                if map
                    .entries
                    .get(..map.len)
                    .unwrap_or(&[])
                    .iter()
                    .any(|(existing, _)| *existing == k)
                {
                    return Err(WireError::Shape);
                }
                if let Some(slot) = map.entries.get_mut(map.len) {
                    *slot = (k, val_slice);
                    map.len = map.len.saturating_add(1);
                } else {
                    return Err(WireError::Limit("map keys"));
                }
            }
        }

        Ok(map)
    }

    pub(crate) fn get(&self, key: u64) -> Option<&'a [u8]> {
        self.entries
            .get(..self.len)
            .unwrap_or(&[])
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, s)| *s)
    }

    pub(crate) fn require(&self, key: u64) -> Result<&'a [u8], WireError> {
        self.get(key).ok_or(WireError::Missing(key))
    }

    pub(crate) fn u64(&self, key: u64) -> Result<u64, WireError> {
        let mut dec = Decoder::new(self.require(key)?);
        dec.read_u64(key)
    }

    pub(crate) fn opt_u64(&self, key: u64) -> Result<Option<u64>, WireError> {
        match self.get(key) {
            None => Ok(None),
            Some(s) => Decoder::new(s).read_u64(key).map(Some),
        }
    }

    pub(crate) fn opt_bool(&self, key: u64) -> Result<bool, WireError> {
        match self.get(key) {
            None => Ok(false),
            Some(s) => Decoder::new(s).read_bool(key),
        }
    }

    pub(crate) fn text(&self, key: u64) -> Result<Cow<'a, str>, WireError> {
        let mut dec = Decoder::new(self.require(key)?);
        dec.read_text(key)
    }

    pub(crate) fn opt_text(&self, key: u64) -> Result<Option<Cow<'a, str>>, WireError> {
        match self.get(key) {
            None => Ok(None),
            Some(s) => Decoder::new(s).read_text(key).map(Some),
        }
    }

    pub(crate) fn bytes(&self, key: u64) -> Result<Cow<'a, [u8]>, WireError> {
        let mut dec = Decoder::new(self.require(key)?);
        dec.read_bytes(key)
    }

    pub(crate) fn opt_zero_bytes(&self, key: u64) -> Result<Vec<u8>, WireError> {
        let Some(slice) = self.get(key) else {
            return Ok(Vec::new());
        };
        let b = Decoder::new(slice).read_bytes(key)?;
        if b.iter().all(|&x| x == 0) {
            Ok(b.into_owned())
        } else {
            Err(WireError::Field(key))
        }
    }

    pub(crate) fn array<const N: usize>(&self, key: u64) -> Result<[u8; N], WireError> {
        let b = self.bytes(key)?;
        b.as_ref().try_into().map_err(|_| WireError::Field(key))
    }

    pub(crate) fn kind(&self) -> Result<Cow<'a, str>, WireError> {
        self.text(0)
    }
}
