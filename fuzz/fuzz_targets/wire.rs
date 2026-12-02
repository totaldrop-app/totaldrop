#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Every wire decoder must accept or reject any input without panicking, and
//! anything it accepts must re-encode to bytes that decode to the same value.

use libfuzzer_sys::fuzz_target;
use totaldrop_proto::wire::{
    Certificate, ClientMessage, Control, DataHeader, Hints, LengthDecoder, ServerMessage,
};

fuzz_target!(|data: &[u8]| {
    if let Ok(m) = ClientMessage::decode(data) {
        assert_eq!(ClientMessage::decode(&m.encode()).ok(), Some(m));
    }
    if let Ok(m) = ServerMessage::decode(data) {
        assert_eq!(ServerMessage::decode(&m.encode()).ok(), Some(m));
    }
    if let Ok(m) = Control::decode(data) {
        assert_eq!(Control::decode(&m.encode()).ok(), Some(m.clone()));
        if matches!(m, Control::Offer { .. }) {
            let mut padded = m;
            if padded.pad_offer().is_ok() {
                let enc = padded.encode();
                assert!(enc.len() <= totaldrop_proto::limits::MAX_MANIFEST_BYTES);
                assert_eq!(enc.len() % totaldrop_proto::wire::MANIFEST_PAD_BYTES, 0);
                assert_eq!(Control::decode(&enc).ok(), Some(padded));
            }
        }
    }
    if let Ok(m) = Certificate::decode(data) {
        assert_eq!(Certificate::decode(&m.encode()).ok(), Some(m));
    }
    if let Ok(m) = Hints::decode(data) {
        assert_eq!(Hints::decode(&m.encode()).ok(), Some(m));
    }
    if let Ok(m) = DataHeader::decode(data) {
        assert_eq!(DataHeader::decode(&m.encode()).ok(), Some(m));
    }
    let mut d = LengthDecoder::new(1 << 20);
    for b in data {
        match d.push(*b) {
            Ok(None) => continue,
            _ => break,
        }
    }
});
