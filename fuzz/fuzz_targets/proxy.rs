#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! SOCKS5h proxy URL parsing, Tor v3 `.onion` validation, and RFC 1928/1929
//! reply parsers must accept or refuse any input without panicking and enforce
//! their structural invariants on every accepted value.

use libfuzzer_sys::fuzz_target;
use totaldrop_proto::proxy;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        if let Ok(parsed) = proxy::parse_proxy_url(s) {
            assert!(!parsed.host.is_empty());
            assert!(!proxy::is_onion_host(&parsed.host));
            assert_ne!(parsed.port, 0);
            if let Some((u, p)) = &parsed.auth {
                assert!((1..=proxy::MAX_SOCKS_FIELD_BYTES).contains(&u.len()));
                assert!((1..=proxy::MAX_SOCKS_FIELD_BYTES).contains(&p.len()));
            }
        }
        let is_onion = proxy::is_onion_host(s);
        if proxy::validate_onion_v3(s).is_ok() {
            assert!(is_onion);
            assert_eq!(s.len(), 62);
            assert!(s.ends_with(".onion"));
        }
        let port = u16::from_be_bytes([
            data.first().copied().unwrap_or(0),
            data.get(1).copied().unwrap_or(0),
        ]);
        if let Ok(req) = proxy::encode_connect_request(s, port) {
            assert_eq!(req.first(), Some(&proxy::SOCKS_VERSION));
            assert_eq!(req.get(1), Some(&0x01));
            assert_ne!(port, 0);
        }
    }

    let _ = proxy::parse_greeting_reply(data, false);
    let _ = proxy::parse_greeting_reply(data, true);
    let _ = proxy::parse_userpass_reply(data);
    if let Ok(consumed) = proxy::parse_connect_reply(data) {
        assert!(consumed <= data.len());
        match data.get(3) {
            Some(0x01) => assert_eq!(consumed, 10),
            Some(0x04) => assert_eq!(consumed, 22),
            Some(0x03) => assert!(consumed >= 7),
            _ => unreachable!(),
        }
    }
});
