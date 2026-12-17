// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! SOCKS5h proxy URL parsing, Tor v3 `.onion` address validation, and
//! RFC 1928 / RFC 1929 wire codecs (spec section 6, #39).
//!
//! All parsing and validation here is synchronous and pure: no DNS lookup or
//! network I/O ever happens in this module.

use std::net::{Ipv4Addr, Ipv6Addr};

/// SOCKS5 protocol version byte (RFC 1928).
pub const SOCKS_VERSION: u8 = 0x05;

/// RFC 1929 username/password subnegotiation version byte.
pub const USERPASS_VERSION: u8 = 0x01;

/// Maximum byte length of a SOCKS5 domain name or RFC 1929 credential field.
pub const MAX_SOCKS_FIELD_BYTES: usize = 255;

/// RFC 1928 authentication method offered or selected during the greeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthMethod {
    /// `0x00`: no authentication required.
    NoAuth,
    /// `0x02`: RFC 1929 username/password authentication.
    UserPass,
}

impl AuthMethod {
    /// Wire byte for this authentication method.
    #[must_use]
    pub const fn as_byte(self) -> u8 {
        match self {
            AuthMethod::NoAuth => 0x00,
            AuthMethod::UserPass => 0x02,
        }
    }
}

/// RFC 1928 `ATYP` address type carried in a `CONNECT` reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundAddrKind {
    /// `0x01`: 4-byte IPv4 address.
    Ipv4,
    /// `0x03`: 1-byte length prefix followed by domain name bytes.
    Domain,
    /// `0x04`: 16-byte IPv6 address.
    Ipv6,
}

/// Non-zero RFC 1928 `REP` reply code returned when the proxy rejects `CONNECT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyCode {
    /// `0x01`: general SOCKS server failure.
    GeneralFailure,
    /// `0x02`: connection not allowed by ruleset.
    NotAllowed,
    /// `0x03`: network unreachable.
    NetworkUnreachable,
    /// `0x04`: host unreachable.
    HostUnreachable,
    /// `0x05`: connection refused.
    ConnectionRefused,
    /// `0x06`: TTL expired.
    TtlExpired,
    /// `0x07`: command not supported.
    CommandNotSupported,
    /// `0x08`: address type not supported.
    AddressTypeNotSupported,
    /// Any unassigned RFC 1928 reply code.
    Other(u8),
}

impl ReplyCode {
    /// Map a non-zero RFC 1928 `REP` byte to its [`ReplyCode`].
    #[must_use]
    pub const fn from_byte(code: u8) -> Self {
        match code {
            0x01 => ReplyCode::GeneralFailure,
            0x02 => ReplyCode::NotAllowed,
            0x03 => ReplyCode::NetworkUnreachable,
            0x04 => ReplyCode::HostUnreachable,
            0x05 => ReplyCode::ConnectionRefused,
            0x06 => ReplyCode::TtlExpired,
            0x07 => ReplyCode::CommandNotSupported,
            0x08 => ReplyCode::AddressTypeNotSupported,
            other => ReplyCode::Other(other),
        }
    }
}

impl core::fmt::Display for ReplyCode {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ReplyCode::GeneralFailure => f.write_str("general SOCKS server failure"),
            ReplyCode::NotAllowed => f.write_str("connection not allowed by ruleset"),
            ReplyCode::NetworkUnreachable => f.write_str("network unreachable"),
            ReplyCode::HostUnreachable => f.write_str("host unreachable"),
            ReplyCode::ConnectionRefused => f.write_str("connection refused"),
            ReplyCode::TtlExpired => f.write_str("TTL expired"),
            ReplyCode::CommandNotSupported => f.write_str("command not supported"),
            ReplyCode::AddressTypeNotSupported => f.write_str("address type not supported"),
            ReplyCode::Other(code) => write!(f, "unknown SOCKS5 reply code 0x{code:02x}"),
        }
    }
}

/// Why a proxy URL, `.onion` hostname, or SOCKS5 handshake frame was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyError {
    /// The URL scheme is neither `socks5h://` nor `socks5://`.
    InvalidScheme,
    /// The proxy URL has no host.
    EmptyHost,
    /// The host is malformed, contains forbidden characters, or exceeds 255 bytes.
    InvalidHost,
    /// The proxy port is missing, zero, non-numeric, or above 65535.
    InvalidPort,
    /// The proxy URL carries a non-root path, query string, or fragment.
    UnexpectedPath,
    /// Username/password userinfo is malformed, empty, or exceeds 255 bytes.
    InvalidCredentials,
    /// A `.onion` hostname failed Tor rend-spec-v3 validation.
    InvalidOnion(&'static str),
    /// The target host passed to `CONNECT` is empty.
    EmptyTargetHost,
    /// The target host passed to `CONNECT` exceeds 255 bytes.
    TargetHostTooLong,
    /// The target port passed to `CONNECT` is zero.
    InvalidTargetPort,
    /// The proxy answered with a SOCKS version other than 5.
    BadSocksVersion(u8),
    /// The proxy refused all offered authentication methods (`0xFF`).
    NoAcceptableAuth,
    /// The proxy selected an authentication method we did not offer.
    UnexpectedAuthMethod(u8),
    /// The proxy answered RFC 1929 auth with a version other than 1.
    BadAuthVersion(u8),
    /// The proxy rejected our RFC 1929 username/password credentials.
    AuthFailed(u8),
    /// The proxy rejected our `CONNECT` request with a non-zero `REP` code.
    ReplyRejected(ReplyCode),
    /// A proxy reply was truncated or structurally invalid.
    InvalidReply(&'static str),
}

impl core::fmt::Display for ProxyError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ProxyError::InvalidScheme => {
                f.write_str("proxy URL must start with socks5h:// or socks5://")
            }
            ProxyError::EmptyHost => f.write_str("proxy URL is missing a host"),
            ProxyError::InvalidHost => f.write_str("proxy host is invalid"),
            ProxyError::InvalidPort => f.write_str("proxy port must be between 1 and 65535"),
            ProxyError::UnexpectedPath => {
                f.write_str("proxy URL must not contain a path, query, or fragment")
            }
            ProxyError::InvalidCredentials => {
                f.write_str("proxy credentials must be user:pass with 1..=255 bytes each")
            }
            ProxyError::InvalidOnion(why) => write!(f, "invalid v3 .onion address: {why}"),
            ProxyError::EmptyTargetHost => f.write_str("target host is empty"),
            ProxyError::TargetHostTooLong => {
                f.write_str("target host exceeds 255 bytes for SOCKS5")
            }
            ProxyError::InvalidTargetPort => f.write_str("target port must be non-zero"),
            ProxyError::BadSocksVersion(v) => {
                write!(f, "unexpected SOCKS version 0x{v:02x}")
            }
            ProxyError::NoAcceptableAuth => {
                f.write_str("proxy rejected all authentication methods")
            }
            ProxyError::UnexpectedAuthMethod(m) => {
                write!(
                    f,
                    "proxy selected unoffered authentication method 0x{m:02x}"
                )
            }
            ProxyError::BadAuthVersion(v) => {
                write!(f, "unexpected SOCKS5 auth reply version 0x{v:02x}")
            }
            ProxyError::AuthFailed(code) => {
                write!(f, "proxy authentication failed (status 0x{code:02x})")
            }
            ProxyError::ReplyRejected(code) => write!(f, "proxy rejected connection: {code}"),
            ProxyError::InvalidReply(why) => write!(f, "invalid SOCKS5 reply: {why}"),
        }
    }
}

impl std::error::Error for ProxyError {}

/// A validated SOCKS5h proxy endpoint.
///
/// Both `socks5h://` and `socks5://` normalize to this type, and the connector
/// always resolves hostnames remotely through the proxy (`ATYP = 0x03`).
#[derive(Clone, PartialEq, Eq)]
pub struct ParsedProxyUrl {
    /// Proxy host (IPv4 literal, unbracketed IPv6 literal, or hostname).
    pub host: String,
    /// Proxy TCP port (`1..=65535`).
    pub port: u16,
    /// Optional RFC 1929 `(username, password)` credentials, each `1..=255` bytes.
    pub auth: Option<(String, String)>,
}

impl Drop for ParsedProxyUrl {
    fn drop(&mut self) {
        if let Some((u, p)) = &mut self.auth {
            zeroize::Zeroize::zeroize(u);
            zeroize::Zeroize::zeroize(p);
        }
    }
}

impl core::fmt::Debug for ParsedProxyUrl {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ParsedProxyUrl")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("auth", &self.auth.as_ref().map(|_| "[redacted]"))
            .finish()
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

/// Strictly decode RFC 3986 `%XX` percent escapes into UTF-8.
fn strict_percent_decode(raw: &str) -> Result<String, ProxyError> {
    let mut out = Vec::with_capacity(raw.len());
    let mut rest = raw.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        if b == b'%' {
            let [h, l, after @ ..] = tail else {
                zeroize::Zeroize::zeroize(&mut out);
                return Err(ProxyError::InvalidCredentials);
            };
            let (Some(hi), Some(lo)) = (hex_nibble(*h), hex_nibble(*l)) else {
                zeroize::Zeroize::zeroize(&mut out);
                return Err(ProxyError::InvalidCredentials);
            };
            out.push((hi << 4) | lo);
            rest = after;
        } else {
            out.push(b);
            rest = tail;
        }
    }
    String::from_utf8(out).map_err(|e| {
        let mut bytes = e.into_bytes();
        zeroize::Zeroize::zeroize(&mut bytes);
        ProxyError::InvalidCredentials
    })
}

fn parse_port(raw: &str) -> Result<u16, ProxyError> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ProxyError::InvalidPort);
    }
    let port = raw.parse::<u16>().map_err(|_| ProxyError::InvalidPort)?;
    if port == 0 {
        return Err(ProxyError::InvalidPort);
    }
    Ok(port)
}

fn is_bidi_format(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn valid_hostname_chars(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= MAX_SOCKS_FIELD_BYTES
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// Parse a SOCKS5 proxy URL of the form `socks5h://[user:pass@]host:port[/]`
/// (also accepting `socks5://`, which is normalized strictly to remote DNS
/// resolution so hostnames are never resolved locally).
///
/// Rejects `.onion` proxy hosts because the TCP connection to the proxy itself
/// uses the host OS resolver; a `.onion` address belongs in `--server` or
/// `--relay`, never `--proxy` (#39).
pub fn parse_proxy_url(input: &str) -> Result<ParsedProxyUrl, ProxyError> {
    if input.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(ProxyError::InvalidHost);
    }
    let rest = input
        .strip_prefix("socks5h://")
        .or_else(|| input.strip_prefix("socks5://"))
        .ok_or(ProxyError::InvalidScheme)?;

    if rest.contains('?') || rest.contains('#') {
        return Err(ProxyError::UnexpectedPath);
    }
    let authority = match rest.split_once('/') {
        Some((auth_part, "")) => auth_part,
        Some(_) => return Err(ProxyError::UnexpectedPath),
        None => rest,
    };
    if authority.is_empty() {
        return Err(ProxyError::EmptyHost);
    }

    let (auth, host_port) = match authority.rsplit_once('@') {
        Some((userinfo, hp)) => {
            if userinfo.contains('@')
                || userinfo.contains('\\')
                || userinfo.chars().any(is_bidi_format)
            {
                return Err(ProxyError::InvalidCredentials);
            }
            let (raw_user, raw_pass) = userinfo
                .split_once(':')
                .ok_or(ProxyError::InvalidCredentials)?;
            let mut user = strict_percent_decode(raw_user)?;
            let mut pass = match strict_percent_decode(raw_pass) {
                Ok(p) => p,
                Err(e) => {
                    zeroize::Zeroize::zeroize(&mut user);
                    return Err(e);
                }
            };
            if user.is_empty()
                || user.len() > MAX_SOCKS_FIELD_BYTES
                || pass.is_empty()
                || pass.len() > MAX_SOCKS_FIELD_BYTES
                || user.chars().any(is_bidi_format)
                || pass.chars().any(is_bidi_format)
            {
                zeroize::Zeroize::zeroize(&mut user);
                zeroize::Zeroize::zeroize(&mut pass);
                return Err(ProxyError::InvalidCredentials);
            }
            (Some((user, pass)), hp)
        }
        None => (None, authority),
    };

    if host_port.is_empty() {
        return Err(ProxyError::EmptyHost);
    }

    let (host, port) = if let Some(after_open) = host_port.strip_prefix('[') {
        let Some((ipv6_str, after_close)) = after_open.split_once(']') else {
            return Err(ProxyError::InvalidHost);
        };
        if ipv6_str.is_empty() {
            return Err(ProxyError::EmptyHost);
        }
        if ipv6_str.parse::<Ipv6Addr>().is_err() {
            return Err(ProxyError::InvalidHost);
        }
        let port_str = after_close
            .strip_prefix(':')
            .ok_or(ProxyError::InvalidPort)?;
        let port = parse_port(port_str)?;
        (ipv6_str.to_owned(), port)
    } else {
        if host_port.contains('[') || host_port.contains(']') {
            return Err(ProxyError::InvalidHost);
        }
        let Some((h, port_str)) = host_port.rsplit_once(':') else {
            return Err(ProxyError::InvalidPort);
        };
        if h.is_empty() {
            return Err(ProxyError::EmptyHost);
        }
        if !valid_hostname_chars(h) || is_onion_host(h) {
            return Err(ProxyError::InvalidHost);
        }
        let port = parse_port(port_str)?;
        (h.to_owned(), port)
    };

    Ok(ParsedProxyUrl { host, port, auth })
}

// ---------------------------------------------------------------------------
// Pure-Rust FIPS 202 SHA3-256 (Keccak-f[1600])

const KECCAK_RC: [u64; 24] = [
    0x0000_0000_0000_0001,
    0x0000_0000_0000_8082,
    0x8000_0000_0000_808a,
    0x8000_0000_8000_8000,
    0x0000_0000_0000_808b,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8009,
    0x0000_0000_0000_008a,
    0x0000_0000_0000_0088,
    0x0000_0000_8000_8009,
    0x0000_0000_8000_000a,
    0x0000_0000_8000_808b,
    0x8000_0000_0000_008b,
    0x8000_0000_0000_8089,
    0x8000_0000_0000_8003,
    0x8000_0000_0000_8002,
    0x8000_0000_0000_0080,
    0x0000_0000_0000_800a,
    0x8000_0000_8000_000a,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8080,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8008,
];

const PI_LANES: [usize; 24] = [
    10, 7, 11, 17, 18, 3, 5, 16, 8, 21, 24, 4, 15, 23, 19, 13, 12, 2, 20, 14, 22, 9, 6, 1,
];

const RHO_OFFSETS: [u32; 24] = [
    1, 3, 6, 10, 15, 21, 28, 36, 45, 55, 2, 14, 27, 41, 56, 8, 25, 43, 62, 18, 39, 61, 20, 44,
];

const ROW_STARTS: [usize; 5] = [0, 5, 10, 15, 20];

#[inline]
fn lane(state: &[u64; 25], idx: usize) -> u64 {
    state.get(idx).copied().unwrap_or(0)
}

#[inline]
fn set_lane(state: &mut [u64; 25], idx: usize, value: u64) {
    if let Some(slot) = state.get_mut(idx) {
        *slot = value;
    }
}

fn keccak_f1600(state: &mut [u64; 25]) {
    for rc in KECCAK_RC {
        // Theta
        let c0 =
            lane(state, 0) ^ lane(state, 5) ^ lane(state, 10) ^ lane(state, 15) ^ lane(state, 20);
        let c1 =
            lane(state, 1) ^ lane(state, 6) ^ lane(state, 11) ^ lane(state, 16) ^ lane(state, 21);
        let c2 =
            lane(state, 2) ^ lane(state, 7) ^ lane(state, 12) ^ lane(state, 17) ^ lane(state, 22);
        let c3 =
            lane(state, 3) ^ lane(state, 8) ^ lane(state, 13) ^ lane(state, 18) ^ lane(state, 23);
        let c4 =
            lane(state, 4) ^ lane(state, 9) ^ lane(state, 14) ^ lane(state, 19) ^ lane(state, 24);

        let d = [
            c4 ^ c1.rotate_left(1),
            c0 ^ c2.rotate_left(1),
            c1 ^ c3.rotate_left(1),
            c2 ^ c4.rotate_left(1),
            c3 ^ c0.rotate_left(1),
        ];

        for row in ROW_STARTS {
            for (col, dx) in d.iter().enumerate() {
                let idx = row.wrapping_add(col);
                let v = lane(state, idx) ^ dx;
                set_lane(state, idx, v);
            }
        }

        // Rho and Pi
        let mut current = lane(state, 1);
        for (pi, rho) in PI_LANES.into_iter().zip(RHO_OFFSETS) {
            let next = lane(state, pi);
            set_lane(state, pi, current.rotate_left(rho));
            current = next;
        }

        // Chi
        for row in ROW_STARTS {
            let a0 = lane(state, row);
            let a1 = lane(state, row.wrapping_add(1));
            let a2 = lane(state, row.wrapping_add(2));
            let a3 = lane(state, row.wrapping_add(3));
            let a4 = lane(state, row.wrapping_add(4));
            set_lane(state, row, a0 ^ (!a1 & a2));
            set_lane(state, row.wrapping_add(1), a1 ^ (!a2 & a3));
            set_lane(state, row.wrapping_add(2), a2 ^ (!a3 & a4));
            set_lane(state, row.wrapping_add(3), a3 ^ (!a4 & a0));
            set_lane(state, row.wrapping_add(4), a4 ^ (!a0 & a1));
        }

        // Iota
        let v0 = lane(state, 0) ^ rc;
        set_lane(state, 0, v0);
    }
}

fn absorb_block(state: &mut [u64; 25], block: &[u8]) {
    let (lanes, _) = block.as_chunks::<8>();
    for (idx, bytes) in lanes.iter().enumerate() {
        let v = lane(state, idx) ^ u64::from_le_bytes(*bytes);
        set_lane(state, idx, v);
    }
    keccak_f1600(state);
}

/// Pure-Rust FIPS 202 SHA3-256 digest (used for Tor v3 `.onion` checksum
/// verification without adding third-party crate dependencies).
#[must_use]
pub fn sha3_256(input: &[u8]) -> [u8; 32] {
    const RATE: usize = 136;
    let mut state = [0u64; 25];

    let (blocks, rem) = input.as_chunks::<RATE>();
    for block in blocks {
        absorb_block(&mut state, block);
    }

    let mut last = [0u8; RATE];
    if let Some(prefix) = last.get_mut(..rem.len()) {
        prefix.copy_from_slice(rem);
    }
    if let Some(slot) = last.get_mut(rem.len()) {
        *slot ^= 0x06;
    }
    if let Some(end) = last.last_mut() {
        *end ^= 0x80;
    }
    absorb_block(&mut state, &last);

    let mut out = [0u8; 32];
    let (words, _) = out.as_chunks_mut::<8>();
    for (idx, dst) in words.iter_mut().enumerate() {
        *dst = lane(&state, idx).to_le_bytes();
    }
    out
}

// ---------------------------------------------------------------------------
// Tor v3 .onion validation (rend-spec-v3 section 6)

/// Fail-closed detector for any `.onion` hostname (case-insensitive, stripping
/// trailing dots, including v2 `.onion`, subdomains, and bare `onion`).
///
/// Used to guarantee that no `.onion` name can ever leak to clearnet OS DNS
/// when no SOCKS5h proxy is configured.
#[must_use]
pub fn is_onion_host(host: &str) -> bool {
    let trimmed = host.trim_end_matches('.');
    trimmed.eq_ignore_ascii_case("onion")
        || trimmed
            .rsplit_once('.')
            .is_some_and(|(_, tld)| tld.eq_ignore_ascii_case("onion"))
}

fn base32_value(b: u8) -> Option<u8> {
    match b {
        b'a'..=b'z' => Some(b.wrapping_sub(b'a')),
        b'2'..=b'7' => Some(b.wrapping_sub(b'2').wrapping_add(26)),
        _ => None,
    }
}

/// Strictly validate a canonical Tor v3 `.onion` hostname per Tor
/// `rend-spec-v3` section 6 and return its 32-byte Ed25519 public key.
///
/// Requires a bare lowercase 56-character RFC 4648 base32 label (`[a-z2-7]`)
/// followed by `.onion` (no uppercase, no trailing dot, no subdomains), version
/// byte `0x03`, and a matching 2-byte SHA3-256 `".onion checksum"` digest.
pub fn validate_onion_v3(host: &str) -> Result<[u8; 32], ProxyError> {
    let Some(label) = host.strip_suffix(".onion") else {
        return Err(ProxyError::InvalidOnion("missing lowercase .onion suffix"));
    };
    if label.contains('.') {
        return Err(ProxyError::InvalidOnion(
            "subdomains are not allowed in v3 .onion addresses",
        ));
    }
    if label.len() != 56 {
        return Err(ProxyError::InvalidOnion(
            "v3 .onion address must have 56 base32 characters",
        ));
    }

    let mut raw = [0u8; 35];
    let (groups, _) = label.as_bytes().as_chunks::<8>();
    let (outs, _) = raw.as_chunks_mut::<5>();
    for (&[c0, c1, c2, c3, c4, c5, c6, c7], out) in groups.iter().zip(outs.iter_mut()) {
        let v0 = base32_value(c0).ok_or(ProxyError::InvalidOnion("invalid base32 character"))?;
        let v1 = base32_value(c1).ok_or(ProxyError::InvalidOnion("invalid base32 character"))?;
        let v2 = base32_value(c2).ok_or(ProxyError::InvalidOnion("invalid base32 character"))?;
        let v3 = base32_value(c3).ok_or(ProxyError::InvalidOnion("invalid base32 character"))?;
        let v4 = base32_value(c4).ok_or(ProxyError::InvalidOnion("invalid base32 character"))?;
        let v5 = base32_value(c5).ok_or(ProxyError::InvalidOnion("invalid base32 character"))?;
        let v6 = base32_value(c6).ok_or(ProxyError::InvalidOnion("invalid base32 character"))?;
        let v7 = base32_value(c7).ok_or(ProxyError::InvalidOnion("invalid base32 character"))?;

        *out = [
            (v0 << 3) | (v1 >> 2),
            (v1 << 6) | (v2 << 1) | (v3 >> 4),
            (v3 << 4) | (v4 >> 1),
            (v4 << 7) | (v5 << 2) | (v6 >> 3),
            (v6 << 5) | v7,
        ];
    }

    let mut pubkey = [0u8; 32];
    if let Some(pk) = raw.get(..32) {
        pubkey.copy_from_slice(pk);
    }
    let checksum = [
        raw.get(32).copied().unwrap_or(0),
        raw.get(33).copied().unwrap_or(0),
    ];
    let version = raw.get(34).copied().unwrap_or(0);

    if version != 0x03 {
        return Err(ProxyError::InvalidOnion("unsupported .onion version"));
    }

    let mut check_input = [0u8; 48];
    if let Some(prefix) = check_input.get_mut(..15) {
        prefix.copy_from_slice(b".onion checksum");
    }
    if let Some(mid) = check_input.get_mut(15..47) {
        mid.copy_from_slice(&pubkey);
    }
    if let Some(ver) = check_input.get_mut(47) {
        *ver = 0x03;
    }
    let digest = sha3_256(&check_input);
    let expected = [
        digest.first().copied().unwrap_or(0),
        digest.get(1).copied().unwrap_or(0),
    ];
    if checksum != expected {
        return Err(ProxyError::InvalidOnion("checksum mismatch"));
    }

    Ok(pubkey)
}

// ---------------------------------------------------------------------------
// RFC 1928 / RFC 1929 SOCKS5 wire codecs

/// Encode the RFC 1928 client method-selection greeting.
///
/// Offers ONLY `0x02` (username/password) when `has_auth` is true so Tor
/// stream-isolation credentials (`IsolateSOCKSAuth`) can never be silently
/// skipped by the proxy, and ONLY `0x00` (no auth) when `has_auth` is false.
#[must_use]
pub const fn encode_greeting(has_auth: bool) -> [u8; 3] {
    let method = if has_auth {
        AuthMethod::UserPass.as_byte()
    } else {
        AuthMethod::NoAuth.as_byte()
    };
    [SOCKS_VERSION, 0x01, method]
}

/// Parse the 2-byte RFC 1928 server method-selection reply.
pub fn parse_greeting_reply(reply: &[u8], offered_auth: bool) -> Result<AuthMethod, ProxyError> {
    let [ver, method] = reply else {
        return Err(ProxyError::InvalidReply("greeting reply must be 2 bytes"));
    };
    if *ver != SOCKS_VERSION {
        return Err(ProxyError::BadSocksVersion(*ver));
    }
    if *method == 0xFF {
        return Err(ProxyError::NoAcceptableAuth);
    }
    if offered_auth {
        if *method == AuthMethod::UserPass.as_byte() {
            Ok(AuthMethod::UserPass)
        } else {
            Err(ProxyError::UnexpectedAuthMethod(*method))
        }
    } else if *method == AuthMethod::NoAuth.as_byte() {
        Ok(AuthMethod::NoAuth)
    } else {
        Err(ProxyError::UnexpectedAuthMethod(*method))
    }
}

/// Encode an RFC 1929 username/password authentication request.
pub fn encode_userpass_auth(user: &str, pass: &str) -> Result<Vec<u8>, ProxyError> {
    let u = user.as_bytes();
    let p = pass.as_bytes();
    if u.is_empty()
        || u.len() > MAX_SOCKS_FIELD_BYTES
        || p.is_empty()
        || p.len() > MAX_SOCKS_FIELD_BYTES
    {
        return Err(ProxyError::InvalidCredentials);
    }
    let ulen = u8::try_from(u.len()).map_err(|_| ProxyError::InvalidCredentials)?;
    let plen = u8::try_from(p.len()).map_err(|_| ProxyError::InvalidCredentials)?;
    let cap = 3usize.saturating_add(u.len()).saturating_add(p.len());
    let mut out = Vec::with_capacity(cap);
    out.push(USERPASS_VERSION);
    out.push(ulen);
    out.extend_from_slice(u);
    out.push(plen);
    out.extend_from_slice(p);
    Ok(out)
}

/// Parse the 2-byte RFC 1929 username/password authentication reply.
pub fn parse_userpass_reply(reply: &[u8]) -> Result<(), ProxyError> {
    let [ver, status] = reply else {
        return Err(ProxyError::InvalidReply("auth reply must be 2 bytes"));
    };
    if *ver != USERPASS_VERSION {
        return Err(ProxyError::BadAuthVersion(*ver));
    }
    if *status != 0x00 {
        return Err(ProxyError::AuthFailed(*status));
    }
    Ok(())
}

/// Encode an RFC 1928 `CONNECT` request (`CMD = 0x01`) for `(host, port)`.
///
/// IPv4 literals use `ATYP = 0x01`, IPv6 literals (with or without `[…]`) use
/// `ATYP = 0x04`, and ALL hostnames use `ATYP = 0x03` (domain name sent
/// verbatim to the proxy with zero local DNS resolution).
pub fn encode_connect_request(host: &str, port: u16) -> Result<Vec<u8>, ProxyError> {
    if port == 0 {
        return Err(ProxyError::InvalidTargetPort);
    }
    if host.is_empty() {
        return Err(ProxyError::EmptyTargetHost);
    }

    let mut out = Vec::with_capacity(7usize.saturating_add(host.len()));
    out.push(SOCKS_VERSION);
    out.push(0x01); // CMD = CONNECT
    out.push(0x00); // RSV

    if let Some(bracketed) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let ipv6 = bracketed
            .parse::<Ipv6Addr>()
            .map_err(|_| ProxyError::InvalidHost)?;
        out.push(0x04);
        out.extend_from_slice(&ipv6.octets());
    } else if host.contains('[') || host.contains(']') {
        return Err(ProxyError::InvalidHost);
    } else if let Ok(ipv4) = host.parse::<Ipv4Addr>() {
        out.push(0x01);
        out.extend_from_slice(&ipv4.octets());
    } else if let Ok(ipv6) = host.parse::<Ipv6Addr>() {
        out.push(0x04);
        out.extend_from_slice(&ipv6.octets());
    } else {
        if host.len() > MAX_SOCKS_FIELD_BYTES {
            return Err(ProxyError::TargetHostTooLong);
        }
        if !valid_hostname_chars(host) {
            return Err(ProxyError::InvalidHost);
        }
        let len = u8::try_from(host.len()).map_err(|_| ProxyError::TargetHostTooLong)?;
        out.push(0x03);
        out.push(len);
        out.extend_from_slice(host.as_bytes());
    }

    out.extend_from_slice(&port.to_be_bytes());
    Ok(out)
}

/// Parse the fixed 4-byte RFC 1928 `CONNECT` reply header (`VER, REP, RSV, ATYP`).
pub fn parse_connect_reply_header(header: &[u8; 4]) -> Result<BoundAddrKind, ProxyError> {
    let [ver, rep, rsv, atyp] = *header;
    if ver != SOCKS_VERSION {
        return Err(ProxyError::BadSocksVersion(ver));
    }
    if rep != 0x00 {
        return Err(ProxyError::ReplyRejected(ReplyCode::from_byte(rep)));
    }
    if rsv != 0x00 {
        return Err(ProxyError::InvalidReply("non-zero reserved byte"));
    }
    match atyp {
        0x01 => Ok(BoundAddrKind::Ipv4),
        0x03 => Ok(BoundAddrKind::Domain),
        0x04 => Ok(BoundAddrKind::Ipv6),
        _ => Err(ProxyError::InvalidReply("unknown address type")),
    }
}

/// Parse a complete RFC 1928 `CONNECT` reply buffer and return the exact number
/// of bytes consumed (`10` for IPv4, `22` for IPv6, `7 + domain_len` for Domain).
pub fn parse_connect_reply(buf: &[u8]) -> Result<usize, ProxyError> {
    let header_slice = buf
        .get(..4)
        .ok_or(ProxyError::InvalidReply("truncated reply header"))?;
    let header: [u8; 4] = header_slice
        .try_into()
        .map_err(|_| ProxyError::InvalidReply("truncated reply header"))?;
    let total = match parse_connect_reply_header(&header)? {
        BoundAddrKind::Ipv4 => 10,
        BoundAddrKind::Ipv6 => 22,
        BoundAddrKind::Domain => {
            let dom_len = *buf
                .get(4)
                .ok_or(ProxyError::InvalidReply("truncated domain length"))?;
            7usize.saturating_add(usize::from(dom_len))
        }
    };
    if buf.len() < total {
        return Err(ProxyError::InvalidReply("truncated bound address"));
    }
    Ok(total)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn to_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn base32_encode_35(raw: &[u8; 35]) -> String {
        const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
        let mut out = String::with_capacity(56);
        let (chunks, _) = raw.as_chunks::<5>();
        for &[b0, b1, b2, b3, b4] in chunks {
            let idxs = [
                b0 >> 3,
                ((b0 & 0x07) << 2) | (b1 >> 6),
                (b1 >> 1) & 0x1f,
                ((b1 & 0x01) << 4) | (b2 >> 4),
                ((b2 & 0x0f) << 1) | (b3 >> 7),
                (b3 >> 2) & 0x1f,
                ((b3 & 0x03) << 3) | (b4 >> 5),
                b4 & 0x1f,
            ];
            for idx in idxs {
                out.push(ALPHABET[usize::from(idx)] as char);
            }
        }
        out
    }

    fn make_onion_with_version(pubkey: [u8; 32], version: u8) -> String {
        let mut check_input = Vec::with_capacity(48);
        check_input.extend_from_slice(b".onion checksum");
        check_input.extend_from_slice(&pubkey);
        check_input.push(version);
        let digest = sha3_256(&check_input);
        let mut raw = [0u8; 35];
        raw[..32].copy_from_slice(&pubkey);
        raw[32] = digest[0];
        raw[33] = digest[1];
        raw[34] = version;
        format!("{}.onion", base32_encode_35(&raw))
    }

    #[test]
    fn sha3_256_matches_nist_vectors() {
        assert_eq!(
            to_hex(&sha3_256(b"")),
            "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a"
        );
        assert_eq!(
            to_hex(&sha3_256(b"abc")),
            "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532"
        );
        assert_eq!(
            to_hex(&sha3_256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "41c0dba2a9d6240849100376a8235e2c82e1b9998a999e21db32dd97496d3376"
        );
        // Boundary around the 136-byte SHA3-256 rate (135 bytes makes 0x06 | 0x80 = 0x86).
        let msg135 = vec![b'a'; 135];
        let msg136 = vec![b'a'; 136];
        let msg137 = vec![b'a'; 137];
        assert_eq!(
            to_hex(&sha3_256(&msg135)),
            "8094bb53c44cfb1e67b7c30447f9a1c33696d2463ecc1d9c92538913392843c9"
        );
        assert_eq!(
            to_hex(&sha3_256(&msg136)),
            "3fc5559f14db8e453a0a3091edbd2bc25e11528d81c66fa570a4efdcc2695ee1"
        );
        assert_eq!(
            to_hex(&sha3_256(&msg137)),
            "f8d6846cedd2ccfadf15c5879ef95af724d799eed7391fb1c91f95344e738614"
        );
        // Known FIPS 202 multi-block vector: 200 bytes of 0xA3.
        assert_eq!(
            to_hex(&sha3_256(&[0xa3u8; 200])),
            "79f38adec5c20307a98ef76e8324afbfd46cfd81b22e3973c65fa1bd9de31787"
        );
    }

    #[test]
    fn onion_v3_validation_accepts_official_and_deterministic_vectors() {
        // External fixed vector from Tor rend-spec-v3 (section 6 example).
        let rend_spec_v3 = "pg6mmjiyjmcrsslvykfwnntlaru7p5svn6y2ymmju6nubxndf4pscryd.onion";
        assert!(is_onion_host(rend_spec_v3));
        assert_eq!(
            validate_onion_v3(rend_spec_v3).map(|pk| to_hex(&pk)),
            Ok("79bcc625184b05194975c28b66b66b0469f7f6556fb1ac3189a79b40dda32f1f".into())
        );

        // External fixed vector: official Tor Project v3 onion address.
        let tor_project = "2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion";
        assert!(is_onion_host(tor_project));
        assert_eq!(
            validate_onion_v3(tor_project).map(|pk| to_hex(&pk)),
            Ok("d1b38b83a83b3ed918c5bb69dd444ad56bc8d5835a914de73447474e5f02591b".into())
        );

        // Deterministic pubkey = 0..32.
        let seq_pk: [u8; 32] = core::array::from_fn(|i| u8::try_from(i).unwrap());
        let seq_onion = "aaaqeayeaudaocajbifqydiob4ibceqtcqkrmfyydenbwha5dyp3kead.onion";
        assert_eq!(validate_onion_v3(seq_onion), Ok(seq_pk));

        // Deterministic pubkey = [0u8; 32].
        let zero_onion = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2dqd.onion";
        assert_eq!(validate_onion_v3(zero_onion), Ok([0u8; 32]));
        assert_eq!(make_onion_with_version([0u8; 32], 0x03), zero_onion);
    }

    #[test]
    fn onion_detection_is_fail_closed_and_v3_rejects_invalid_addresses() {
        for h in [
            "onion",
            "ONION",
            "foo.onion",
            "FOO.ONION",
            "foo.onion.",
            "foo.onion...",
            "sub.2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion",
            "facebookcorewwwi.onion",
        ] {
            assert!(is_onion_host(h), "{h}");
        }
        for h in [
            "",
            ".",
            "example.com",
            "onion.example.com",
            "notonion",
            "127.0.0.1",
            "::1",
        ] {
            assert!(!is_onion_host(h), "{h}");
        }

        // Invalid suffix / uppercase / trailing dot.
        for bad in [
            "example.com",
            "2GZYXA5IHM7NSGGFXNU52RCK2VV4RVMDLKIU3ZZUI5DU4XYCLEN53WID.ONION",
            "2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion.",
        ] {
            assert!(
                matches!(validate_onion_v3(bad), Err(ProxyError::InvalidOnion(_))),
                "{bad}"
            );
        }
        // Subdomain.
        assert!(matches!(
            validate_onion_v3("sub.2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion"),
            Err(ProxyError::InvalidOnion(_))
        ));
        // v2 16-char onion and wrong length.
        for bad in ["facebookcorewwwi.onion", ".onion", "aaaa.onion"] {
            assert!(
                matches!(validate_onion_v3(bad), Err(ProxyError::InvalidOnion(_))),
                "{bad}"
            );
        }
        // Invalid base32 characters (0, 1, 8, 9, uppercase, '=').
        for ch in ['0', '1', '8', '9', 'A', '='] {
            let bad = format!("{ch}{}.onion", "a".repeat(55));
            assert!(
                matches!(validate_onion_v3(&bad), Err(ProxyError::InvalidOnion(_))),
                "{bad}"
            );
        }
        // Checksum mismatch (flip a checksum base32 character while keeping version 0x03).
        assert_eq!(
            validate_onion_v3("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2eqd.onion"),
            Err(ProxyError::InvalidOnion("checksum mismatch"))
        );
        // Wrong version byte (0x02 and 0x04 with recomputed checksum).
        for ver in [0x02u8, 0x04u8] {
            let bad = make_onion_with_version([0u8; 32], ver);
            assert_eq!(
                validate_onion_v3(&bad),
                Err(ProxyError::InvalidOnion("unsupported .onion version"))
            );
        }
    }

    #[test]
    fn parse_proxy_url_accepts_valid_forms_and_redacts_debug() {
        let p = parse_proxy_url("socks5h://127.0.0.1:9050").unwrap();
        assert_eq!(p.host, "127.0.0.1");
        assert_eq!(p.port, 9050);
        assert_eq!(p.auth, None);

        // socks5:// normalizes identically to socks5h://.
        assert_eq!(parse_proxy_url("socks5://127.0.0.1:9050/").unwrap(), p);

        // IPv6 literal + credentials with percent escapes.
        let v6 = parse_proxy_url("socks5h://u%3A1:p%40ss%252@[::1]:9150/").unwrap();
        assert_eq!(v6.host, "::1");
        assert_eq!(v6.port, 9150);
        assert_eq!(v6.auth, Some(("u:1".into(), "p@ss%2".into())));

        // Redacted Debug never prints secrets.
        let dbg = format!("{v6:?}");
        assert!(dbg.contains("[redacted]"), "{dbg}");
        assert!(!dbg.contains("u:1"), "{dbg}");
        assert!(!dbg.contains("p@ss%2"), "{dbg}");

        // Boundary credential lengths: 1 and 255 bytes accepted.
        let max_u = "u".repeat(255);
        let max_p = "p".repeat(255);
        let max_url = format!("socks5h://{max_u}:{max_p}@proxy.local:1080");
        let parsed = parse_proxy_url(&max_url).unwrap();
        assert_eq!(parsed.auth, Some((max_u, max_p)));
        assert_eq!(parsed.host, "proxy.local");
        assert_eq!(parsed.port, 1080);

        // Lowercase and uppercase hex escapes, including percent-encoded '@' (%40) and '\' (%5C).
        let hex_p = parse_proxy_url("socks5h://a%62:c%44@127.0.0.1:9050").unwrap();
        assert_eq!(hex_p.auth, Some(("ab".into(), "cD".into())));
        let pct_delim = parse_proxy_url("socks5h://user:p%40ss%5Cok@127.0.0.1:9050").unwrap();
        assert_eq!(pct_delim.host, "127.0.0.1");
        assert_eq!(pct_delim.port, 9050);
        assert_eq!(pct_delim.auth, Some(("user".into(), "p@ss\\ok".into())));

        // Valid localhost and clearnet proxy hostnames remain accepted.
        for host in ["localhost", "proxy-1.example.com"] {
            let parsed = parse_proxy_url(&format!("socks5h://{host}:9050")).unwrap();
            assert_eq!(parsed.host, host);
            assert_eq!(parsed.port, 9050);
        }
    }

    #[test]
    fn parse_proxy_url_rejects_every_error_case() {
        for bad in [
            "http://127.0.0.1:9050",
            "SOCKS5H://127.0.0.1:9050",
            "127.0.0.1:9050",
        ] {
            assert_eq!(
                parse_proxy_url(bad),
                Err(ProxyError::InvalidScheme),
                "{bad}"
            );
        }
        for bad in [
            "socks5h://",
            "socks5h://:9050",
            "socks5h://[]:9050",
            "socks5h://u:p@",
        ] {
            assert_eq!(parse_proxy_url(bad), Err(ProxyError::EmptyHost), "{bad}");
        }
        for bad in [
            "socks5h://127.0.0.1",
            "socks5h://127.0.0.1:0",
            "socks5h://127.0.0.1:65536",
            "socks5h://127.0.0.1:+9050",
            "socks5h://127.0.0.1:abc",
            "socks5h://127.0.0.1:",
            "socks5h://[::1]",
            "socks5h://[::1]:0",
        ] {
            assert_eq!(parse_proxy_url(bad), Err(ProxyError::InvalidPort), "{bad}");
        }
        for bad in [
            "socks5h://127.0.0.1:9050/path",
            "socks5h://127.0.0.1:9050//",
            "socks5h://127.0.0.1:9050?a=1",
            "socks5h://127.0.0.1:9050#frag",
        ] {
            assert_eq!(
                parse_proxy_url(bad),
                Err(ProxyError::UnexpectedPath),
                "{bad}"
            );
        }
        let over_host = format!("socks5h://{}:9050", "a".repeat(256));
        for bad in [
            "socks5h://[::1:9050",
            "socks5h://[not-ipv6]:9050",
            "socks5h://bad]host:9050",
            "socks5h://::1:9050",
            "socks5h://127.0.0.1:9050\n",
            "socks5h://127.0.0.1 :9050",
            "socks5h://127.0.0.1%00:9050",
            "socks5h://bad%host:9050",
            "socks5h://evil;host:9050",
            "socks5h://bad\u{202E}host:9050",
            "socks5h://2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion:9050",
            "socks5h://2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.ONION:9050",
            "socks5h://2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion.:9050",
            "socks5h://sub.2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion:9050",
            &over_host,
        ] {
            assert_eq!(parse_proxy_url(bad), Err(ProxyError::InvalidHost), "{bad}");
        }
        let over_u = format!("socks5h://{}:p@127.0.0.1:9050", "u".repeat(256));
        let over_p = format!("socks5h://u:{}@127.0.0.1:9050", "p".repeat(256));
        for bad in [
            "socks5h://useronly@127.0.0.1:9050",
            "socks5h://:pass@127.0.0.1:9050",
            "socks5h://user:@127.0.0.1:9050",
            "socks5h://u%2:p@127.0.0.1:9050",
            "socks5h://u%ZZ:p@127.0.0.1:9050",
            "socks5h://u%FF:p@127.0.0.1:9050",
            "socks5h://user:p@ss@127.0.0.1:9050",
            "socks5h://a@b:pass@127.0.0.1:9050",
            "socks5h://u1:p1@u2:p2@127.0.0.1:9050",
            "socks5h://evil.example:9050\\@127.0.0.1:9050",
            "socks5h://u\u{202E}:p@127.0.0.1:9050",
            "socks5h://u:p\u{202E}@127.0.0.1:9050",
            "socks5h://u\u{2066}:p@127.0.0.1:9050",
            "socks5h://u\u{200F}:p@127.0.0.1:9050",
            "socks5h://u\u{061C}:p@127.0.0.1:9050",
            "socks5h://u%E2%80%AE:p@127.0.0.1:9050",
            &over_u,
            &over_p,
        ] {
            assert_eq!(
                parse_proxy_url(bad),
                Err(ProxyError::InvalidCredentials),
                "{bad}"
            );
        }
    }

    #[test]
    fn rfc1928_and_rfc1929_codecs_round_trip_and_reject_errors() {
        assert_eq!(encode_greeting(false), [0x05, 0x01, 0x00]);
        assert_eq!(encode_greeting(true), [0x05, 0x01, 0x02]);

        assert_eq!(
            parse_greeting_reply(&[0x05, 0x00], false),
            Ok(AuthMethod::NoAuth)
        );
        assert_eq!(
            parse_greeting_reply(&[0x05, 0x02], true),
            Ok(AuthMethod::UserPass)
        );
        assert_eq!(
            parse_greeting_reply(&[0x04, 0x00], false),
            Err(ProxyError::BadSocksVersion(0x04))
        );
        assert_eq!(
            parse_greeting_reply(&[0x05, 0xFF], false),
            Err(ProxyError::NoAcceptableAuth)
        );
        assert_eq!(
            parse_greeting_reply(&[0x05, 0x00], true),
            Err(ProxyError::UnexpectedAuthMethod(0x00))
        );
        assert_eq!(
            parse_greeting_reply(&[0x05, 0x02], false),
            Err(ProxyError::UnexpectedAuthMethod(0x02))
        );
        assert!(matches!(
            parse_greeting_reply(&[0x05], false),
            Err(ProxyError::InvalidReply(_))
        ));

        let auth = encode_userpass_auth("alice", "secret").unwrap();
        assert_eq!(auth, b"\x01\x05alice\x06secret");
        assert_eq!(
            encode_userpass_auth("", "secret"),
            Err(ProxyError::InvalidCredentials)
        );
        assert_eq!(
            encode_userpass_auth("alice", ""),
            Err(ProxyError::InvalidCredentials)
        );
        assert_eq!(
            encode_userpass_auth(&"a".repeat(256), "b"),
            Err(ProxyError::InvalidCredentials)
        );
        assert_eq!(parse_userpass_reply(&[0x01, 0x00]), Ok(()));
        assert_eq!(
            parse_userpass_reply(&[0x02, 0x00]),
            Err(ProxyError::BadAuthVersion(0x02))
        );
        assert_eq!(
            parse_userpass_reply(&[0x01, 0x01]),
            Err(ProxyError::AuthFailed(0x01))
        );
        assert!(matches!(
            parse_userpass_reply(&[0x01]),
            Err(ProxyError::InvalidReply(_))
        ));

        // CONNECT encoding for IPv4, IPv6 (plain & bracketed), and Domain (ATYP=0x03).
        assert_eq!(
            encode_connect_request("127.0.0.1", 443).unwrap(),
            vec![0x05, 0x01, 0x00, 0x01, 127, 0, 0, 1, 0x01, 0xbb]
        );
        let v6_expected = vec![
            0x05, 0x01, 0x00, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0x00, 0x50,
        ];
        assert_eq!(encode_connect_request("::1", 80).unwrap(), v6_expected);
        assert_eq!(encode_connect_request("[::1]", 80).unwrap(), v6_expected);

        let domain_req = encode_connect_request("rendezvous.totaldrop.app", 443).unwrap();
        assert_eq!(&domain_req[..5], &[0x05, 0x01, 0x00, 0x03, 24]);
        assert_eq!(&domain_req[5..29], b"rendezvous.totaldrop.app");
        assert_eq!(&domain_req[29..], &[0x01, 0xbb]);

        let localhost_req = encode_connect_request("localhost", 8080).unwrap();
        assert_eq!(&localhost_req[..5], &[0x05, 0x01, 0x00, 0x03, 9]);
        assert_eq!(&localhost_req[5..14], b"localhost");
        assert_eq!(&localhost_req[14..], &8080u16.to_be_bytes());

        let onion_host = "2gzyxa5ihm7nsggfxnu52rck2vv4rvmdlkiu3zzui5du4xyclen53wid.onion";
        let onion_req = encode_connect_request(onion_host, 80).unwrap();
        assert_eq!(&onion_req[..5], &[0x05, 0x01, 0x00, 0x03, 62]);
        assert_eq!(&onion_req[5..67], onion_host.as_bytes());
        assert_eq!(&onion_req[67..], &[0x00, 0x50]);

        assert_eq!(
            encode_connect_request("example.com", 0),
            Err(ProxyError::InvalidTargetPort)
        );
        assert_eq!(
            encode_connect_request("", 443),
            Err(ProxyError::EmptyTargetHost)
        );
        assert_eq!(
            encode_connect_request(&"a".repeat(256), 443),
            Err(ProxyError::TargetHostTooLong)
        );
        for bad_host in [
            "[not-ipv6]",
            "bad[host",
            "bad host",
            "127.0.0.1%00",
            "bad%host",
            "evil;host",
            "bad\u{202E}host",
        ] {
            assert_eq!(
                encode_connect_request(bad_host, 443),
                Err(ProxyError::InvalidHost),
                "{bad_host}"
            );
        }

        // CONNECT reply parsing: IPv4, IPv6, Domain, and all error codes.
        assert_eq!(
            parse_connect_reply(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0x1f, 0x90]),
            Ok(10)
        );
        let mut v6_rep = vec![0x05, 0x00, 0x00, 0x04];
        v6_rep.extend_from_slice(&[0u8; 18]);
        assert_eq!(parse_connect_reply(&v6_rep), Ok(22));
        let dom_rep = [0x05, 0x00, 0x00, 0x03, 4, b't', b'e', b's', b't', 0, 80];
        assert_eq!(parse_connect_reply(&dom_rep), Ok(11));

        // Truncated replies and invalid headers.
        assert!(matches!(
            parse_connect_reply(&[0x05, 0x00, 0x00]),
            Err(ProxyError::InvalidReply(_))
        ));
        assert!(matches!(
            parse_connect_reply(&[0x05, 0x00, 0x00, 0x01, 1, 2]),
            Err(ProxyError::InvalidReply(_))
        ));
        assert!(matches!(
            parse_connect_reply(&[0x05, 0x00, 0x00, 0x03]),
            Err(ProxyError::InvalidReply(_))
        ));
        assert!(matches!(
            parse_connect_reply(&[0x05, 0x00, 0x01, 0x01, 0, 0, 0, 0, 0, 0]),
            Err(ProxyError::InvalidReply(_))
        ));
        assert!(matches!(
            parse_connect_reply(&[0x05, 0x00, 0x00, 0x09, 0, 0, 0, 0, 0, 0]),
            Err(ProxyError::InvalidReply(_))
        ));
        assert_eq!(
            parse_connect_reply(&[0x04, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0]),
            Err(ProxyError::BadSocksVersion(0x04))
        );

        for (byte, expected) in [
            (0x01, ReplyCode::GeneralFailure),
            (0x02, ReplyCode::NotAllowed),
            (0x03, ReplyCode::NetworkUnreachable),
            (0x04, ReplyCode::HostUnreachable),
            (0x05, ReplyCode::ConnectionRefused),
            (0x06, ReplyCode::TtlExpired),
            (0x07, ReplyCode::CommandNotSupported),
            (0x08, ReplyCode::AddressTypeNotSupported),
            (0x99, ReplyCode::Other(0x99)),
        ] {
            let err = parse_connect_reply(&[0x05, byte, 0x00, 0x01, 0, 0, 0, 0, 0, 0]).unwrap_err();
            assert_eq!(err, ProxyError::ReplyRejected(expected));
            assert!(!err.to_string().is_empty());
        }

        // Exercise Display on every ProxyError variant.
        for err in [
            ProxyError::InvalidScheme,
            ProxyError::EmptyHost,
            ProxyError::InvalidHost,
            ProxyError::InvalidPort,
            ProxyError::UnexpectedPath,
            ProxyError::InvalidCredentials,
            ProxyError::InvalidOnion("test"),
            ProxyError::EmptyTargetHost,
            ProxyError::TargetHostTooLong,
            ProxyError::InvalidTargetPort,
            ProxyError::BadSocksVersion(4),
            ProxyError::NoAcceptableAuth,
            ProxyError::UnexpectedAuthMethod(9),
            ProxyError::BadAuthVersion(2),
            ProxyError::AuthFailed(1),
            ProxyError::ReplyRejected(ReplyCode::ConnectionRefused),
            ProxyError::InvalidReply("test"),
        ] {
            assert!(!err.to_string().is_empty());
        }
    }
}
