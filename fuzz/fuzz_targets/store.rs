#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Fuzz target for store server CBOR codecs and HTTP route parser
//! (`totaldrop_proto::store`). Every accepted message must survive an
//! encode -> decode round trip without changing value.

use libfuzzer_sys::fuzz_target;
use totaldrop_proto::limits;
use totaldrop_proto::store::{
    AbuseReport, LinkManifest, PowChallenge, PowSolution, StoreAllocRequest, StoreAllocResponse,
    StoreErrorBody, StoreRoute, chunk_path, container_path, finalize_path, manifest_path,
    parse_route, report_path, sanitize_abuse_note,
};
use totaldrop_proto::wire::WireError;

fuzz_target!(|data: &[u8]| {
    if let Ok(m) = LinkManifest::decode(data) {
        let encoded = m.encode();
        if encoded.len() > limits::MAX_MANIFEST_BYTES {
            assert_eq!(
                LinkManifest::decode(&encoded),
                Err(WireError::Limit("manifest size"))
            );
        } else {
            assert_eq!(LinkManifest::decode(&encoded), Ok(m));
        }
    }
    if let Ok(c) = PowChallenge::decode(data) {
        assert_eq!(PowChallenge::decode(&c.encode()), Ok(c));
    }
    if let Ok(s) = PowSolution::decode(data) {
        assert_eq!(PowSolution::decode(&s.encode()), Ok(s));
    }
    if let Ok(r) = StoreAllocRequest::decode(data) {
        assert_eq!(StoreAllocRequest::decode(&r.encode()), Ok(r));
    }
    if let Ok(r) = StoreAllocResponse::decode(data) {
        let rt = StoreAllocResponse::decode(&r.encode()).unwrap();
        assert_eq!(rt.container_id, r.container_id);
        assert_eq!(rt.upload_token, r.upload_token);
        assert_eq!(rt.expires_at, r.expires_at);
    }
    if let Ok(rep) = AbuseReport::decode(data) {
        assert_eq!(AbuseReport::decode(&rep.encode()), Ok(rep));
    }
    if let Ok(err) = StoreErrorBody::decode(data) {
        assert_eq!(StoreErrorBody::decode(&err.encode()), Ok(err));
    }
    if let Ok(s) = std::str::from_utf8(data) {
        let _ = sanitize_abuse_note(s);
        if let Some(route) = parse_route(s) {
            match route {
                StoreRoute::Health | StoreRoute::Challenge | StoreRoute::Alloc => {}
                StoreRoute::Container(id) => assert_eq!(container_path(id), s),
                StoreRoute::Manifest(id) => assert_eq!(manifest_path(id), s),
                StoreRoute::Finalize(id) => assert_eq!(finalize_path(id), s),
                StoreRoute::Report(id) => assert_eq!(report_path(id), s),
                StoreRoute::Chunk {
                    container_id,
                    entry,
                    index,
                } => assert_eq!(chunk_path(container_id, entry, index), s),
            }
        }
    }
});
