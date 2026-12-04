#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Fuzz target for offline link URL parsing and canonical unpadded base64url
//! codecs (`totaldrop_proto::store`).

use libfuzzer_sys::fuzz_target;
use totaldrop_proto::store::{
    ContainerId, LinkError, OfflineLink, decode_b64url, encode_b64url, parse_token_b64url,
};
use totaldrop_proto::{MAX_LINK_BYTES, strip_invisible_format};

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        let parsed = OfflineLink::parse(s);
        if s.len() > MAX_LINK_BYTES {
            assert_eq!(parsed, Err(LinkError::TooLong));
        } else {
            let stripped = strip_invisible_format(s);
            assert_eq!(parsed, OfflineLink::parse(&stripped));
            if stripped.trim().contains('?') {
                assert_eq!(parsed, Err(LinkError::QueryNotAllowed));
            }
            if let Ok(link) = parsed {
                assert!(OfflineLink::looks_like_link(s));
                let https = link.to_https_url();
                let scheme = link.to_scheme_url();
                assert_eq!(OfflineLink::parse(&https), Ok(link.clone()));
                assert_eq!(OfflineLink::parse(&scheme), Ok(link));
            }
        }

        if let Ok(raw) = decode_b64url(s) {
            assert_eq!(encode_b64url(&raw), s);
        }
        if let Ok(id) = ContainerId::parse_b64url(s) {
            assert_eq!(id.to_b64url(), s);
        }
        if let Ok(tok) = parse_token_b64url(s) {
            assert_eq!(encode_b64url(&tok), s);
        }
    }
});
