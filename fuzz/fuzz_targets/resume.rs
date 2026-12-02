#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Resume records are read back from the receiver's state folder on disk
//! (decision 0020). The decoder must accept or reject any byte slice without
//! panicking, and any accepted record must re-encode to bytes that decode to
//! the exact same value.

use libfuzzer_sys::fuzz_target;
use totaldrop_proto::wire::ResumeRecord;

fuzz_target!(|data: &[u8]| {
    if let Ok(record) = ResumeRecord::decode(data) {
        assert_eq!(ResumeRecord::decode(&record.encode()).ok(), Some(record));
    }
});
