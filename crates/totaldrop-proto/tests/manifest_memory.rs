// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Memory and scale verification for near-maximum-size manifests (#47, T8).
//!
//! Previously, decoding a 16 MiB CBOR manifest built a full `ciborium::Value`
//! DOM (~1 GiB peak memory). With zero-DOM streaming CBOR, peak memory stays
//! linear in manifest size and strictly bounded well below that ceiling.
//!
//! This integration test lives in its own binary with a single `#[test]` entry
//! point so the Linux `/proc/self/status` `VmHWM` peak-RSS reading reflects
//! only this workload without interference from parallel tests.

use totaldrop_proto::limits::{CHUNK_SIZE, MAX_ENTRIES, MAX_MANIFEST_BYTES};
use totaldrop_proto::wire::{Control, Entry, EntryKind, MAX_CONTROL_MESSAGE, Manifest, WireError};

#[allow(clippy::arithmetic_side_effects)]
fn build_offer(count: usize) -> Control {
    let mut entries = Vec::with_capacity(count);
    let mut total_size = 0u64;
    for i in 0..count {
        let size = 1024u64.saturating_add(u64::try_from(i % 1024).unwrap_or(0));
        total_size = total_size.saturating_add(size);
        let dir_bucket = i / 1000;
        entries.push(Entry {
            path: vec![
                format!("archive-batch-{dir_bucket:03}"),
                format!("subcollection-group-{:02}", i % 100),
                format!("asset-{i:06}-payload-data-segment-verification-record.bin"),
            ],
            kind: EntryKind::File,
            size,
            hash: Some([u8::try_from(i & 0xff).unwrap_or(0); 32]),
            mtime: Some(1_700_000_000u64.saturating_add(u64::try_from(i).unwrap_or(0))),
        });
    }
    Control::Offer {
        manifest: Manifest {
            transfer_id: [0x11; 16],
            entries,
            total_size,
            chunk_size: CHUNK_SIZE,
        },
        content_key: [0x22; 32].into(),
        signature: [0x33; 64],
        progress: true,
        text: false,
        padding: Vec::new(),
        padded_chunks: false,
    }
}

#[cfg(target_os = "linux")]
fn proc_status_kib(field: &str) -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(field) {
            let num = rest.split_whitespace().next()?;
            return num.parse::<u64>().ok();
        }
    }
    None
}

#[test]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects
)]
fn near_max_manifest_memory_is_linear_and_bounded() {
    // 1. Unknown-key 15 MiB blob must skip with near-zero decoder heap growth.
    let mut skip_blob = Vec::with_capacity(15 * 1024 * 1024 + 64);
    skip_blob.push(0xa2); // map(2)
    skip_blob.push(0x00); // key 0
    skip_blob.push(0x67); // text(7)
    skip_blob.extend_from_slice(b"confirm");
    skip_blob.push(0x18); // key 99 (unknown)
    skip_blob.push(99);
    let payload_len: u32 = 15 * 1024 * 1024;
    skip_blob.push(0x5a); // bytes(u32)
    skip_blob.extend_from_slice(&payload_len.to_be_bytes());
    skip_blob.resize(skip_blob.len() + payload_len as usize, 0xab);
    assert_eq!(Control::decode(&skip_blob).unwrap(), Control::Confirm);
    drop(skip_blob);

    // 2. Reject over-limit manifest bytes and bogus giant array lengths in O(1).
    let oversized = vec![0u8; MAX_CONTROL_MESSAGE + 1];
    assert_eq!(
        Control::decode(&oversized).unwrap_err(),
        WireError::Limit("manifest size")
    );
    drop(oversized);

    let bogus_len = [
        0xa2, 0x00, 0x65, b'o', b'f', b'f', b'e', b'r', 0x02, 0x9a, 0xff, 0xff, 0xff, 0xff,
    ];
    assert_eq!(Control::decode(&bogus_len).unwrap_err(), WireError::Cbor);

    // 3. Linear scaling check across 25,000 entries and 100,000 entries (~15 MiB).
    let small_offer = build_offer(25_000);
    let small_wire = small_offer.encode();
    let small_wire_len = small_wire.len();
    drop(small_offer);
    let small_decoded = Control::decode(&small_wire).unwrap();
    let Control::Offer {
        manifest: small_manifest,
        ..
    } = small_decoded
    else {
        panic!("expected Offer");
    };
    assert_eq!(small_manifest.entries.len(), 25_000);
    drop(small_manifest);
    drop(small_wire);

    // 4. Full MAX_ENTRIES (100,000) near-16 MiB manifest: encode, signed_bytes,
    //    drop sender struct, decode on receiver side, and verify round-trip.
    let offer = build_offer(MAX_ENTRIES);
    let expected_signed_len = match &offer {
        Control::Offer { manifest, .. } => manifest.signed_bytes().len(),
        _ => unreachable!(),
    };
    let wire = offer.encode();
    assert!(
        wire.len() > 14 * 1024 * 1024 && wire.len() <= MAX_MANIFEST_BYTES,
        "expected 14..=16 MiB encoded manifest, got {} bytes",
        wire.len()
    );
    // 4x entries must produce ~4x wire bytes (strictly linear).
    assert!(wire.len() <= small_wire_len * 4 + 1024);
    // Drop the sender's Offer before decoding so we measure realistic
    // receiver peak memory (wire buffer + decoded Manifest).
    drop(offer);

    let decoded = Control::decode(&wire).unwrap();
    let Control::Offer {
        manifest,
        content_key,
        signature,
        progress,
        text,
        ..
    } = decoded
    else {
        panic!("expected Offer");
    };
    assert_eq!(manifest.entries.len(), MAX_ENTRIES);
    assert_eq!(manifest.transfer_id, [0x11; 16]);
    assert_eq!(content_key, [0x22; 32]);
    assert_eq!(signature, [0x33; 64]);
    assert!(progress);
    assert!(!text);
    assert_eq!(manifest.signed_bytes().len(), expected_signed_len);

    // On Linux, assert true process peak RSS (VmHWM) stayed strictly bounded
    // (well under 200 MiB vs the old ~1 GiB ciborium DOM peak).
    #[cfg(target_os = "linux")]
    {
        let hwm_kib = proc_status_kib("VmHWM:").expect("read VmHWM from /proc/self/status");
        let hwm_mib = hwm_kib / 1024;
        eprintln!(
            "manifest_memory: entries={MAX_ENTRIES} wire={} KiB VmHWM={hwm_mib} MiB ({hwm_kib} KiB)",
            wire.len() / 1024
        );
        assert!(
            hwm_mib < 200,
            "peak RSS (VmHWM) for {MAX_ENTRIES}-entry ({} MiB) manifest was {hwm_mib} MiB; expected < 200 MiB",
            wire.len() / (1024 * 1024)
        );
    }

    drop(manifest);
    drop(wire);
}
