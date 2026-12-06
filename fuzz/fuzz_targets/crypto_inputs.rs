#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Untrusted cryptographic & URL parser fuzz target (#767): exercises
//! `Cpace::finish`, `DeviceKeys::decapsulate`, `kem_encapsulate`,
//! `verify_pq_signature`, `verify_hybrid_signature`, `verify_relay_directory`,
//! and `rendezvous::check_url` against arbitrary attacker-controlled bytes.

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use totaldrop_core::relay_directory::{TrustedDirectoryKey, verify_relay_directory};
use totaldrop_core::rendezvous::check_url;
use totaldrop_crypto::cpace::{Cpace, Role};
use totaldrop_crypto::identity::{
    DeviceKeys, PQ_SIGNATURE_SIZE, PQ_SIGNING_PUBLIC_SIZE, kem_encapsulate,
    verify_hybrid_signature, verify_pq_signature, verify_signature,
};

fn static_keys() -> &'static DeviceKeys {
    static KEYS: OnceLock<DeviceKeys> = OnceLock::new();
    KEYS.get_or_init(|| DeviceKeys::from_seeds([0x11; 32], [0x22; 32], [0x33; 64], [0x44; 32]))
}

fuzz_target!(|data: &[u8]| {
    let keys = static_keys();

    // 1. CPace peer message parsing & scalar_mult_vfy.
    if let Ok((cpace, _)) = Cpace::start(Role::Initiator, b"7-840-1499", &[0x55; 16]) {
        let _ = cpace.finish(data);
    }

    // 2. ML-KEM-768 encapsulation key & ciphertext parsers.
    let _ = kem_encapsulate(data);
    let _ = keys.decapsulate(data);

    // 3. Standalone & hybrid Ed25519 + ML-DSA-65 signature verifiers.
    let ed_pk = keys.signing_public();
    let _ = verify_signature(&ed_pk, b"fuzz", data);
    if data.len() >= PQ_SIGNING_PUBLIC_SIZE {
        let (pq_pk, rest) = data.split_at(PQ_SIGNING_PUBLIC_SIZE);
        let _ = verify_pq_signature(pq_pk, b"fuzz", rest);
        if rest.len() >= 64 + PQ_SIGNATURE_SIZE {
            let (ed_sig, tail) = rest.split_at(64);
            let (pq_sig, msg) = tail.split_at(PQ_SIGNATURE_SIZE);
            let _ = verify_hybrid_signature(&ed_pk, pq_pk, msg, ed_sig, pq_sig);
        }
    }

    // 4. Signed relay directory verifier & rendezvous/relay URL policy parser.
    let trusted = [TrustedDirectoryKey {
        key_id: [0xaa; 8],
        public_key: ed_pk,
    }];
    let _ = verify_relay_directory(data, &trusted, 1_800_000_000, 1);

    if let Ok(s) = std::str::from_utf8(data) {
        let _ = check_url(s);
    }
});
