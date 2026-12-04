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
            assert_eq!(parsed.err(), Some(LinkError::TooLong));
        } else {
            let stripped = strip_invisible_format(s);
            let parsed_stripped = OfflineLink::parse(&stripped);
            match (&parsed, &parsed_stripped) {
                (Ok(a), Ok(b)) => {
                    assert_eq!(a.container_id(), b.container_id());
                    assert_eq!(a.key(), b.key());
                }
                (Err(a), Err(b)) => assert_eq!(a, b),
                _ => panic!("stripping invisible format changed OfflineLink::parse outcome"),
            }
            if stripped.trim().contains('?') {
                assert_eq!(parsed.err(), Some(LinkError::QueryNotAllowed));
            } else if let Ok(link) = parsed {
                assert!(OfflineLink::looks_like_link(s));
                let https = link.to_https_url();
                let scheme = link.to_scheme_url();
                let from_https = OfflineLink::parse(&https).expect("re-parse https link");
                assert_eq!(from_https.container_id(), link.container_id());
                assert_eq!(from_https.key(), link.key());
                let from_scheme = OfflineLink::parse(&scheme).expect("re-parse scheme link");
                assert_eq!(from_scheme.container_id(), link.container_id());
                assert_eq!(from_scheme.key(), link.key());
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
