#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Arbitrary UDP datagrams and GRO batch strides must never panic the QUIC
//! short-header destination CID parser, including short/truncated segments,
//! mixed long/short GRO batches, and short final segments (#32).

use libfuzzer_sys::fuzz_target;
use totaldrop_proto::quic::{DCID_END, MIN_SHORT_PKT_LEN, gro_segments, short_header_dcid};

fn check_segment(seg: &[u8]) {
    let parsed = short_header_dcid(seg);
    if seg.len() < MIN_SHORT_PKT_LEN || seg.first().is_none_or(|b| b & 0x80 != 0) {
        assert!(parsed.is_none());
    } else {
        assert_eq!(parsed.as_ref().map(<[u8; 8]>::as_slice), seg.get(1..DCID_END));
    }
}

fuzz_target!(|data: &[u8]| {
    check_segment(data);

    // Mixed GRO batch parse using leading 2 bytes as arbitrary stride (including 0,
    // sub-header strides, mid-packet splits, and strides larger than payload).
    if let Some((hdr, payload)) = data.split_at_checked(2)
        && let Ok(stride_bytes) = <[u8; 2]>::try_from(hdr)
    {
        let stride = usize::from(u16::from_le_bytes(stride_bytes));
        let mut total = 0usize;
        for seg in gro_segments(payload, stride) {
            total = total.saturating_add(seg.len());
            check_segment(seg);
        }
        assert_eq!(total, payload.len());
    }
});
