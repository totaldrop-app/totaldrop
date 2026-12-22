// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Unit tests and cross-implementation test vectors for offline links.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use super::*;
use crate::EntryCipher;

fn hex(bytes: &[u8]) -> String {
    use core::fmt::Write;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

#[test]
fn key_derivation_separates_manifest_content_container_and_key() {
    let k1 = LinkKey::from_bytes([0x11; 32]);
    let k2 = LinkKey::from_bytes([0x22; 32]);
    let id1 = [0xAA; 16];
    let id2 = [0xBB; 16];

    let d1 = derive_link_keys(&k1, &id1);
    let d1_again = derive_link_keys(&k1, &id1);
    let d2 = derive_link_keys(&k1, &id2);
    let d3 = derive_link_keys(&k2, &id1);

    assert_eq!(d1.manifest, d1_again.manifest);
    assert_eq!(d1.content.as_bytes(), d1_again.content.as_bytes());
    assert_ne!(d1.manifest.as_bytes(), d1.content.as_bytes());
    assert_ne!(d1.manifest, d2.manifest);
    assert_ne!(d1.content.as_bytes(), d2.content.as_bytes());
    assert_ne!(d1.manifest, d3.manifest);
    assert_ne!(d1.content.as_bytes(), d3.content.as_bytes());
}

#[test]
fn link_manifest_round_trip_and_authentication_failures() {
    let key = LinkKey::generate().unwrap();
    let id = [0x42; 16];
    let other_id = [0x43; 16];
    let sender_keys = derive_link_keys(&key, &id);
    let receiver_keys = derive_link_keys(&key, &id);
    let other_keys = derive_link_keys(&LinkKey::from_bytes([0x99; 32]), &id);

    let pt = b"deterministic CBOR manifest bytes";
    let ct = seal_link_manifest(&sender_keys.manifest, &id, pt).unwrap();
    assert_eq!(ct.len(), pt.len() + MANIFEST_OVERHEAD);

    // Sealing the same plaintext twice under the same (LinkKey, container_id)
    // draws a fresh random salt and produces a distinct ciphertext.
    let ct2 = seal_link_manifest(&sender_keys.manifest, &id, pt).unwrap();
    assert_ne!(&ct[..MANIFEST_SALT_SIZE], &ct2[..MANIFEST_SALT_SIZE]);
    assert_ne!(&ct[MANIFEST_SALT_SIZE..], &ct2[MANIFEST_SALT_SIZE..]);

    let opened = open_link_manifest(&receiver_keys.manifest, &id, &ct).unwrap();
    assert_eq!(opened, pt);
    let opened2 = open_link_manifest(&receiver_keys.manifest, &id, &ct2).unwrap();
    assert_eq!(opened2, pt);

    // Wrong container ID fails AAD authentication.
    assert_eq!(
        open_link_manifest(&receiver_keys.manifest, &other_id, &ct),
        Err(Error::Inauthentic)
    );
    // Wrong key fails authentication.
    assert_eq!(
        open_link_manifest(&other_keys.manifest, &id, &ct),
        Err(Error::Inauthentic)
    );
    // Flipped bit in salt prefix fails authentication.
    let mut tampered_salt = ct.clone();
    tampered_salt[0] ^= 0x01;
    assert_eq!(
        open_link_manifest(&receiver_keys.manifest, &id, &tampered_salt),
        Err(Error::Inauthentic)
    );
    // Flipped bit in ciphertext/tag body fails authentication.
    let mut tampered_body = ct.clone();
    tampered_body[MANIFEST_SALT_SIZE] ^= 0x01;
    assert_eq!(
        open_link_manifest(&receiver_keys.manifest, &id, &tampered_body),
        Err(Error::Inauthentic)
    );
    // Truncated below MANIFEST_OVERHEAD (salt + tag) is Malformed.
    assert_eq!(
        open_link_manifest(&receiver_keys.manifest, &id, &ct[..MANIFEST_OVERHEAD - 1]),
        Err(Error::Malformed)
    );
    // Empty plaintext seals and opens cleanly under a fresh key.
    let empty_key = LinkKey::generate().unwrap();
    let empty_id = [0x44; 16];
    let empty_sender = derive_link_keys(&empty_key, &empty_id);
    let empty_receiver = derive_link_keys(&empty_key, &empty_id);
    let empty_ct = seal_link_manifest(&empty_sender.manifest, &empty_id, b"").unwrap();
    assert_eq!(empty_ct.len(), MANIFEST_OVERHEAD);
    assert_eq!(
        open_link_manifest(&empty_receiver.manifest, &empty_id, &empty_ct).unwrap(),
        b""
    );
}

#[test]
fn link_manifest_rejects_oversized_inputs() {
    let id = [0x10; 16];
    let seal_key = LinkManifestKey::from_bytes([0x55; 32]);
    let huge_pt = vec![0u8; MAX_LINK_MANIFEST_PLAINTEXT + 1];
    assert_eq!(
        seal_link_manifest(&seal_key, &id, &huge_pt),
        Err(Error::Malformed)
    );
    let open_key = LinkManifestKey::from_bytes([0x55; 32]);
    let huge_ct = vec![0u8; MAX_LINK_MANIFEST_PLAINTEXT + MANIFEST_OVERHEAD + 1];
    assert_eq!(
        open_link_manifest(&open_key, &id, &huge_ct),
        Err(Error::Malformed)
    );
}

#[test]
fn derived_content_key_works_with_entry_cipher() {
    let link_key = LinkKey::from_bytes([0x77; 32]);
    let id = [0x01; 16];
    let keys = derive_link_keys(&link_key, &id);

    let sender = EntryCipher::new(&keys.content, &id, 0);
    let receiver = EntryCipher::new(&keys.content, &id, 0);
    let ct = sender.seal(0, true, b"offline file chunk").unwrap();
    let pt = receiver.open(0, true, &ct).unwrap();
    assert_eq!(pt, b"offline file chunk");
}

#[test]
fn leading_zero_bits_handles_all_boundaries() {
    assert_eq!(leading_zero_bits(&[0u8; 32]), 256);
    let mut d = [0u8; 32];
    d[0] = 0x80;
    assert_eq!(leading_zero_bits(&d), 0);
    d[0] = 0x00;
    d[1] = 0x0F;
    assert_eq!(leading_zero_bits(&d), 12);
    let mut last_bit = [0u8; 32];
    last_bit[31] = 0x01;
    assert_eq!(leading_zero_bits(&last_bit), 255);
}

#[test]
fn pow_mac_and_solve_verify_round_trip() {
    let secret = [0x33; 32];
    let nonce = [0x44; 32];
    let difficulty = 8;
    let expires_at = 1_800_000_000;

    let mac = compute_pow_mac(&secret, &nonce, difficulty, expires_at);
    assert!(verify_pow_mac(
        &secret, &nonce, difficulty, expires_at, &mac
    ));

    let mut bad_mac = mac;
    bad_mac[31] ^= 1;
    assert!(!verify_pow_mac(
        &secret, &nonce, difficulty, expires_at, &bad_mac
    ));
    assert!(!verify_pow_mac(
        &secret,
        &nonce,
        difficulty + 1,
        expires_at,
        &mac
    ));
    assert!(!verify_pow_mac(
        &secret,
        &nonce,
        difficulty,
        expires_at + 1,
        &mac
    ));

    let counter = solve_pow(&nonce, difficulty, expires_at, &mac, 100_000).unwrap();
    assert!(verify_pow(&nonce, difficulty, expires_at, &mac, counter));
    assert!(verify_pow_solution(
        &secret,
        &nonce,
        difficulty,
        expires_at,
        expires_at - 1,
        &mac,
        counter
    ));
    assert!(!verify_pow_solution(
        &secret, &nonce, difficulty, expires_at, expires_at, &mac, counter
    ));
    assert!(!verify_pow_solution(
        &secret,
        &nonce,
        difficulty,
        expires_at,
        expires_at + 1,
        &mac,
        counter
    ));
    assert!(!verify_pow_solution(
        &secret,
        &nonce,
        difficulty,
        expires_at,
        expires_at - 1,
        &bad_mac,
        counter
    ));
    let wrong_secret = [0x99; 32];
    assert!(!verify_pow_solution(
        &wrong_secret,
        &nonce,
        difficulty,
        expires_at,
        expires_at - 1,
        &mac,
        counter
    ));
    let wrong_counter = (1u64..)
        .map(|delta| counter.wrapping_add(delta))
        .find(|&c| !verify_pow(&nonce, difficulty, expires_at, &mac, c))
        .unwrap();
    assert!(!verify_pow_solution(
        &secret,
        &nonce,
        difficulty,
        expires_at,
        expires_at - 1,
        &mac,
        wrong_counter
    ));

    // Difficulty 0 succeeds on counter 0 immediately.
    let mac0 = compute_pow_mac(&secret, &nonce, 0, expires_at);
    assert_eq!(solve_pow(&nonce, 0, expires_at, &mac0, 1).unwrap(), 0);
    assert!(verify_pow(&nonce, 0, expires_at, &mac0, 0));

    // Exhausted attempts fails with PowError::Exhausted (distinct from InvalidDifficulty).
    assert_eq!(
        solve_pow(&nonce, difficulty, expires_at, &mac, 0),
        Err(PowError::Exhausted)
    );
    // Excessive difficulty fails closed with PowError::InvalidDifficulty.
    assert!(!verify_pow(
        &nonce,
        MAX_POW_DIFFICULTY + 1,
        expires_at,
        &mac,
        0
    ));
    assert_eq!(
        solve_pow(&nonce, MAX_POW_DIFFICULTY + 1, expires_at, &mac, 10),
        Err(PowError::InvalidDifficulty)
    );
    assert!(!PowError::Exhausted.to_string().is_empty());
    assert!(!PowError::InvalidDifficulty.to_string().is_empty());
}

#[test]
fn delete_token_hash_and_constant_time_verify() {
    let token = DeleteToken::generate().unwrap();
    let hash = token.hash();
    assert!(verify_delete_token(token.as_bytes(), &hash));

    let mut wrong_token = *token.as_bytes();
    wrong_token[0] ^= 0x80;
    assert!(!verify_delete_token(&wrong_token, &hash));

    let mut wrong_hash = hash;
    wrong_hash[31] ^= 0x01;
    assert!(!verify_delete_token(token.as_bytes(), &wrong_hash));
}

#[test]
fn debug_redacts_all_secret_types() {
    let link_key = LinkKey::from_bytes([0xAB; 32]);
    let delete_token = DeleteToken::from_bytes([0xCD; 32]);
    let keys = derive_link_keys(&link_key, &[0xEF; 16]);

    assert_eq!(format!("{link_key:?}"), "LinkKey(..)");
    assert_eq!(format!("{delete_token:?}"), "DeleteToken(..)");
    assert_eq!(format!("{:?}", keys.manifest), "LinkManifestKey(..)");
    let dbg = format!("{keys:?}");
    assert!(dbg.contains("LinkManifestKey(..)"));
    assert!(dbg.contains("ContentKey(..)"));
    assert!(!dbg.contains("171"));
    assert!(!dbg.contains("ab"));
    assert_eq!(link_key, LinkKey::from_bytes([0xAB; 32]));
    assert_ne!(link_key, LinkKey::from_bytes([0xAC; 32]));
    assert_eq!(delete_token, DeleteToken::from_bytes([0xCD; 32]));
    assert_ne!(delete_token, DeleteToken::from_bytes([0xCE; 32]));
}

#[test]
fn golden_cross_implementation_vectors() {
    // Fixed inputs shared verbatim with server/store-worker/test/pow.test.ts.
    let secret = [0x11u8; 32];
    let nonce = [0x22u8; 32];
    let difficulty: u8 = 8;
    let expires_at: u64 = 1_700_000_000;
    let counter: u64 = 42;
    let delete_token = [0x33u8; 32];

    let mac = compute_pow_mac(&secret, &nonce, difficulty, expires_at);
    let digest = pow_hash(&nonce, difficulty, expires_at, &mac, counter);
    let del_hash = hash_delete_token(&delete_token);

    // Sanity checks against independent HMAC-SHA-256 / SHA-256 invocations.
    let mut raw_mac_in = Vec::new();
    raw_mac_in.extend_from_slice(b"totaldrop TD0 store challenge");
    raw_mac_in.extend_from_slice(&nonce);
    raw_mac_in.push(difficulty);
    raw_mac_in.extend_from_slice(&expires_at.to_be_bytes());
    assert_eq!(raw_mac_in.len(), 70);
    let mut h = HmacSha256::new_from_slice(&secret).unwrap();
    h.update(&raw_mac_in);
    let expected_mac: [u8; 32] = h.finalize().into_bytes().into();
    assert_eq!(mac, expected_mac);

    let mut raw_pow_in = Vec::new();
    raw_pow_in.extend_from_slice(b"totaldrop TD0 store pow");
    raw_pow_in.extend_from_slice(&nonce);
    raw_pow_in.push(difficulty);
    raw_pow_in.extend_from_slice(&expires_at.to_be_bytes());
    raw_pow_in.extend_from_slice(&mac);
    raw_pow_in.extend_from_slice(&counter.to_be_bytes());
    assert_eq!(raw_pow_in.len(), 104);
    assert_eq!(digest, <[u8; 32]>::from(Sha256::digest(&raw_pow_in)));

    let mut raw_del_in = Vec::new();
    raw_del_in.extend_from_slice(b"totaldrop TD0 store delete");
    raw_del_in.extend_from_slice(&delete_token);
    assert_eq!(raw_del_in.len(), 58);
    assert_eq!(del_hash, <[u8; 32]>::from(Sha256::digest(&raw_del_in)));

    // Exact golden vectors shared verbatim with Cloudflare Workers WebCrypto
    // (`server/store-worker/test/pow.test.ts`).
    assert_eq!(
        hex(&mac),
        "3f57564df7c38d37b6df8f14db9b40115a36f283b879bf2ac2ebdb0c06913801"
    );
    assert_eq!(
        hex(&digest),
        "11c19ca80400f0cd0ae41c9dc840b121ffc3bf4811662330a6216606512b9580"
    );
    assert_eq!(
        hex(&del_hash),
        "8eed23f9df90d6a18c2026645c5a7eb254bf2c7d0f79bfd41f8a26b12b46d742"
    );
}

#[test]
fn golden_link_kdf_and_manifest_seal_vectors() {
    // Known-answer vectors for derive_link_keys, derive_manifest_seal_key,
    // and seal_link_manifest_with_salt, independently verified against the
    // BLAKE3 derive_key specification and OpenSSL RFC 8439 ChaCha20-Poly1305.
    let link_key = LinkKey::from_bytes([0x11u8; LINK_KEY_SIZE]);
    let container_id = [0x22u8; CONTAINER_ID_SIZE];
    let salt = [0x33u8; MANIFEST_SALT_SIZE];
    let plaintext = b"totaldrop link manifest vector";

    let sender_keys = derive_link_keys(&link_key, &container_id);
    assert_eq!(
        hex(sender_keys.manifest.as_bytes()),
        "5d28f1fae808773586e821088994ab5fd1abc68e7734abe8548ed5d28e5c1760"
    );
    assert_eq!(
        hex(sender_keys.content.as_bytes()),
        "3ff98d03a1b5bc586e79e408a7abf0c94d1717b2fc02ab8f679df5c8a0edfda3"
    );

    let seal_key = derive_manifest_seal_key(&sender_keys.manifest, &container_id, &salt);
    assert_eq!(
        hex(&seal_key),
        "77293502592de35d6e17b63bae1d3518a2e81c32bde9ac8f62a38ba3a88ee14b"
    );

    let sealed =
        seal_link_manifest_with_salt(&sender_keys.manifest, &container_id, &salt, plaintext)
            .unwrap();
    assert_eq!(
        hex(&sealed),
        "333333333333333333333333333333333333333333333333fffc6a6039d441961cbd8fe32f90988cb2fe70c023b8b5a8a409e413c07a90720e895ec098ea370430bd5991e6ad"
    );

    let receiver_keys = derive_link_keys(&link_key, &container_id);
    let opened = open_link_manifest(&receiver_keys.manifest, &container_id, &sealed).unwrap();
    assert_eq!(opened, plaintext);
}
