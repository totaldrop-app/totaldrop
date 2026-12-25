#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Arbitrary byte sequences must never panic the `TDM0`/`TDA0` direct-path
//! migration wire codec, and valid frames must round-trip identically (#32).

use libfuzzer_sys::fuzz_target;
use totaldrop_proto::quic::{
    MAX_MIGRATE_DCIDS, MIGRATE_ACK, MIGRATE_BINDING_LEN, MIGRATE_HEADER_LEN, MIGRATE_REQ,
    QUIC_CID_LEN, decode_migrate_dcids_body, decode_migrate_dcids_header, encode_migrate_dcids,
};

fuzz_target!(|data: &[u8]| {
    // 1. Arbitrary slices fed directly to header and body decoders.
    for tag in [MIGRATE_REQ, MIGRATE_ACK] {
        if let Ok(hdr) = decode_migrate_dcids_header(data, tag) {
            assert!((1..=MAX_MIGRATE_DCIDS).contains(&hdr.count));
        }
    }
    if let Some((&first, rest)) = data.split_first() {
        let count = usize::from(first);
        if let Ok(dcids) = decode_migrate_dcids_body(rest, count) {
            assert_eq!(dcids.len(), count);
            assert!((1..=MAX_MIGRATE_DCIDS).contains(&count));
        }
    }

    // 2. Full-frame split decode + canonical encode round-trip check.
    if let Some((hdr_bytes, body_bytes)) = data.split_at_checked(MIGRATE_HEADER_LEN) {
        for tag in [MIGRATE_REQ, MIGRATE_ACK] {
            if let Ok(hdr) = decode_migrate_dcids_header(hdr_bytes, tag)
                && let Ok(dcids) = decode_migrate_dcids_body(body_bytes, hdr.count)
            {
                let reencoded = encode_migrate_dcids(tag, &hdr.binding, &dcids)
                    .expect("decoded frame must re-encode cleanly");
                assert_eq!(reencoded, data);
            }
        }
    }

    // 3. Structured encode -> decode round-trip for arbitrary tag, binding, and DCID list.
    if let Some((tag_and_binding, tail)) = data.split_at_checked(4 + MIGRATE_BINDING_LEN)
        && let Some((tag_bytes, binding_bytes)) = tag_and_binding.split_at_checked(4)
        && let Ok(tag) = <[u8; 4]>::try_from(tag_bytes)
        && let Ok(binding) = <[u8; MIGRATE_BINDING_LEN]>::try_from(binding_bytes)
    {
        let (chunks, _) = tail.as_chunks::<QUIC_CID_LEN>();
        let encoded = encode_migrate_dcids(tag, &binding, chunks);
        if chunks.is_empty() || chunks.len() > MAX_MIGRATE_DCIDS {
            assert!(encoded.is_err());
        } else {
            let wire = encoded.expect("valid DCID slice must encode");
            let (hdr_bytes, body_bytes) = wire
                .split_at_checked(MIGRATE_HEADER_LEN)
                .expect("encoded wire shorter than header");
            let hdr =
                decode_migrate_dcids_header(hdr_bytes, tag).expect("encoded header must decode");
            assert_eq!(hdr.binding, binding);
            assert_eq!(hdr.count, chunks.len());
            let body =
                decode_migrate_dcids_body(body_bytes, hdr.count).expect("encoded body must decode");
            assert_eq!(body, chunks);
        }
    }
});
