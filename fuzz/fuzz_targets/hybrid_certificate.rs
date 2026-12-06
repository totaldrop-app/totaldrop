#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Device certificate (v0 classical and v1 hybrid `Ed25519 + ML-DSA-65`) wire
//! decoder fuzz target.
//!
//! Every arbitrary byte slice must decode or fail cleanly without panicking;
//! any decoded certificate must uphold its version invariants, produce
//! deterministic `signed_bytes`, and round-trip through `encode` -> `decode`.

use libfuzzer_sys::fuzz_target;
use totaldrop_crypto::identity::{kem_encapsulate, verify_hybrid_signature, verify_signature};
use totaldrop_proto::wire::{
    CERT_VERSION_V0, CERT_VERSION_V1, Certificate, KEM_KEY_SIZE, MAX_MAILBOX_BODY,
    PQ_SIGNATURE_SIZE, PQ_SIGNING_KEY_SIZE,
};

fuzz_target!(|data: &[u8]| {
    if let Ok(cert) = Certificate::decode(data) {
        assert_eq!(cert.kem_key.len(), KEM_KEY_SIZE);
        let signed = cert.signed_bytes();
        match cert.version {
            CERT_VERSION_V0 => {
                assert!(cert.pq_signing_key.is_none());
                assert!(cert.pq_signature.is_none());
                let _ = verify_signature(&cert.signing_key, &signed, &cert.signature);
            }
            CERT_VERSION_V1 => {
                assert_eq!(
                    cert.pq_signing_key.as_ref().map(Vec::len),
                    Some(PQ_SIGNING_KEY_SIZE)
                );
                assert_eq!(
                    cert.pq_signature.as_ref().map(Vec::len),
                    Some(PQ_SIGNATURE_SIZE)
                );
                if let (Some(pq_pk), Some(pq_sig)) =
                    (cert.pq_signing_key.as_deref(), cert.pq_signature.as_deref())
                {
                    let _ = verify_hybrid_signature(
                        &cert.signing_key,
                        pq_pk,
                        &signed,
                        &cert.signature,
                        pq_sig,
                    );
                }
            }
            _ => unreachable!("decoder must reject unknown certificate versions"),
        }
        // ML-KEM-768 encapsulation key parser must never panic on arbitrary 1184-byte keys.
        let _ = kem_encapsulate(&cert.kem_key);
        let encoded = cert.encode();
        assert!(encoded.len().saturating_add(16) <= MAX_MAILBOX_BODY);
        let decoded = Certificate::decode(&encoded).expect("re-encoded certificate must decode");
        assert_eq!(decoded, cert);
        assert_eq!(decoded.encode(), encoded);
        assert_eq!(decoded.signed_bytes(), signed);
    }
});
