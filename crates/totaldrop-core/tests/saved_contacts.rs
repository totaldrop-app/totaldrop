// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! End-to-end integration tests for saved contacts (`#38`):
//! pairing -> 4-word SAS -> encrypted 0600 store -> daily rotating inbox ->
//! single-use `"meet"` envelope + replay rejection -> Noise KK + ML-KEM-768
//! handshake over real loopback QUIC -> live encrypted file & text transfers
//! without a transfer code -> zeroized deletion & silent rejection.

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::fs;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;

use totaldrop_core::contact::{
    ContactError, ContactStore, MeetReplayGuard, default_key_path_for, load_or_create_store_key,
    open_meet_envelope, pair_contact, poll_inbox_slots, seal_meet_envelope,
};
use totaldrop_core::pairing::issue_certificate;
use totaldrop_core::secure::{
    ContactHandshakeInput, handshake_contact_receive, handshake_contact_send,
};
use totaldrop_core::transfer::{self, Progress};
use totaldrop_core::transport::{EndpointKey, endpoint};
use totaldrop_core::{Error, Stop};
use totaldrop_crypto::identity::DeviceKeys;
use totaldrop_proto::contact::{CONTACT_VERSION, MeetEnvelope, TrustPolicy};

async fn quic_pair() -> (
    quinn::Endpoint,
    quinn::Endpoint,
    quinn::Connection,
    quinn::Connection,
    EndpointKey,
    EndpointKey,
) {
    let ka = EndpointKey::generate().unwrap();
    let kb = EndpointKey::generate().unwrap();
    let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
    let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
    let addr_b = sb.local_addr().unwrap();
    let (ea, _, _) = endpoint(sa, &ka, &kb.public()).unwrap();
    let (eb, _, _) = endpoint(sb, &kb, &ka.public()).unwrap();
    let (ca, cb) = tokio::join!(
        async { ea.connect(addr_b, "totaldrop").unwrap().await.unwrap() },
        async { eb.accept().await.unwrap().await.unwrap() },
    );
    (ea, eb, ca, cb, ka, kb)
}

#[tokio::test]
async fn saved_contact_end_to_end_file_text_and_zeroized_delete() {
    let dir = tempfile::tempdir().unwrap();
    let now: u64 = 1_760_000_000;

    // 1. Pair Alice & Bob and verify identical 4-word SAS (Purpose::Sas).
    let keys_a = DeviceKeys::generate().unwrap();
    let keys_b = DeviceKeys::generate().unwrap();
    let cert_a = issue_certificate(&keys_a);
    let cert_b = issue_certificate(&keys_b);
    let pairing_hash = [0xA5u8; 64];
    let pairing_kem_ss = [0x5Au8; 32];

    let (bob_for_alice, sas_a) = pair_contact(
        &cert_b,
        &pairing_hash,
        &pairing_kem_ss,
        "Bob",
        TrustPolicy::Ask,
        now,
        &[],
    )
    .unwrap();
    let (alice_for_bob, sas_b) = pair_contact(
        &cert_a,
        &pairing_hash,
        &pairing_kem_ss,
        "Alice",
        TrustPolicy::AutoAccept,
        now,
        &[],
    )
    .unwrap();
    assert_eq!(sas_a, sas_b);
    assert_eq!(
        bob_for_alice.secret().as_bytes(),
        alice_for_bob.secret().as_bytes()
    );

    let mut store_a = ContactStore::new(keys_a).unwrap();
    let mut store_b = ContactStore::new(keys_b).unwrap();
    store_a.add_contact(bob_for_alice).unwrap();
    store_b.add_contact(alice_for_bob).unwrap();

    // 2. Persist both encrypted ContactStores (0600 on Unix) and reload.
    let path_a = dir.path().join("alice.tdc");
    let path_b = dir.path().join("bob.tdc");
    let key_a = load_or_create_store_key(&default_key_path_for(&path_a)).unwrap();
    let key_b = load_or_create_store_key(&default_key_path_for(&path_b)).unwrap();
    store_a.save(&path_a, &key_a).unwrap();
    store_b.save(&path_b, &key_b).unwrap();

    let raw_b = fs::read(&path_b).unwrap();
    assert!(!raw_b.windows(5).any(|w| w == b"Alice"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            fs::metadata(&path_b).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let store_a = ContactStore::load(&path_a, &key_a).unwrap();
    let mut store_b = ContactStore::load(&path_b, &key_b).unwrap();
    let alice_id = store_a.own_id();
    let bob_id = store_b.own_id();

    // 3. Alice derives Bob's daily rotating inbox (Purpose::Inbox) and seals a
    //    single-use "meet" envelope (carrying NO file CK).
    let (_ea, _eb, ca, cb, ep_a, _ep_b) = quic_pair().await;
    let meet_nonce = [0x77u8; 32];
    let meet = MeetEnvelope {
        version: CONTACT_VERSION,
        nonce: meet_nonce,
        sender_id: alice_id,
        sent_at_utc: now,
        expires_at_utc: now + 3600,
        room_hint: "meet-file-session".into(),
        endpoint_key: ep_a.public(),
        relay_url: None,
    };
    let bob_entry = store_a.get(&bob_id).unwrap();
    let enc_meet = seal_meet_envelope(bob_entry.secret(), &bob_id, &meet).unwrap();
    let enc_wire = enc_meet.to_cbor();
    let enc_received =
        totaldrop_proto::contact::EncryptedMeetEnvelope::from_cbor(&enc_wire).unwrap();

    // 4. Bob polls {day-1, day, day+1} UTC slots, accepts and persists the
    //    "meet" envelope BEFORE starting the handshake, and rejects replay both
    //    in memory and after reloading from disk.
    let bob_slots = poll_inbox_slots(store_b.get(&alice_id).unwrap(), &bob_id, now + 120);
    assert!(bob_slots.iter().any(|(_, id)| *id == enc_received.inbox_id));

    let (sender_id, opened_meet) = store_b
        .accept_and_persist_meet_envelope(&enc_received, now + 120, &path_b, &key_b)
        .unwrap()
        .unwrap();
    assert_eq!(sender_id, alice_id);
    assert_eq!(opened_meet, meet);
    assert!(matches!(
        store_b.accept_and_persist_meet_envelope(&enc_received, now + 121, &path_b, &key_b),
        Err(ContactError::EnvelopeReplayed)
    ));
    let mut reloaded_after_meet = ContactStore::load(&path_b, &key_b).unwrap();
    assert!(matches!(
        reloaded_after_meet.open_meet_envelope(&enc_received, now + 122),
        Err(ContactError::EnvelopeReplayed)
    ));
    let alice_entry = store_b.get(&alice_id).unwrap();
    let mut replay = MeetReplayGuard::new();

    // 5. Run real Noise_KK + ML-KEM-768 handshake over loopback QUIC without a code!
    let (chan_a, chan_b) = tokio::join!(
        handshake_contact_send(
            &ca,
            ContactHandshakeInput {
                keys: store_a.own_keys(),
                peer: &bob_entry.record().identity,
                session_nonce: opened_meet.nonce,
            },
        ),
        handshake_contact_receive(
            &cb,
            ContactHandshakeInput {
                keys: store_b.own_keys(),
                peer: &alice_entry.record().identity,
                session_nonce: opened_meet.nonce,
            },
        ),
    );
    let (chan_a, mut chan_b) = (chan_a.unwrap(), chan_b.unwrap());
    assert_eq!(chan_a.verification, chan_b.verification);

    // 6. Send a real encrypted file over the Noise KK + ML-KEM-768 channel!
    let src_file = dir.path().join("secret-note.txt");
    let file_payload = b"End-to-end encrypted file sent via saved contact without a code!\n";
    fs::write(&src_file, file_payload).unwrap();
    let recv_dir = dir.path().join("received");
    fs::create_dir_all(&recv_dir).unwrap();

    let (entries, skipped) = transfer::scan(std::slice::from_ref(&src_file)).unwrap();
    assert_eq!(skipped, 0);
    let progress: Progress = Arc::new(|_, _| {});
    let stop = Stop::new();
    let pinned_alice_cert = alice_entry.record().identity.to_pinned_certificate(now);

    let (send_res, recv_res) = tokio::join!(
        transfer::send_files(
            &ca,
            chan_a,
            store_a.own_keys(),
            entries,
            false,
            Arc::clone(&progress),
            &stop,
        ),
        async {
            let offer = transfer::receive_offer(&mut chan_b, &pinned_alice_cert).await?;
            transfer::accept(&cb, chan_b, offer, &recv_dir, Arc::clone(&progress), &stop).await
        }
    );
    let send_report = send_res.unwrap();
    let recv_report = recv_res.unwrap();
    assert_eq!(send_report.files_ok, 1);
    assert_eq!(send_report.files_failed, 0);
    assert_eq!(recv_report.files_ok, 1);
    assert_eq!(recv_report.files_failed, 0);
    assert_eq!(
        fs::read(recv_dir.join("secret-note.txt")).unwrap(),
        file_payload
    );

    // 7. Send an encrypted text transfer over a second Noise KK + ML-KEM-768 session!
    let (_ea2, _eb2, ca2, cb2, _ep_a2, _ep_b2) = quic_pair().await;
    let text_nonce = [0x88u8; 32];
    let (chan_a2, chan_b2) = tokio::join!(
        handshake_contact_send(
            &ca2,
            ContactHandshakeInput {
                keys: store_a.own_keys(),
                peer: &bob_entry.record().identity,
                session_nonce: text_nonce,
            },
        ),
        handshake_contact_receive(
            &cb2,
            ContactHandshakeInput {
                keys: store_b.own_keys(),
                peer: &alice_entry.record().identity,
                session_nonce: text_nonce,
            },
        ),
    );
    let (chan_a2, mut chan_b2) = (chan_a2.unwrap(), chan_b2.unwrap());
    let secret_text = "Hello Bob via Noise KK + ML-KEM-768!";
    let text_entry = transfer::text_entry(secret_text, transfer::TEXT_FILE).unwrap();
    let (tsend, trecv) = tokio::join!(
        transfer::send_files(
            &ca2,
            chan_a2,
            store_a.own_keys(),
            vec![text_entry],
            true,
            Arc::clone(&progress),
            &stop,
        ),
        async {
            let offer = transfer::receive_offer(&mut chan_b2, &pinned_alice_cert).await?;
            assert!(offer.summary.text);
            transfer::accept_text(&cb2, chan_b2, offer, &stop).await
        }
    );
    assert_eq!(tsend.unwrap().files_ok, 1);
    assert_eq!(trecv.unwrap().text.as_deref(), Some(secret_text));

    // 8. Bob deletes Alice -> keys zeroized & removed from disk, subsequent
    //    "meet" envelope silently ignored, and handshake without pinned key fails!
    assert!(store_b.delete_contact(&alice_id));
    store_b.save(&path_b, &key_b).unwrap();
    let reloaded_b = ContactStore::load(&path_b, &key_b).unwrap();
    assert!(reloaded_b.get(&alice_id).is_none());

    let meet2 = MeetEnvelope {
        nonce: [0x99u8; 32],
        ..meet
    };
    let enc_meet2 = seal_meet_envelope(bob_entry.secret(), &bob_id, &meet2).unwrap();
    assert_eq!(
        open_meet_envelope(&reloaded_b, &mut replay, &enc_meet2, now + 200).unwrap(),
        None,
        "deleted contact's meet envelope must be silently ignored"
    );

    // Without Alice's pinned keys, Bob cannot authenticate Alice's Noise KK handshake.
    let (_ea3, _eb3, ca3, cb3, _, _) = quic_pair().await;
    let stranger = DeviceKeys::generate().unwrap();
    let stranger_id = totaldrop_core::contact::identity_from_keys(&stranger);
    let (ra3, rb3) = tokio::join!(
        handshake_contact_send(
            &ca3,
            ContactHandshakeInput {
                keys: store_a.own_keys(),
                peer: &bob_entry.record().identity,
                session_nonce: [0xBBu8; 32],
            },
        ),
        handshake_contact_receive(
            &cb3,
            ContactHandshakeInput {
                keys: reloaded_b.own_keys(),
                peer: &stranger_id,
                session_nonce: [0xBBu8; 32],
            },
        ),
    );
    assert!(matches!(rb3, Err(Error::ContactAuth)), "responder: {rb3:?}");
    assert!(
        matches!(
            ra3,
            Err(Error::ContactAuth | Error::Protocol("stream ended early"))
        ),
        "initiator: {ra3:?}"
    );
}
