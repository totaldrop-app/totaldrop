#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Fuzz target for saved-contact CBOR wire parsers and petname guards (#38).

use libfuzzer_sys::fuzz_target;
use totaldrop_core::contact::ContactStore;
use totaldrop_proto::contact::{
    ContactId, ContactRecord, EncryptedMeetEnvelope, MeetEnvelope, check_petname_confusable,
    unpad_meet_plaintext, validate_petname,
};

fuzz_target!(|data: &[u8]| {
    let _ = unpad_meet_plaintext(data);
    assert_eq!(ContactStore::fuzz_deserialize_store_plaintext(data), Ok(()));
    if let Ok(meet) = MeetEnvelope::from_cbor(data) {
        assert_eq!(MeetEnvelope::from_cbor(&meet.to_cbor()), Ok(meet));
    }
    if let Ok(enc) = EncryptedMeetEnvelope::from_cbor(data) {
        assert_eq!(EncryptedMeetEnvelope::from_cbor(&enc.to_cbor()), Ok(enc));
    }
    if let Ok(rec) = ContactRecord::from_cbor(data) {
        assert!(validate_petname(&rec.petname).is_ok());
        assert_eq!(ContactRecord::from_cbor(&rec.to_cbor()), Ok(rec));
    }
    if let Ok(text) = core::str::from_utf8(data) {
        if let Ok(norm) = validate_petname(text) {
            assert_eq!(validate_petname(&norm), Ok(norm));
        }
        let mut parts = text.split('\u{1f}');
        if let Some(candidate) = parts.next() {
            let existing: Vec<String> = parts.take(16).map(str::to_owned).collect();
            let _ = check_petname_confusable(candidate, &existing);
        }
        if let Some(id) = ContactId::from_hex(text) {
            assert_eq!(ContactId::from_hex(&id.to_hex()), Some(id));
        }
    }
});
