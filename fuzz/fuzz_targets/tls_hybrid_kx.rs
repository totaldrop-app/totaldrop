#![no_main]
// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! RFC 10024 post-quantum hybrid TLS 1.3 key-share (`X25519MLKEM768`,
//! `SecP384r1MLKEM1024`) and FIPS 203 ML-KEM encapsulation/decapsulation
//! parser fuzz target.
//!
//! Arbitrary peer shares, encapsulation keys, and ciphertexts must either
//! satisfy FIPS 203 section 7.2 / RFC 10024 length and point checks or fail
//! cleanly without panicking; strict post-quantum groups must never complete
//! a standalone classical component fallback.

use libfuzzer_sys::fuzz_target;
use totaldrop_core::tls::{
    SECP384R1MLKEM1024, SECP384R1MLKEM1024_STRICT, X25519MLKEM768, X25519MLKEM768_STRICT,
};
use totaldrop_crypto::kem::{
    MLKEM768_CIPHERTEXT_SIZE, MLKEM1024_CIPHERTEXT_SIZE, MlKem768KeyPair, MlKem1024KeyPair,
    mlkem768_encapsulate, mlkem1024_encapsulate,
};

fuzz_target!(|data: &[u8]| {
    let Some((&selector, payload)) = data.split_first() else {
        return;
    };

    match selector % 8 {
        0 => {
            if let Ok((ct, _ss)) = mlkem768_encapsulate(payload) {
                assert_eq!(ct.len(), MLKEM768_CIPHERTEXT_SIZE);
            }
        }
        1 => {
            if let Ok((ct, _ss)) = mlkem1024_encapsulate(payload) {
                assert_eq!(ct.len(), MLKEM1024_CIPHERTEXT_SIZE);
            }
        }
        2 => {
            if let Ok(done) = X25519MLKEM768.start_and_complete(payload) {
                assert_eq!(done.pub_key.len(), 1088 + 32);
                assert_eq!(done.secret.secret_bytes().len(), 32 + 32);
            }
        }
        3 => {
            if let Ok(done) = SECP384R1MLKEM1024.start_and_complete(payload) {
                assert_eq!(done.pub_key.len(), 97 + 1568);
                assert_eq!(done.pub_key.first(), Some(&0x04));
                assert_eq!(done.secret.secret_bytes().len(), 48 + 32);
            }
        }
        4 => {
            if let Ok(active) = X25519MLKEM768.start()
                && let Ok(ss) = active.complete(payload)
            {
                assert_eq!(ss.secret_bytes().len(), 32 + 32);
            }
            if let Ok(strict) = X25519MLKEM768_STRICT.start() {
                assert!(strict.complete_hybrid_component(payload).is_err());
            }
        }
        5 => {
            if let Ok(active) = SECP384R1MLKEM1024.start()
                && let Ok(ss) = active.complete(payload)
            {
                assert_eq!(ss.secret_bytes().len(), 48 + 32);
            }
            if let Ok(strict) = SECP384R1MLKEM1024_STRICT.start() {
                assert!(strict.complete_hybrid_component(payload).is_err());
            }
        }
        6 => {
            if let Ok(kp) = MlKem768KeyPair::generate() {
                let res = kp.decapsulate(payload);
                assert_eq!(res.is_ok(), payload.len() == MLKEM768_CIPHERTEXT_SIZE);
            }
        }
        _ => {
            if let Ok(kp) = MlKem1024KeyPair::generate() {
                let res = kp.decapsulate(payload);
                assert_eq!(res.is_ok(), payload.len() == MLKEM1024_CIPHERTEXT_SIZE);
            }
        }
    }
});
