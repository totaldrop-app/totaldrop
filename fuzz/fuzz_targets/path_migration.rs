#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Untrusted UDP/GRO packet inspection and `#32` direct-path migration probe
//! parser fuzz target (#844):
//!
//! 1. `short_header_dcid`: arbitrary UDP payloads, fixed-bit greasing (RFC 9287),
//!    and long-header rejection.
//! 2. `Fallback::on_inner_recv`: all 8 `PathState` variants, bounded non-evicting
//!    `MainDcids`, mixed UDP GRO strides (`0`, `1`, partial tail, `stride > len`,
//!    full batch overflow, tight split buffers), `bufs`/`meta`/`count` mismatches,
//!    and IPv4 / IPv6 / IPv4-mapped IPv6 peers — asserting zero panics, T6
//!    (`RelayOnly` always returns `0`), and no unauthorized `RELAY_PEER` rewrites.
//! 3. `#32` Part 2/3 direct-probe message parsing (`decode_migrate_dcids_header`,
//!    `decode_migrate_dcids_body`, `encode_migrate_dcids`): arbitrary raw frames,
//!    tag/binding bit-flip rejection, count boundaries, and encode/decode round-trip.

use std::io::IoSliceMut;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

use libfuzzer_sys::fuzz_target;
use totaldrop_core::path::fuzzing::{
    EcnCodepoint, FuzzPathState, RecvMeta, build_main_dcids, run_on_inner_recv,
};
use totaldrop_core::path::{RELAY_PEER, canonical, in_family, is_relay};
use totaldrop_core::transport::fuzzing::verify_migrate_dcids_header;
use totaldrop_proto::quic::{
    MAX_MIGRATE_DCIDS as MAX_RELAY_TX_DCIDS, MIGRATE_ACK, MIGRATE_BINDING_LEN, MIGRATE_HEADER_LEN,
    MIGRATE_REQ, MIN_SHORT_PKT_LEN, QUIC_CID_LEN, decode_migrate_dcids_body, encode_migrate_dcids,
    short_header_dcid,
};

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

    fn take_u16(&mut self) -> Option<u16> {
        let arr = self.take_array::<2>()?;
        Some(u16::from_be_bytes(arr))
    }

    fn take_array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.bytes.split_at_checked(N)?;
        self.bytes = rest;
        head.try_into().ok()
    }

    fn take_slice(&mut self, max_len: usize) -> &'a [u8] {
        let take = self.bytes.len().min(max_len);
        let (head, rest) = self.bytes.split_at(take);
        self.bytes = rest;
        head
    }

    fn take_sock_addr(&mut self) -> Option<SocketAddr> {
        let kind = self.take_u8()? % 6;
        let port = self.take_u16()?;
        match kind {
            0 => Some(SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::new(192, 0, 2, 7),
                port,
            ))),
            1 => Some(SocketAddr::V6(SocketAddrV6::new(
                Ipv4Addr::new(192, 0, 2, 7).to_ipv6_mapped(),
                port,
                0,
                0,
            ))),
            2 => {
                let octets = self.take_array::<4>()?;
                Some(SocketAddr::V4(SocketAddrV4::new(
                    Ipv4Addr::from(octets),
                    port,
                )))
            }
            3 => {
                let octets = self.take_array::<4>()?;
                Some(SocketAddr::V6(SocketAddrV6::new(
                    Ipv4Addr::from(octets).to_ipv6_mapped(),
                    port,
                    0,
                    0,
                )))
            }
            4 => {
                let octets = self.take_array::<16>()?;
                Some(SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::from(octets),
                    port,
                    0,
                    0,
                )))
            }
            _ => Some(if port & 1 == 0 {
                RELAY_PEER
            } else {
                in_family(RELAY_PEER, true)
            }),
        }
    }

    fn take_dcid(&mut self) -> Option<[u8; QUIC_CID_LEN]> {
        self.take_array::<QUIC_CID_LEN>()
    }

    fn remaining(&self) -> &'a [u8] {
        self.bytes
    }
}

fn check_short_header_dcid(slice: &[u8]) {
    let got = short_header_dcid(slice);
    let expected =
        if slice.len() >= MIN_SHORT_PKT_LEN && slice.first().is_some_and(|b| b & 0x80 == 0) {
            slice
                .get(1..1 + QUIC_CID_LEN)
                .and_then(|s| <[u8; QUIC_CID_LEN]>::try_from(s).ok())
        } else {
            None
        };
    assert_eq!(got, expected);

    if let Some((&first, rest)) = slice.split_first() {
        let mut flipped = Vec::with_capacity(slice.len().min(64));
        flipped.push(first | 0x80);
        flipped.extend_from_slice(rest.get(..rest.len().min(63)).unwrap_or_default());
        assert_eq!(
            short_header_dcid(&flipped),
            None,
            "long header must always be rejected"
        );

        // RFC 9287: short header with fixed bit cleared (0x00) or set (0x40).
        for mask in [0x00u8, 0x40u8] {
            flipped[0] = (first & 0x3F) | mask;
            if flipped.len() >= MIN_SHORT_PKT_LEN {
                assert_eq!(
                    short_header_dcid(&flipped).as_ref().map(|d| d.as_slice()),
                    flipped.get(1..1 + QUIC_CID_LEN)
                );
            } else {
                assert_eq!(short_header_dcid(&flipped), None);
            }
        }
    }
}

fn check_main_dcids(raw_ids: &[[u8; QUIC_CID_LEN]]) {
    let retained = build_main_dcids(raw_ids);
    assert!(retained.len() <= MAX_RELAY_TX_DCIDS);

    let mut expected = Vec::new();
    for &id in raw_ids {
        if !expected.contains(&id) && expected.len() < MAX_RELAY_TX_DCIDS {
            expected.push(id);
        }
    }
    assert_eq!(retained, expected);
}

fn check_probe_parser(data: &[u8]) {
    let raw_tag: [u8; 4] = data
        .get(..4)
        .and_then(|s| s.try_into().ok())
        .unwrap_or(MIGRATE_REQ);
    let raw_binding: [u8; MIGRATE_BINDING_LEN] = data
        .get(4..4 + MIGRATE_BINDING_LEN)
        .and_then(|s| s.try_into().ok())
        .unwrap_or([0x5Au8; MIGRATE_BINDING_LEN]);

    // 1. Raw untrusted header + body parsing against MIGRATE_REQ, MIGRATE_ACK,
    //    and attacker-derived tag/binding.
    if let Some(hdr_slice) = data.get(..MIGRATE_HEADER_LEN)
        && let Ok(hdr) = <[u8; MIGRATE_HEADER_LEN]>::try_from(hdr_slice)
    {
        let body = data.get(MIGRATE_HEADER_LEN..).unwrap_or_default();
        for &(tag, binding) in &[
            (MIGRATE_REQ, &[0xA5u8; MIGRATE_BINDING_LEN]),
            (MIGRATE_ACK, &[0x5Au8; MIGRATE_BINDING_LEN]),
            (raw_tag, &raw_binding),
        ] {
            if let Some(count) = verify_migrate_dcids_header(&hdr, tag, binding) {
                assert!((1..=MAX_RELAY_TX_DCIDS).contains(&count));
                assert_eq!(hdr.get(..4), Some(&tag[..]));
                assert_eq!(hdr.get(4..4 + MIGRATE_BINDING_LEN), Some(&binding[..]));
                if let Ok(dcids) = decode_migrate_dcids_body(body, count) {
                    assert!(!dcids.is_empty());
                    assert_eq!(dcids.len(), count);
                    assert_eq!(body.len(), count * QUIC_CID_LEN);
                }
            }
        }
    }

    // 2. Arbitrary body + arbitrary expected_count (including 0, > MAX, misaligned).
    let raw_count = usize::from(data.first().copied().unwrap_or(0));
    let body_tail = data.get(1..).unwrap_or_default();
    if let Ok(dcids) = decode_migrate_dcids_body(body_tail, raw_count) {
        assert!((1..=MAX_RELAY_TX_DCIDS).contains(&raw_count));
        assert_eq!(body_tail.len(), raw_count * QUIC_CID_LEN);
        assert_eq!(dcids.len(), raw_count);
    }

    // 3. Structured valid-header probe exercising count bounds, bit-flip
    //    rejection, and lossless encode -> decode round-trip.
    let Some((&selector, tail)) = data.split_first() else {
        return;
    };
    let tag = if selector & 1 == 0 {
        MIGRATE_REQ
    } else {
        MIGRATE_ACK
    };
    let binding = [selector.wrapping_mul(31).wrapping_add(7); MIGRATE_BINDING_LEN];
    let count_byte = tail.first().copied().unwrap_or(0);
    let body = tail.get(1..).unwrap_or_default();

    let mut hdr = [0u8; MIGRATE_HEADER_LEN];
    hdr[..4].copy_from_slice(&tag);
    hdr[4..4 + MIGRATE_BINDING_LEN].copy_from_slice(&binding);
    hdr[4 + MIGRATE_BINDING_LEN] = count_byte;

    let decoded_count = verify_migrate_dcids_header(&hdr, tag, &binding);
    if (1..=MAX_RELAY_TX_DCIDS).contains(&usize::from(count_byte)) {
        assert_eq!(decoded_count, Some(usize::from(count_byte)));

        // Every single bit flip in the tag or 32-byte exporter binding must fail.
        let flip_byte = usize::from(selector) % (4 + MIGRATE_BINDING_LEN);
        let flip_bit = 1u8 << (usize::from(count_byte) % 8);
        let mut tampered = hdr;
        tampered[flip_byte] ^= flip_bit;
        assert_eq!(verify_migrate_dcids_header(&tampered, tag, &binding), None);

        // Take exact body slice if enough bytes exist, or pass raw tail.
        let need = usize::from(count_byte) * QUIC_CID_LEN;
        let candidate_body = body.get(..need).unwrap_or(body);
        if let Ok(dcids) = decode_migrate_dcids_body(candidate_body, usize::from(count_byte)) {
            let encoded = encode_migrate_dcids(tag, &binding, &dcids)
                .expect("validated decoded DCIDs must encode");
            assert_eq!(
                encoded.len(),
                MIGRATE_HEADER_LEN + dcids.len() * QUIC_CID_LEN
            );
            let enc_hdr: [u8; MIGRATE_HEADER_LEN] = encoded[..MIGRATE_HEADER_LEN]
                .try_into()
                .expect("encoded header length matches MIGRATE_HEADER_LEN");
            let re_count = verify_migrate_dcids_header(&enc_hdr, tag, &binding)
                .expect("re-encoded header must decode");
            assert_eq!(re_count, dcids.len());
            let re_dcids = decode_migrate_dcids_body(&encoded[MIGRATE_HEADER_LEN..], re_count)
                .expect("re-encoded body must decode");
            assert_eq!(re_dcids, dcids);
        }
    } else {
        assert_eq!(decoded_count, None);
    }
}

fn synth_gro_payload(
    cur: &mut Cursor<'_>,
    dcids: &[[u8; QUIC_CID_LEN]],
    buf_cap: usize,
) -> (Vec<u8>, usize, usize) {
    let mode = cur.take_u8().unwrap_or(0);
    let mut buf = vec![0u8; buf_cap];

    if mode & 0x80 == 0 || dcids.is_empty() || buf_cap < MIN_SHORT_PKT_LEN {
        // Pure raw fuzzer bytes with arbitrary len & stride (including 0, 1, > len).
        let raw = cur.take_slice(buf_cap);
        buf[..raw.len()].copy_from_slice(raw);
        let meta_len = match cur.take_u8().unwrap_or(0) % 4 {
            0 => raw.len(),
            1 => raw
                .len()
                .saturating_add(usize::from(cur.take_u8().unwrap_or(0) % 17)),
            2 => 0,
            _ => usize::from(cur.take_u8().unwrap_or(0)),
        };
        let stride = match cur.take_u8().unwrap_or(0) % 6 {
            0 => 0,
            1 => 1,
            2 => meta_len,
            3 => meta_len.saturating_add(7),
            4 => MIN_SHORT_PKT_LEN,
            _ => usize::from(cur.take_u8().unwrap_or(0)),
        };
        return (buf, meta_len, stride);
    }

    // Structured mixed UDP GRO batch combining matching main_conn short-header
    // segments, non-matching probe short-header segments, long-header packets,
    // and optional partial tail segments.
    let stride = MIN_SHORT_PKT_LEN + usize::from(mode & 0x1F);
    let seg_count = 1 + usize::from((mode >> 5) & 0x03);
    let mut written = 0usize;
    let probe_dcid = [0xEEu8; QUIC_CID_LEN];

    for idx in 0..seg_count {
        if written >= buf_cap {
            break;
        }
        let seg_flags = cur.take_u8().unwrap_or(idx as u8);
        let remaining = buf_cap.saturating_sub(written);
        let seg_len = if idx + 1 == seg_count && seg_flags & 0x08 != 0 {
            // Partial tail (either < MIN_SHORT_PKT_LEN or >= MIN_SHORT_PKT_LEN).
            remaining.min(1 + usize::from(seg_flags & 0x3F)).min(stride)
        } else {
            remaining.min(stride)
        };
        if seg_len == 0 {
            break;
        }
        let dst = &mut buf[written..written + seg_len];
        for b in dst.iter_mut() {
            *b = seg_flags;
        }
        match seg_flags & 0x03 {
            0 => {
                // Valid matching main_conn short header (with RFC 9287 greased bit).
                dst[0] = if seg_flags & 0x04 != 0 { 0x43 } else { 0x03 };
                if let Some(id_dst) = dst.get_mut(1..1 + QUIC_CID_LEN) {
                    let chosen = &dcids[usize::from(seg_flags >> 4) % dcids.len()];
                    id_dst.copy_from_slice(chosen);
                }
            }
            1 => {
                // Short header with non-matching probe DCID.
                dst[0] = 0x43;
                if let Some(id_dst) = dst.get_mut(1..1 + QUIC_CID_LEN) {
                    id_dst.copy_from_slice(&probe_dcid);
                }
            }
            2 => {
                // QUIC long header (form bit 0x80 set).
                dst[0] = 0xC0 | (seg_flags & 0x3F);
            }
            _ => {
                // Arbitrary fuzzer-supplied bytes for this segment.
                let raw = cur.take_slice(seg_len);
                dst[..raw.len()].copy_from_slice(raw);
            }
        }
        written = written.saturating_add(seg_len);
    }

    (buf, written, stride)
}

fuzz_target!(|data: &[u8]| {
    // 1. Standalone `short_header_dcid` fuzzing.
    check_short_header_dcid(data);
    if let Some((&split, rest)) = data.split_first() {
        let cut = usize::from(split) % (rest.len().saturating_add(1));
        check_short_header_dcid(&rest[..cut]);
        check_short_header_dcid(&rest[cut..]);
    }

    // 2. `#32` Part 2/3 direct-probe wire parser fuzzing.
    check_probe_parser(data);

    // 3. `Fallback::on_inner_recv` + `MainDcids` fuzzing.
    let mut cur = Cursor::new(data);
    let Some(hdr_flags) = cur.take_u8() else {
        return;
    };
    let ipv6 = hdr_flags & 0x01 != 0;
    let state_kind = (hdr_flags >> 1) & 0x07;
    let dcid_count = usize::from(cur.take_u8().unwrap_or(0) % 21);

    let Some(peer) = cur.take_sock_addr() else {
        return;
    };
    let alt_peer = cur
        .take_sock_addr()
        .unwrap_or(SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::new(198, 51, 100, 99),
            5555,
        )));

    let mut raw_dcids = Vec::with_capacity(dcid_count);
    for _ in 0..dcid_count {
        let Some(id) = cur.take_dcid() else {
            break;
        };
        raw_dcids.push(id);
    }
    check_main_dcids(&raw_dcids);

    let state = match state_kind {
        0 => FuzzPathState::Initial,
        1 => FuzzPathState::RelayOnly,
        2 => FuzzPathState::Direct(peer),
        3 => FuzzPathState::DirectOnRelay(peer),
        4 => FuzzPathState::Relay,
        5 => FuzzPathState::RelayAcceptingDirect {
            peer,
            dcids: raw_dcids.clone(),
        },
        6 => FuzzPathState::UpgradedDirect {
            peer,
            dcids: raw_dcids.clone(),
        },
        _ => FuzzPathState::UpgradedOnRelay {
            peer,
            dcids: raw_dcids.clone(),
        },
    };

    let buf_count = usize::from(cur.take_u8().unwrap_or(1) % 7);
    let meta_count = usize::from(cur.take_u8().unwrap_or(1) % 7);
    let cap = buf_count.min(meta_count);
    let count = usize::from(cur.take_u8().unwrap_or(0) % 9);

    let mut storage = Vec::with_capacity(buf_count);
    let mut meta = Vec::with_capacity(meta_count);

    for i in 0..buf_count {
        let slot_cap = usize::from(cur.take_u8().unwrap_or(64));
        let (buf, meta_len, stride) = synth_gro_payload(&mut cur, &raw_dcids, slot_cap);
        storage.push(buf);
        if i < meta_count {
            let addr_sel = cur.take_u8().unwrap_or(0) % 5;
            let addr = match addr_sel {
                0 => peer,
                1 => in_family(canonical(peer), !peer.is_ipv6()),
                2 => alt_peer,
                3 => in_family(RELAY_PEER, ipv6),
                _ => canonical(peer),
            };
            let ecn = match cur.take_u8().unwrap_or(0) % 4 {
                0 => None,
                1 => Some(EcnCodepoint::Ect0),
                2 => Some(EcnCodepoint::Ect1),
                _ => Some(EcnCodepoint::Ce),
            };
            let dst_ip = if cur.take_u8().unwrap_or(0) & 1 == 0 {
                None
            } else if ipv6 {
                Some(IpAddr::V6(Ipv6Addr::LOCALHOST))
            } else {
                Some(IpAddr::V4(Ipv4Addr::LOCALHOST))
            };
            meta.push(RecvMeta {
                addr,
                len: meta_len,
                stride,
                ecn,
                dst_ip,
            });
        }
    }
    while meta.len() < meta_count {
        meta.push(RecvMeta::default());
    }

    let orig_meta = meta.clone();
    let eff_count = count.min(cap);

    let mut slices: Vec<IoSliceMut<'_>> = storage
        .iter_mut()
        .map(|b| IoSliceMut::new(b.as_mut_slice()))
        .collect();

    let (out, heard, accepted) = run_on_inner_recv(state, &mut slices, &mut meta, count, ipv6);
    drop(slices);

    // Universal safety bound.
    assert!(out <= cap);

    match state_kind {
        // T6 privacy invariant: RelayOnly drops every UDP datagram silently.
        1 => {
            assert_eq!(out, 0, "RelayOnly must always return 0 (T6)");
            assert!(!heard, "RelayOnly must never record heard");
        }
        // Non-upgraded states never rewrite any address or split batches.
        0 | 2 | 3 | 4 => {
            assert_eq!(out, eff_count);
            for i in 0..eff_count {
                assert_eq!(meta[i].addr, orig_meta[i].addr);
                assert_eq!(meta[i].len, orig_meta[i].len);
                assert_eq!(meta[i].stride, orig_meta[i].stride);
                assert_eq!(meta[i].dst_ip, orig_meta[i].dst_ip);
            }
            if state_kind == 0 || state_kind == 4 {
                assert!(!heard);
            }
        }
        // RelayAcceptingDirect (5), UpgradedDirect (6), UpgradedOnRelay (7).
        _ => {
            assert!(out >= eff_count);
            let peer_canon = canonical(peer);
            let relay_addr = in_family(RELAY_PEER, ipv6);

            // Empty DCID set can never classify any segment as main.
            if accepted.is_empty() {
                assert_eq!(out, eff_count);
                assert!(!heard);
            }

            // Original slots from non-peer addresses must NEVER be rewritten.
            let mut rewrote_to_relay = false;
            for i in 0..eff_count {
                if canonical(orig_meta[i].addr) != peer_canon {
                    assert_eq!(meta[i].addr, orig_meta[i].addr);
                    assert_eq!(meta[i].len, orig_meta[i].len);
                    assert_eq!(meta[i].stride, orig_meta[i].stride);
                    assert_eq!(meta[i].dst_ip, orig_meta[i].dst_ip);
                    continue;
                }

                // If slot `i` was rewritten to RELAY_PEER (and peer itself was
                // not already RELAY_PEER), every segment in it must carry an
                // authenticated main_conn DCID.
                if !is_relay(peer) && is_relay(meta[i].addr) {
                    rewrote_to_relay = true;
                    assert_eq!(meta[i].addr, relay_addr);
                    assert_eq!(meta[i].dst_ip, None);
                    let eff_len = meta[i].len.min(storage[i].len());
                    assert!(eff_len > 0);
                    let stride = meta[i].stride.max(1);
                    for seg in storage[i][..eff_len].chunks(stride) {
                        let dcid = short_header_dcid(seg)
                            .expect("rewritten RELAY_PEER segment must be a short header");
                        assert!(
                            accepted.contains(&dcid),
                            "unauthorized DCID rewritten to RELAY_PEER"
                        );
                    }
                }
            }
            if rewrote_to_relay {
                assert!(heard, "rewriting main_conn slot to RELAY_PEER must record heard");
            }

            // Newly split overflow slots hold ONLY non-main ("other") segments.
            for j in eff_count..out {
                assert!(meta[j].len <= storage[j].len());
                assert!(meta[j].len > 0);
                if !is_relay(peer) {
                    assert!(
                        !is_relay(meta[j].addr),
                        "split other slot must not carry RELAY_PEER"
                    );
                }
                let stride = meta[j].stride.max(1);
                for seg in storage[j][..meta[j].len].chunks(stride) {
                    assert!(
                        !short_header_dcid(seg).is_some_and(|d| accepted.contains(&d)),
                        "main_conn segment leaked into split other slot"
                    );
                }
            }
        }
    }

    // Also ensure leftover bytes never cause issues when re-fed to short_header_dcid.
    check_short_header_dcid(cur.remaining());
});
