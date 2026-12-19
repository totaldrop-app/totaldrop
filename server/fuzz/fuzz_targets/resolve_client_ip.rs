#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
//! Untrusted reverse-proxy HTTP forwarding header fuzz target (#842): exercises
//! `totaldrop_rendezvous::resolve_client_ip` directly via
//! `http::HeaderValue::from_bytes` across arbitrary raw byte headers (including
//! `obs-text` `0x80..=0xFF`, multi-line `X-Forwarded-For`, mixed IPv4 / IPv6 /
//! IPv4-mapped IPv6 addresses, trusted proxy lists, decoy `X-Real-IP` /
//! `Forwarded` headers, and `MAX_FORWARDED_HOPS` boundaries).
//!
//! Asserts zero panics and fail-closed normalization/trust invariants.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use http::Request;
use http::header::{HeaderName, HeaderValue};
use libfuzzer_sys::fuzz_target;
use totaldrop_rendezvous::{MAX_FORWARDED_HOPS, normalize_ip, resolve_client_ip};

struct Cursor<'a> {
    bytes: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    fn take_u8(&mut self) -> Option<u8> {
        let (&first, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        Some(first)
    }

    fn take_array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.bytes.split_at_checked(N)?;
        self.bytes = rest;
        head.try_into().ok()
    }

    fn take_ip(&mut self) -> Option<IpAddr> {
        let kind = self.take_u8()? % 6;
        match kind {
            0 => Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            1 => Some(IpAddr::V6(Ipv6Addr::LOCALHOST)),
            2 => Some(IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped())),
            3 => {
                let octets = self.take_array::<4>()?;
                Some(IpAddr::V4(Ipv4Addr::from(octets)))
            }
            4 => {
                let octets = self.take_array::<4>()?;
                Some(IpAddr::V6(Ipv4Addr::from(octets).to_ipv6_mapped()))
            }
            _ => {
                let octets = self.take_array::<16>()?;
                Some(IpAddr::V6(Ipv6Addr::from(octets)))
            }
        }
    }

    fn remaining(&self) -> &'a [u8] {
        self.bytes
    }
}

fn is_trusted(ip: IpAddr, trusted: &[IpAddr]) -> bool {
    let norm = normalize_ip(ip);
    trusted.iter().any(|&p| normalize_ip(p) == norm)
}

fn to_mapped_if_v4(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => IpAddr::V6(v4.to_ipv6_mapped()),
        IpAddr::V6(_) => ip,
    }
}

/// Map bytes that `http::HeaderValue::from_bytes` rejects (CTL `< 0x20` other
/// than `\t`, and `0x7F`) into valid header bytes (`,`, OWS, or `obs-text`) so
/// fuzzer mutations consistently exercise `resolve_client_ip`'s byte loop
/// including `0x80..=0xFF` `obs-text`.
fn legalize_header_bytes(raw: &[u8]) -> Vec<u8> {
    raw.iter()
        .map(|&b| match b {
            0x09 | 0x20..=0x7E | 0x80..=0xFF => b,
            0x00 | 0x0A | 0x0D => b',',
            0x01..=0x08 => b' ',
            0x0B..=0x1F => b'\t',
            0x7F => 0x80,
        })
        .collect()
}

fn build_request(
    xff_lines: &[HeaderValue],
    decoys: &[(&'static str, HeaderValue)],
) -> Option<Request<()>> {
    let mut builder = Request::builder().uri("/v0/allocate");
    for val in xff_lines {
        builder = builder.header(HeaderName::from_static("x-forwarded-for"), val.clone());
    }
    for (name, val) in decoys {
        builder = builder.header(HeaderName::from_static(name), val.clone());
    }
    builder.body(()).ok()
}

/// Independent check of all fail-closed, canonicalization, trust-boundary,
/// decoy-immunity, and hop-limit invariants on `resolve_client_ip`.
fn verify_invariants(peer: IpAddr, xff_lines: &[HeaderValue], trusted: &[IpAddr]) {
    let Some(req) = build_request(xff_lines, &[]) else {
        return;
    };
    let peer_norm = normalize_ip(peer);

    // 1. Default-off (empty trusted proxy list) always fails closed to canonical peer.
    assert_eq!(resolve_client_ip(peer, &req, &[]), peer_norm);

    // 2. Output is always canonical (never unnormalized `::ffff:a.b.c.d`).
    let got = resolve_client_ip(peer, &req, trusted);
    assert_eq!(normalize_ip(got), got);

    // 3. IPv4 and IPv4-mapped IPv6 peer forms must produce identical results.
    assert_eq!(resolve_client_ip(to_mapped_if_v4(peer), &req, trusted), got);

    // 4. Adding decoy `X-Real-IP` and RFC 7239 `Forwarded` headers must never
    //    change the resolved client IP.
    if let (Ok(real_ip), Ok(forwarded)) = (
        HeaderValue::from_bytes(b"198.51.100.77"),
        HeaderValue::from_bytes(b"for=198.51.100.88"),
    ) && let Some(req_with_decoys) = build_request(
        xff_lines,
        &[("x-real-ip", real_ip), ("forwarded", forwarded)],
    ) {
        assert_eq!(resolve_client_ip(peer, &req_with_decoys, trusted), got);
    }

    // 5. Untrusted peers always fail closed to canonical peer.
    if trusted.is_empty() || !is_trusted(peer, trusted) {
        assert_eq!(got, peer_norm);
        return;
    }

    // 6. If a client IP distinct from `peer_norm` was returned, it must be
    //    untrusted and reachable within `MAX_FORWARDED_HOPS` valid ASCII entries
    //    from the right end of `X-Forwarded-For` with no malformed right-hand entry.
    if got != peer_norm {
        assert!(!is_trusted(got, trusted));
        let mut seen_hops: usize = 0;
        let mut matched = false;
        'outer: for value in req.headers().get_all("x-forwarded-for").iter().rev() {
            for raw in value.as_bytes().rsplit(|&b| b == b',') {
                seen_hops = seen_hops.saturating_add(1);
                assert!(
                    seen_hops <= MAX_FORWARDED_HOPS,
                    "resolved IP past MAX_FORWARDED_HOPS"
                );
                assert!(raw.is_ascii(), "non-ASCII entry right of resolved IP");
                let text = std::str::from_utf8(raw).expect("ASCII slice is valid UTF-8");
                let parsed: IpAddr = text
                    .trim_matches([' ', '\t'])
                    .parse()
                    .expect("malformed entry right of resolved IP");
                let ip = normalize_ip(parsed);
                if !is_trusted(ip, trusted) {
                    assert_eq!(ip, got);
                    matched = true;
                    break 'outer;
                }
            }
        }
        assert!(matched, "resolved IP was not found in X-Forwarded-For");
    }
}

fuzz_target!(|data: &[u8]| {
    let mut cur = Cursor::new(data);
    let Some(flags) = cur.take_u8() else {
        return;
    };
    let Some(peer) = cur.take_ip() else {
        return;
    };

    let proxy_count = usize::from(flags & 0x03);
    let mut trusted = Vec::with_capacity(proxy_count.saturating_add(1));
    if flags & 0x04 != 0 {
        // Include peer (possibly in IPv4-mapped form) to exercise trusted path.
        trusted.push(if flags & 0x08 != 0 {
            to_mapped_if_v4(peer)
        } else {
            peer
        });
    }
    for _ in 0..proxy_count {
        let Some(p) = cur.take_ip() else {
            break;
        };
        trusted.push(p);
    }

    let rest = cur.remaining();

    // Case A: raw `HeaderValue::from_bytes` directly across NUL-delimited lines.
    let mut raw_lines = Vec::new();
    for chunk in rest.split(|&b| b == 0).take(8) {
        if let Ok(val) = HeaderValue::from_bytes(chunk) {
            raw_lines.push(val);
        }
    }
    verify_invariants(peer, &raw_lines, &trusted);

    // Case B: header-legalized bytes (preserving `obs-text` `0x80..=0xFF` and
    // OWS) split into multi-line `X-Forwarded-For` values.
    let mut legal_lines = Vec::new();
    for chunk in rest.split(|&b| b == b'\n').take(8) {
        let legal = legalize_header_bytes(chunk);
        if let Ok(val) = HeaderValue::from_bytes(&legal) {
            legal_lines.push(val);
        }
    }
    verify_invariants(peer, &legal_lines, &trusted);

    // Case C: `MAX_FORWARDED_HOPS` boundary probe (exact limit vs limit + 1)
    // using an attacker-controlled prefix/suffix from the fuzzer input.
    if flags & 0x10 != 0 && !trusted.is_empty() {
        let hop_ip = trusted[0].to_string();
        let client_ip = "203.0.113.42";
        let tail = legalize_header_bytes(rest.get(..rest.len().min(64)).unwrap_or_default());

        // Exact boundary: 1 untrusted client + (MAX_FORWARDED_HOPS - 1) trusted hops.
        let mut exact_parts = Vec::with_capacity(MAX_FORWARDED_HOPS);
        exact_parts.push(client_ip.as_bytes().to_vec());
        for _ in 0..MAX_FORWARDED_HOPS.saturating_sub(1) {
            exact_parts.push(hop_ip.as_bytes().to_vec());
        }
        let exact_bytes = exact_parts.join(&b',');
        if let Ok(exact_val) = HeaderValue::from_bytes(&exact_bytes) {
            if let Some(exact_req) = build_request(&[exact_val.clone()], &[])
                && is_trusted(peer, &trusted)
                && let Ok(client_addr) = client_ip.parse::<IpAddr>()
                && !is_trusted(client_addr, &trusted)
            {
                assert_eq!(
                    resolve_client_ip(peer, &exact_req, &trusted),
                    normalize_ip(client_addr)
                );
            }
            let mut prefix_and_exact = Vec::new();
            if let Ok(prefix_val) = HeaderValue::from_bytes(&tail) {
                prefix_and_exact.push(prefix_val);
            }
            prefix_and_exact.push(exact_val);
            verify_invariants(peer, &prefix_and_exact, &trusted);
        }

        // Over-limit boundary: 1 untrusted client + MAX_FORWARDED_HOPS trusted hops
        // (total MAX_FORWARDED_HOPS + 1) must fail closed to `normalize_ip(peer)`.
        let mut over_parts = Vec::with_capacity(MAX_FORWARDED_HOPS.saturating_add(1));
        over_parts.push(client_ip.as_bytes().to_vec());
        for _ in 0..MAX_FORWARDED_HOPS {
            over_parts.push(hop_ip.as_bytes().to_vec());
        }
        let over_bytes = over_parts.join(&b',');
        if let Ok(over_val) = HeaderValue::from_bytes(&over_bytes)
            && let Some(over_req) = build_request(&[over_val], &[])
        {
            assert_eq!(
                resolve_client_ip(peer, &over_req, &trusted),
                normalize_ip(peer)
            );
        }
    }
});
