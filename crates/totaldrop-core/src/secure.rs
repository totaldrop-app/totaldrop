// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! The secure handshake on the first QUIC stream (spec section 6):
//! Noise XXpsk3 with the PSK from CPace, then the ML-KEM-768 hybrid step,
//! then key confirmation under the new keys.

use totaldrop_crypto::channel::{MAX_SESSION_MESSAGE, Opener, Sealer, session, session_keys};
use totaldrop_crypto::identity::{DeviceKeys, kem_encapsulate};
use totaldrop_proto::wire::{Certificate, Control, MAX_FRAME};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{Error, Result};
use crate::framing::{expect_frame, write_frame};

const NOISE_XXPSK3: &str = "Noise_XXpsk3_25519_ChaChaPoly_BLAKE2b";
const NOISE_MAX: usize = 65535;
/// Hard ceiling for the post-QUIC Noise + ML-KEM + key confirmation handshake (#767).
const HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// An established secure session.
pub struct SecureChannel {
    /// Encrypts outgoing control messages.
    pub sealer: Sealer,
    /// Decrypts incoming control messages.
    pub opener: Opener,
    /// The control stream, sending half.
    pub send: quinn::SendStream,
    /// The control stream, receiving half.
    pub recv: quinn::RecvStream,
    /// Indices of the four verification words.
    pub verification: [u16; 4],
}

impl core::fmt::Debug for SecureChannel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SecureChannel(..)")
    }
}

/// Write one control message.
pub async fn send_control(
    sealer: &mut Sealer,
    send: &mut quinn::SendStream,
    msg: &Control,
) -> Result<()> {
    let encoded = Zeroizing::new(msg.encode());
    let ct = sealer.seal(&encoded)?;
    drop(encoded);
    write_frame(send, &ct).await
}

/// Read one control message.
pub async fn recv_control(opener: &mut Opener, recv: &mut quinn::RecvStream) -> Result<Control> {
    let ct = expect_frame(recv, MAX_SESSION_MESSAGE.saturating_add(64)).await?;
    let plain = Zeroizing::new(opener.open(&ct)?);
    Ok(Control::decode(&plain)?)
}

/// Everything the handshake needs from the mailbox phase.
pub struct HandshakeInput<'a> {
    /// This device's keys.
    pub keys: &'a DeviceKeys,
    /// The peer's verified certificate, received in the `confirm` phase.
    pub peer: &'a Certificate,
    /// The Noise PSK derived from CPace.
    pub psk: [u8; 32],
    /// The mailbox ID, bound into the Noise prologue.
    pub mailbox_id: [u8; 16],
}

impl Drop for HandshakeInput<'_> {
    fn drop(&mut self) {
        self.psk.zeroize();
    }
}

fn prologue(mailbox_id: &[u8; 16]) -> Vec<u8> {
    let mut p = b"totaldrop/0".to_vec();
    p.extend_from_slice(mailbox_id);
    p
}

fn noise_err(_: snow::Error) -> Error {
    // Any failure here means the peer does not hold the code or the keys.
    Error::WrongCode
}

async fn write_noise(state: &mut snow::HandshakeState, send: &mut quinn::SendStream) -> Result<()> {
    let mut buf = vec![0u8; NOISE_MAX];
    let n = state.write_message(&[], &mut buf).map_err(noise_err)?;
    buf.truncate(n);
    write_frame(send, &buf).await
}

async fn read_noise(state: &mut snow::HandshakeState, recv: &mut quinn::RecvStream) -> Result<()> {
    let msg = expect_frame(recv, NOISE_MAX).await?;
    let mut buf = vec![0u8; NOISE_MAX];
    let n = state.read_message(&msg, &mut buf).map_err(noise_err)?;
    if n != 0 {
        return Err(Error::Protocol("unexpected handshake payload"));
    }
    Ok(())
}

/// Run the handshake. `initiator` is the receiver of the transfer; it opens
/// the control stream, on whichever connection it chose.
pub async fn handshake(
    conn: &quinn::Connection,
    input: HandshakeInput<'_>,
    initiator: bool,
) -> Result<SecureChannel> {
    handshake_with_timeout(conn, input, initiator, HANDSHAKE_TIMEOUT).await
}

async fn handshake_with_timeout(
    conn: &quinn::Connection,
    input: HandshakeInput<'_>,
    initiator: bool,
    limit: std::time::Duration,
) -> Result<SecureChannel> {
    tokio::time::timeout(limit, async {
        let (send, recv) = if initiator {
            conn.open_bi().await?
        } else {
            conn.accept_bi().await?
        };
        handshake_on_inner(send, recv, input, initiator).await
    })
    .await
    .map_err(|_| Error::Connect("timed out".into()))?
}

/// Run the handshake on a control stream already opened or accepted.
pub async fn handshake_on(
    send: quinn::SendStream,
    recv: quinn::RecvStream,
    input: HandshakeInput<'_>,
    initiator: bool,
) -> Result<SecureChannel> {
    tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        handshake_on_inner(send, recv, input, initiator),
    )
    .await
    .map_err(|_| Error::Connect("timed out".into()))?
}

async fn handshake_on_inner(
    mut send: quinn::SendStream,
    mut recv: quinn::RecvStream,
    mut input: HandshakeInput<'_>,
    initiator: bool,
) -> Result<SecureChannel> {
    let params: snow::params::NoiseParams = NOISE_XXPSK3
        .parse()
        .map_err(|_| Error::Protocol("noise parameters"))?;
    let prologue = prologue(&input.mailbox_id);
    let builder = snow::Builder::new(params)
        .local_private_key(input.keys.static_secret())
        .map_err(noise_err)?
        .psk(3, &input.psk)
        .map_err(noise_err)?
        .prologue(&prologue)
        .map_err(noise_err)?;
    let mut state = if initiator {
        builder.build_initiator()
    } else {
        builder.build_responder()
    }
    .map_err(noise_err)?;
    input.psk.zeroize();

    // XX: -> e ; <- e, ee, s, es ; -> s, se, psk
    if initiator {
        write_noise(&mut state, &mut send).await?;
        read_noise(&mut state, &mut recv).await?;
        write_noise(&mut state, &mut send).await?;
    } else {
        read_noise(&mut state, &mut recv).await?;
        write_noise(&mut state, &mut send).await?;
        read_noise(&mut state, &mut recv).await?;
    }

    // The peer's static key must be the one in its signed certificate.
    if state.get_remote_static() != Some(&input.peer.static_key[..]) {
        return Err(Error::WrongCode);
    }
    let h = Zeroizing::new(state.get_handshake_hash().to_vec());
    let mut transport = state.into_transport_mode().map_err(noise_err)?;

    // Post-quantum hybrid step: the initiator encapsulates to the
    // responder's ML-KEM key and sends the ciphertext as the first
    // transport message.
    let ss = if initiator {
        let (ct, ss) = kem_encapsulate(&input.peer.kem_key)?;
        let ss = Zeroizing::new(ss);
        let mut buf = vec![0u8; NOISE_MAX];
        let n = transport.write_message(&ct, &mut buf).map_err(noise_err)?;
        buf.truncate(n);
        write_frame(&mut send, &buf).await?;
        ss
    } else {
        let msg = expect_frame(&mut recv, NOISE_MAX).await?;
        let mut buf = vec![0u8; NOISE_MAX];
        let n = transport.read_message(&msg, &mut buf).map_err(noise_err)?;
        buf.truncate(n);
        Zeroizing::new(input.keys.decapsulate(&buf)?)
    };
    let (k_i2r, k_r2i) = session_keys(&h, &ss);
    let (k_i2r, k_r2i) = (Zeroizing::new(k_i2r), Zeroizing::new(k_r2i));
    let verification = totaldrop_crypto::channel::verification_indices(&h, &ss);
    drop(ss);
    drop(h);
    drop(transport);
    let (mut sealer, mut opener) = session(&k_i2r, &k_r2i, initiator);
    drop(k_i2r);
    drop(k_r2i);

    // Key confirmation: nothing else flows until the peer proves it holds
    // the new keys.
    send_control(&mut sealer, &mut send, &Control::Confirm).await?;
    let confirm = expect_frame(&mut recv, MAX_FRAME).await?;
    let plain = Zeroizing::new(opener.open(&confirm).map_err(|_| Error::WrongCode)?);
    if Control::decode(&plain)? != Control::Confirm {
        return Err(Error::Protocol("expected key confirmation"));
    }

    // Control frames (cancel, progress, entry_done) preempt bulk file streams
    // (which use Quinn's default priority 0) when the send window is busy (#651).
    let _ = send.set_priority(1);

    Ok(SecureChannel {
        sealer,
        opener,
        send,
        recv,
        verification,
    })
}

const NOISE_KK: &str = "Noise_KK_25519_ChaChaPoly_BLAKE2b";

/// Pinned cryptographic inputs for a saved-contact `Noise_KK` + `ML-KEM-768`
/// handshake (`#38`).
pub struct ContactHandshakeInput<'a> {
    /// This device's long-term keys (X25519 static secret + ML-KEM-768 key).
    pub keys: &'a DeviceKeys,
    /// The peer's pinned contact identity from the encrypted local store.
    pub peer: &'a totaldrop_proto::contact::ContactIdentity,
    /// Single-use 32-byte nonce from the `"meet"` envelope, bound into the
    /// Noise prologue.
    pub session_nonce: [u8; 32],
}

fn contact_prologue(session_nonce: &[u8; 32]) -> Vec<u8> {
    let mut p = b"totaldrop/0/contact".to_vec();
    p.extend_from_slice(session_nonce);
    p
}

fn contact_noise_err(_: snow::Error) -> Error {
    Error::ContactAuth
}

async fn write_contact_noise(
    state: &mut snow::HandshakeState,
    send: &mut quinn::SendStream,
) -> Result<()> {
    let mut buf = vec![0u8; NOISE_MAX];
    let n = state
        .write_message(&[], &mut buf)
        .map_err(contact_noise_err)?;
    buf.truncate(n);
    write_frame(send, &buf).await
}

async fn read_contact_noise(
    state: &mut snow::HandshakeState,
    recv: &mut quinn::RecvStream,
) -> Result<()> {
    let msg = expect_frame(recv, NOISE_MAX).await?;
    let mut buf = vec![0u8; NOISE_MAX];
    let n = state
        .read_message(&msg, &mut buf)
        .map_err(contact_noise_err)?;
    if n != 0 {
        return Err(Error::Protocol("unexpected handshake payload"));
    }
    Ok(())
}

/// Run the saved-contact `Noise_KK` + `ML-KEM-768` hybrid handshake as
/// initiator (sender opening the control stream).
pub async fn handshake_contact_send(
    conn: &quinn::Connection,
    input: ContactHandshakeInput<'_>,
) -> Result<SecureChannel> {
    handshake_contact(conn, input, true).await
}

/// Run the saved-contact `Noise_KK` + `ML-KEM-768` hybrid handshake as
/// responder (receiver accepting the control stream).
pub async fn handshake_contact_receive(
    conn: &quinn::Connection,
    input: ContactHandshakeInput<'_>,
) -> Result<SecureChannel> {
    handshake_contact(conn, input, false).await
}

/// Run the saved-contact `Noise_KK_25519_ChaChaPoly_BLAKE2b` + `ML-KEM-768`
/// hybrid handshake on a QUIC connection.
pub async fn handshake_contact(
    conn: &quinn::Connection,
    input: ContactHandshakeInput<'_>,
    initiator: bool,
) -> Result<SecureChannel> {
    let (send, recv) = if initiator {
        conn.open_bi().await?
    } else {
        conn.accept_bi().await?
    };
    handshake_contact_on(send, recv, input, initiator).await
}

/// Run the saved-contact `Noise_KK_25519_ChaChaPoly_BLAKE2b` + `ML-KEM-768`
/// hybrid handshake on a control stream already opened or accepted.
///
/// Both peers supply their own static X25519 private key and the peer's pinned
/// static X25519 + ML-KEM-768 public keys. Because `Noise_KK`'s handshake hash
/// `h` is public, both sides exchange fresh 32-byte random secrets inside
/// Noise KK's authenticated transport (`ee, es, se, ss`) alongside the
/// ML-KEM-768 ciphertext so the resulting session keys (`k_i2r`, `k_r2i`) and
/// 4-word SAS depend on **both** Noise KK classical forward secrecy and
/// ML-KEM-768 post-quantum secrecy.
pub async fn handshake_contact_on(
    mut send: quinn::SendStream,
    mut recv: quinn::RecvStream,
    input: ContactHandshakeInput<'_>,
    initiator: bool,
) -> Result<SecureChannel> {
    if input.peer.ml_kem_ek().len() != totaldrop_crypto::identity::KEM_PUBLIC_SIZE {
        return Err(Error::ContactAuth);
    }
    let params: snow::params::NoiseParams = NOISE_KK
        .parse()
        .map_err(|_| Error::Protocol("noise parameters"))?;
    let prologue = contact_prologue(&input.session_nonce);
    let builder = snow::Builder::new(params)
        .local_private_key(input.keys.static_secret())
        .map_err(contact_noise_err)?
        .remote_public_key(input.peer.static_x25519())
        .map_err(contact_noise_err)?
        .prologue(&prologue)
        .map_err(contact_noise_err)?;
    let mut state = if initiator {
        builder.build_initiator()
    } else {
        builder.build_responder()
    }
    .map_err(contact_noise_err)?;

    // KK: -> e, es, ss ; <- e, ee, se
    if initiator {
        write_contact_noise(&mut state, &mut send).await?;
        read_contact_noise(&mut state, &mut recv).await?;
    } else {
        read_contact_noise(&mut state, &mut recv).await?;
        write_contact_noise(&mut state, &mut send).await?;
    }

    if state.get_remote_static() != Some(&input.peer.static_x25519()[..]) {
        return Err(Error::ContactAuth);
    }
    let h = Zeroizing::new(state.get_handshake_hash().to_vec());
    let mut transport = state.into_transport_mode().map_err(contact_noise_err)?;

    // Hybrid PQ forward-secret + mutually authenticated step inside Noise KK's
    // authenticated transport (#38):
    //   I -> R: transport.write(ct_s_r (1088 B) || ek_eph_i (1184 B) || secret_i (32 B))
    //   R -> I: transport.write(ct_eph (1088 B) || ct_s_i (1088 B) || secret_r (32 B))
    let kem_ct_len = totaldrop_crypto::identity::KEM_CIPHERTEXT_SIZE;
    let kem_pk_len = totaldrop_crypto::identity::KEM_PUBLIC_SIZE;
    let flight1_len = kem_ct_len.saturating_add(kem_pk_len).saturating_add(32);
    let flight2_len = kem_ct_len.saturating_add(kem_ct_len).saturating_add(32);

    let (ss_combined, hybrid_input) = if initiator {
        let eph_kem =
            totaldrop_crypto::identity::EphemeralKemKey::generate().map_err(|_| Error::Random)?;
        let ek_eph_i = eph_kem.public();
        let (ct_s_r, ss_s_r_raw) =
            kem_encapsulate(input.peer.ml_kem_ek()).map_err(|_| Error::ContactAuth)?;
        let ss_s_r = Zeroizing::new(ss_s_r_raw);
        let mut secret_i = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut *secret_i).map_err(|_| Error::Random)?;

        let mut payload = Zeroizing::new(Vec::with_capacity(flight1_len));
        payload.extend_from_slice(&ct_s_r);
        payload.extend_from_slice(&ek_eph_i);
        payload.extend_from_slice(&*secret_i);

        let mut buf = vec![0u8; NOISE_MAX];
        let n = transport
            .write_message(&payload, &mut buf)
            .map_err(contact_noise_err)?;
        drop(payload);
        buf.truncate(n);
        write_frame(&mut send, &buf).await?;

        let msg = expect_frame(&mut recv, NOISE_MAX).await?;
        let mut rbuf = Zeroizing::new(vec![0u8; NOISE_MAX]);
        let rn = transport
            .read_message(&msg, &mut rbuf)
            .map_err(contact_noise_err)?;
        if rn != flight2_len {
            return Err(Error::ContactAuth);
        }
        let Some(ct_eph) = rbuf.get(..kem_ct_len) else {
            return Err(Error::ContactAuth);
        };
        let Some(ct_s_i) = rbuf.get(kem_ct_len..kem_ct_len.saturating_add(kem_ct_len)) else {
            return Err(Error::ContactAuth);
        };
        let Some(sr_slice) = rbuf.get(kem_ct_len.saturating_add(kem_ct_len)..flight2_len) else {
            return Err(Error::ContactAuth);
        };
        let mut secret_r = Zeroizing::new([0u8; 32]);
        secret_r.copy_from_slice(sr_slice);

        let ss_eph = Zeroizing::new(
            eph_kem
                .decapsulate(ct_eph)
                .map_err(|_| Error::ContactAuth)?,
        );
        drop(eph_kem);
        let ss_s_i = Zeroizing::new(
            input
                .keys
                .decapsulate(ct_s_i)
                .map_err(|_| Error::ContactAuth)?,
        );
        let ss_combined = Zeroizing::new(totaldrop_crypto::channel::combine_contact_kem_secrets(
            &ss_eph, &ss_s_r, &ss_s_i,
        ));

        let mut transcript = Zeroizing::new(Vec::with_capacity(
            h.len()
                .saturating_add(64)
                .saturating_add(ct_s_r.len())
                .saturating_add(ek_eph_i.len())
                .saturating_add(ct_eph.len())
                .saturating_add(ct_s_i.len()),
        ));
        transcript.extend_from_slice(&h);
        transcript.extend_from_slice(&*secret_i);
        transcript.extend_from_slice(&*secret_r);
        transcript.extend_from_slice(&ct_s_r);
        transcript.extend_from_slice(&ek_eph_i);
        transcript.extend_from_slice(ct_eph);
        transcript.extend_from_slice(ct_s_i);
        (ss_combined, transcript)
    } else {
        let msg = expect_frame(&mut recv, NOISE_MAX).await?;
        let mut rbuf = Zeroizing::new(vec![0u8; NOISE_MAX]);
        let rn = transport
            .read_message(&msg, &mut rbuf)
            .map_err(contact_noise_err)?;
        if rn != flight1_len {
            return Err(Error::ContactAuth);
        }
        let Some(ct_s_r) = rbuf.get(..kem_ct_len) else {
            return Err(Error::ContactAuth);
        };
        let Some(ek_eph_i) = rbuf.get(kem_ct_len..kem_ct_len.saturating_add(kem_pk_len)) else {
            return Err(Error::ContactAuth);
        };
        let Some(si_slice) = rbuf.get(kem_ct_len.saturating_add(kem_pk_len)..flight1_len) else {
            return Err(Error::ContactAuth);
        };
        let mut secret_i = Zeroizing::new([0u8; 32]);
        secret_i.copy_from_slice(si_slice);

        let ss_s_r = Zeroizing::new(
            input
                .keys
                .decapsulate(ct_s_r)
                .map_err(|_| Error::ContactAuth)?,
        );
        let (ct_eph, ss_eph_raw) = kem_encapsulate(ek_eph_i).map_err(|_| Error::ContactAuth)?;
        let ss_eph = Zeroizing::new(ss_eph_raw);
        let (ct_s_i, ss_s_i_raw) =
            kem_encapsulate(input.peer.ml_kem_ek()).map_err(|_| Error::ContactAuth)?;
        let ss_s_i = Zeroizing::new(ss_s_i_raw);

        let mut secret_r = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut *secret_r).map_err(|_| Error::Random)?;

        let mut payload = Zeroizing::new(Vec::with_capacity(flight2_len));
        payload.extend_from_slice(&ct_eph);
        payload.extend_from_slice(&ct_s_i);
        payload.extend_from_slice(&*secret_r);

        let mut buf = vec![0u8; NOISE_MAX];
        let n = transport
            .write_message(&payload, &mut buf)
            .map_err(contact_noise_err)?;
        drop(payload);
        buf.truncate(n);
        write_frame(&mut send, &buf).await?;

        let ss_combined = Zeroizing::new(totaldrop_crypto::channel::combine_contact_kem_secrets(
            &ss_eph, &ss_s_r, &ss_s_i,
        ));

        let mut transcript = Zeroizing::new(Vec::with_capacity(
            h.len()
                .saturating_add(64)
                .saturating_add(ct_s_r.len())
                .saturating_add(ek_eph_i.len())
                .saturating_add(ct_eph.len())
                .saturating_add(ct_s_i.len()),
        ));
        transcript.extend_from_slice(&h);
        transcript.extend_from_slice(&*secret_i);
        transcript.extend_from_slice(&*secret_r);
        transcript.extend_from_slice(ct_s_r);
        transcript.extend_from_slice(ek_eph_i);
        transcript.extend_from_slice(&ct_eph);
        transcript.extend_from_slice(&ct_s_i);
        (ss_combined, transcript)
    };

    let (k_i2r, k_r2i) = session_keys(&hybrid_input, &ss_combined);
    let (k_i2r, k_r2i) = (Zeroizing::new(k_i2r), Zeroizing::new(k_r2i));
    let verification = totaldrop_crypto::channel::verification_indices(&hybrid_input, &ss_combined);
    drop(hybrid_input);
    drop(ss_combined);
    drop(h);
    drop(transport);

    let (mut sealer, mut opener) = session(&k_i2r, &k_r2i, initiator);
    drop(k_i2r);
    drop(k_r2i);

    // Explicit key confirmation under the hybrid session keys.
    send_control(&mut sealer, &mut send, &Control::Confirm).await?;
    let confirm = expect_frame(&mut recv, MAX_FRAME).await?;
    let plain = Zeroizing::new(opener.open(&confirm).map_err(|_| Error::ContactAuth)?);
    if Control::decode(&plain)? != Control::Confirm {
        return Err(Error::ContactAuth);
    }

    let _ = send.set_priority(1);

    Ok(SecureChannel {
        sealer,
        opener,
        send,
        recv,
        verification,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::net::{SocketAddr, UdpSocket};

    use super::*;
    use crate::pairing::issue_certificate;
    use crate::transport::{EndpointKey, endpoint};

    async fn quic_pair() -> (
        quinn::Endpoint,
        quinn::Endpoint,
        quinn::Connection,
        quinn::Connection,
    ) {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let addr_b = sb.local_addr().unwrap();
        let (ea, _, _) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (eb, _, _) = endpoint(sb, &kb, &ka.public()).unwrap();
        let (ca, cb) = tokio::join!(
            async { ea.connect(addr_b, "totaldrop").unwrap().await.unwrap() },
            async { eb.accept().await.unwrap().await.unwrap() },
        );
        (ea, eb, ca, cb)
    }

    #[tokio::test]
    async fn handshake_succeeds_and_matches_verification_words() {
        let (_ea, _eb, ca, cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let cert_a = issue_certificate(&ka);
        let cert_b = issue_certificate(&kb);
        let psk = [0x42u8; 32];
        let mailbox_id = [0x11u8; 16];

        let (ra, rb) = tokio::join!(
            handshake(
                &ca,
                HandshakeInput {
                    keys: &ka,
                    peer: &cert_b,
                    psk,
                    mailbox_id,
                },
                true,
            ),
            handshake(
                &cb,
                HandshakeInput {
                    keys: &kb,
                    peer: &cert_a,
                    psk,
                    mailbox_id,
                },
                false,
            ),
        );
        let (mut ch_a, mut ch_b) = (ra.unwrap(), rb.unwrap());
        assert_eq!(ch_a.verification, ch_b.verification);

        send_control(&mut ch_a.sealer, &mut ch_a.send, &Control::Confirm)
            .await
            .unwrap();
        assert_eq!(
            recv_control(&mut ch_b.opener, &mut ch_b.recv)
                .await
                .unwrap(),
            Control::Confirm
        );
    }

    #[tokio::test]
    async fn handshake_rejects_wrong_psk() {
        let (_ea, _eb, ca, cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let cert_a = issue_certificate(&ka);
        let cert_b = issue_certificate(&kb);
        let mailbox_id = [0x22u8; 16];

        let (ra, rb) = tokio::join!(
            handshake(
                &ca,
                HandshakeInput {
                    keys: &ka,
                    peer: &cert_b,
                    psk: [0x01u8; 32],
                    mailbox_id,
                },
                true,
            ),
            handshake(
                &cb,
                HandshakeInput {
                    keys: &kb,
                    peer: &cert_a,
                    psk: [0x02u8; 32],
                    mailbox_id,
                },
                false,
            ),
        );
        assert!(matches!(rb, Err(Error::WrongCode)), "responder: {rb:?}");
        assert!(
            matches!(
                ra,
                Err(Error::WrongCode | Error::PeerLeft | Error::Protocol("stream ended early"))
            ),
            "initiator: {ra:?}"
        );
    }

    #[tokio::test]
    async fn handshake_rejects_mismatched_static_key() {
        let (_ea, _eb, ca, cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let other = DeviceKeys::generate().unwrap();
        let cert_a = issue_certificate(&ka);
        // Certificate carries a different Noise static key than `kb` uses.
        let mut wrong_cert_b = issue_certificate(&kb);
        wrong_cert_b.static_key = other.static_public();
        let psk = [0x33u8; 32];
        let mailbox_id = [0x44u8; 16];

        let (ra, rb) = tokio::join!(
            handshake(
                &ca,
                HandshakeInput {
                    keys: &ka,
                    peer: &wrong_cert_b,
                    psk,
                    mailbox_id,
                },
                true,
            ),
            handshake(
                &cb,
                HandshakeInput {
                    keys: &kb,
                    peer: &cert_a,
                    psk,
                    mailbox_id,
                },
                false,
            ),
        );
        assert!(matches!(ra, Err(Error::WrongCode)), "initiator: {ra:?}");
        assert!(
            matches!(
                rb,
                Err(Error::WrongCode | Error::PeerLeft | Error::Protocol("stream ended early"))
            ),
            "responder: {rb:?}"
        );
    }

    #[tokio::test]
    async fn handshake_times_out_against_silent_peer() {
        let (_ea, _eb, ca, _cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let cert_b = issue_certificate(&kb);
        // Responder never accepts the control stream or sends Noise bytes.
        let err = handshake_with_timeout(
            &ca,
            HandshakeInput {
                keys: &ka,
                peer: &cert_b,
                psk: [0x55u8; 32],
                mailbox_id: [0x66u8; 16],
            },
            true,
            std::time::Duration::from_millis(120),
        )
        .await
        .unwrap_err();
        assert_eq!(err.cause(), crate::error::Cause::TimedOut);
    }

    fn identity_of(keys: &DeviceKeys) -> totaldrop_proto::contact::ContactIdentity {
        totaldrop_proto::contact::ContactIdentity::Device {
            static_x25519: keys.static_public(),
            verifying_key: keys.signing_public(),
            ml_kem_ek: keys.kem_public(),
        }
    }

    #[tokio::test]
    async fn contact_handshake_succeeds_and_matches_verification_words() {
        let (_ea, _eb, ca, cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let id_a = identity_of(&ka);
        let id_b = identity_of(&kb);
        let nonce = [0x5Au8; 32];

        let (ra, rb) = tokio::join!(
            handshake_contact_send(
                &ca,
                ContactHandshakeInput {
                    keys: &ka,
                    peer: &id_b,
                    session_nonce: nonce,
                },
            ),
            handshake_contact_receive(
                &cb,
                ContactHandshakeInput {
                    keys: &kb,
                    peer: &id_a,
                    session_nonce: nonce,
                },
            ),
        );
        let (mut ch_a, mut ch_b) = (ra.unwrap(), rb.unwrap());
        assert_eq!(ch_a.verification, ch_b.verification);

        // Bidirectional AEAD control messages under derived Sealer/Opener.
        send_control(&mut ch_a.sealer, &mut ch_a.send, &Control::Confirm)
            .await
            .unwrap();
        assert_eq!(
            recv_control(&mut ch_b.opener, &mut ch_b.recv)
                .await
                .unwrap(),
            Control::Confirm
        );
        send_control(
            &mut ch_b.sealer,
            &mut ch_b.send,
            &Control::Cancel {
                transfer_id: [0u8; 16],
                reason: "done".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            recv_control(&mut ch_a.opener, &mut ch_a.recv)
                .await
                .unwrap(),
            Control::Cancel {
                transfer_id: [0u8; 16],
                reason: "done".into()
            }
        );
    }

    #[tokio::test]
    async fn contact_handshake_rejects_wrong_remote_static_key() {
        let (_ea, _eb, ca, cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let attacker = DeviceKeys::generate().unwrap();
        let id_a = identity_of(&ka);
        let wrong_id_b = totaldrop_proto::contact::ContactIdentity::Device {
            static_x25519: attacker.static_public(),
            verifying_key: kb.signing_public(),
            ml_kem_ek: kb.kem_public(),
        };
        let nonce = [0x6Bu8; 32];

        let (ra, rb) = tokio::join!(
            handshake_contact_send(
                &ca,
                ContactHandshakeInput {
                    keys: &ka,
                    peer: &wrong_id_b,
                    session_nonce: nonce,
                },
            ),
            handshake_contact_receive(
                &cb,
                ContactHandshakeInput {
                    keys: &kb,
                    peer: &id_a,
                    session_nonce: nonce,
                },
            ),
        );
        assert!(matches!(rb, Err(Error::ContactAuth)), "responder: {rb:?}");
        assert!(
            matches!(
                ra,
                Err(Error::ContactAuth | Error::Protocol("stream ended early"))
            ),
            "initiator: {ra:?}"
        );

        // Also test responder holding the wrong pinned static key for initiator.
        let (_ea2, _eb2, ca2, cb2) = quic_pair().await;
        let wrong_id_a = totaldrop_proto::contact::ContactIdentity::Device {
            static_x25519: attacker.static_public(),
            verifying_key: ka.signing_public(),
            ml_kem_ek: ka.kem_public(),
        };
        let id_b = identity_of(&kb);
        let (ra2, rb2) = tokio::join!(
            handshake_contact_send(
                &ca2,
                ContactHandshakeInput {
                    keys: &ka,
                    peer: &id_b,
                    session_nonce: nonce,
                },
            ),
            handshake_contact_receive(
                &cb2,
                ContactHandshakeInput {
                    keys: &kb,
                    peer: &wrong_id_a,
                    session_nonce: nonce,
                },
            ),
        );
        assert!(
            matches!(rb2, Err(Error::ContactAuth)),
            "responder2: {rb2:?}"
        );
        assert!(
            matches!(
                ra2,
                Err(Error::ContactAuth | Error::Protocol("stream ended early"))
            ),
            "initiator2: {ra2:?}"
        );
    }

    #[tokio::test]
    async fn contact_handshake_rejects_wrong_session_nonce() {
        let (_ea, _eb, ca, cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let id_a = identity_of(&ka);
        let id_b = identity_of(&kb);

        let (ra, rb) = tokio::join!(
            handshake_contact_send(
                &ca,
                ContactHandshakeInput {
                    keys: &ka,
                    peer: &id_b,
                    session_nonce: [0x01; 32],
                },
            ),
            handshake_contact_receive(
                &cb,
                ContactHandshakeInput {
                    keys: &kb,
                    peer: &id_a,
                    session_nonce: [0x02; 32],
                },
            ),
        );
        assert!(matches!(rb, Err(Error::ContactAuth)), "responder: {rb:?}");
        assert!(
            matches!(
                ra,
                Err(Error::ContactAuth | Error::Protocol("stream ended early"))
            ),
            "initiator: {ra:?}"
        );
    }

    #[tokio::test]
    async fn contact_handshake_rejects_tampered_kem_ciphertext() {
        let (_ea, _eb, ca, cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let id_a = identity_of(&ka);
        let id_b = identity_of(&kb);
        let nonce = [0x7Cu8; 32];

        // Malicious/corrupted initiator completes Noise_KK validly, then flips
        // 1 bit in the ML-KEM-768 ciphertext before sending inside Noise transport.
        let bad_initiator = async {
            let (mut send, mut recv) = ca.open_bi().await.unwrap();
            let params: snow::params::NoiseParams = NOISE_KK.parse().unwrap();
            let mut state = snow::Builder::new(params)
                .local_private_key(ka.static_secret())
                .unwrap()
                .remote_public_key(id_b.static_x25519())
                .unwrap()
                .prologue(&contact_prologue(&nonce))
                .unwrap()
                .build_initiator()
                .unwrap();
            write_contact_noise(&mut state, &mut send).await.unwrap();
            read_contact_noise(&mut state, &mut recv).await.unwrap();
            let h = state.get_handshake_hash().to_vec();
            let mut transport = state.into_transport_mode().unwrap();

            let eph_kem = totaldrop_crypto::identity::EphemeralKemKey::generate().unwrap();
            let ek_eph_i = eph_kem.public();
            let (mut ct_s_r, ss_s_r) = kem_encapsulate(id_b.ml_kem_ek()).unwrap();
            ct_s_r[0] ^= 0x01; // Flip 1 bit of ML-KEM ciphertext!
            let secret_i = [0x11u8; 32];
            let mut payload = Vec::new();
            payload.extend_from_slice(&ct_s_r);
            payload.extend_from_slice(&ek_eph_i);
            payload.extend_from_slice(&secret_i);
            let mut buf = vec![0u8; NOISE_MAX];
            let n = transport.write_message(&payload, &mut buf).unwrap();
            buf.truncate(n);
            write_frame(&mut send, &buf).await.unwrap();

            let msg = expect_frame(&mut recv, NOISE_MAX).await.unwrap();
            let mut rbuf = vec![0u8; NOISE_MAX];
            let rn = transport.read_message(&msg, &mut rbuf).unwrap();
            let kem_ct_len = totaldrop_crypto::identity::KEM_CIPHERTEXT_SIZE;
            assert_eq!(rn, kem_ct_len * 2 + 32);
            let ct_eph = &rbuf[..kem_ct_len];
            let ct_s_i = &rbuf[kem_ct_len..kem_ct_len * 2];
            let secret_r = &rbuf[kem_ct_len * 2..kem_ct_len * 2 + 32];
            let ss_eph = eph_kem.decapsulate(ct_eph).unwrap();
            let ss_s_i = ka.decapsulate(ct_s_i).unwrap();
            let ss_combined =
                totaldrop_crypto::channel::combine_contact_kem_secrets(&ss_eph, &ss_s_r, &ss_s_i);

            let mut hybrid_input = Vec::new();
            hybrid_input.extend_from_slice(&h);
            hybrid_input.extend_from_slice(&secret_i);
            hybrid_input.extend_from_slice(secret_r);
            hybrid_input.extend_from_slice(&ct_s_r);
            hybrid_input.extend_from_slice(&ek_eph_i);
            hybrid_input.extend_from_slice(ct_eph);
            hybrid_input.extend_from_slice(ct_s_i);
            let (k_i2r, k_r2i) = session_keys(&hybrid_input, &ss_combined);
            let (mut sealer, mut opener) = session(&k_i2r, &k_r2i, true);
            send_control(&mut sealer, &mut send, &Control::Confirm)
                .await
                .unwrap();
            let confirm = expect_frame(&mut recv, MAX_FRAME).await.unwrap();
            opener.open(&confirm).map_err(|_| Error::ContactAuth)
        };

        let (ra, rb) = tokio::join!(
            bad_initiator,
            handshake_contact_receive(
                &cb,
                ContactHandshakeInput {
                    keys: &kb,
                    peer: &id_a,
                    session_nonce: nonce,
                },
            ),
        );
        assert!(matches!(ra, Err(Error::ContactAuth)), "initiator: {ra:?}");
        assert!(matches!(rb, Err(Error::ContactAuth)), "responder: {rb:?}");
    }

    #[tokio::test]
    async fn contact_handshake_rejects_confirm_mismatch() {
        let (_ea, _eb, ca, cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let id_a = identity_of(&ka);
        let id_b = identity_of(&kb);
        let nonce = [0x8Du8; 32];

        // Initiator derives exact matching keys, but sends Control::Cancel
        // instead of Control::Confirm during key confirmation.
        let wrong_confirm = async {
            let (mut send, mut recv) = ca.open_bi().await.unwrap();
            let params: snow::params::NoiseParams = NOISE_KK.parse().unwrap();
            let mut state = snow::Builder::new(params)
                .local_private_key(ka.static_secret())
                .unwrap()
                .remote_public_key(id_b.static_x25519())
                .unwrap()
                .prologue(&contact_prologue(&nonce))
                .unwrap()
                .build_initiator()
                .unwrap();
            write_contact_noise(&mut state, &mut send).await.unwrap();
            read_contact_noise(&mut state, &mut recv).await.unwrap();
            let h = state.get_handshake_hash().to_vec();
            let mut transport = state.into_transport_mode().unwrap();

            let eph_kem = totaldrop_crypto::identity::EphemeralKemKey::generate().unwrap();
            let ek_eph_i = eph_kem.public();
            let (ct_s_r, ss_s_r) = kem_encapsulate(id_b.ml_kem_ek()).unwrap();
            let secret_i = [0x22u8; 32];
            let mut payload = Vec::new();
            payload.extend_from_slice(&ct_s_r);
            payload.extend_from_slice(&ek_eph_i);
            payload.extend_from_slice(&secret_i);
            let mut buf = vec![0u8; NOISE_MAX];
            let n = transport.write_message(&payload, &mut buf).unwrap();
            buf.truncate(n);
            write_frame(&mut send, &buf).await.unwrap();

            let msg = expect_frame(&mut recv, NOISE_MAX).await.unwrap();
            let mut rbuf = vec![0u8; NOISE_MAX];
            let rn = transport.read_message(&msg, &mut rbuf).unwrap();
            let kem_ct_len = totaldrop_crypto::identity::KEM_CIPHERTEXT_SIZE;
            assert_eq!(rn, kem_ct_len * 2 + 32);
            let ct_eph = &rbuf[..kem_ct_len];
            let ct_s_i = &rbuf[kem_ct_len..kem_ct_len * 2];
            let secret_r = &rbuf[kem_ct_len * 2..kem_ct_len * 2 + 32];
            let ss_eph = eph_kem.decapsulate(ct_eph).unwrap();
            let ss_s_i = ka.decapsulate(ct_s_i).unwrap();
            let ss_combined =
                totaldrop_crypto::channel::combine_contact_kem_secrets(&ss_eph, &ss_s_r, &ss_s_i);

            let mut hybrid_input = Vec::new();
            hybrid_input.extend_from_slice(&h);
            hybrid_input.extend_from_slice(&secret_i);
            hybrid_input.extend_from_slice(secret_r);
            hybrid_input.extend_from_slice(&ct_s_r);
            hybrid_input.extend_from_slice(&ek_eph_i);
            hybrid_input.extend_from_slice(ct_eph);
            hybrid_input.extend_from_slice(ct_s_i);
            let (k_i2r, k_r2i) = session_keys(&hybrid_input, &ss_combined);
            let (mut sealer, _opener) = session(&k_i2r, &k_r2i, true);
            send_control(
                &mut sealer,
                &mut send,
                &Control::Cancel {
                    transfer_id: [0u8; 16],
                    reason: "not confirm".into(),
                },
            )
            .await
            .unwrap();
        };

        let (_, rb) = tokio::join!(
            wrong_confirm,
            handshake_contact_receive(
                &cb,
                ContactHandshakeInput {
                    keys: &kb,
                    peer: &id_a,
                    session_nonce: nonce,
                },
            ),
        );
        assert!(matches!(rb, Err(Error::ContactAuth)), "responder: {rb:?}");
    }

    #[tokio::test]
    async fn contact_handshake_authenticates_initiator_static_pq_key() {
        // Simulate a quantum adversary who recovered Alice's X25519 static key
        // (and Ed25519 signing key) but does NOT possess Alice's ML-KEM-768
        // private key: responder's static PQ encapsulation to Alice's pinned
        // ml_kem_ek must reject the impersonator with Error::ContactAuth.
        let (_ea, _eb, ca, cb) = quic_pair().await;
        let ka = DeviceKeys::generate().unwrap();
        let kb = DeviceKeys::generate().unwrap();
        let id_a = identity_of(&ka);
        let id_b = identity_of(&kb);

        let mut forged_seeds = ka.to_seeds();
        forged_seeds.kem_seed[0] ^= 0xff;
        let forged_ka = DeviceKeys::from_device_seeds(&forged_seeds);
        let nonce = [0x9Eu8; 32];

        let (ra, rb) = tokio::join!(
            handshake_contact_send(
                &ca,
                ContactHandshakeInput {
                    keys: &forged_ka,
                    peer: &id_b,
                    session_nonce: nonce,
                },
            ),
            handshake_contact_receive(
                &cb,
                ContactHandshakeInput {
                    keys: &kb,
                    peer: &id_a,
                    session_nonce: nonce,
                },
            ),
        );
        assert!(matches!(ra, Err(Error::ContactAuth)), "initiator: {ra:?}");
        assert!(matches!(rb, Err(Error::ContactAuth)), "responder: {rb:?}");
    }
}
