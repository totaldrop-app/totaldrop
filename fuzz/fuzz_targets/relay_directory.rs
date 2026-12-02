#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! The signed community relay directory decoder and URL validator must accept
//! or reject any input without panicking, and every accepted directory must
//! pass `validate()`, re-encode canonically, and decode back to the same value.

use libfuzzer_sys::fuzz_target;
use totaldrop_proto::relay_directory::{RelayDirectory, validate_relay_url};

fuzz_target!(|data: &[u8]| {
    if let Ok(dir) = RelayDirectory::decode(data) {
        assert_eq!(dir.validate(), Ok(()));
        let encoded = dir.encode();
        let signed = dir.signed_bytes();
        let round_trip = RelayDirectory::decode(&encoded);
        assert_eq!(round_trip.as_ref().ok(), Some(&dir));
        if let Ok(decoded) = round_trip {
            assert_eq!(decoded.encode(), encoded);
            assert_eq!(decoded.signed_bytes(), signed);
        }
    }
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = validate_relay_url(s);
    }
});
