// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Protocol rules of TotalDrop version 0 that do not involve cryptography:
//! transfer codes (spec section 5), limits and path safety (spec section 11).

mod cbor;
pub mod portmap;
pub mod quic;
pub mod relay;
pub mod relay_directory;
pub mod store;
pub mod wire;

use unicode_normalization::UnicodeNormalization;

pub mod limits {
    //! Limits from spec section 11 and time limits shared by clients and the
    //! Rust server; not negotiated on the wire.

    /// Maximum number of entries in one transfer.
    pub const MAX_ENTRIES: usize = 100_000;
    /// Maximum size of an encoded manifest, in bytes.
    pub const MAX_MANIFEST_BYTES: usize = 16 * 1024 * 1024;
    /// Maximum number of segments in a path.
    pub const MAX_PATH_DEPTH: usize = 64;
    /// Maximum length of one path segment, in bytes of UTF-8.
    pub const MAX_SEGMENT_BYTES: usize = 255;
    /// Maximum length of a whole path joined with `/`, in bytes of UTF-8.
    pub const MAX_PATH_BYTES: usize = 4096;
    /// Plaintext chunk size.
    pub const CHUNK_SIZE: u64 = 1 << 20;
    /// Maximum number of chunks in one file.
    pub const MAX_CHUNKS: u64 = 1 << 32;
    /// Maximum time a rendezvous WebSocket handshake or write may wait (#459).
    pub const RENDEZVOUS_IO_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(10);
    /// Default hosted relay session cap in bytes (2 GiB, ADR 0027).
    pub const HOSTED_RELAY_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
    /// Default hosted relay session cap in seconds (2 hours, ADR 0027).
    pub const HOSTED_RELAY_MAX_SECS: u64 = 2 * 60 * 60;
    /// Per-chunk STREAM framing overhead: 4-byte frame length plus 16-byte AEAD tag.
    pub const CHUNK_WIRE_OVERHEAD: u64 = 20;
    /// Conservative percentage margin (10%) covering per-datagram relay + QUIC
    /// framing (32-byte destination key, 2-byte length, QUIC header and 16-byte
    /// tag per ~1.2 KiB datagram ≈ 6.5%) plus ACKs and modest retransmits.
    pub const RELAY_WIRE_OVERHEAD_PCT: u64 = 10;
    /// Fixed per-transfer relay overhead floor (64 KiB) for QUIC/Noise
    /// handshake, manifest, and control frames when at least one file is sent.
    pub const RELAY_SESSION_OVERHEAD: u64 = 64 * 1024;
}

/// Number of chunks a file of `size` bytes is split into. An empty file is one
/// empty chunk. Returns `None` if the file exceeds [`limits::MAX_CHUNKS`].
pub fn chunk_count(size: u64) -> Option<u64> {
    let n = if size == 0 {
        1
    } else {
        size.div_ceil(limits::CHUNK_SIZE)
    };
    (n <= limits::MAX_CHUNKS).then_some(n)
}

/// Conservative estimate of total relay wire bytes for a set of file sizes
/// (excluding directories, which send zero chunks), including per-chunk STREAM
/// framing, per-datagram relay+QUIC framing, ACKs, retransmits, and session
/// handshake headroom. Returns `None` on overflow or if any file exceeds
/// [`limits::MAX_CHUNKS`].
pub fn estimated_wire_bytes(file_sizes: impl IntoIterator<Item = u64>) -> Option<u64> {
    let mut framed = 0u64;
    let mut any = false;
    for size in file_sizes {
        any = true;
        let chunks = chunk_count(size)?;
        let overhead = chunks.checked_mul(limits::CHUNK_WIRE_OVERHEAD)?;
        framed = framed.checked_add(size)?.checked_add(overhead)?;
    }
    if !any {
        return Some(0);
    }
    // Exact `ceil(framed * RELAY_WIRE_OVERHEAD_PCT / 100)` without truncating
    // non-divisor percentages or overflowing `u64`.
    let margin = u128::from(framed)
        .checked_mul(u128::from(limits::RELAY_WIRE_OVERHEAD_PCT))?
        .div_ceil(100);
    let transport_margin = u64::try_from(margin).ok()?;
    framed
        .checked_add(transport_margin)?
        .checked_add(limits::RELAY_SESSION_OVERHEAD)
}

/// Why a path was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {
    /// The path has no segments or more than [`limits::MAX_PATH_DEPTH`].
    BadDepth,
    /// The whole path is longer than [`limits::MAX_PATH_BYTES`].
    TooLong,
    /// Segment at this position is empty, `.` or `..`.
    DotOrEmpty(usize),
    /// Segment at this position contains a separator, NUL or control character.
    ForbiddenChar(usize),
    /// Segment at this position contains a bidirectional control character.
    BidiControl(usize),
    /// Segment at this position is a reserved Windows device name.
    ReservedName(usize),
    /// Segment at this position ends in a dot or a space.
    TrailingDotOrSpace(usize),
    /// Segment at this position is longer than [`limits::MAX_SEGMENT_BYTES`].
    SegmentTooLong(usize),
}

/// A path that passed every rule of spec section 11, normalized to NFC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafePath(Vec<String>);

impl SafePath {
    /// The normalized segments.
    pub fn segments(&self) -> &[String] {
        &self.0
    }

    /// The key used to detect paths that differ only in case. Two entries of
    /// one transfer with the same key are a conflict on every platform.
    pub fn collision_key(&self) -> String {
        self.0
            .iter()
            .map(|s| s.to_lowercase())
            .collect::<Vec<_>>()
            .join("/")
    }
}

const RESERVED: [&str; 31] = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "CONIN$",
    "CONOUT$",
    "CLOCK$",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "COM\u{00B9}",
    "COM\u{00B2}",
    "COM\u{00B3}",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "LPT\u{00B9}",
    "LPT\u{00B2}",
    "LPT\u{00B3}",
];

/// Characters no segment may contain on any platform. Besides the path
/// separators and NUL, these are the characters Windows reserves: `:` would
/// otherwise let a segment such as `C:` name another drive, or `name:stream`
/// an alternate data stream.
const FORBIDDEN: [char; 10] = ['/', '\\', '\0', ':', '<', '>', '"', '|', '?', '*'];

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Validate and normalize a path received in an `offer` or a container.
pub fn validate_path<S: AsRef<str>>(segments: &[S]) -> Result<SafePath, PathError> {
    if segments.is_empty() || segments.len() > limits::MAX_PATH_DEPTH {
        return Err(PathError::BadDepth);
    }
    let mut out = Vec::with_capacity(segments.len());
    let mut total: usize = 0;
    for (i, raw) in segments.iter().enumerate() {
        let seg: String = raw.as_ref().nfc().collect();
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(PathError::DotOrEmpty(i));
        }
        if seg
            .chars()
            .any(|c| FORBIDDEN.contains(&c) || c.is_control())
        {
            return Err(PathError::ForbiddenChar(i));
        }
        if seg.chars().any(is_bidi_control) {
            return Err(PathError::BidiControl(i));
        }
        let stem = seg
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if RESERVED.contains(&stem.as_str()) {
            return Err(PathError::ReservedName(i));
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            return Err(PathError::TrailingDotOrSpace(i));
        }
        if seg.len() > limits::MAX_SEGMENT_BYTES {
            return Err(PathError::SegmentTooLong(i));
        }
        total = total
            .saturating_add(seg.len())
            .saturating_add(usize::from(i > 0));
        if total > limits::MAX_PATH_BYTES {
            return Err(PathError::TooLong);
        }
        out.push(seg);
    }
    Ok(SafePath(out))
}

/// Why a transfer code could not be parsed or generated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeError {
    /// The code does not start with a valid nameplate number.
    BadNameplate,
    /// The code does not have two or three words.
    WrongWordCount,
    /// This word is not in the list, and is not a valid list index.
    UnknownWord(String),
    /// The operating system's random number generator failed.
    Random,
}

impl core::fmt::Display for CodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CodeError::BadNameplate => {
                f.write_str("the code must start with a number, like 7-harbor-rocket")
            }
            CodeError::WrongWordCount => {
                f.write_str("the code must have two or three words after the number")
            }
            CodeError::UnknownWord(w) => write!(f, "{w:?} is not a code word"),
            CodeError::Random => f.write_str("the random number generator failed"),
        }
    }
}

impl std::error::Error for CodeError {}

/// A transfer code such as `7-harbor-rocket` (spec section 5).
///
/// The protocol works with list indices, never with words: CPace receives
/// [`TransferCode::canonical`], so a code read from a localized word list
/// works for a receiver using the English one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferCode {
    nameplate: u32,
    words: Vec<u16>,
}

/// Invisible format characters a code can pick up when it is copied, as
/// inclusive ranges: the soft hyphen, the Arabic letter mark, the zero-width
/// space, non-joiner and joiner, the left-to-right and right-to-left marks,
/// the embeddings and overrides with their pop, the word joiner, the
/// isolates with theirs, and the byte order mark. Only these: no letter,
/// digit or space is ever dropped. The Android app's `stripInvisibleFormat`
/// (app/lib/ui/core/l10n.dart) uses the same list, and a test checks it.
pub const INVISIBLE_FORMAT: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),
    (0x061C, 0x061C),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x2060),
    (0x2066, 0x2069),
    (0xFEFF, 0xFEFF),
];

/// `text` without [`INVISIBLE_FORMAT`] characters. A right-to-left message
/// isolates the code (U+2068 and U+2069) so it keeps its order, and a copy
/// of the code takes the marks along; chat apps add others. CPace only
/// sees [`TransferCode::canonical`], so this lets more spellings reach the
/// same code and no more: a look-alike letter still fails.
pub fn strip_invisible_format(text: &str) -> String {
    text.chars()
        .filter(|c| {
            let c = u32::from(*c);
            !INVISIBLE_FORMAT
                .iter()
                .any(|(start, end)| (*start..=*end).contains(&c))
        })
        .collect()
}

pub mod web_url;
pub use web_url::{MAX_WEB_URL_BYTES, single_web_url};

/// `text` with Arabic-Indic (U+0660 to U+0669) and Extended Arabic-Indic
/// (U+06F0 to U+06F9) digits replaced by ASCII digits. Arabic, Persian and
/// Urdu keyboards type these for the number keys. Only these two ranges:
/// the code still reaches CPace as ASCII ([`TransferCode::canonical`]), so
/// nothing changes on the wire.
pub fn ascii_digits(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            // Both ranges start at a multiple of 16, so the low four bits
            // are the digit's value.
            '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}' => {
                char::from_digit(u32::from(c) & 0xF, 10).unwrap_or(c)
            }
            _ => c,
        })
        .collect()
}

/// The longest text [`TransferCode::classify_link`] and
/// [`TransferCode::from_link`] read. A link with the longest code and every
/// character escaped is far shorter.
pub const MAX_LINK_BYTES: usize = 1024;

/// What a TotalDrop receive link carries when classified by
/// [`TransferCode::classify_link`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiveLink {
    /// A valid transfer code.
    Code(TransferCode),
    /// Empty input, or a receive link prefix with nothing where the code goes.
    Empty,
    /// Input longer than [`MAX_LINK_BYTES`], or anything that fails to parse
    /// as a valid transfer code (including query strings and malformed codes).
    Invalid,
}

/// `%XX` escapes decoded once; a `%` not followed by two hex digits stays
/// as it is, and bytes that are not UTF-8 become U+FFFD.
fn percent_decode(s: &str) -> String {
    let hex = |b: &u8| {
        char::from(*b)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    let mut out = Vec::with_capacity(s.len());
    let mut rest = s.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        // Two hex digits exactly, so a sign (`%+7`) is not read as one.
        if b == b'%'
            && let [h, l, after @ ..] = tail
            && let (Some(h), Some(l)) = (hex(h), hex(l))
            && let Some(v) = h.checked_mul(16).and_then(|v| v.checked_add(l))
        {
            out.push(v);
            rest = after;
            continue;
        }
        out.push(b);
        rest = tail;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn english() -> &'static [&'static str; 2048] {
    bip39::Language::English.word_list()
}

impl TransferCode {
    /// Pick `word_count` (2 or 3) random words for a nameplate allocated by
    /// the rendezvous server.
    pub fn generate(nameplate: u32, word_count: usize) -> Result<Self, CodeError> {
        if nameplate == 0 {
            return Err(CodeError::BadNameplate);
        }
        if !(2..=3).contains(&word_count) {
            return Err(CodeError::WrongWordCount);
        }
        let mut words = Vec::with_capacity(word_count);
        for _ in 0..word_count {
            // 2^32 is a multiple of 2048, so the low 11 bits are uniform.
            let r = getrandom::u32().map_err(|_| CodeError::Random)?;
            words.push(u16::try_from(r & 0x7FF).unwrap_or(0));
        }
        Ok(Self { nameplate, words })
    }

    /// Parse what a person typed: words or list indices, separated by
    /// hyphens or spaces, in any letter case. Invisible format characters
    /// are dropped first ([`strip_invisible_format`]) and Arabic-Indic
    /// digits read as ASCII ([`ascii_digits`]).
    pub fn parse(input: &str) -> Result<Self, CodeError> {
        let lowered = ascii_digits(&strip_invisible_format(input))
            .trim()
            .to_lowercase();
        let mut tokens = lowered
            .split(|c: char| c == '-' || c.is_whitespace())
            .filter(|t| !t.is_empty());

        let nameplate = tokens
            .next()
            .filter(|t| t.chars().all(|c| c.is_ascii_digit()))
            .and_then(|t| t.parse::<u32>().ok())
            .filter(|n| *n > 0)
            .ok_or(CodeError::BadNameplate)?;

        let mut words = Vec::new();
        for t in tokens {
            let index = if t.chars().all(|c| c.is_ascii_digit()) {
                t.parse::<u16>().ok().filter(|i| *i < 2048)
            } else {
                bip39::Language::English.find_word(t)
            };
            words.push(index.ok_or_else(|| CodeError::UnknownWord(t.to_string()))?);
        }
        if !(2..=3).contains(&words.len()) {
            return Err(CodeError::WrongWordCount);
        }
        Ok(Self { nameplate, words })
    }

    /// The code in a text that may hold more than the code, such as a
    /// whole share message pasted back. In this order, the first that
    /// parses wins:
    ///
    /// 1. the whole text, as [`TransferCode::parse`] reads it;
    /// 2. a part between U+2068 and U+2069 with at least one word: the share
    ///    text isolates the code so that a right-to-left sentence keeps its
    ///    order;
    /// 3. a number with two or three words joined by hyphens
    ///    (`7-harbor-rocket`), with no letter, digit or hyphen glued to
    ///    either end.
    ///
    /// Spaces between the parts and numbers as words are only read in 1
    /// and 2, so a date, a file name or a sentence that goes on after the
    /// code never turns into a different code.
    pub fn find(text: &str) -> Option<Self> {
        if let Ok(code) = Self::parse(text) {
            return Some(code);
        }
        let mut rest = text;
        while let Some((_, after)) = rest.split_once('\u{2068}') {
            let Some((inside, next)) = after.split_once('\u{2069}') else {
                break;
            };
            // At least one word: right-to-left chat apps isolate numbers and
            // dates too, and "2026 10 30" must not read as a code.
            if inside.chars().any(|c| c.is_ascii_alphabetic())
                && let Ok(code) = Self::parse(inside)
            {
                return Some(code);
            }
            rest = next;
        }
        let chars: Vec<char> = ascii_digits(&strip_invisible_format(text))
            .chars()
            .collect();
        let glued = |at: Option<usize>| {
            at.and_then(|i| chars.get(i))
                .is_some_and(|c| c.is_alphanumeric() || *c == '-')
        };
        // The index just past the run of `pred` characters from `from`.
        let run_end = |from: usize, pred: fn(&char) -> bool| {
            chars
                .get(from..)
                .and_then(|rest| rest.iter().position(|c| !pred(c)))
                .map_or(chars.len(), |n| from.saturating_add(n))
        };
        for (start, c) in chars.iter().enumerate() {
            if !c.is_ascii_digit() || glued(start.checked_sub(1)) {
                continue;
            }
            let mut end = run_end(start, char::is_ascii_digit);
            let mut words = 0usize;
            while chars.get(end) == Some(&'-') {
                let word = end.saturating_add(1);
                let word_end = run_end(word, char::is_ascii_alphabetic);
                if word_end == word {
                    break;
                }
                words = words.saturating_add(1);
                end = word_end;
            }
            if !(2..=3).contains(&words) || glued(Some(end)) {
                continue;
            }
            let candidate: String = chars.get(start..end).unwrap_or_default().iter().collect();
            if let Ok(code) = Self::parse(&candidate) {
                return Some(code);
            }
        }
        None
    }

    /// Classify a TotalDrop receive link (`https://totaldrop.app/r#…`,
    /// `https://totaldrop.app/r/#…`, `http://totaldrop.app/r#…`,
    /// `http://totaldrop.app/r/#…`, `totaldrop://r/…`, `totaldrop:…`, matched
    /// ASCII-case-insensitively) or a bare code into a valid
    /// [`ReceiveLink::Code`], an empty prefix [`ReceiveLink::Empty`], or
    /// [`ReceiveLink::Invalid`].
    ///
    /// Strict, unlike [`TransferCode::find`]: after the prefix, the whole rest
    /// must be the code, with `%XX` escapes decoded once. Anything longer than
    /// [`MAX_LINK_BYTES`] is refused unread as [`ReceiveLink::Invalid`].
    pub fn classify_link(text: &str) -> ReceiveLink {
        if text.len() > MAX_LINK_BYTES {
            return ReceiveLink::Invalid;
        }
        // Before the prefixes: a mark in front of the link hides them.
        let t = strip_invisible_format(text);
        let t = t.trim();
        if matches!(
            t.to_ascii_lowercase().as_str(),
            "" | "totaldrop:"
                | "totaldrop://r"
                | "totaldrop://r/"
                | "totaldrop://r?"
                | "totaldrop://r#"
                | "totaldrop://r?#"
                | "totaldrop://r/?"
                | "totaldrop://r/#"
                | "totaldrop://r/?#"
                | "https://totaldrop.app/r"
                | "https://totaldrop.app/r/"
                | "https://totaldrop.app/r#"
                | "https://totaldrop.app/r/#"
                | "https://totaldrop.app/r?"
                | "https://totaldrop.app/r/?"
                | "https://totaldrop.app/r?#"
                | "https://totaldrop.app/r/?#"
                | "http://totaldrop.app/r"
                | "http://totaldrop.app/r/"
                | "http://totaldrop.app/r#"
                | "http://totaldrop.app/r/#"
                | "http://totaldrop.app/r?"
                | "http://totaldrop.app/r/?"
                | "http://totaldrop.app/r?#"
                | "http://totaldrop.app/r/?#"
        ) {
            return ReceiveLink::Empty;
        }
        let raw = strip_prefix_ascii_case(t, "https://totaldrop.app/r#")
            .or_else(|| strip_prefix_ascii_case(t, "https://totaldrop.app/r/#"))
            .or_else(|| strip_prefix_ascii_case(t, "http://totaldrop.app/r#"))
            .or_else(|| strip_prefix_ascii_case(t, "http://totaldrop.app/r/#"))
            .or_else(|| strip_prefix_ascii_case(t, "totaldrop://r/"))
            .or_else(|| strip_prefix_ascii_case(t, "totaldrop:"))
            .unwrap_or(t);
        match Self::parse(&percent_decode(raw)) {
            Ok(code) => ReceiveLink::Code(code),
            Err(_) => ReceiveLink::Invalid,
        }
    }

    /// The code in a TotalDrop link (`https://totaldrop.app/r#…`,
    /// `https://totaldrop.app/r/#…`, `totaldrop://r/…`) or a bare code.
    /// Strict, unlike [`TransferCode::find`]: after the prefix, the whole rest
    /// must be the code, with `%XX` escapes decoded once. This reads
    /// command-line arguments, QR codes and links that other apps hand to
    /// TotalDrop, so a file name, a query or a text with a date in it must not
    /// become a code. Anything longer than [`MAX_LINK_BYTES`] is refused
    /// unread.
    pub fn from_link(text: &str) -> Option<Self> {
        match Self::classify_link(text) {
            ReceiveLink::Code(code) => Some(code),
            ReceiveLink::Empty | ReceiveLink::Invalid => None,
        }
    }

    /// The link a QR code carries (`https://totaldrop.app/r#…`). The code
    /// sits after `#`, so it never reaches a web server (#29).
    pub fn qr_link(&self) -> String {
        format!("https://totaldrop.app/r#{self}")
    }

    /// The code in a scanned QR code (`https://totaldrop.app/r#…`,
    /// `https://totaldrop.app/r/#…` or `totaldrop://r/…`, #29). Unlike
    /// [`TransferCode::from_link`], bare codes, `http://`, and `totaldrop:`
    /// without `//r/` are refused so an unrelated QR code in view is never
    /// read as a transfer code.
    pub fn from_qr(text: &str) -> Option<Self> {
        if text.len() > MAX_LINK_BYTES {
            return None;
        }
        let clean = strip_invisible_format(text);
        let t = clean.trim();
        let raw = strip_prefix_ascii_case(t, "https://totaldrop.app/r#")
            .or_else(|| strip_prefix_ascii_case(t, "https://totaldrop.app/r/#"))
            .or_else(|| strip_prefix_ascii_case(t, "totaldrop://r/"))?;
        Self::parse(&percent_decode(raw)).ok()
    }

    /// The nameplate number.
    pub fn nameplate(&self) -> u32 {
        self.nameplate
    }

    /// The canonical form given to CPace, for example `7-840-1499`.
    pub fn canonical(&self) -> String {
        let mut s = self.nameplate.to_string();
        for w in &self.words {
            s.push('-');
            s.push_str(&w.to_string());
        }
        s
    }

    /// The form shown to people with the English list, for example `7-harbor-rocket`.
    pub fn to_english(&self) -> String {
        let list = english();
        let mut s = self.nameplate.to_string();
        for w in &self.words {
            s.push('-');
            s.push_str(list.get(usize::from(*w)).copied().unwrap_or("?"));
        }
        s
    }
}

pub(crate) fn strip_prefix_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| s.get(prefix.len()..))
        .flatten()
}

impl core::fmt::Display for TransferCode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.to_english())
    }
}

/// The English word at `index` of the 2048-word list, as shown for
/// verification words (spec section 6). `None` for an index of 2048 or more.
pub fn english_word(index: u16) -> Option<&'static str> {
    bip39::Language::English
        .word_list()
        .get(usize::from(index))
        .copied()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn documented_example_code_is_valid() {
        let c = TransferCode::parse("7-harbor-rocket").unwrap();
        assert_eq!(c.canonical(), "7-840-1499");
        assert_eq!(c.to_string(), "7-harbor-rocket");
    }

    #[test]
    fn codes_parse_loosely_but_canonically() {
        let a = TransferCode::parse("  7 Harbor   ROCKET ").unwrap();
        let b = TransferCode::parse("7-840-1499").unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn invisible_format_characters_are_dropped() {
        let want = TransferCode::parse("7-harbor-rocket").unwrap();
        for typed in [
            // Isolated in a right-to-left share text, copied with the marks.
            "\u{2068}7-harbor-rocket\u{2069}",
            "\u{200F}\u{2066}7 harbor\u{2069} rocket\u{061C}",
            "\u{202A}7-harbor-\u{202E}rocket\u{202C}",
            // Zero-width space, joiners, word joiner, soft hyphen, BOM.
            "\u{FEFF}7-har\u{200B}bor-rock\u{00AD}et\u{200D}",
            "7\u{2060}-harbor\u{200C}-rocket\u{200E}",
        ] {
            assert_eq!(TransferCode::parse(typed).as_ref(), Ok(&want), "{typed:?}");
        }
        assert_eq!(
            TransferCode::parse("\u{2068}\u{2069}"),
            Err(CodeError::BadNameplate)
        );
    }

    #[test]
    fn only_invisible_format_characters_are_dropped() {
        for &(start, end) in INVISIBLE_FORMAT {
            for c in (start..=end).filter_map(char::from_u32) {
                assert_eq!(strip_invisible_format(&format!("a{c}b")), "ab");
            }
        }
        // Neighbours of the ranges, and a Cyrillic look-alike "а", stay.
        let kept = concat!(
            "\u{00AC}\u{00AE}\u{061B}\u{061D}\u{200A}\u{2010}\u{2029}\u{202F}",
            "\u{205F}\u{2061}\u{2065}\u{206A}\u{FEFE}\u{0430} 7-x",
        );
        assert_eq!(strip_invisible_format(kept), kept);
        assert!(matches!(
            TransferCode::parse("7-h\u{0430}rbor-rocket"),
            Err(CodeError::UnknownWord(_))
        ));
    }

    #[test]
    fn arabic_indic_digits_are_read_as_ascii() {
        let want = TransferCode::parse("7-harbor-rocket").unwrap();
        // Arabic (ar) and Extended Arabic-Indic (fa, ur) keyboards.
        for typed in ["\u{0667}-harbor-rocket", "\u{06F7}-harbor-rocket"] {
            assert_eq!(TransferCode::parse(typed).as_ref(), Ok(&want), "{typed:?}");
        }
        // Word indices too, and mixed with ASCII and isolated as in a share text.
        assert_eq!(
            TransferCode::parse("\u{2068}\u{0667}-\u{0668}4\u{06F0}-1\u{0664}\u{0669}9\u{2069}"),
            Ok(want)
        );
        let big = TransferCode::parse("\u{0661}\u{0660}\u{06F2}\u{06F5}-harbor-rocket").unwrap();
        assert_eq!(big.nameplate(), 1025);
        assert_eq!(big.to_string(), "1025-harbor-rocket");
        // Every digit of both ranges.
        for first in [0x0660, 0x06F0] {
            for value in 0..10u32 {
                let c = char::from_u32(first + value).unwrap();
                let want = char::from_digit(value, 10).unwrap();
                assert_eq!(ascii_digits(&c.to_string()), want.to_string(), "{c:?}");
                let code = TransferCode::parse(&format!("1{c}-harbor-rocket")).unwrap();
                assert_eq!(code.nameplate(), 10 + value, "{c:?}");
            }
        }
        // Neighbours of the ranges (U+066A is the Arabic percent sign) and
        // other scripts' digits stay as they are, so they cannot make a code.
        let kept = "\u{065F}\u{066A}\u{06EF}\u{06FA}\u{0967}\u{FF17}";
        assert_eq!(ascii_digits(kept), kept);
        for c in kept.chars() {
            assert_eq!(
                TransferCode::parse(&format!("{c}-harbor-rocket")),
                Err(CodeError::BadNameplate),
                "{c:?}"
            );
        }
    }

    #[test]
    fn codes_are_found_in_a_pasted_message() {
        let want = TransferCode::parse("7-abandon-ability").unwrap();
        for text in [
            "7-abandon-ability",
            "  7 Abandon   ABILITY ",
            "Get my files with TotalDrop. Code: 7-abandon-ability",
            "Get my files with TotalDrop. Code: \u{2068}7-abandon-ability\u{2069}",
            "استلم ملفاتي عبر TotalDrop. الرمز: \u{2068}7-abandon-ability\u{2069}",
            "TotalDrop で私のファイルを受け取ってください。コード：7-abandon-ability",
            // Isolated, spaces and numbers as words are read too.
            "Code: \u{2068}7 abandon 1\u{2069}, thanks",
            "\u{2068}not this\u{2069} \u{2068}7-abandon-ability\u{2069}",
            // Numbers and words around the code are not taken along.
            "Room 12 code 7-abandon-ability",
            "On 2026-10-30, code 7-abandon-ability",
            "Code 7-abandon-ability all good",
            "the code is \u{0667}-abandon-ability.",
            "(7-abandon-ability)",
        ] {
            assert_eq!(TransferCode::find(text).as_ref(), Some(&want), "{text:?}");
        }
        assert_eq!(
            TransferCode::find("Code: 12-zoo-zone-able!"),
            TransferCode::parse("12-zoo-zone-able").ok()
        );
        assert_eq!(
            TransferCode::find("7-840-1499"),
            TransferCode::parse("7-harbor-rocket").ok()
        );
        for text in [
            "",
            "not a code",
            "7 abandon",
            "\u{2068}\u{2069}",
            // Glued to a letter, a digit or a hyphen at either end.
            "abc7-abandon-ability",
            "7-abandon-abilityé",
            "Code: 7-abandon-ability-",
            "コード7-abandon-ability",
            // An unfinished or extra word is not cut off.
            "12-zoo-zone-ab",
            "7-abandon-ability-zoo-zone",
            // Dates, numbers and file names.
            "meet at 3 4 5",
            "On 2026-10-30",
            "call 555 1234 0000 code",
            "/home/u/Photos/2024-10-30/beach.jpg",
            "IMG 2024 10 30.jpg",
            "on \u{2068}2026 10 30\u{2069}",
            // Spaced words in a sentence are only read when isolated.
            "Code: 7 abandon ability thanks",
        ] {
            assert_eq!(TransferCode::find(text), None, "{text:?}");
        }
    }

    #[test]
    fn bad_codes_are_rejected() {
        assert_eq!(
            TransferCode::parse("harbor-rocket"),
            Err(CodeError::BadNameplate)
        );
        assert_eq!(
            TransferCode::parse("0-harbor-rocket"),
            Err(CodeError::BadNameplate)
        );
        assert_eq!(
            TransferCode::parse("7-harbor"),
            Err(CodeError::WrongWordCount)
        );
        assert_eq!(
            TransferCode::parse("7-harbor-comet"),
            Err(CodeError::UnknownWord("comet".into()))
        );
        assert_eq!(
            TransferCode::parse("7-harbor-2048"),
            Err(CodeError::UnknownWord("2048".into()))
        );
    }

    #[test]
    fn generated_codes_round_trip() {
        for n in [2, 3] {
            let c = TransferCode::generate(42, n).unwrap();
            assert_eq!(TransferCode::parse(&c.to_string()).unwrap(), c);
            assert_eq!(TransferCode::parse(&c.canonical()).unwrap(), c);
        }
        assert_eq!(
            TransferCode::generate(42, 4),
            Err(CodeError::WrongWordCount)
        );
    }

    #[test]
    fn chunk_counts() {
        assert_eq!(chunk_count(0), Some(1));
        assert_eq!(chunk_count(1), Some(1));
        assert_eq!(chunk_count(limits::CHUNK_SIZE), Some(1));
        assert_eq!(chunk_count(limits::CHUNK_SIZE + 1), Some(2));
        assert_eq!(chunk_count(u64::MAX), None);
    }

    #[test]
    fn safe_paths_pass_and_normalize() {
        let p = validate_path(&["Fotoğraflar", "tatil 2026.jpg"]).unwrap();
        assert_eq!(p.segments().len(), 2);
        // A decomposed "ö" (o + combining diaeresis) becomes the composed form.
        let nfd = validate_path(&["o\u{0308}rnek.txt"]).unwrap();
        assert_eq!(nfd.segments()[0], "\u{00F6}rnek.txt");
    }

    #[test]
    fn traversal_and_tricks_are_rejected() {
        assert_eq!(validate_path(&["..", "etc"]), Err(PathError::DotOrEmpty(0)));
        assert_eq!(validate_path(&["a", ""]), Err(PathError::DotOrEmpty(1)));
        assert_eq!(validate_path(&["a/b"]), Err(PathError::ForbiddenChar(0)));
        assert_eq!(validate_path(&["a\\b"]), Err(PathError::ForbiddenChar(0)));
        assert_eq!(validate_path(&["a\nb"]), Err(PathError::ForbiddenChar(0)));
        for ctl in [
            '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}',
            '\u{2068}', '\u{2069}',
        ] {
            let name = format!("fatura{ctl}fdp.exe");
            assert_eq!(
                validate_path(&[name.as_str()]),
                Err(PathError::BidiControl(0)),
                "{name:?}"
            );
        }
        // Implicit directional marks (ALM, LRM, RLM) occur in legitimate RTL
        // filenames and do not reverse Latin characters, so they stay allowed.
        for name in [
            "تقرير\u{200F}2026.pdf",
            "דוח\u{200E}1.txt",
            "ملف\u{061C}1.txt",
        ] {
            assert!(validate_path(&[name]).is_ok(), "{name:?}");
        }
        assert_eq!(validate_path(&["con.txt"]), Err(PathError::ReservedName(0)));
        assert_eq!(validate_path(&["LPT9"]), Err(PathError::ReservedName(0)));
        for reserved in [
            "CONIN$",
            "conout$.log",
            "clock$.txt",
            "com\u{00B9}.txt",
            "COM\u{00B2}",
            "com\u{00B3}",
            "lpt\u{00B9}.log",
            "LPT\u{00B2}",
            "LPT\u{00B3}",
        ] {
            assert_eq!(
                validate_path(&[reserved]),
                Err(PathError::ReservedName(0)),
                "{reserved:?}"
            );
        }
        assert_eq!(
            validate_path(&["notes."]),
            Err(PathError::TrailingDotOrSpace(0))
        );
        assert_eq!(
            validate_path(&["notes "]),
            Err(PathError::TrailingDotOrSpace(0))
        );
        let long = "a".repeat(256);
        assert_eq!(
            validate_path(&[long.as_str()]),
            Err(PathError::SegmentTooLong(0))
        );
        let deep = vec!["a"; 65];
        assert_eq!(validate_path(&deep), Err(PathError::BadDepth));
        let empty: [&str; 0] = [];
        assert_eq!(validate_path(&empty), Err(PathError::BadDepth));
    }

    #[test]
    fn case_only_differences_collide() {
        let a = validate_path(&["Rapor.PDF"]).unwrap();
        let b = validate_path(&["rapor.pdf"]).unwrap();
        assert_eq!(a.collision_key(), b.collision_key());
    }

    #[test]
    fn windows_drive_and_stream_names_are_rejected() {
        for seg in [
            "C:",
            "D:evil",
            "name:stream",
            "a<b",
            "a>b",
            "a\"b",
            "a|b",
            "a?b",
            "a*b",
        ] {
            assert_eq!(
                validate_path(&["x", seg]),
                Err(PathError::ForbiddenChar(1)),
                "{seg}"
            );
        }
    }

    fn link(text: &str) -> Option<String> {
        TransferCode::from_link(text).map(|c| c.to_string())
    }

    #[test]
    fn codes_from_links() {
        for text in [
            "https://totaldrop.app/r#7-abandon-ability",
            "https://totaldrop.app/r/#7-abandon-ability",
            "HTTPS://TOTALDROP.APP/R#7-Abandon-Ability",
            "HTTPS://TOTALDROP.APP/R/#7-Abandon-Ability",
            "http://totaldrop.app/r#7-abandon-ability",
            "http://totaldrop.app/r/#7-abandon-ability",
            "totaldrop://r/7-abandon-ability",
            "TOTALDROP://R/7-Abandon-Ability",
            "totaldrop:7-abandon-ability",
            "totaldrop://r/7%20abandon%20ability",
            " 7-abandon-ability ",
        ] {
            assert_eq!(link(text), Some("7-abandon-ability".into()), "{text:?}");
        }
        assert_eq!(
            link("totaldrop://r/12-zoo-zone-able"),
            Some("12-zoo-zone-able".into())
        );
    }

    #[test]
    fn links_with_marks_and_escapes() {
        // A right-to-left message isolates the link or the code, and chat
        // apps add marks; escaped, they decode to the same marks.
        for text in [
            "\u{2068}totaldrop://r/7-abandon-ability\u{2069}",
            "\u{2068}https://totaldrop.app/r#7-abandon-ability\u{2069}",
            "totaldrop://r/\u{2068}7-abandon-ability\u{2069}",
            "totaldrop://r/%E2%81%A87-abandon-ability%E2%81%A9",
            "\u{FEFF}totaldrop://r/7-aban\u{200B}don-ability",
        ] {
            assert_eq!(link(text), Some("7-abandon-ability".into()), "{text:?}");
        }
    }

    #[test]
    fn links_must_hold_only_the_code() {
        // Files opened with TotalDrop, QR codes and links from other apps
        // are not searched: only the whole rest is read.
        for text in [
            "https://example.com",
            "https://example.com/r#7-abandon-ability",
            "https://totaldrop.app.example.com/r#7-abandon-ability",
            "totaldrop://r/7-abandon-ability?x=1",
            "totaldrop://r/7-abandon-ability/extra",
            "totaldrop://r/evil?code=7-abandon-ability",
            "totaldrop://x/7-abandon-ability",
            "/home/u/Photos/2024-10-30/beach.jpg",
            "IMG 7-abandon-ability.jpg",
            "Get my files with TotalDrop. Code: 7-abandon-ability",
            "",
        ] {
            assert_eq!(link(text), None, "{text:?}");
        }
    }

    #[test]
    fn link_escapes_are_decoded_once_and_exactly() {
        // %2537 is "%37" after one pass; read twice it would be "7".
        assert_eq!(link("totaldrop://r/%2537-abandon-ability"), None);
        assert_eq!(
            link("totaldrop://r/%37-abandon-ability"),
            Some("7-abandon-ability".into())
        );
        // A sign is not a hex digit, and a lone % stays.
        assert_eq!(percent_decode("%+7"), "%+7");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%4"), "%4");
        assert_eq!(percent_decode("%C3%A7"), "ç");
        assert_eq!(percent_decode("%FF"), "\u{FFFD}");
    }

    #[test]
    fn long_links_are_not_read() {
        let pad = " ".repeat(MAX_LINK_BYTES);
        assert_eq!(link(&format!("totaldrop://r/7-abandon-ability{pad}")), None);
        assert_eq!(
            TransferCode::classify_link(&format!("totaldrop://r/7-abandon-ability{pad}")),
            ReceiveLink::Invalid
        );
        assert_eq!(
            TransferCode::classify_link(&format!("https://totaldrop.app/r{pad}")),
            ReceiveLink::Invalid
        );
        let just = " ".repeat(MAX_LINK_BYTES - "totaldrop://r/7-abandon-ability".len());
        assert_eq!(
            link(&format!("totaldrop://r/7-abandon-ability{just}")),
            Some("7-abandon-ability".into())
        );
    }

    #[test]
    fn receive_links_are_classified_and_match_from_link() {
        let want = TransferCode::parse("7-harbor-rocket").unwrap();
        let valid = [
            "https://totaldrop.app/r#7-harbor-rocket",
            "https://totaldrop.app/r/#7-harbor-rocket",
            "HTTPS://TOTALDROP.APP/R#7-Harbor-Rocket",
            "HTTPS://TOTALDROP.APP/R/#7-Harbor-Rocket",
            "http://totaldrop.app/r#7-harbor-rocket",
            "http://totaldrop.app/r/#7-harbor-rocket",
            "HTTP://TOTALDROP.APP/R/#7-Harbor-Rocket",
            "totaldrop://r/7-harbor-rocket",
            "TOTALDROP://R/7-Harbor-Rocket",
            "totaldrop:7-harbor-rocket",
            "TOTALDROP:7-Harbor-Rocket",
            "https://totaldrop.app/r#7%20harbor%20rocket",
            "totaldrop://r/%37-harbor-rocket",
            " \u{2068}https://totaldrop.app/r#7-harbor-rocket\u{2069} ",
            "\u{FEFF}totaldrop://r/7-har\u{200B}bor-rocket",
            " 7-harbor-rocket ",
        ];
        for s in valid {
            let classified = TransferCode::classify_link(s);
            assert_eq!(classified, ReceiveLink::Code(want.clone()), "{s:?}");
            assert_eq!(TransferCode::from_link(s), Some(want.clone()), "{s:?}");
        }

        let empty = [
            "",
            "   ",
            "\u{2068}\u{2069}",
            "totaldrop:",
            "TOTALDROP:",
            "totaldrop://r",
            "totaldrop://r/",
            "TOTALDROP://R/",
            "totaldrop://r?",
            "totaldrop://r#",
            "totaldrop://r?#",
            "totaldrop://r/?",
            "totaldrop://r/#",
            "totaldrop://r/?#",
            "TOTALDROP://R/?#",
            "https://totaldrop.app/r",
            "https://totaldrop.app/r/",
            "https://totaldrop.app/r#",
            "https://totaldrop.app/r/#",
            "https://totaldrop.app/r?",
            "https://totaldrop.app/r/?",
            "https://totaldrop.app/r?#",
            "https://totaldrop.app/r/?#",
            "HTTPS://TOTALDROP.APP/R",
            "HTTPS://TOTALDROP.APP/R/",
            "HTTPS://TOTALDROP.APP/R#",
            "HTTPS://TOTALDROP.APP/R/#",
            "HTTPS://TOTALDROP.APP/R/?",
            "HTTPS://TOTALDROP.APP/R/?#",
            "http://totaldrop.app/r",
            "http://totaldrop.app/r/",
            "http://totaldrop.app/r#",
            "http://totaldrop.app/r/#",
            "http://totaldrop.app/r?",
            "http://totaldrop.app/r/?",
            "http://totaldrop.app/r?#",
            "http://totaldrop.app/r/?#",
            "HTTP://TOTALDROP.APP/R/#",
            " \u{2068}https://totaldrop.app/r#\u{2069} ",
            "\u{FEFF}totaldrop://r/\u{200B}",
        ];
        for s in empty {
            let classified = TransferCode::classify_link(s);
            assert_eq!(classified, ReceiveLink::Empty, "{s:?}");
            assert_eq!(TransferCode::from_link(s), None, "{s:?}");
        }

        let too_long = "a".repeat(MAX_LINK_BYTES + 1);
        let invalid = [
            "totaldrop://r/x?c=7-harbor-rocket",
            "totaldrop://r?c=7-harbor-rocket",
            "https://totaldrop.app/r?x#7-harbor-rocket",
            "https://totaldrop.app/r?x=1",
            "https://totaldrop.app/r/?x=1",
            "https://totaldrop.app/r#7-harbor",
            "https://totaldrop.app/r/#7-harbor",
            "HTTPS://TOTALDROP.APP/R/#7-harbor",
            "https://totaldrop.app/r#?",
            "https://totaldrop.app/r#[bad]",
            "http://totaldrop.app/r?x=1",
            "http://totaldrop.app/r#7-harbor",
            "http://totaldrop.app/r/#7-harbor",
            "totaldrop:7-harbor",
            "totaldrop://r/7-harbor",
            "totaldrop://r/7-harbor-rocket?x=1",
            "https://totaldrop.app/r#%20",
            too_long.as_str(),
        ];
        for s in invalid {
            let classified = TransferCode::classify_link(s);
            assert_eq!(classified, ReceiveLink::Invalid, "{s:?}");
            assert_eq!(TransferCode::from_link(s), None, "{s:?}");
        }
    }

    #[test]
    fn qr_codes_accept_only_totaldrop_https_and_custom_scheme_links() {
        let qr = |s: &str| TransferCode::from_qr(s).map(|c| c.to_string());
        let parsed = TransferCode::parse("7-harbor-rocket").unwrap();
        assert_eq!(parsed.qr_link(), "https://totaldrop.app/r#7-harbor-rocket");
        assert_eq!(qr(&parsed.qr_link()), Some("7-harbor-rocket".into()));
        assert_eq!(
            qr("  \u{00AD}\u{2068}HTTPS://TOTALDROP.APP/R#7-Harbor-Rocket\u{2069} "),
            Some("7-harbor-rocket".into())
        );
        assert_eq!(
            qr("https://totaldrop.app/r/#7-harbor-rocket"),
            Some("7-harbor-rocket".into())
        );
        assert_eq!(
            qr("totaldrop://r/7%20harbor%20rocket"),
            Some("7-harbor-rocket".into())
        );
        assert_eq!(
            qr("TOTALDROP://R/12-zoo-zone-able"),
            Some("12-zoo-zone-able".into())
        );

        for rejected in [
            "7-harbor-rocket",
            "http://totaldrop.app/r#7-harbor-rocket",
            "totaldrop:7-harbor-rocket",
            "https://totaldrop.app/r/7-harbor-rocket",
            "https://totaldrop.app/r?c=7-harbor-rocket",
            "https://totaldrop.app/r#7-harbor-rocket?x=1",
            "https://evil.example/r#7-harbor-rocket",
            "totaldrop://r/%2537-harbor-rocket",
            "WIFI:S:Home;T:WPA;P:secret;;",
            "",
        ] {
            assert_eq!(qr(rejected), None, "{rejected:?}");
        }
    }

    #[test]
    fn hosted_relay_limits_and_wire_byte_estimates() {
        assert_eq!(limits::HOSTED_RELAY_MAX_BYTES, 2 * 1024 * 1024 * 1024);
        assert_eq!(limits::HOSTED_RELAY_MAX_SECS, 2 * 60 * 60);
        assert_eq!(estimated_wire_bytes([]), Some(0));
        let expected = |framed: u64| {
            framed
                + framed.div_ceil(100 / limits::RELAY_WIRE_OVERHEAD_PCT)
                + limits::RELAY_SESSION_OVERHEAD
        };
        // Empty file sends 1 empty chunk -> CHUNK_WIRE_OVERHEAD + transport/session headroom.
        assert_eq!(
            estimated_wire_bytes([0]),
            Some(expected(limits::CHUNK_WIRE_OVERHEAD))
        );
        // 1 MiB exact -> 1 chunk.
        assert_eq!(
            estimated_wire_bytes([limits::CHUNK_SIZE]),
            Some(expected(limits::CHUNK_SIZE + limits::CHUNK_WIRE_OVERHEAD))
        );
        // 1 MiB + 1 -> 2 chunks.
        assert_eq!(
            estimated_wire_bytes([limits::CHUNK_SIZE + 1]),
            Some(expected(
                limits::CHUNK_SIZE + 1 + 2 * limits::CHUNK_WIRE_OVERHEAD
            ))
        );
        // Multiple files accumulate cleanly.
        assert_eq!(
            estimated_wire_bytes([100, 200]),
            Some(expected(300 + 2 * limits::CHUNK_WIRE_OVERHEAD))
        );
        // A ~1.9 GiB file would exceed the 2 GiB relay cap once per-datagram
        // relay+QUIC framing (~6.5%) and ACKs are counted, so pre-flight rejects it.
        let near_two_gib = 1_900 * 1024 * 1024;
        assert!(estimated_wire_bytes([near_two_gib]).unwrap() > limits::HOSTED_RELAY_MAX_BYTES);
        // A 1.8 GiB file still fits comfortably with transport headroom.
        let safe_under_cap = 1_800 * 1024 * 1024;
        assert!(estimated_wire_bytes([safe_under_cap]).unwrap() <= limits::HOSTED_RELAY_MAX_BYTES);
        // Overflow fails closed (None).
        assert_eq!(estimated_wire_bytes([u64::MAX]), None);
    }
}
