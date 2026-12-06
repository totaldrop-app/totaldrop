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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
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
}
