// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! QUIC with raw public keys (spec section 6).
//!
//! Every transfer uses a fresh, single-use Ed25519 endpoint key on each side.
//! TLS 1.3 inside QUIC presents these keys as raw public keys (RFC 7250), and
//! each side accepts only the exact key the other announced in its
//! authenticated `HINTS`. This keeps relays and observers from linking
//! sessions and from reading transport metadata; the source of trust is
//! still the Noise handshake that runs inside.

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use ring::signature::KeyPair;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{
    CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, SubjectPublicKeyInfoDer,
    UnixTime,
};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::sign::CertifiedKey;
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};

use crate::error::{Error, Result};

/// ALPN for protocol version 0.
pub const ALPN: &[u8] = b"totaldrop/0";

/// Name sent in TLS; every TotalDrop connection uses the same one, so it
/// says nothing about who is connecting.
const SERVER_NAME: &str = "totaldrop";

/// DER prefix of an Ed25519 SubjectPublicKeyInfo (RFC 8410).
const ED25519_SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

fn spki(public: &[u8; 32]) -> Vec<u8> {
    let mut der = ED25519_SPKI_PREFIX.to_vec();
    der.extend_from_slice(public);
    der
}

fn provider() -> Arc<CryptoProvider> {
    // Outer QUIC TLS only; post-quantum confidentiality lives in Noise XXpsk3 + ML-KEM-768.
    // Switching to aws-lc-rs requires a dedicated decision record for cross-platform C/CMake (#851).
    #[allow(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

/// A single-use Ed25519 key identifying this side's QUIC endpoint.
pub struct EndpointKey {
    pkcs8: Vec<u8>,
    public: [u8; 32],
}

impl core::fmt::Debug for EndpointKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("EndpointKey(..)")
    }
}

impl Drop for EndpointKey {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.pkcs8);
    }
}

impl EndpointKey {
    /// Generate a fresh key.
    pub fn generate() -> Result<Self> {
        let rng = ring::rand::SystemRandom::new();
        let doc =
            ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| Error::Random)?;
        let pair =
            ring::signature::Ed25519KeyPair::from_pkcs8(doc.as_ref()).map_err(|_| Error::Random)?;
        let public: [u8; 32] = pair
            .public_key()
            .as_ref()
            .try_into()
            .map_err(|_| Error::Random)?;
        Ok(Self {
            pkcs8: doc.as_ref().to_vec(),
            public,
        })
    }

    /// The 32-byte public key announced in `HINTS`.
    pub fn public(&self) -> [u8; 32] {
        self.public
    }

    /// Sign `message`, to prove to a relay that this side holds the key.
    pub fn sign(&self, message: &[u8]) -> Result<[u8; 64]> {
        let pair =
            ring::signature::Ed25519KeyPair::from_pkcs8(&self.pkcs8).map_err(|_| Error::Random)?;
        pair.sign(message)
            .as_ref()
            .try_into()
            .map_err(|_| Error::Random)
    }

    fn certified(&self, provider: &CryptoProvider) -> Result<Arc<CertifiedKey>> {
        let der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.pkcs8.clone()));
        let signer = provider
            .key_provider
            .load_private_key(der)
            .map_err(|e| Error::Connect(e.to_string()))?;
        Ok(Arc::new(CertifiedKey::new(
            vec![CertificateDer::from(spki(&self.public))],
            signer,
        )))
    }
}

/// Accepts exactly one raw public key.
#[derive(Debug)]
struct Pinned {
    expected: Vec<u8>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl Pinned {
    fn new(peer: &[u8; 32], provider: &CryptoProvider) -> Self {
        Self {
            expected: spki(peer),
            algorithms: provider.signature_verification_algorithms,
        }
    }

    fn check(&self, presented: &CertificateDer<'_>, others: &[CertificateDer<'_>]) -> bool {
        others.is_empty() && presented.as_ref() == self.expected.as_slice()
    }

    fn verify13(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> core::result::Result<HandshakeSignatureValid, rustls::Error> {
        if dss.scheme != SignatureScheme::ED25519 || cert.as_ref() != self.expected.as_slice() {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::BadSignature,
            ));
        }
        rustls::crypto::verify_tls13_signature_with_raw_key(
            message,
            &SubjectPublicKeyInfoDer::from(cert.as_ref()),
            dss,
            &self.algorithms,
        )
    }
}

fn wrong_key() -> rustls::Error {
    rustls::Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure)
}

fn no_tls12() -> rustls::Error {
    rustls::Error::PeerIncompatible(rustls::PeerIncompatible::Tls12NotOffered)
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> core::result::Result<ServerCertVerified, rustls::Error> {
        if self.check(end_entity, intermediates) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(wrong_key())
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> core::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> core::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.verify13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

impl ClientCertVerifier for Pinned {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> core::result::Result<ClientCertVerified, rustls::Error> {
        if self.check(end_entity, intermediates) {
            Ok(ClientCertVerified::assertion())
        } else {
            Err(wrong_key())
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> core::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> core::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.verify13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

/// How much one stream may have in flight: 8 MiB.
const STREAM_WINDOW: u32 = 8 * 1024 * 1024;

/// How much one connection may have in flight, all streams together: 16 MiB.
pub(crate) const CONNECTION_WINDOW: u32 = 16 * 1024 * 1024;

fn transport_config() -> Arc<quinn::TransportConfig> {
    let mut t = quinn::TransportConfig::default();
    // One control stream; up to four data streams at a time (spec section 8),
    // with a little room for streams that are finishing.
    t.max_concurrent_bidi_streams(1u8.into());
    t.max_concurrent_uni_streams(8u8.into());
    // Room for several megabytes in flight, so a path with a long round
    // trip is not held to window / RTT: quinn's default of 1.25 MB per
    // stream allows one stream only about 4 MB/s at 300 ms over the relay
    // (#185). An honest client never has more than these windows in flight,
    // which also bounds what the relay holds for its connection; the
    // Cloudflare relay enforces a bound of its own with probes (#190).
    t.stream_receive_window(STREAM_WINDOW.into());
    t.receive_window(CONNECTION_WINDOW.into());
    t.send_window(u64::from(CONNECTION_WINDOW));
    // Often enough that a direct path that goes quiet stands out within
    // FALLBACK_SILENCE even with a few keep-alives lost (#185).
    t.keep_alive_interval(Some(Duration::from_secs(2)));
    if let Ok(idle) = quinn::IdleTimeout::try_from(Duration::from_secs(30)) {
        t.max_idle_timeout(Some(idle));
    }
    Arc::new(t)
}

/// How much the kernel may queue for the socket each way (#341).
///
/// A socket starts with the system's default (often about 200 KiB), which
/// can overflow when a fast sender's packets arrive in bursts faster than
/// the receiving app drains them; each packet dropped there counts as
/// congestion, and the sender halves its rate. This was the suspected cause
/// when a phone received at ~14 MB/s with 0.45 % loss on a 5 ms LAN, where
/// it sent at ~22 MB/s (7 Nov 2026). Linux grants 2 x min(request,
/// `net.core.rmem_max`); macOS and the BSDs refuse a request above their
/// limit, so smaller sizes are tried after it.
pub const SOCKET_BUFFER: usize = 4 * 1024 * 1024;

/// A UDP socket bound before `HINTS` are sent, so its port can be announced.
/// It is dual-stack, so the same port reaches the device over IPv4 and
/// IPv6 (#403); on a system without IPv6 it is a plain IPv4 socket.
pub fn bind_socket() -> Result<UdpSocket> {
    let socket = match dual_stack() {
        Ok(s) => s,
        Err(_) => UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0)))?,
    };
    widen(&socket);
    Ok(socket)
}

/// An IPv6 socket on every address that also takes IPv4. `IPV6_V6ONLY`
/// is cleared explicitly: Linux defaults to dual-stack, Windows and some
/// BSDs do not.
fn dual_stack() -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_only_v6(false)?;
    socket.bind(&SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, 0)).into())?;
    Ok(socket.into())
}

/// Ask for [`SOCKET_BUFFER`] each way, then for a half and a quarter of it
/// if the system refuses. When every size is refused the default stays,
/// which is slower but still works.
fn widen(socket: &UdpSocket) {
    let s = socket2::SockRef::from(socket);
    let sizes = [SOCKET_BUFFER, SOCKET_BUFFER / 2, SOCKET_BUFFER / 4];
    let _ = sizes.iter().any(|&n| s.set_recv_buffer_size(n).is_ok());
    let _ = sizes.iter().any(|&n| s.set_send_buffer_size(n).is_ok());
}

/// The addresses at which `socket` can likely be reached: loopback, the
/// IPv4 address of the interface that holds the default route, and on a
/// dual-stack socket the IPv6 address the system would send from (#403).
/// Finding these with an unconnected UDP `connect` sends no packet.
pub fn local_addresses(socket: &UdpSocket) -> Result<Vec<SocketAddr>> {
    let local = socket.local_addr()?;
    let port = local.port();
    let mut out = vec![SocketAddr::from(([127, 0, 0, 1], port))];
    // 192.0.2.1 is TEST-NET-1 (RFC 5737); nothing is sent to it.
    if let Some(ip) = source_for(SocketAddr::from(([192, 0, 2, 1], 9)))
        && !ip.is_unspecified()
        && !ip.is_loopback()
    {
        out.push(SocketAddr::new(ip, port));
    }
    // 2001:db8::1 is in the documentation prefix (RFC 3849).
    let doc = std::net::Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1);
    if local.is_ipv6()
        && let Some(std::net::IpAddr::V6(ip)) = source_for(SocketAddr::from((doc, 9)))
        && announceable_v6(ip)
    {
        out.push(SocketAddr::new(ip.into(), port));
    }
    Ok(out)
}

/// Whether this device should dial `target` (#403). Not addresses in
/// `0.0.0.0/8`, RFC 1112 reserved `240.0.0.0/4` (which covers both
/// `255.255.255.255` and [`crate::path::RELAY_PEER`]), or IPv4-compatible IPv6
/// ones (`::a.b.c.d`), which name no peer; not multicast ones (#450: a peer's
/// `HINTS` must not make this device send to every device on the LAN); not
/// IPv6 link-local ones, which need an interface scope that `HINTS` do not
/// carry; and for IPv6, only when the system would send from an address
/// [`announceable_v6`] accepts: dialling from a hardware (EUI-64) address
/// would show the peer the very address this device keeps out of its own
/// `HINTS`.
pub fn dialable(target: SocketAddr) -> bool {
    match target.ip() {
        std::net::IpAddr::V4(ip) => {
            !(ip.octets()[0] == 0 || ip.octets()[0] >= 240 || ip.is_multicast())
        }
        std::net::IpAddr::V6(ip)
            if ip.is_multicast()
                || (!ip.is_loopback() && ip.segments()[..6].iter().all(|s| *s == 0)) =>
        {
            false
        }
        std::net::IpAddr::V6(ip) => {
            ip.is_loopback()
                || (announceable_v6(ip)
                    && matches!(source_for(target), Some(std::net::IpAddr::V6(src)) if src.is_loopback() || announceable_v6(src)))
        }
    }
}

/// The address this device would send to `target` from, if it has a route.
fn source_for(target: SocketAddr) -> Option<std::net::IpAddr> {
    let any: SocketAddr = if target.is_ipv4() {
        SocketAddr::from(([0, 0, 0, 0], 0))
    } else {
        SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, 0))
    };
    let probe = UdpSocket::bind(any).ok()?;
    probe.connect(target).ok()?;
    Some(probe.local_addr().ok()?.ip())
}

/// Whether an IPv6 address may go into `HINTS`: one another device can
/// reach (not loopback, unspecified, link-local, which needs an interface
/// scope, or IPv4-mapped), and not one built from the network card's
/// hardware address (modified EUI-64, `…:xxff:fexx:…`), which stays the
/// same on every network and would let a peer recognise the device from
/// one transfer to the next.
///
/// The address is the one the system picks as its source. Android, iOS,
/// macOS and Windows use temporary addresses (RFC 8981) by default, and so
/// pick one that changes over time. Linux picks a temporary address only
/// where they are turned on (`use_tempaddr` 2, as NetworkManager does on
/// many distributions); otherwise it picks a stable-privacy address (RFC
/// 7217), which stays the same on one network, so two transfers from the
/// same network can be linked to each other by their address, as with a
/// public IPv4 address. Choosing among the interface's addresses
/// ourselves is #405. Either way the first 64 bits name the network line,
/// as a public IPv4 address does.
pub fn announceable_v6(ip: std::net::Ipv6Addr) -> bool {
    let o = ip.octets();
    let link_local = ip.segments().first().is_some_and(|s| s & 0xffc0 == 0xfe80);
    let eui64 = o.get(11) == Some(&0xff) && o.get(12) == Some(&0xfe);
    !(ip.is_loopback()
        || ip.is_unspecified()
        || link_local
        || ip.to_ipv4_mapped().is_some()
        || eui64)
}

/// One QUIC endpoint per side that both listens and dials. Each direction
/// accepts only the peer's announced endpoint key, and each side presents its
/// own, so the connection is equally authenticated whichever side opened it.
/// A firewall in front of either device then still leaves one way through.
///
/// The endpoint can also reach the peer through a relay at
/// [`RELAY_PEER`](crate::path::RELAY_PEER); the returned pipes connect it to a
/// relay link (see [`crate::relay::spawn`]), and the returned
/// [`Fallback`](crate::path::Fallback) moves a direct connection onto it.
pub fn endpoint(
    socket: UdpSocket,
    own: &EndpointKey,
    peer: &[u8; 32],
) -> Result<(
    quinn::Endpoint,
    crate::path::RelayPipes,
    crate::path::Fallback,
)> {
    endpoint_for(socket, own, peer, false)
}

/// Like [`endpoint`], initializing [`PathSocket`](crate::path::PathSocket) in
/// `RelayOnly` mode before `EndpointDriver` starts when `relay_only` is set so
/// pre-queued or unsolicited direct UDP packets never trigger a reply (T6).
pub(crate) fn endpoint_for(
    socket: UdpSocket,
    own: &EndpointKey,
    peer: &[u8; 32],
    relay_only: bool,
) -> Result<(
    quinn::Endpoint,
    crate::path::RelayPipes,
    crate::path::Fallback,
)> {
    let runtime = quinn::default_runtime().ok_or(Error::Connect("no async runtime".into()))?;
    let inner = runtime.wrap_udp_socket(socket)?;
    endpoint_on(inner, own, peer, relay_only)
}

/// [`endpoint`] on a socket that is already wrapped for quinn.
fn endpoint_on(
    inner: Arc<dyn quinn::AsyncUdpSocket>,
    own: &EndpointKey,
    peer: &[u8; 32],
    relay_only: bool,
) -> Result<(
    quinn::Endpoint,
    crate::path::RelayPipes,
    crate::path::Fallback,
)> {
    let provider = provider();

    let mut server_tls = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| Error::Connect(e.to_string()))?
        .with_client_cert_verifier(Arc::new(Pinned::new(peer, &provider)))
        .with_cert_resolver(Arc::new(
            rustls::server::AlwaysResolvesServerRawPublicKeys::new(own.certified(&provider)?),
        ));
    server_tls.alpn_protocols = vec![ALPN.to_vec()];
    let server_crypto = Arc::new(
        QuicServerConfig::try_from(server_tls).map_err(|e| Error::Connect(e.to_string()))?,
    );
    let mut server = quinn::ServerConfig::with_crypto(server_crypto);
    server.transport_config(transport_config());
    let mut probe_server = server.clone();
    probe_server.migration(false);

    let mut client_tls = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| Error::Connect(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned::new(peer, &provider)))
        .with_client_cert_resolver(Arc::new(
            rustls::client::AlwaysResolvesClientRawPublicKeys::new(own.certified(&provider)?),
        ));
    client_tls.alpn_protocols = vec![ALPN.to_vec()];
    // No session tickets or 0-RTT: every connection is fresh and unlinkable.
    client_tls.resumption = rustls::client::Resumption::disabled();
    let client_crypto =
        QuicClientConfig::try_from(client_tls).map_err(|e| Error::Connect(e.to_string()))?;
    let mut client = quinn::ClientConfig::new(Arc::new(client_crypto));
    client.transport_config(transport_config());

    let runtime = quinn::default_runtime().ok_or(Error::Connect("no async runtime".into()))?;
    let reset_tokens = crate::path::ResetTokens::new()?;
    let (socket, pipes, fallback) =
        crate::path::PathSocket::with_options(inner, reset_tokens.clone(), relay_only);
    fallback.set_probe_server(Arc::new(probe_server));
    let mut ep_config = quinn::EndpointConfig::new(reset_tokens);
    ep_config.cid_generator(|| Box::new(crate::path::FixedCidGenerator));
    let mut endpoint =
        quinn::Endpoint::new_with_abstract_socket(ep_config, Some(server), socket, runtime)?;
    endpoint.set_default_client_config(client);
    Ok((endpoint, pipes, fallback))
}

/// Close `conn` with application reason `"stopped"`, finishing the closing
/// watch on `fallback` so post-drain packets from an unacknowledged peer
/// receive the saved `CONNECTION_CLOSE` instead of a stateless reset (#512,
/// #555).
pub(crate) fn close_stopped(
    conn: &quinn::Connection,
    fallback: Option<&crate::path::Fallback>,
    unheard: bool,
) {
    if let Some(fallback) = fallback {
        let arm = unheard && conn.close_reason().is_none();
        fallback.finish_closing(arm, conn.remote_address());
    }
    conn.close(0u32.into(), b"stopped");
}

/// The next incoming connection whose handshake completes; the pinned key
/// check inside TLS turns away anyone else. With `relay_only`, a connection
/// that did not come through the relay is closed too: in privacy mode this
/// side announced no address, and a peer that dials one anyway must not get
/// a direct path that confirms it.
async fn accept_one(endpoint: &quinn::Endpoint, relay_only: bool) -> Result<quinn::Connection> {
    loop {
        let incoming = endpoint
            .accept()
            .await
            .ok_or(Error::Connect(crate::error::msg::ENDPOINT_CLOSED.into()))?;
        if relay_only && !crate::path::is_relay(incoming.remote_address()) {
            incoming.refuse();
            continue;
        }
        if let Ok(conn) = incoming.await {
            return Ok(conn);
        }
    }
}

/// How long the side that normally waits holds back before it also dials,
/// so the usual direction wins when both work.
const REVERSE_DELAY: Duration = Duration::from_millis(400);

/// How long direct addresses get before the relay is contacted and tried as
/// well, so a working direct path wins and the relay never hears of it.
const RELAY_DELAY: Duration = Duration::from_millis(1200);

/// Where the other device can be reached.
#[derive(Debug, Clone, Default)]
pub struct Paths {
    /// Addresses from its `HINTS`, tried directly.
    pub direct: Vec<SocketAddr>,
    /// The relay link to it, if there is one. It is opened only when the
    /// relay attempt starts.
    pub relay: Option<crate::relay::Gate>,
    /// Privacy mode on this side: accept only connections through the relay.
    pub relay_only: bool,
}

impl Paths {
    fn is_empty(&self) -> bool {
        self.direct.is_empty() && self.relay.is_none()
    }
}

/// The receiver's connection: it dials the sender and, at the same time,
/// accepts the sender dialling it. The first connection that comes up is the
/// one; the receiver then opens the control stream on it, which tells the
/// sender which connection was chosen.
pub async fn receiver_connection(
    endpoint: &quinn::Endpoint,
    sender: &Paths,
    wait: Duration,
) -> Result<quinn::Connection> {
    let dial = async {
        match connect_any(endpoint, sender).await {
            Ok(conn) => Ok(conn),
            // Keep waiting for the other direction.
            Err(e) => {
                tokio::time::sleep(wait).await;
                Err(e)
            }
        }
    };
    let result = tokio::time::timeout(wait, async {
        tokio::select! {
            r = dial => r,
            r = accept_one(endpoint, sender.relay_only) => r,
        }
    })
    .await;
    match result {
        Ok(r) => r,
        Err(_) => Err(Error::Connect(crate::error::msg::NO_CONNECTION.into())),
    }
}

/// The sender's connection and the control stream the receiver opened on it.
/// The sender accepts the receiver dialling in and, a moment later, also
/// dials the receiver. Whichever connection carries the receiver's control
/// stream is the one; the others are closed.
pub async fn sender_connection(
    endpoint: &quinn::Endpoint,
    receiver: &Paths,
    wait: Duration,
) -> Result<(quinn::Connection, quinn::SendStream, quinn::RecvStream)> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<quinn::Connection>();
    let mut sources = tokio::task::JoinSet::new();
    let connected = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // The relay link opens on the sender's own clock: at once with no direct
    // address, otherwise after RELAY_DELAY, and not at all once a
    // connection has come up and been chosen. The dial below only tries the
    // relay path.
    let mut dial = receiver.clone();
    if let Some(gate) = receiver.relay.clone() {
        let delay = if receiver.direct.is_empty() {
            Duration::ZERO
        } else {
            RELAY_DELAY
        };
        let connected = connected.clone();
        sources.spawn(async move {
            tokio::time::sleep(delay).await;
            // A connection came up but was not chosen yet: give it time, then
            // fall back to the relay if it still has not carried the control
            // stream. This task is aborted as soon as one is chosen.
            if connected.load(std::sync::atomic::Ordering::SeqCst) {
                tokio::time::sleep(RELAY_DELAY).await;
            }
            gate.open();
        });
        dial.relay = Some(crate::relay::Gate::default());
    }
    {
        let (endpoint, tx) = (endpoint.clone(), tx.clone());
        let relay_only = receiver.relay_only;
        sources.spawn(async move {
            while let Ok(conn) = accept_one(&endpoint, relay_only).await {
                if tx.send(conn).is_err() {
                    break;
                }
            }
        });
    }
    if !receiver.is_empty() {
        let endpoint = endpoint.clone();
        sources.spawn(async move {
            tokio::time::sleep(REVERSE_DELAY).await;
            if let Ok(conn) = connect_any(&endpoint, &dial).await {
                let _ = tx.send(conn);
            }
        });
    } else {
        drop(tx);
    }

    let mut waiting = tokio::task::JoinSet::new();
    let mut open: Vec<quinn::Connection> = Vec::new();
    let chosen = tokio::time::timeout(wait, async {
        loop {
            tokio::select! {
                Some(conn) = rx.recv() => {
                    connected.store(true, std::sync::atomic::Ordering::SeqCst);
                    open.push(conn.clone());
                    waiting.spawn(async move {
                        conn.accept_bi().await.map(|(s, r)| (conn, s, r))
                    });
                }
                Some(done) = waiting.join_next(), if !waiting.is_empty() => {
                    if let Ok(Ok(found)) = done {
                        return Some(found);
                    }
                }
                else => return None,
            }
        }
    })
    .await;
    sources.abort_all();
    waiting.abort_all();
    match chosen {
        Ok(Some((conn, send, recv))) => {
            for other in open.iter().filter(|c| c.stable_id() != conn.stable_id()) {
                other.close(0u32.into(), b"another path won");
            }
            Ok((conn, send, recv))
        }
        _ => Err(Error::Connect(
            crate::error::msg::RECEIVER_DID_NOT_CONNECT.into(),
        )),
    }
}

/// How long one handshake attempt may take.
const HANDSHAKE: Duration = Duration::from_secs(10);

/// How often a fresh handshake attempt starts on a path that has not
/// answered yet, while the earlier ones go on.
const ATTEMPT: Duration = Duration::from_secs(4);

/// Try every path at once, a little staggered and the relay last, and keep
/// the first connection whose handshake completes. Each path is tried again
/// and again until the caller gives up: QUIC waits longer and longer
/// between resending an unanswered handshake packet, so a path that starts
/// working late (a relay link that connects on its second try, a NAT
/// mapping that opens) would otherwise go unnoticed for many seconds
/// (#185). A fresh attempt sends its first packet at once.
pub async fn connect_any(endpoint: &quinn::Endpoint, paths: &Paths) -> Result<quinn::Connection> {
    if paths.is_empty() {
        return Err(Error::Connect(
            crate::error::msg::NO_ADDRESS_ANNOUNCED.into(),
        ));
    }
    let mut targets: Vec<(SocketAddr, Duration, Option<crate::relay::Gate>)> = paths
        .direct
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let i = u64::try_from(i).unwrap_or(0);
            (*a, Duration::from_millis(150u64.saturating_mul(i)), None)
        })
        .collect();
    if let Some(gate) = &paths.relay {
        let delay = if paths.direct.is_empty() {
            Duration::ZERO
        } else {
            RELAY_DELAY
        };
        targets.push((crate::path::RELAY_PEER, delay, Some(gate.clone())));
    }
    let mut attempts = tokio::task::JoinSet::new();
    for (addr, delay, gate) in targets {
        let endpoint = endpoint.clone();
        attempts.spawn(async move {
            tokio::time::sleep(delay).await;
            // Only now, with no direct connection yet, contact the relay.
            // Datagrams wait in the pipes until the link is up.
            if let Some(gate) = gate {
                gate.open();
            }
            keep_dialling(&endpoint, addr).await
        });
    }
    let mut last = Error::Connect(crate::error::msg::NO_ADDRESS_ANSWERED.into());
    while let Some(joined) = attempts.join_next().await {
        match joined {
            Ok(Ok(conn)) => {
                attempts.abort_all();
                return Ok(conn);
            }
            Ok(Err(e)) => last = e,
            Err(_) => {}
        }
    }
    Err(last)
}

/// Dial `addr`, starting a fresh attempt every [`ATTEMPT`] until one
/// completes. Returns an error only when the address cannot be dialled at
/// all, for example an IPv6 address on an IPv4 socket.
async fn keep_dialling(endpoint: &quinn::Endpoint, addr: SocketAddr) -> Result<quinn::Connection> {
    let mut tries = tokio::task::JoinSet::new();
    let mut next = tokio::time::Instant::now();
    loop {
        tokio::select! {
            () = tokio::time::sleep_until(next) => {
                let connecting = endpoint
                    .connect(addr, SERVER_NAME)
                    .map_err(|e| Error::Connect(e.to_string()))?;
                tries.spawn(async move {
                    tokio::time::timeout(HANDSHAKE, connecting).await.ok()?.ok()
                });
                next = next.checked_add(ATTEMPT).unwrap_or(next);
            }
            // Match inside: a pattern here that did not match would switch
            // this branch off until the next fresh try, and a later try's
            // success would wait for it.
            Some(done) = tries.join_next(), if !tries.is_empty() => {
                if let Ok(Some(conn)) = done {
                    return Ok(conn);
                }
            }
        }
    }
}

mod migration {
    use super::SERVER_NAME;
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::time::Duration;

    /// Which side of a relayed connection drives the direct-path migration
    /// commit handshake (#32). Matches the initial connection race: the receiver
    /// (`Initiator`) opens the migration stream on its chosen direct probe, and
    /// the sender (`Responder`) accepts it on whichever probe carries it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum MigrateRole {
        /// Receiver: opens the commit stream on the first direct probe that comes up.
        Initiator,
        /// Sender: accepts the commit stream across open direct probes and closes
        /// losing probes once one commits.
        Responder,
    }

    /// Timing parameters for probing direct paths while a transfer runs over the
    /// relay (#32).
    #[derive(Debug, Clone, Copy)]
    pub(crate) struct MigrateSchedule {
        /// Wait before the first direct probe dial, and starting backoff between
        /// rounds.
        pub(crate) first: Duration,
        /// Longest wait between direct probe rounds.
        pub(crate) max: Duration,
        /// How long one direct probe QUIC handshake may take.
        pub(crate) handshake: Duration,
        /// How long each phase of the 4-step commit exchange on an established
        /// probe may take.
        pub(crate) sync: Duration,
    }

    /// Default direct-path probing schedule for relayed transfers (#32): probes
    /// start after 2 seconds and double up to 30 seconds so a direct path that
    /// opens soon is caught promptly without waking the radio often during a long
    /// relay-only transfer.
    pub(crate) const MIGRATE_SCHEDULE: MigrateSchedule = MigrateSchedule {
        first: Duration::from_secs(2),
        max: Duration::from_secs(30),
        handshake: Duration::from_secs(4),
        sync: Duration::from_secs(3),
    };

    /// Fixed 4-byte markers exchanged on a direct probe's single bidirectional
    /// stream to synchronize the [`PathSocket`](crate::path::PathSocket)
    /// switchover (#32). `MIGRATE_REQ` and `MIGRATE_ACK` each carry a 32-byte
    /// dual TLS 1.3 exporter channel binding (derived via BLAKE3 from both
    /// `main_conn` and `probe` RFC 8446 exporters with direction-specific domain
    /// contexts), followed by a 1-byte count (`1..=MAX_RELAY_TX_DCIDS`) and
    /// `count * 8` bytes holding the sender's non-evicting set of outgoing 1-RTT
    /// `RELAY_PEER` destination CIDs. This cryptographically binds the probe
    /// stream (and its subsequent `TDG0` / `TDO0` commit) to the exact relayed
    /// `main_conn` session without trusting any unauthenticated wire or relay
    /// frame. `MIGRATE_OK` confirms the responder's commit over the reliable QUIC
    /// stream so transient packet loss recovers via QUIC retransmission; if
    /// `TDO0` is lost past `sync`, the initiator's `AcceptGuard` reverts to
    /// `Relay` while the responder's `Fallback::watch` recovers onto the parked
    /// relay after `silence`. All four markers
    /// start with `'T'` (`0x54`), so an older peer's `framing::read_frame` (16 MiB
    /// cap) can never accept them as a transfer control frame.
    pub(super) use totaldrop_proto::quic::{
        MIGRATE_ACK, MIGRATE_BINDING_LEN, MIGRATE_GO, MIGRATE_HEADER_LEN, MIGRATE_OK, MIGRATE_REQ,
    };

    /// RFC 8446 / RFC 5705 TLS 1.3 exporter labels binding a direct migration
    /// probe to the exact relayed `main_conn` session via
    /// [`totaldrop_crypto::Purpose::MigrateReq`] and
    /// [`totaldrop_crypto::Purpose::MigrateAck`] (#32).
    pub(super) const MIGRATE_MAIN_EXPORTER_LABEL: &[u8] = b"EXPORTER-totaldrop-td0-migrate-main-v0";
    pub(super) const MIGRATE_PROBE_EXPORTER_LABEL: &[u8] =
        b"EXPORTER-totaldrop-td0-migrate-probe-v0";

    pub(super) fn migrate_binding(
        main_conn: &quinn::Connection,
        probe: &quinn::Connection,
        purpose: totaldrop_crypto::Purpose,
    ) -> Option<[u8; MIGRATE_BINDING_LEN]> {
        let mut material = zeroize::Zeroizing::new([0u8; 64]);
        let (main_exp, probe_exp) = material.split_at_mut(32);
        main_conn
            .export_keying_material(main_exp, MIGRATE_MAIN_EXPORTER_LABEL, b"")
            .ok()?;
        probe
            .export_keying_material(probe_exp, MIGRATE_PROBE_EXPORTER_LABEL, b"")
            .ok()?;
        Some(totaldrop_crypto::derive_key(purpose, &*material))
    }

    pub(super) fn encode_migrate_dcids(
        tag: [u8; 4],
        binding: &[u8; MIGRATE_BINDING_LEN],
        dcids: &crate::path::MainDcids,
    ) -> std::result::Result<Vec<u8>, totaldrop_proto::quic::MigrateCodecError> {
        totaldrop_proto::quic::encode_migrate_dcids(tag, binding, dcids.as_slice())
    }

    pub(super) fn decode_migrate_dcids_header(
        hdr: &[u8; MIGRATE_HEADER_LEN],
        expected_tag: [u8; 4],
        expected_binding: &[u8; MIGRATE_BINDING_LEN],
    ) -> Option<usize> {
        let parsed = totaldrop_proto::quic::decode_migrate_dcids_header(hdr, expected_tag).ok()?;
        // Constant-time comparison via `blake3::Hash::PartialEq`.
        if blake3::Hash::from(parsed.binding) != blake3::Hash::from(*expected_binding) {
            return None;
        }
        Some(parsed.count)
    }

    pub(super) fn decode_migrate_dcids_body(
        body: &[u8],
        expected_count: usize,
    ) -> Option<crate::path::MainDcids> {
        let parsed = totaldrop_proto::quic::decode_migrate_dcids_body(body, expected_count).ok()?;
        let mut out = crate::path::MainDcids::empty();
        for id in parsed {
            out.insert(id);
        }
        (!out.is_empty()).then_some(out)
    }

    pub(super) async fn read_migrate_dcids(
        recv: &mut quinn::RecvStream,
        expected_tag: [u8; 4],
        expected_binding: &[u8; MIGRATE_BINDING_LEN],
        io_err: &'static [u8],
    ) -> std::result::Result<crate::path::MainDcids, &'static [u8]> {
        let mut hdr = [0u8; MIGRATE_HEADER_LEN];
        recv.read_exact(&mut hdr).await.map_err(|_| io_err)?;
        let count = decode_migrate_dcids_header(&hdr, expected_tag, expected_binding)
            .ok_or(&b"unexpected"[..])?;
        let byte_len = count.saturating_mul(crate::path::QUIC_CID_LEN);
        let mut body = [0u8; crate::path::MAX_RELAY_TX_DCIDS * crate::path::QUIC_CID_LEN];
        let slice = body.get_mut(..byte_len).ok_or(&b"unexpected"[..])?;
        recv.read_exact(slice).await.map_err(|_| io_err)?;
        decode_migrate_dcids_body(slice, count).ok_or(&b"unexpected"[..])
    }

    /// Maximum concurrent in-flight probe handshakes or unchosen direct probe
    /// connections held while waiting to migrate (#32).
    pub(super) const MAX_OPEN_PROBES: usize = 8;

    /// Inputs to [`spawn_migration`] (#32).
    pub(crate) struct Migration {
        pub(crate) endpoint: quinn::Endpoint,
        pub(crate) conn: quinn::Connection,
        pub(crate) direct: Vec<SocketAddr>,
        pub(crate) relay_only: bool,
        pub(crate) fallback: crate::path::Fallback,
        pub(crate) parker: Option<crate::relay::Parker>,
        pub(crate) gate: crate::relay::Gate,
        pub(crate) role: MigrateRole,
        pub(crate) schedule: MigrateSchedule,
        pub(crate) silence: Duration,
        pub(crate) network_change: Option<crate::path::NetworkChange>,
    }

    /// Probe for a direct path on a relayed connection and, once migrated, watch
    /// the direct path so a later drop moves back onto the parked relay (#32,
    /// #185).
    pub(crate) fn spawn_migration(m: Migration) -> tokio::task::JoinHandle<()> {
        if m.relay_only {
            m.fallback.set_relay_only();
            m.endpoint.set_server_config(None);
            return tokio::spawn(async {});
        }
        if !crate::path::is_relay(m.conn.remote_address()) {
            return tokio::spawn(async {});
        }
        m.fallback.start_relay();
        if let Some(probe_server) = m.fallback.probe_server() {
            m.endpoint
                .set_server_config(Some(probe_server.as_ref().clone()));
        }
        tokio::spawn(async move {
            let Migration {
                endpoint,
                conn,
                direct,
                relay_only: _,
                fallback,
                parker,
                gate,
                role,
                schedule,
                silence,
                network_change,
            } = m;
            let ctx = MigrateContext {
                endpoint: &endpoint,
                conn: &conn,
                direct: &direct,
                fallback: &fallback,
                parker: parker.as_ref(),
                schedule,
            };
            let migrated = migrate_to_direct(&ctx, role).await;
            endpoint.set_server_config(None);
            if migrated.is_some() && conn.close_reason().is_none() {
                // Subscribe only after migration commits so an earlier network
                // change signal cannot move the newly established path.
                fallback
                    .watch_with(conn, gate, silence, network_change)
                    .await;
            }
        })
    }

    struct MigrateContext<'a> {
        endpoint: &'a quinn::Endpoint,
        conn: &'a quinn::Connection,
        direct: &'a [SocketAddr],
        fallback: &'a crate::path::Fallback,
        parker: Option<&'a crate::relay::Parker>,
        schedule: MigrateSchedule,
    }

    /// Reverts `PathState::RelayAcceptingDirect` back to `PathState::Relay` if a
    /// commit handshake fails, times out, or is cancelled before
    /// [`AcceptGuard::commit`] runs (#32).
    struct AcceptGuard<'a> {
        fallback: &'a crate::path::Fallback,
        peer: SocketAddr,
        active: bool,
    }

    impl<'a> AcceptGuard<'a> {
        fn enter(
            fallback: &'a crate::path::Fallback,
            peer: SocketAddr,
            dcids: crate::path::MainDcids,
        ) -> Option<Self> {
            fallback.accept_direct_upgrade(peer, dcids).then_some(Self {
                fallback,
                peer,
                active: true,
            })
        }

        fn commit(mut self) -> bool {
            self.active = false;
            self.fallback.finish_direct_upgrade(self.peer)
        }
    }

    impl Drop for AcceptGuard<'_> {
        fn drop(&mut self) {
            if self.active {
                self.fallback.revert_direct_upgrade(self.peer);
            }
        }
    }

    async fn migrate_to_direct(ctx: &MigrateContext<'_>, role: MigrateRole) -> Option<SocketAddr> {
        let run = async {
            match role {
                MigrateRole::Initiator => migrate_as_initiator(ctx).await,
                MigrateRole::Responder => migrate_as_responder(ctx).await,
            }
        };
        tokio::select! {
            biased;
            _ = ctx.conn.closed() => None,
            migrated = run => migrated,
        }
    }

    fn deliver_probe(
        tx: &tokio::sync::mpsc::Sender<quinn::Connection>,
        conn: quinn::Connection,
    ) -> bool {
        match tx.try_send(conn) {
            Ok(()) => true,
            Err(tokio::sync::mpsc::error::TrySendError::Full(conn)) => {
                conn.close(0u32.into(), b"busy");
                true
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(conn)) => {
                conn.close(0u32.into(), b"done");
                false
            }
        }
    }

    /// Spawn direct-path accept and periodic dial tasks into `sources`, delivering
    /// completed direct QUIC connections (pinned to the peer's single-use endpoint
    /// key by `endpoint`) over `tx`. Incoming probes are accepted explicitly with
    /// `probe_server` (`migration(false)`) so an active probe can never be
    /// migrated onto `RELAY_PEER` or a spoofed address, unvalidated probes are
    /// answered with a stateless QUIC Retry before allocating an `in_flight`
    /// slot (#920), and `RELAY_PEER` is filtered out of `direct` before dialing
    /// (#32).
    pub(super) fn spawn_direct_sources(
        sources: &mut tokio::task::JoinSet<()>,
        endpoint: &quinn::Endpoint,
        probe_server: Option<Arc<quinn::ServerConfig>>,
        direct: &[SocketAddr],
        schedule: MigrateSchedule,
        tx: tokio::sync::mpsc::Sender<quinn::Connection>,
    ) {
        {
            let endpoint = endpoint.clone();
            let tx = tx.clone();
            sources.spawn(async move {
                let mut in_flight = tokio::task::JoinSet::new();
                loop {
                    tokio::select! {
                        incoming = endpoint.accept(), if in_flight.len() < MAX_OPEN_PROBES => {
                            let Some(incoming) = incoming else {
                                break;
                            };
                            if crate::path::is_relay(incoming.remote_address()) {
                                incoming.refuse();
                                continue;
                            }
                            let Some(server) = probe_server.clone() else {
                                incoming.refuse();
                                continue;
                            };
                            if !incoming.remote_address_validated() {
                                if let Err(err) = incoming.retry() {
                                    err.into_incoming().refuse();
                                }
                                continue;
                            }
                            let handshake = schedule.handshake;
                            in_flight.spawn(async move {
                                let connecting = incoming.accept_with(server).ok()?;
                                tokio::time::timeout(handshake, connecting).await.ok()?.ok()
                            });
                        }
                        Some(done) = in_flight.join_next(), if !in_flight.is_empty() => {
                            if let Ok(Some(conn)) = done
                                && !deliver_probe(&tx, conn)
                            {
                                break;
                            }
                        }
                    }
                }
            });
        }
        let direct: Vec<SocketAddr> = direct
            .iter()
            .copied()
            .filter(|a| !crate::path::is_relay(*a))
            .collect();
        if !direct.is_empty() {
            let endpoint = endpoint.clone();
            sources.spawn(async move {
                let mut pause = schedule.first;
                tokio::time::sleep(pause).await;
                loop {
                    if tx.is_closed() {
                        return;
                    }
                    let mut tries = tokio::task::JoinSet::new();
                    for (i, addr) in direct.iter().copied().enumerate() {
                        let endpoint = endpoint.clone();
                        let stagger = Duration::from_millis(
                            150u64.saturating_mul(u64::try_from(i).unwrap_or(0)),
                        );
                        let handshake = schedule.handshake;
                        tries.spawn(async move {
                            if !stagger.is_zero() {
                                tokio::time::sleep(stagger).await;
                            }
                            let connecting = endpoint.connect(addr, SERVER_NAME).ok()?;
                            tokio::time::timeout(handshake, connecting).await.ok()?.ok()
                        });
                    }
                    while let Some(done) = tries.join_next().await {
                        if let Ok(Some(conn)) = done {
                            if !deliver_probe(&tx, conn) {
                                return;
                            }
                            tries.abort_all();
                            break;
                        }
                    }
                    tokio::time::sleep(pause).await;
                    pause = pause.saturating_mul(2).min(schedule.max);
                }
            });
        }
    }

    async fn drain_probes(rx: &mut tokio::sync::mpsc::Receiver<quinn::Connection>) {
        rx.close();
        while let Some(extra) = rx.recv().await {
            extra.close(0u32.into(), b"another path won");
        }
    }

    enum CommitOutcome {
        Committed,
        Failed(&'static [u8]),
    }

    async fn migrate_as_initiator(ctx: &MigrateContext<'_>) -> Option<SocketAddr> {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<quinn::Connection>(MAX_OPEN_PROBES);
        let mut sources = tokio::task::JoinSet::new();
        spawn_direct_sources(
            &mut sources,
            ctx.endpoint,
            ctx.fallback.probe_server(),
            ctx.direct,
            ctx.schedule,
            tx,
        );

        while let Some(probe) = rx.recv().await {
            if crate::path::is_relay(probe.remote_address()) {
                probe.close(0u32.into(), b"unexpected");
                continue;
            }
            let peer = crate::path::canonical(probe.remote_address());
            match initiator_commit(&probe, peer, ctx).await {
                CommitOutcome::Committed => {
                    sources.abort_all();
                    drain_probes(&mut rx).await;
                    return Some(peer);
                }
                CommitOutcome::Failed(reason) => {
                    probe.close(0u32.into(), reason);
                }
            }
        }
        sources.abort_all();
        None
    }

    async fn initiator_commit(
        probe: &quinn::Connection,
        peer: SocketAddr,
        ctx: &MigrateContext<'_>,
    ) -> CommitOutcome {
        if crate::path::is_relay(peer) {
            return CommitOutcome::Failed(b"unexpected");
        }
        let Some(my_dcids) = ctx.fallback.relay_tx_dcids() else {
            return CommitOutcome::Failed(b"failed");
        };
        let (Some(req_binding), Some(ack_binding)) = (
            migrate_binding(ctx.conn, probe, totaldrop_crypto::Purpose::MigrateReq),
            migrate_binding(ctx.conn, probe, totaldrop_crypto::Purpose::MigrateAck),
        ) else {
            return CommitOutcome::Failed(b"failed");
        };
        let Ok(req_msg) = encode_migrate_dcids(MIGRATE_REQ, &req_binding, &my_dcids) else {
            return CommitOutcome::Failed(b"failed");
        };

        let step1 = tokio::time::timeout(ctx.schedule.sync, async {
            let (mut send, mut recv) = probe.open_bi().await.map_err(|_| &b"failed"[..])?;
            send.write_all(&req_msg).await.map_err(|_| &b"failed"[..])?;
            let peer_dcids =
                read_migrate_dcids(&mut recv, MIGRATE_ACK, &ack_binding, b"failed").await?;
            Ok((send, recv, peer_dcids))
        })
        .await;
        let (mut send, mut recv, peer_dcids) = match step1 {
            Ok(Ok(parts)) => parts,
            Ok(Err(reason)) => return CommitOutcome::Failed(reason),
            Err(_) => return CommitOutcome::Failed(b"timed out"),
        };
        if ctx.conn.close_reason().is_some() {
            return CommitOutcome::Failed(b"closed");
        }

        // Begin accepting incoming `main_conn` packets carrying `peer_dcids` from
        // `peer` before sending `TDG0`, while keeping outgoing traffic and the
        // relay link active until the responder reliably confirms with `TDO0` on
        // the bidirectional stream. Give `step2` its own full `sync` budget so
        // packet loss during `step1` cannot starve `TDO0` PTO recovery.
        let Some(guard) = AcceptGuard::enter(ctx.fallback, peer, peer_dcids) else {
            return CommitOutcome::Failed(b"failed");
        };
        let step2 = tokio::time::timeout(ctx.schedule.sync, async {
            send.write_all(&MIGRATE_GO)
                .await
                .map_err(|_| &b"failed"[..])?;
            let _ = send.finish();
            let mut ok_buf = [0u8; 4];
            recv.read_exact(&mut ok_buf)
                .await
                .map_err(|_| &b"failed"[..])?;
            if ok_buf != MIGRATE_OK {
                return Err(&b"unexpected"[..]);
            }
            Ok(())
        })
        .await;
        match step2 {
            Ok(Ok(())) => {}
            Ok(Err(reason)) => return CommitOutcome::Failed(reason),
            Err(_) => return CommitOutcome::Failed(b"timed out"),
        }
        if ctx.conn.close_reason().is_some() {
            return CommitOutcome::Failed(b"closed");
        }
        ctx.endpoint.set_server_config(None);
        if !guard.commit() {
            return CommitOutcome::Failed(b"failed");
        }
        if let Some(parker) = ctx.parker {
            parker.park(ctx.fallback);
        }
        probe.close(0u32.into(), b"migrated");
        CommitOutcome::Committed
    }

    async fn migrate_as_responder(ctx: &MigrateContext<'_>) -> Option<SocketAddr> {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<quinn::Connection>(MAX_OPEN_PROBES);
        let mut sources = tokio::task::JoinSet::new();
        spawn_direct_sources(
            &mut sources,
            ctx.endpoint,
            ctx.fallback.probe_server(),
            ctx.direct,
            ctx.schedule,
            tx,
        );

        let mut open: std::collections::VecDeque<quinn::Connection> =
            std::collections::VecDeque::with_capacity(MAX_OPEN_PROBES);
        let mut waiting = tokio::task::JoinSet::new();
        loop {
            let ready = tokio::select! {
                Some(probe) = rx.recv() => {
                    if crate::path::is_relay(probe.remote_address()) {
                        probe.close(0u32.into(), b"unexpected");
                        continue;
                    }
                    open.retain(|c| c.close_reason().is_none());
                    while open.len() >= MAX_OPEN_PROBES {
                        if let Some(evicted) = open.pop_front() {
                            evicted.close(0u32.into(), b"replaced");
                        }
                    }
                    open.push_back(probe.clone());
                    let sync_wait = ctx.schedule.sync;
                    let main_conn = ctx.conn.clone();
                    waiting.spawn(async move {
                        let Some(req_binding) =
                            migrate_binding(&main_conn, &probe, totaldrop_crypto::Purpose::MigrateReq)
                        else {
                            probe.close(0u32.into(), b"failed");
                            return None;
                        };
                        let now = tokio::time::Instant::now();
                        let deadline = now.checked_add(sync_wait).unwrap_or(now);
                        let accepted = tokio::time::timeout_at(deadline, probe.accept_bi()).await;
                        let Ok(Ok((send, mut recv))) = accepted else {
                            if accepted.is_err() {
                                probe.close(0u32.into(), b"timed out");
                            }
                            return None;
                        };
                        let peer_dcids = match tokio::time::timeout_at(
                            deadline,
                            read_migrate_dcids(&mut recv, MIGRATE_REQ, &req_binding, b"unexpected"),
                        )
                        .await
                        {
                            Ok(Ok(dcids)) => dcids,
                            Ok(Err(reason)) => {
                                probe.close(0u32.into(), reason);
                                return None;
                            }
                            Err(_) => {
                                probe.close(0u32.into(), b"timed out");
                                return None;
                            }
                        };
                        Some((probe, send, recv, peer_dcids))
                    });
                    None
                }
                Some(done) = waiting.join_next(), if !waiting.is_empty() => {
                    done.ok().flatten()
                }
                else => break,
            };
            let Some((probe, mut send, mut recv, peer_dcids)) = ready else {
                continue;
            };
            let winner = probe.stable_id();
            for other in open.drain(..) {
                if other.stable_id() != winner {
                    other.close(0u32.into(), b"another path won");
                }
            }
            waiting.abort_all();

            if ctx.conn.close_reason().is_some() {
                probe.close(0u32.into(), b"closed");
                break;
            }
            let peer = crate::path::canonical(probe.remote_address());
            if crate::path::is_relay(peer) {
                probe.close(0u32.into(), b"unexpected");
                continue;
            }
            let Some(my_dcids) = ctx.fallback.relay_tx_dcids() else {
                probe.close(0u32.into(), b"failed");
                continue;
            };
            let Some(ack_binding) =
                migrate_binding(ctx.conn, &probe, totaldrop_crypto::Purpose::MigrateAck)
            else {
                probe.close(0u32.into(), b"failed");
                continue;
            };
            let Ok(ack_msg) = encode_migrate_dcids(MIGRATE_ACK, &ack_binding, &my_dcids) else {
                probe.close(0u32.into(), b"failed");
                continue;
            };

            let Some(guard) = AcceptGuard::enter(ctx.fallback, peer, peer_dcids) else {
                probe.close(0u32.into(), b"failed");
                sources.abort_all();
                drain_probes(&mut rx).await;
                return None;
            };
            let committed = tokio::time::timeout(ctx.schedule.sync, async {
                send.write_all(&ack_msg).await.ok()?;
                let mut go = [0u8; 4];
                recv.read_exact(&mut go).await.ok()?;
                (go == MIGRATE_GO).then_some(())
            })
            .await;
            if matches!(committed, Ok(Some(()))) && ctx.conn.close_reason().is_none() {
                ctx.endpoint.set_server_config(None);
                sources.abort_all();
                drain_probes(&mut rx).await;
                if guard.commit() {
                    if let Some(parker) = ctx.parker {
                        parker.park(ctx.fallback);
                    }
                    // Confirm over the reliable QUIC stream inside a bounded
                    // background task so a dropped UDP packet is PTO-retransmitted
                    // while a peer with a 0-byte flow-control window cannot delay
                    // entering `Fallback::watch`.
                    let main_conn = ctx.conn.clone();
                    let wait = ctx.schedule.sync;
                    tokio::spawn(async move {
                        let send_ok = async {
                            let _ = send.write_all(&MIGRATE_OK).await;
                            let _ = send.finish();
                            probe.closed().await;
                        };
                        tokio::select! {
                            () = send_ok => {}
                            _ = main_conn.closed() => {}
                            () = tokio::time::sleep(wait) => {}
                        }
                        probe.close(0u32.into(), b"done");
                    });
                    return Some(peer);
                }
                probe.close(0u32.into(), b"failed");
                return None;
            }
            drop(guard);
            if ctx.conn.close_reason().is_some() {
                probe.close(0u32.into(), b"closed");
                break;
            }
            let reason: &[u8] = if committed.is_err() {
                b"timed out"
            } else {
                b"failed"
            };
            probe.close(0u32.into(), reason);
        }
        sources.abort_all();
        waiting.abort_all();
        for c in open {
            c.close(0u32.into(), b"closed");
        }
        None
    }
}

#[cfg(test)]
use migration::{
    MAX_OPEN_PROBES, MIGRATE_ACK, MIGRATE_BINDING_LEN, MIGRATE_GO, MIGRATE_HEADER_LEN, MIGRATE_OK,
    MIGRATE_REQ, MigrateSchedule, decode_migrate_dcids_body, decode_migrate_dcids_header,
    encode_migrate_dcids, migrate_binding, read_migrate_dcids, spawn_direct_sources,
};
pub(crate) use migration::{MIGRATE_SCHEDULE, MigrateRole, Migration, spawn_migration};

/// Internal hook for fuzzing constant-time exporter binding verification on
/// `#32` Part 2/3 migration headers (`fuzz/fuzz_targets/path_migration.rs`,
/// #844); wire framing itself lives in `totaldrop-proto::quic`.
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
#[allow(
    missing_docs,
    reason = "Feature-gated fuzz hooks, not public API (#844)."
)]
pub mod fuzzing {
    use super::migration;
    use totaldrop_proto::quic::{MIGRATE_BINDING_LEN, MIGRATE_HEADER_LEN};

    pub fn verify_migrate_dcids_header(
        hdr: &[u8; MIGRATE_HEADER_LEN],
        expected_tag: [u8; 4],
        expected_binding: &[u8; MIGRATE_BINDING_LEN],
    ) -> Option<usize> {
        migration::decode_migrate_dcids_header(hdr, expected_tag, expected_binding)
    }
}

/// Connections for tests in other modules.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub(crate) mod testing {
    use super::*;

    /// A sender's and a receiver's connection over a relay stand-in that
    /// carries the sender's datagrams one every `gap`: a slow link, where
    /// data sent stays on the way for a while (#193). The receiver's
    /// datagrams (acknowledgements) go through at once.
    pub(crate) async fn over_slow_relay(gap: Duration) -> (quinn::Connection, quinn::Connection) {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let (sender, pa, _) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (receiver, pb, _) = endpoint(sb, &kb, &ka.public()).unwrap();
        let (mut a_out, a_in, mut b_out, b_in) =
            (pa.outgoing, pa.incoming, pb.outgoing, pb.incoming);
        tokio::spawn(async move {
            while let Some(d) = a_out.recv().await {
                tokio::time::sleep(gap).await;
                let _ = b_in.send(d).await;
            }
        });
        tokio::spawn(async move {
            while let Some(d) = b_out.recv().await {
                let _ = a_in.send(d).await;
            }
        });
        let gate = crate::relay::Gate::default();
        gate.open();
        let paths = Paths {
            direct: Vec::new(),
            relay: Some(gate),
            relay_only: true,
        };
        let wait = Duration::from_secs(10);
        let recv_side = async {
            let conn = receiver_connection(&receiver, &paths, wait).await.unwrap();
            let (mut send, _recv) = conn.open_bi().await.unwrap();
            send.write_all(b"x").await.unwrap();
            (conn, send)
        };
        let send_side = async { sender_connection(&sender, &paths, wait).await.unwrap() };
        let ((receiver_conn, _ctl), (sender_conn, _send, _recv)) =
            tokio::join!(recv_side, send_side);
        (sender_conn, receiver_conn)
    }

    /// Which ways a [`Cuttable`] socket's traffic is cut off.
    #[derive(Debug, Default)]
    pub(crate) struct Cut {
        pub(crate) outgoing: std::sync::atomic::AtomicBool,
        pub(crate) incoming: std::sync::atomic::AtomicBool,
        udp_sent: std::sync::atomic::AtomicU64,
        udp_rcvd: std::sync::atomic::AtomicU64,
        drop_next_outgoing: std::sync::atomic::AtomicU64,
        dropped_outgoing: std::sync::atomic::AtomicU64,
        drop_next_incoming: std::sync::atomic::AtomicU64,
        dropped_incoming: std::sync::atomic::AtomicU64,
        outgoing_limit: std::sync::atomic::AtomicU64,
        sent_after_arm: std::sync::atomic::AtomicU64,
        incoming_limit: std::sync::atomic::AtomicU64,
        rcvd_after_arm: std::sync::atomic::AtomicU64,
        tripped_flag: std::sync::atomic::AtomicBool,
        tripped: tokio::sync::Notify,
    }

    impl Cut {
        pub(crate) fn set(&self, outgoing: bool, incoming: bool) {
            self.outgoing
                .store(outgoing, std::sync::atomic::Ordering::SeqCst);
            self.incoming
                .store(incoming, std::sync::atomic::Ordering::SeqCst);
        }

        /// Number of UDP datagram transmissions passed through to the inner
        /// socket.
        pub(crate) fn udp_sent(&self) -> u64 {
            self.udp_sent.load(std::sync::atomic::Ordering::SeqCst)
        }

        /// Number of UDP datagram batches delivered from the inner socket.
        pub(crate) fn udp_rcvd(&self) -> u64 {
            self.udp_rcvd.load(std::sync::atomic::Ordering::SeqCst)
        }

        /// Silently drop the next `count` outgoing UDP datagrams in `try_send`.
        pub(crate) fn drop_next_outgoing(&self, count: u64) {
            self.drop_next_outgoing
                .store(count, std::sync::atomic::Ordering::SeqCst);
        }

        /// Number of outgoing UDP datagrams dropped via [`Self::drop_next_outgoing`].
        pub(crate) fn dropped_outgoing(&self) -> u64 {
            self.dropped_outgoing
                .load(std::sync::atomic::Ordering::SeqCst)
        }

        /// Silently drop the next `count` incoming UDP receive batches in `poll_recv`.
        pub(crate) fn drop_next_incoming(&self, count: u64) {
            self.drop_next_incoming
                .store(count, std::sync::atomic::Ordering::SeqCst);
        }

        /// Number of incoming UDP receive batches dropped via [`Self::drop_next_incoming`].
        pub(crate) fn dropped_incoming(&self) -> u64 {
            self.dropped_incoming
                .load(std::sync::atomic::Ordering::SeqCst)
        }

        /// Cut outgoing packets once `bytes` of UDP payload have been passed
        /// to `try_send`, then wake [`Self::tripped`].
        pub(crate) fn trip_outgoing_after(&self, bytes: u64) {
            self.sent_after_arm
                .store(0, std::sync::atomic::Ordering::SeqCst);
            self.tripped_flag
                .store(false, std::sync::atomic::Ordering::SeqCst);
            self.outgoing_limit
                .store(bytes, std::sync::atomic::Ordering::SeqCst);
        }

        /// Cut both directions once `bytes` of UDP payload have arrived via
        /// `poll_recv`, then wake [`Self::tripped`].
        pub(crate) fn trip_both_after_incoming(&self, bytes: u64) {
            self.rcvd_after_arm
                .store(0, std::sync::atomic::Ordering::SeqCst);
            self.tripped_flag
                .store(false, std::sync::atomic::Ordering::SeqCst);
            self.incoming_limit
                .store(bytes, std::sync::atomic::Ordering::SeqCst);
        }

        pub(crate) async fn tripped(&self) {
            loop {
                let notified = self.tripped.notified();
                tokio::pin!(notified);
                // Register before checking, so a trip in between is not missed.
                notified.as_mut().enable();
                if self.tripped_flag.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                notified.await;
            }
        }
    }

    /// A UDP socket whose traffic can be cut off while the connection over
    /// it stays up: a Wi-Fi that drops, a NAT mapping that expires, a
    /// network that lets the handshake through and then stops carrying
    /// anything.
    #[derive(Debug)]
    pub(crate) struct Cuttable {
        pub(crate) inner: Arc<dyn quinn::AsyncUdpSocket>,
        pub(crate) cut: Arc<Cut>,
    }

    impl quinn::AsyncUdpSocket for Cuttable {
        fn create_io_poller(self: Arc<Self>) -> std::pin::Pin<Box<dyn quinn::UdpPoller>> {
            self.inner.clone().create_io_poller()
        }

        fn try_send(&self, transmit: &quinn::udp::Transmit) -> std::io::Result<()> {
            if self.cut.outgoing.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(());
            }
            if self
                .cut
                .drop_next_outgoing
                .try_update(
                    std::sync::atomic::Ordering::SeqCst,
                    std::sync::atomic::Ordering::SeqCst,
                    |left| left.checked_sub(1),
                )
                .is_ok()
            {
                self.cut
                    .dropped_outgoing
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return Ok(());
            }
            let limit = self
                .cut
                .outgoing_limit
                .load(std::sync::atomic::Ordering::SeqCst);
            if limit > 0 {
                let len = u64::try_from(transmit.contents.len()).unwrap_or(0);
                let prev = self
                    .cut
                    .sent_after_arm
                    .fetch_add(len, std::sync::atomic::Ordering::SeqCst);
                if prev.saturating_add(len) >= limit {
                    self.cut
                        .outgoing_limit
                        .store(0, std::sync::atomic::Ordering::SeqCst);
                    self.cut
                        .outgoing
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    self.cut
                        .tripped_flag
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    self.cut.tripped.notify_waiters();
                    return Ok(());
                }
            }
            self.cut
                .udp_sent
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.try_send(transmit)
        }

        fn poll_recv(
            &self,
            cx: &mut std::task::Context,
            bufs: &mut [std::io::IoSliceMut<'_>],
            meta: &mut [quinn::udp::RecvMeta],
        ) -> std::task::Poll<std::io::Result<usize>> {
            loop {
                match self.inner.poll_recv(cx, bufs, meta) {
                    std::task::Poll::Ready(Ok(n)) => {
                        if self.cut.incoming.load(std::sync::atomic::Ordering::SeqCst) {
                            continue;
                        }
                        if n > 0
                            && self
                                .cut
                                .drop_next_incoming
                                .try_update(
                                    std::sync::atomic::Ordering::SeqCst,
                                    std::sync::atomic::Ordering::SeqCst,
                                    |left| left.checked_sub(1),
                                )
                                .is_ok()
                        {
                            self.cut
                                .dropped_incoming
                                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            continue;
                        }
                        let limit = self
                            .cut
                            .incoming_limit
                            .load(std::sync::atomic::Ordering::SeqCst);
                        if limit > 0 {
                            let got = meta
                                .get(..n)
                                .unwrap_or_default()
                                .iter()
                                .fold(0u64, |acc, m| {
                                    acc.saturating_add(u64::try_from(m.len).unwrap_or(0))
                                });
                            let prev = self
                                .cut
                                .rcvd_after_arm
                                .fetch_add(got, std::sync::atomic::Ordering::SeqCst);
                            if prev.saturating_add(got) >= limit {
                                self.cut
                                    .incoming_limit
                                    .store(0, std::sync::atomic::Ordering::SeqCst);
                                self.cut.set(true, true);
                                self.cut
                                    .tripped_flag
                                    .store(true, std::sync::atomic::Ordering::SeqCst);
                                self.cut.tripped.notify_waiters();
                                continue;
                            }
                        }
                        if n > 0 {
                            self.cut.udp_rcvd.fetch_add(
                                u64::try_from(n).unwrap_or(0),
                                std::sync::atomic::Ordering::SeqCst,
                            );
                        }
                        return std::task::Poll::Ready(Ok(n));
                    }
                    other => return other,
                }
            }
        }

        fn local_addr(&self) -> std::io::Result<SocketAddr> {
            self.inner.local_addr()
        }

        fn max_transmit_segments(&self) -> usize {
            self.inner.max_transmit_segments()
        }

        fn max_receive_segments(&self) -> usize {
            self.inner.max_receive_segments()
        }

        fn may_fragment(&self) -> bool {
            self.inner.may_fragment()
        }
    }

    pub(crate) struct CuttableDirect {
        pub(crate) sender_conn: quinn::Connection,
        pub(crate) receiver_conn: quinn::Connection,
        pub(crate) sender_ep: quinn::Endpoint,
        pub(crate) receiver_ep: quinn::Endpoint,
        pub(crate) sender_cut: Arc<Cut>,
        pub(crate) receiver_cut: Arc<Cut>,
        pub(crate) sender_fallback: crate::path::Fallback,
        pub(crate) receiver_fallback: crate::path::Fallback,
    }

    /// Direct sender and receiver connections whose sockets can be cut off,
    /// together with their endpoints and [`Fallback`](crate::path::Fallback)
    /// handles so a test can wait for a closed connection to drain (#512,
    /// #555).
    pub(crate) async fn over_cuttable_direct() -> CuttableDirect {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sender_addr = sa.local_addr().unwrap();
        let receiver_addr = sb.local_addr().unwrap();
        let runtime = quinn::default_runtime().unwrap();
        let sender_cut = Arc::new(Cut::default());
        let receiver_cut = Arc::new(Cut::default());
        let (sender_ep, _, sender_fallback) = endpoint_on(
            Arc::new(Cuttable {
                inner: runtime.wrap_udp_socket(sa).unwrap(),
                cut: sender_cut.clone(),
            }),
            &ka,
            &kb.public(),
            false,
        )
        .unwrap();
        let (receiver_ep, _, receiver_fallback) = endpoint_on(
            Arc::new(Cuttable {
                inner: runtime.wrap_udp_socket(sb).unwrap(),
                cut: receiver_cut.clone(),
            }),
            &kb,
            &ka.public(),
            false,
        )
        .unwrap();
        let wait = Duration::from_secs(8);
        let to_sender = Paths {
            direct: vec![sender_addr],
            relay: None,
            relay_only: false,
        };
        let to_receiver = Paths {
            direct: vec![receiver_addr],
            relay: None,
            relay_only: false,
        };
        let recv_side = async {
            let conn = receiver_connection(&receiver_ep, &to_sender, wait)
                .await
                .unwrap();
            let (mut send, _recv) = conn.open_bi().await.unwrap();
            send.write_all(b"x").await.unwrap();
            (conn, send)
        };
        let send_side = async {
            sender_connection(&sender_ep, &to_receiver, wait)
                .await
                .unwrap()
        };
        let ((receiver_conn, _ctl), (sender_conn, _send, _recv)) =
            tokio::join!(recv_side, send_side);
        sender_fallback.watch_closing(sender_conn.remote_address());
        receiver_fallback.watch_closing(receiver_conn.remote_address());
        CuttableDirect {
            sender_conn,
            receiver_conn,
            sender_ep,
            receiver_ep,
            sender_cut,
            receiver_cut,
            sender_fallback,
            receiver_fallback,
        }
    }

    /// A sender's and a receiver's connection over a link paced at
    /// `bytes_per_sec` (#341), modelling a Wi-Fi LAN rate without per-packet
    /// sleep granularity limits.
    pub(crate) async fn over_paced_link(
        bytes_per_sec: u64,
    ) -> (quinn::Connection, quinn::Connection) {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let (sender, pa, _) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (receiver, pb, _) = endpoint(sb, &kb, &ka.public()).unwrap();
        let (mut a_out, a_in, mut b_out, b_in) =
            (pa.outgoing, pa.incoming, pb.outgoing, pb.incoming);
        let (q_tx, mut q_rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(d) = a_out.recv().await {
                if q_tx.send(d).is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            let burst = Duration::from_millis(5);
            let mut next_free: Option<tokio::time::Instant> = None;
            while let Some(d) = q_rx.recv().await {
                let now = tokio::time::Instant::now();
                // Allow 5 ms of Tokio 1 ms timer-wheel slack so sub-millisecond
                // packet intervals are not rounded up to 1 ms per datagram,
                // while capping any credit across idle setup gaps to <= 5 ms.
                let floor = now.checked_sub(burst).unwrap_or(now);
                let start = next_free.map_or(now, |t| t.max(floor));
                let tx_ns = u128::from(d.len() as u64)
                    .saturating_mul(1_000_000_000)
                    .checked_div(u128::from(bytes_per_sec.max(1)))
                    .unwrap_or(0);
                let due = start
                    .checked_add(Duration::from_nanos(
                        u64::try_from(tx_ns).unwrap_or(u64::MAX),
                    ))
                    .unwrap_or(start);
                next_free = Some(due);
                if due > now {
                    tokio::time::sleep_until(due).await;
                }
                let _ = b_in.send(d).await;
            }
        });
        tokio::spawn(async move {
            while let Some(d) = b_out.recv().await {
                let _ = a_in.send(d).await;
            }
        });
        let gate = crate::relay::Gate::default();
        gate.open();
        let paths = Paths {
            direct: Vec::new(),
            relay: Some(gate),
            relay_only: true,
        };
        let wait = Duration::from_secs(10);
        let recv_side = async {
            let conn = receiver_connection(&receiver, &paths, wait).await.unwrap();
            let (mut send, _recv) = conn.open_bi().await.unwrap();
            send.write_all(b"x").await.unwrap();
            (conn, send)
        };
        let send_side = async { sender_connection(&sender, &paths, wait).await.unwrap() };
        let ((receiver_conn, _ctl), (sender_conn, _send, _recv)) =
            tokio::join!(recv_side, send_side);
        (sender_conn, receiver_conn)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    /// How a test side's socket is bound and dialled (#403).
    #[derive(Debug, Clone, Copy)]
    enum Kind {
        /// An IPv4 socket on loopback, as before #403.
        V4,
        /// A dual-stack socket, dialled over IPv4 loopback.
        DualOverV4,
        /// A dual-stack socket, dialled over IPv6 loopback.
        DualOverV6,
    }

    /// A socket of `kind` and the address the other side dials.
    fn test_socket(kind: Kind) -> (UdpSocket, SocketAddr) {
        let socket = match kind {
            Kind::V4 => UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap(),
            Kind::DualOverV4 | Kind::DualOverV6 => dual_stack().unwrap(),
        };
        let port = socket.local_addr().unwrap().port();
        let addr = match kind {
            Kind::V4 | Kind::DualOverV4 => SocketAddr::from(([127, 0, 0, 1], port)),
            Kind::DualOverV6 => SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port)),
        };
        (socket, addr)
    }

    /// Whether this machine has IPv6 loopback. Where it has none, the IPv6
    /// tests check the IPv4 fallback instead (#403); CI sets
    /// `TOTALDROP_REQUIRE_IPV6`, so there a missing IPv6 fails the tests
    /// instead of passing them unseen.
    fn has_ipv6() -> bool {
        let ok = UdpSocket::bind(SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, 0))).is_ok()
            && dual_stack().is_ok();
        if !ok {
            assert!(
                std::env::var_os("TOTALDROP_REQUIRE_IPV6").is_none(),
                "TOTALDROP_REQUIRE_IPV6 is set but this machine has no IPv6"
            );
            eprintln!("no IPv6 on this machine: checking the IPv4 fallback only");
            if dual_stack().is_err() {
                assert!(bind_socket().unwrap().local_addr().unwrap().is_ipv4());
            }
        }
        ok
    }

    fn pair() -> (quinn::Endpoint, SocketAddr, quinn::Endpoint, SocketAddr) {
        pair_of(Kind::V4, Kind::V4)
    }

    fn pair_of(a: Kind, b: Kind) -> (quinn::Endpoint, SocketAddr, quinn::Endpoint, SocketAddr) {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let ((sa, aa), (sb, ab)) = (test_socket(a), test_socket(b));
        let (a, _, _) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (b, _, _) = endpoint(sb, &kb, &ka.public()).unwrap();
        (a, aa, b, ab)
    }

    /// A closed UDP port: what a firewall in front of the sender looks like.
    fn unreachable() -> SocketAddr {
        let s = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let addr = s.local_addr().unwrap();
        drop(s);
        addr
    }

    async fn run(sender_reachable: bool, receiver_reachable: bool) -> bool {
        run_on(Kind::V4, Kind::V4, sender_reachable, receiver_reachable).await
    }

    async fn run_on(
        sender_kind: Kind,
        receiver_kind: Kind,
        sender_reachable: bool,
        receiver_reachable: bool,
    ) -> bool {
        let (sender, sender_addr, receiver, receiver_addr) = pair_of(sender_kind, receiver_kind);
        let to_sender = if sender_reachable {
            sender_addr
        } else {
            unreachable()
        };
        let to_receiver = if receiver_reachable {
            receiver_addr
        } else {
            unreachable()
        };
        let wait = Duration::from_secs(8);
        let recv_side = async {
            let paths = Paths {
                direct: vec![to_sender],
                relay: None,
                relay_only: false,
            };
            let conn = receiver_connection(&receiver, &paths, wait).await?;
            let (mut send, _recv) = conn.open_bi().await?;
            send.write_all(b"hello")
                .await
                .map_err(|e| Error::Connect(e.to_string()))?;
            Ok::<_, Error>(conn)
        };
        let send_side = async {
            let paths = Paths {
                direct: vec![to_receiver],
                relay: None,
                relay_only: false,
            };
            let (_conn, _send, mut recv) = sender_connection(&sender, &paths, wait).await?;
            let mut buf = [0u8; 5];
            recv.read_exact(&mut buf)
                .await
                .map_err(|e| Error::Connect(e.to_string()))?;
            Ok::<_, Error>(buf)
        };
        // A firewall drops packets instead of refusing them; a closed port on
        // loopback refuses. Either way the dial to it fails.
        let (r, s) = tokio::join!(recv_side, send_side);
        matches!((r, s), (Ok(_), Ok(buf)) if &buf == b"hello")
    }

    #[tokio::test]
    async fn receiver_dials_sender() {
        assert!(run(true, false).await);
    }

    #[tokio::test]
    async fn sender_dials_receiver_when_sender_is_unreachable() {
        assert!(run(false, true).await);
    }

    #[tokio::test]
    async fn both_directions_open() {
        assert!(run(true, true).await);
    }

    /// #403: two dual-stack sides connect over IPv6, either side dialling.
    #[tokio::test]
    async fn a_direct_path_over_ipv6() {
        if !has_ipv6() {
            return;
        }
        let d = Kind::DualOverV6;
        assert!(run_on(d, d, true, false).await, "receiver dialled");
        assert!(run_on(d, d, false, true).await, "sender dialled");
    }

    /// #403: an IPv4-only side (a version from before #403, or a system
    /// without IPv6) and a dual-stack side connect over IPv4, either way.
    #[tokio::test]
    async fn an_ipv4_side_reaches_a_dual_stack_side() {
        if !has_ipv6() {
            return;
        }
        let (v4, dual) = (Kind::V4, Kind::DualOverV4);
        assert!(
            run_on(v4, dual, true, false).await,
            "dual-stack dialled IPv4"
        );
        assert!(
            run_on(v4, dual, false, true).await,
            "IPv4 dialled dual-stack"
        );
        assert!(
            run_on(dual, v4, true, false).await,
            "IPv4 dialled dual-stack"
        );
        assert!(
            run_on(dual, v4, false, true).await,
            "dual-stack dialled IPv4"
        );
    }

    /// #403: an IPv6 address announced to a side whose socket is IPv4
    /// only fails that one dial; the race goes on with the others.
    #[tokio::test]
    async fn an_ipv6_address_does_not_stop_an_ipv4_side() {
        let (sender, sender_addr, receiver, _) = pair();
        let v6 = SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, sender_addr.port()));
        let paths = Paths {
            direct: vec![v6, sender_addr],
            relay: None,
            relay_only: false,
        };
        let wait = Duration::from_secs(8);
        let accept = async {
            let conn = accept_one(&sender, false).await.unwrap();
            let (mut send, _recv) = conn.open_bi().await.unwrap();
            send.write_all(b"x").await.unwrap();
            conn
        };
        let (dialled, _accepted) =
            tokio::join!(receiver_connection(&receiver, &paths, wait), accept);
        assert_eq!(dialled.unwrap().remote_address(), sender_addr);
    }

    /// #403: which IPv6 addresses go into `HINTS`.
    #[test]
    fn only_reachable_private_ipv6_addresses_are_announced() {
        let yes = [
            // A temporary or stable-privacy global address.
            "2a02:4e0:2d8a:1b00:5d1c:8f3e:91a2:6b47",
            // A unique local address (RFC 4193), usable on the LAN.
            "fd12:3456:789a:1::1",
        ];
        let no = [
            "::1",
            "::",
            "fe80::1c2d:3e4f:5a6b:7c8d",
            "::ffff:192.0.2.7",
            // Modified EUI-64 from the MAC address 00:1a:2b:3c:4d:5e.
            "2a02:4e0:2d8a:1b00:21a:2bff:fe3c:4d5e",
        ];
        for a in yes {
            assert!(
                announceable_v6(a.parse().unwrap()),
                "{a} should be announced"
            );
        }
        for a in no {
            assert!(
                !announceable_v6(a.parse().unwrap()),
                "{a} should not be announced"
            );
        }
    }

    /// #450: a peer's `HINTS` cannot make this device send to a broadcast
    /// or multicast address, which would reach every device on the LAN
    /// instead of the peer. Loopback stays dialable (two apps on one
    /// machine, and the tests).
    #[test]
    fn broadcast_and_multicast_are_not_dialled() {
        let no = [
            "255.255.255.255:9",
            "224.0.0.251:5353",
            "239.255.255.250:1900",
            "0.0.0.0:9",
            "0.1.2.3:9",
            "[ff02::1]:9",
            "[::192.168.1.20]:9",
            "[ff05::c]:1900",
        ];
        for a in no {
            assert!(!dialable(a.parse().unwrap()), "{a} should not be dialled");
        }
        assert!(dialable("127.0.0.1:9".parse().unwrap()));
        assert!(dialable("[::1]:9".parse().unwrap()));
        assert!(dialable("192.168.1.20:9".parse().unwrap()));
    }

    /// #403: the socket is dual-stack where the system has IPv6, and the
    /// local addresses stay within what `HINTS` accepts.
    #[test]
    fn the_socket_takes_both_families() {
        let socket = bind_socket().unwrap();
        let local = local_addresses(&socket).unwrap();
        assert!(local.len() <= 3, "{local:?}");
        assert!(local.iter().all(|a| match a.ip() {
            std::net::IpAddr::V6(ip) => announceable_v6(ip),
            std::net::IpAddr::V4(_) => true,
        }));
        if !has_ipv6() {
            return;
        }
        let addr = socket.local_addr().unwrap();
        assert!(addr.is_ipv6() && addr.ip().is_unspecified());
        assert!(!socket2::SockRef::from(&socket).only_v6().unwrap());
    }

    /// Carry datagrams between two endpoints' relay pipes, as a relay would:
    /// only while both sides' links are open, dropping the rest, as the relay
    /// drops frames for a peer that is not there yet.
    fn cross(
        a: crate::path::RelayPipes,
        b: crate::path::RelayPipes,
        ga: crate::relay::Gate,
        gb: crate::relay::Gate,
    ) {
        cross_from(a, b, ga, gb, Duration::ZERO);
    }

    /// Like [`cross`], but everything sent in the first `after` is lost: a
    /// relay that is slow to get going, or one side's link that only gets
    /// through on a later try (#185).
    fn cross_from(
        a: crate::path::RelayPipes,
        b: crate::path::RelayPipes,
        ga: crate::relay::Gate,
        gb: crate::relay::Gate,
        after: Duration,
    ) {
        let ready = tokio::time::Instant::now().checked_add(after).unwrap();
        let (mut a_out, a_in, mut b_out, b_in) = (a.outgoing, a.incoming, b.outgoing, b.incoming);
        let (ga2, gb2) = (ga.clone(), gb.clone());
        tokio::spawn(async move {
            while let Some(d) = a_out.recv().await {
                if ga.is_open() && gb.is_open() && tokio::time::Instant::now() >= ready {
                    let _ = b_in.send(d).await;
                }
            }
        });
        tokio::spawn(async move {
            while let Some(d) = b_out.recv().await {
                if ga2.is_open() && gb2.is_open() && tokio::time::Instant::now() >= ready {
                    let _ = a_in.send(d).await;
                }
            }
        });
    }

    /// Connect over the relay stand-in, with `direct` as each side's direct
    /// addresses.
    async fn over_relay(direct: Vec<SocketAddr>) {
        over_late_relay(direct, Duration::ZERO, Duration::from_secs(10)).await;
    }

    /// #403: the relay path works on dual-stack sockets, where QUIC sees
    /// the stand-in as an IPv4-mapped address.
    #[tokio::test]
    async fn the_relay_path_on_dual_stack_sockets() {
        if !has_ipv6() {
            return;
        }
        over_relay_on(
            Kind::DualOverV4,
            vec![unreachable()],
            Duration::ZERO,
            Duration::from_secs(10),
        )
        .await;
    }

    /// Connect over a relay stand-in that loses everything for `after`,
    /// within `wait`.
    async fn over_late_relay(direct: Vec<SocketAddr>, after: Duration, wait: Duration) {
        over_relay_on(Kind::V4, direct, after, wait).await;
    }

    async fn over_relay_on(kind: Kind, direct: Vec<SocketAddr>, after: Duration, wait: Duration) {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let ((sa, _), (sb, _)) = (test_socket(kind), test_socket(kind));
        let (sender, pa, _) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (receiver, pb, _) = endpoint(sb, &kb, &ka.public()).unwrap();
        let (send_gate, recv_gate) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        cross_from(pa, pb, send_gate.clone(), recv_gate.clone(), after);
        let to_sender = Paths {
            direct: direct.clone(),
            relay: Some(recv_gate.clone()),
            relay_only: false,
        };
        let to_receiver = Paths {
            direct,
            relay: Some(send_gate.clone()),
            relay_only: false,
        };
        let recv_side = async {
            let conn = receiver_connection(&receiver, &to_sender, wait).await?;
            assert!(crate::path::is_relay(conn.remote_address()));
            let (mut send, _recv) = conn.open_bi().await?;
            send.write_all(b"relay")
                .await
                .map_err(|e| Error::Connect(e.to_string()))?;
            Ok::<_, Error>(conn)
        };
        let send_side = async {
            let (conn, _send, mut recv) = sender_connection(&sender, &to_receiver, wait).await?;
            assert!(crate::path::is_relay(conn.remote_address()));
            let mut buf = [0u8; 5];
            recv.read_exact(&mut buf)
                .await
                .map_err(|e| Error::Connect(e.to_string()))?;
            Ok::<_, Error>(buf)
        };
        let (r, s) = tokio::join!(recv_side, send_side);
        assert!(r.is_ok(), "receiver: {:?}", r.err());
        assert_eq!(&s.unwrap(), b"relay");
        assert!(send_gate.is_open() && recv_gate.is_open());
    }

    /// A privacy-mode side refuses a direct connection even from the
    /// paired device, which dials an address it learned some other way,
    /// and the transfer goes through the relay.
    #[tokio::test]
    async fn privacy_mode_refuses_a_direct_dial() {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let receiver_addr = sb.local_addr().unwrap();
        let (sender, pa, _) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (receiver, pb, _) = endpoint(sb, &kb, &ka.public()).unwrap();
        let (send_gate, recv_gate) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        cross(pa, pb, send_gate.clone(), recv_gate.clone());
        // The receiver is in privacy mode and announced nothing; the sender
        // dials its real address anyway.
        let to_sender = Paths {
            direct: Vec::new(),
            relay: Some(recv_gate.clone()),
            relay_only: true,
        };
        let to_receiver = Paths {
            direct: vec![receiver_addr],
            relay: Some(send_gate.clone()),
            relay_only: false,
        };
        let wait = Duration::from_secs(10);
        let recv_side = async {
            let conn = receiver_connection(&receiver, &to_sender, wait).await?;
            let (mut send, _recv) = conn.open_bi().await?;
            send.write_all(b"relay")
                .await
                .map_err(|e| Error::Connect(e.to_string()))?;
            Ok::<_, Error>(conn)
        };
        let send_side = async {
            let (conn, _send, mut recv) = sender_connection(&sender, &to_receiver, wait).await?;
            let mut buf = [0u8; 5];
            recv.read_exact(&mut buf)
                .await
                .map_err(|e| Error::Connect(e.to_string()))?;
            Ok::<_, Error>((conn, buf))
        };
        let (r, s) = tokio::join!(recv_side, send_side);
        assert_eq!(r.unwrap().remote_address(), crate::path::RELAY_PEER);
        let (conn, buf) = s.unwrap();
        assert_eq!(&buf, b"relay");
        assert_eq!(conn.remote_address(), crate::path::RELAY_PEER);
    }

    #[tokio::test]
    async fn relay_path_when_no_direct_path_works() {
        over_relay(vec![unreachable()]).await;
    }

    /// In privacy mode both sides contact the relay at once (#63): the
    /// connection over the relay comes up before the sender's own dial
    /// starts, so the sender's link did not wait for that dial.
    ///
    /// The clock is paused, so it moves only when every task is waiting on
    /// a timer. The marker below is a timer of REVERSE_DELAY, the one the
    /// sender's dial waits on, started at the same instant; it can fire only
    /// once nothing else can make progress, however slow the machine is
    /// (#126). Had the sender's link waited for its dial, the receiver's
    /// first packets would be dropped and nothing could connect before the
    /// marker.
    ///
    /// Stricter still, and independent of quinn's retransmission timers:
    /// no time may pass at all. Both links open at the first instant and
    /// every packet goes through the stand-in at once, so the connection is
    /// up before any timer fires; a dropped packet would have to wait for a
    /// retransmission, and a late link for its own timer.
    #[tokio::test(start_paused = true)]
    async fn privacy_mode_uses_the_relay_at_once() {
        let start = tokio::time::Instant::now();
        let connected_first = tokio::select! {
            biased;
            () = over_relay(Vec::new()) => true,
            () = tokio::time::sleep(REVERSE_DELAY) => false,
        };
        assert!(
            connected_first,
            "the relay link waited for the sender's own dial"
        );
        assert_eq!(start.elapsed(), Duration::ZERO, "a timer had to fire");
    }

    /// When a direct path works, neither side contacts the relay (#63).
    #[tokio::test]
    async fn direct_path_never_opens_the_relay() {
        let (sender, sender_addr, receiver, receiver_addr) = pair();
        let (recv_gate, send_gate) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        let wait = Duration::from_secs(8);
        let recv_side = async {
            let paths = Paths {
                direct: vec![sender_addr],
                relay: Some(recv_gate.clone()),
                relay_only: false,
            };
            let conn = receiver_connection(&receiver, &paths, wait).await?;
            let (mut send, _recv) = conn.open_bi().await?;
            send.write_all(b"hello")
                .await
                .map_err(|e| Error::Connect(e.to_string()))?;
            Ok::<_, Error>(conn)
        };
        let send_side = async {
            let paths = Paths {
                direct: vec![receiver_addr],
                relay: Some(send_gate.clone()),
                relay_only: false,
            };
            let (conn, _send, mut recv) = sender_connection(&sender, &paths, wait).await?;
            let mut buf = [0u8; 5];
            recv.read_exact(&mut buf)
                .await
                .map_err(|e| Error::Connect(e.to_string()))?;
            Ok::<_, Error>((conn, buf))
        };
        let (r, s) = tokio::join!(recv_side, send_side);
        let (conn, buf) = s.unwrap();
        assert_ne!(r.unwrap().remote_address(), crate::path::RELAY_PEER);
        assert_ne!(conn.remote_address(), crate::path::RELAY_PEER);
        assert_eq!(&buf, b"hello");
        assert!(!recv_gate.is_open());
        assert!(!send_gate.is_open());
    }

    /// A relay path that only starts carrying packets after a while is
    /// still used, as long as it works before the receiver gives up (#185).
    /// QUIC waits longer and longer between resending a handshake packet
    /// that got no answer (about 1, 3, 7 and 15 seconds after the first),
    /// so a single attempt limited to HANDSHAKE (10 seconds) never resends
    /// after a path that starts working at 7.5 seconds; fresh attempts do.
    #[tokio::test(start_paused = true)]
    async fn a_relay_path_that_starts_working_late_is_still_used() {
        for after in [7_500, 12_000] {
            let start = tokio::time::Instant::now();
            over_late_relay(
                Vec::new(),
                Duration::from_millis(after),
                crate::CONNECT_TIMEOUT,
            )
            .await;
            assert!(start.elapsed() < crate::CONNECT_TIMEOUT);
        }
        over_late_relay(
            vec![unreachable()],
            Duration::from_millis(9_500),
            crate::CONNECT_TIMEOUT,
        )
        .await;
    }

    /// A stream may have several megabytes in flight, so a path with a long
    /// round trip, such as the relay, is not held to the window divided by
    /// the round trip: about 4 MB/s with quinn's default 1.25 MB at 300 ms
    /// (#185). The receiver here never reads, so the writer gets exactly as
    /// far as the receiver's flow-control window lets it.
    #[tokio::test]
    async fn a_stream_can_have_several_megabytes_in_flight() {
        let (a, _, b, b_addr) = pair();
        let accept = tokio::spawn(async move {
            let conn = b.accept().await.unwrap().await.unwrap();
            // Hold the connection open without reading anything.
            tokio::time::sleep(Duration::from_secs(30)).await;
            drop(conn);
        });
        let conn = a.connect(b_addr, SERVER_NAME).unwrap().await.unwrap();
        let mut send = conn.open_uni().await.unwrap();
        let chunk = vec![0u8; 64 * 1024];
        let mut written = 0usize;
        let goal = 6 * 1024 * 1024;
        while written < goal {
            match tokio::time::timeout(Duration::from_secs(2), send.write_all(&chunk)).await {
                Ok(Ok(())) => written += chunk.len(),
                _ => break,
            }
        }
        accept.abort();
        assert!(
            written >= goal,
            "only {written} bytes fit in the receiver's window"
        );
    }

    use super::testing::{Cut, Cuttable};

    /// An endpoint on loopback whose direct traffic is cut as `cut` says.
    fn cuttable_endpoint(
        own: &EndpointKey,
        peer: &EndpointKey,
        cut: &Arc<Cut>,
        kind: Kind,
    ) -> (
        quinn::Endpoint,
        SocketAddr,
        crate::path::RelayPipes,
        crate::path::Fallback,
    ) {
        let (socket, addr) = test_socket(kind);
        let inner = quinn::default_runtime()
            .unwrap()
            .wrap_udp_socket(socket)
            .unwrap();
        let wrapped = Arc::new(Cuttable {
            inner,
            cut: cut.clone(),
        });
        let (endpoint, pipes, fallback) = endpoint_on(wrapped, own, &peer.public(), false).unwrap();
        (endpoint, addr, pipes, fallback)
    }

    /// Two sides connected directly over cuttable sockets, with a relay
    /// stand-in between their pipes that is not contacted yet.
    struct Direct {
        sender: quinn::Connection,
        receiver: quinn::Connection,
        sender_fallback: crate::path::Fallback,
        receiver_fallback: crate::path::Fallback,
        send_gate: crate::relay::Gate,
        recv_gate: crate::relay::Gate,
        sender_cut: Arc<Cut>,
        receiver_cut: Arc<Cut>,
        _held: (quinn::Endpoint, quinn::Endpoint, quinn::SendStream),
    }

    async fn direct() -> Direct {
        direct_on(Kind::V4).await
    }

    async fn direct_on(kind: Kind) -> Direct {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let (sender_cut, receiver_cut) = (Arc::new(Cut::default()), Arc::new(Cut::default()));
        let (sender, sender_addr, pa, sender_fallback) =
            cuttable_endpoint(&ka, &kb, &sender_cut, kind);
        let (receiver, receiver_addr, pb, receiver_fallback) =
            cuttable_endpoint(&kb, &ka, &receiver_cut, kind);
        let (send_gate, recv_gate) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        cross(pa, pb, send_gate.clone(), recv_gate.clone());
        let wait = Duration::from_secs(8);
        let to_sender = Paths {
            direct: vec![sender_addr],
            relay: Some(recv_gate.clone()),
            relay_only: false,
        };
        let to_receiver = Paths {
            direct: vec![receiver_addr],
            relay: Some(send_gate.clone()),
            relay_only: false,
        };
        let (r, s) = tokio::join!(
            async {
                let conn = receiver_connection(&receiver, &to_sender, wait)
                    .await
                    .unwrap();
                let (mut ctl, _recv) = conn.open_bi().await.unwrap();
                ctl.write_all(b"x").await.unwrap();
                (conn, ctl)
            },
            sender_connection(&sender, &to_receiver, wait),
        );
        let (receiver_conn, ctl) = r;
        let (sender_conn, _send, _recv) = s.unwrap();
        let canonical = crate::path::canonical;
        assert_eq!(canonical(sender_conn.remote_address()), receiver_addr);
        assert_eq!(canonical(receiver_conn.remote_address()), sender_addr);
        assert!(!send_gate.is_open() && !recv_gate.is_open());
        Direct {
            sender: sender_conn,
            receiver: receiver_conn,
            sender_fallback,
            receiver_fallback,
            send_gate,
            recv_gate,
            sender_cut,
            receiver_cut,
            _held: (sender, receiver, ctl),
        }
    }

    impl Direct {
        /// A watch on each side, with `silence` as the wait.
        fn watch_both(&self, silence: Duration) -> (crate::path::Watch, crate::path::Watch) {
            (self.watch_sender(silence), self.watch(silence, false))
        }

        fn watch_sender(&self, silence: Duration) -> crate::path::Watch {
            self.watch(silence, true)
        }

        fn watch(&self, silence: Duration, sender: bool) -> crate::path::Watch {
            let (fallback, conn, gate) = if sender {
                (&self.sender_fallback, &self.sender, &self.send_gate)
            } else {
                (&self.receiver_fallback, &self.receiver, &self.recv_gate)
            };
            crate::path::Watch::spawn(fallback, conn.clone(), gate.clone(), silence)
        }
    }

    /// Send 4 MiB from the sender: the first half while the path works,
    /// then call `cut`, then the rest. True when everything arrived, intact,
    /// within `within`.
    async fn send_across(d: &Direct, cut: impl FnOnce(), within: Duration) -> bool {
        let data: Vec<u8> = (0..4 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
        let (first, second) = data.split_at(data.len() / 2);
        let mut out = d.sender.open_uni().await.unwrap();
        out.write_all(first).await.unwrap();
        let mut incoming = d.receiver.accept_uni().await.unwrap();
        let mut got = vec![0u8; first.len()];
        incoming.read_exact(&mut got).await.unwrap();
        cut();
        let rest = second.to_vec();
        let write = tokio::spawn(async move {
            let _ = out.write_all(&rest).await;
            let _ = out.finish();
            out
        });
        let Ok(Ok(read)) = tokio::time::timeout(within, incoming.read_to_end(usize::MAX)).await
        else {
            return false;
        };
        got.extend_from_slice(&read);
        let _out = write.await;
        got == data
    }

    /// A direct connection whose path stops carrying anything after the
    /// handshake moves onto the relay, and the transfer goes on (#185).
    /// Before, nothing moved, and QUIC gave up after its 30-second idle
    /// timeout ("timed out") although the relay would have worked. Here the
    /// direct path dies both ways, as when a phone's Wi-Fi drops; the
    /// watch on each side notices on its own and the sides meet again on
    /// the relay.
    #[tokio::test]
    async fn a_direct_connection_that_goes_quiet_moves_to_the_relay() {
        goes_quiet_and_moves(Kind::V4).await;
    }

    /// #403: the same on dual-stack sockets, over IPv4 and over IPv6: the
    /// watch follows QUIC's address in its own family and the relay's
    /// datagrams arrive in that family, so QUIC never sees a second
    /// address.
    #[tokio::test]
    async fn a_dual_stack_connection_that_goes_quiet_moves_to_the_relay() {
        if !has_ipv6() {
            return;
        }
        goes_quiet_and_moves(Kind::DualOverV4).await;
        goes_quiet_and_moves(Kind::DualOverV6).await;
    }

    async fn goes_quiet_and_moves(kind: Kind) {
        let d = direct_on(kind).await;
        let _watches = d.watch_both(Duration::from_secs(2));
        let addresses = (d.sender.remote_address(), d.receiver.remote_address());
        let arrived = send_across(
            &d,
            || {
                d.sender_cut.set(true, true);
                d.receiver_cut.set(true, true);
            },
            Duration::from_secs(25),
        )
        .await;
        assert!(
            arrived,
            "the transfer stalled once the direct path went quiet"
        );
        assert!(d.sender_fallback.moved() && d.receiver_fallback.moved());
        assert!(d.send_gate.is_open() && d.recv_gate.is_open());
        // QUIC still sees the direct address: nothing had to migrate.
        assert_eq!(
            (d.sender.remote_address(), d.receiver.remote_address()),
            addresses
        );
    }

    /// When only one direction dies, the side that stops hearing moves
    /// first, the other stops hearing it and follows, and the transfer
    /// goes on (#185 review).
    #[tokio::test]
    async fn a_direct_path_that_dies_one_way_moves_to_the_relay() {
        let d = direct().await;
        let _watches = d.watch_both(Duration::from_secs(2));
        // The sender's datagrams no longer reach the receiver.
        let arrived = send_across(
            &d,
            || d.sender_cut.set(true, false),
            Duration::from_secs(25),
        )
        .await;
        assert!(arrived, "the transfer stalled once one direction died");
        assert!(d.sender_fallback.moved() && d.receiver_fallback.moved());
    }

    /// A side that moved comes back as soon as the direct path carries
    /// datagrams again, so a side whose peer did not move (no shared relay,
    /// or a link closed during setup, or a peer that was only paused) does
    /// not lose a direct path that recovers (#185 review). Here only the
    /// sender watches; the path is gone until the sender has heard nothing
    /// for longer than its wait and moved, then comes back.
    ///
    /// #395: the move is waited for from the moment of the cut, with a
    /// deadline, instead of a fixed sleep from the start, and the transfer
    /// gets time to pick up again. While the path is gone QUIC doubles its
    /// wait before each resend, and what the sender resends while on the
    /// relay is lost, since the receiver is not on it; so once the path is
    /// back the transfer can stand still for some seconds before QUIC
    /// resends (measured on Linux). That is the likely reason the old
    /// 25-second limit was missed three times on a slow runner
    /// (windows-11-arm), where only the missed limit was seen; the failure
    /// message below now shows the timing. How soon the transfer picks up
    /// again is not what this test checks (#435); that it picks up at all,
    /// directly, is.
    #[tokio::test]
    async fn a_side_that_moved_comes_back_when_the_direct_path_returns() {
        let silence = Duration::from_secs(2);
        // Several times the wait plus a tick: a slow runner still moves
        // well within it.
        let move_deadline = Duration::from_secs(15);
        // From the cut. A connection that is really lost ends before this,
        // at QUIC's 30-second idle timeout, so a failure still shows; only
        // a slow restart has to fit.
        let arrive_deadline = Duration::from_secs(45);
        let d = direct().await;
        let _watch = d.watch_sender(silence);
        let (sender_cut, receiver_cut) = (d.sender_cut.clone(), d.receiver_cut.clone());
        let fallback = d.sender_fallback.clone();
        let (was_cut, cut_at) = tokio::sync::oneshot::channel::<tokio::time::Instant>();
        let healed = tokio::spawn(async move {
            let cut = cut_at.await.ok()?;
            let moved = tokio::time::timeout(move_deadline, async {
                while !fallback.moved() {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .is_ok();
            let after = cut.elapsed();
            sender_cut.set(false, false);
            receiver_cut.set(false, false);
            Some((moved, after))
        });
        let arrived = send_across(
            &d,
            || {
                d.sender_cut.set(true, true);
                d.receiver_cut.set(true, true);
                let _ = was_cut.send(tokio::time::Instant::now());
            },
            arrive_deadline,
        )
        .await;
        let (moved, after) = healed.await.unwrap().expect("the path was never cut");
        assert!(
            moved,
            "the sender did not move within {move_deadline:?} of the cut"
        );
        assert!(
            arrived,
            "the transfer did not survive a direct path that came back \
             (moved {after:?} after the cut; sender: {:?})",
            d.sender.stats().path
        );
        assert!(!d.sender_fallback.moved(), "the sender stayed on the relay");
    }

    /// An idle direct connection stays direct: QUIC's keep-alives count as
    /// hearing from the other side, so a pause in the transfer (a person
    /// reading the offer, say) does not move it onto the relay (#185).
    #[tokio::test]
    async fn an_idle_direct_connection_stays_direct() {
        let d = direct().await;
        // Longer than one keep-alive interval, much shorter than the wait.
        let silence = Duration::from_secs(4);
        let _watch = d.watch_sender(silence);
        tokio::time::sleep(silence.saturating_mul(2)).await;
        assert!(
            !d.sender_fallback.moved(),
            "an idle connection moved to the relay"
        );
        assert!(!d.send_gate.is_open());
        assert!(d.sender.close_reason().is_none());
    }

    /// A try that ends without a connection does not hold up a later one
    /// that succeeds: its success is used at once, not at the next fresh
    /// try (#185 review). The path starts working just after the first try
    /// gives up at HANDSHAKE.
    #[tokio::test(start_paused = true)]
    async fn a_failed_try_does_not_delay_a_later_one() {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let (dialler, pa, _) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (listener, pb, _) = endpoint(sb, &kb, &ka.public()).unwrap();
        let (ga, gb) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        gb.open();
        let after = HANDSHAKE.checked_add(Duration::from_millis(200)).unwrap();
        cross_from(pa, pb, ga.clone(), gb, after);
        let accept = tokio::spawn(async move {
            let conn = listener.accept().await.unwrap().await.unwrap();
            tokio::time::sleep(Duration::from_secs(60)).await;
            drop(conn);
        });
        let paths = Paths {
            direct: Vec::new(),
            relay: Some(ga),
            relay_only: true,
        };
        let start = tokio::time::Instant::now();
        let conn = connect_any(&dialler, &paths).await.unwrap();
        let took = start.elapsed();
        accept.abort();
        assert_eq!(conn.remote_address(), crate::path::RELAY_PEER);
        // Fresh tries start at 0, 4, 8 and 12 seconds.
        assert!(
            took < ATTEMPT.saturating_mul(3),
            "connected only after {took:?}"
        );
    }

    /// #341: the socket asks for large kernel buffers. Linux grants
    /// 2 x min(request, cap), so the exact size is checked there; elsewhere
    /// the socket must at least get more than a plain one.
    #[test]
    fn the_socket_asks_for_large_buffers() {
        let plain = UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], 0))).unwrap();
        let plain = socket2::SockRef::from(&plain);
        let ours = bind_socket().unwrap();
        let ours = socket2::SockRef::from(&ours);
        let got = (
            ours.recv_buffer_size().unwrap(),
            ours.send_buffer_size().unwrap(),
        );
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let cap = |f: &str| {
                std::fs::read_to_string(f)
                    .ok()
                    .and_then(|v| v.trim().parse::<usize>().ok())
            };
            let want = |max: Option<usize>, default: usize| match max {
                Some(m) => SOCKET_BUFFER.min(m).saturating_mul(2),
                // An unreadable cap: the kernel doubles whatever it grants.
                None => default.saturating_add(1),
            };
            let pr = plain.recv_buffer_size().unwrap();
            let ps = plain.send_buffer_size().unwrap();
            let rmax = cap("/proc/sys/net/core/rmem_max");
            let wmax = cap("/proc/sys/net/core/wmem_max");
            assert!(
                got.0 >= want(rmax, pr),
                "receive buffer {} (cap {rmax:?})",
                got.0
            );
            assert!(
                got.1 >= want(wmax, ps),
                "send buffer {} (cap {wmax:?})",
                got.1
            );
        }
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        {
            let pr = plain.recv_buffer_size().unwrap();
            let ps = plain.send_buffer_size().unwrap();
            assert!(got.0 > pr, "receive buffer {} not above {pr}", got.0);
            assert!(got.1 > ps, "send buffer {} not above {ps}", got.1);
        }
    }

    /// #435: once a side that moved comes back to a direct path that
    /// recovered, the transfer picks up at once. The path is gone for
    /// longer than the wait, so the sender moves; the receiver does not
    /// (it does not watch), so what the sender sends while moved is lost.
    /// Before, QUIC had doubled its wait before each resend while the path
    /// was gone, and the transfer could stand still for 10 seconds or more
    /// after the sender came back. How long depends on where QUIC's wait
    /// happens to be, so one cut shows it only now and then (2 runs in 10
    /// stood still for 6 to 9 seconds on Linux); with three cuts the test
    /// failed 4 runs in 4 without the fix. That the sender sent its last
    /// packets again is checked too, so the fix is seen working whatever
    /// the timing.
    #[tokio::test]
    async fn a_transfer_picks_up_as_soon_as_the_sender_is_back() {
        for gone in [4, 6, 8].map(Duration::from_secs) {
            picks_up_after(gone).await;
        }
    }

    async fn picks_up_after(gone: Duration) {
        // From the sender's return to the last byte: loopback needs well
        // under a second; a slow runner gets ample room, still short of
        // the stand-still this test is about.
        let picks_up = Duration::from_secs(4);
        let d = direct().await;
        let _watch = d.watch_sender(Duration::from_secs(2));
        let (sender_cut, receiver_cut) = (d.sender_cut.clone(), d.receiver_cut.clone());
        let fallback = d.sender_fallback.clone();
        // How long a slow runner may take to move, and to come back.
        let deadline = Duration::from_secs(15);
        let (was_cut, cut_at) = tokio::sync::oneshot::channel::<tokio::time::Instant>();
        let back = tokio::spawn(async move {
            // The moment of the cut itself, not when this task woke.
            let cut = cut_at.await.ok()?;
            // Wait for the move with a deadline rather than read it once
            // after a fixed sleep: a slow runner may move late (#395).
            let moved = tokio::time::timeout(deadline, async {
                while !fallback.moved() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .is_ok();
            // Then keep the path gone for `gone` from the cut, if the move
            // took less.
            tokio::time::sleep(gone.saturating_sub(cut.elapsed())).await;
            sender_cut.set(false, false);
            receiver_cut.set(false, false);
            let came_back = tokio::time::timeout(deadline, async {
                while fallback.moved() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .is_ok();
            Some((moved, came_back, tokio::time::Instant::now()))
        });
        let arrived = send_across(
            &d,
            || {
                d.sender_cut.set(true, true);
                d.receiver_cut.set(true, true);
                let _ = was_cut.send(tokio::time::Instant::now());
            },
            Duration::from_secs(45),
        )
        .await;
        let done = tokio::time::Instant::now();
        let (moved, came_back, back_at) = back.await.unwrap().expect("the path was never cut");
        assert!(moved, "cut {gone:?}: the sender did not move");
        assert!(came_back, "cut {gone:?}: the sender did not come back");
        assert!(arrived, "cut {gone:?}: the transfer did not finish");
        // Something is sent again only if QUIC sent something while moved:
        // in a short cut it may have been waiting for its next probe the
        // whole time (#471). What went through the relay is sent again.
        let (rerouted, replayed) = (
            d.sender_fallback.rerouted_total(),
            d.sender_fallback.replayed(),
        );
        assert!(
            rerouted == 0 || replayed > 0,
            "cut {gone:?}: {rerouted} datagrams went through the relay, \
             none was sent again on coming back"
        );
        let took = done.saturating_duration_since(back_at);
        assert!(
            took <= picks_up,
            "cut {gone:?}: the transfer took {took:?} after the sender came back \
             ({rerouted} through the relay, {replayed} sent again; sender: {:?})",
            d.sender.stats().path
        );
    }

    /// Decision 0018 (step 3) / #32: when the system reports that the active
    /// network changed, both sides move onto the relay at once instead of
    /// waiting out `FALLBACK_SILENCE`. Here `silence` is 60 seconds, yet the
    /// 4 MiB transfer completes well before that once `notify()` fires.
    #[tokio::test]
    async fn a_network_change_moves_onto_the_relay_without_waiting_for_silence() {
        let d = direct().await;
        let silence = Duration::from_secs(60);
        let send_change = crate::path::NetworkChange::new();
        let recv_change = crate::path::NetworkChange::new();
        let _w1 = crate::path::Watch::spawn_with(
            &d.sender_fallback,
            d.sender.clone(),
            d.send_gate.clone(),
            silence,
            Some(send_change.clone()),
        );
        let _w2 = crate::path::Watch::spawn_with(
            &d.receiver_fallback,
            d.receiver.clone(),
            d.recv_gate.clone(),
            silence,
            Some(recv_change.clone()),
        );
        let arrived = send_across(
            &d,
            || {
                d.sender_cut.set(true, true);
                d.receiver_cut.set(true, true);
                send_change.notify();
                recv_change.notify();
            },
            Duration::from_secs(10),
        )
        .await;
        assert!(
            arrived,
            "the transfer did not move onto the relay on network change"
        );
        assert!(d.sender_fallback.moved() && d.receiver_fallback.moved());
        assert!(d.send_gate.is_open() && d.recv_gate.is_open());
    }

    /// If the system signals a network change while the direct path still
    /// carries packets (for instance, a secondary interface changed), the
    /// side moves back to the direct path as soon as datagrams keep arriving
    /// after `LATE`.
    #[tokio::test]
    async fn a_network_change_while_direct_still_works_comes_back() {
        let d = direct().await;
        let send_change = crate::path::NetworkChange::new();
        let _w = crate::path::Watch::spawn_with(
            &d.sender_fallback,
            d.sender.clone(),
            d.send_gate.clone(),
            Duration::from_secs(60),
            Some(send_change.clone()),
        );
        send_change.notify();
        let moved = tokio::time::timeout(Duration::from_secs(5), async {
            while !d.sender_fallback.moved() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .is_ok();
        assert!(moved, "the sender did not move on network change");
        let came_back = tokio::time::timeout(Duration::from_secs(10), async {
            while d.sender_fallback.moved() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .is_ok();
        assert!(
            came_back,
            "the sender stayed on the relay despite direct keep-alives"
        );
    }

    const FAST_MIGRATE: MigrateSchedule = MigrateSchedule {
        first: Duration::from_millis(80),
        max: Duration::from_millis(200),
        handshake: Duration::from_millis(500),
        sync: Duration::from_secs(2),
    };

    /// Carry datagrams between two endpoints' relay pipes while counting every
    /// forwarded byte (with an optional per-datagram pacing delay to emulate a
    /// slower relay path).
    fn cross_counting(
        a: crate::path::RelayPipes,
        b: crate::path::RelayPipes,
        ga: crate::relay::Gate,
        gb: crate::relay::Gate,
        gap: Duration,
    ) -> Arc<std::sync::atomic::AtomicU64> {
        use std::sync::atomic::{AtomicU64, Ordering};
        let bytes = Arc::new(AtomicU64::new(0));
        let (mut a_out, a_in, mut b_out, b_in) = (a.outgoing, a.incoming, b.outgoing, b.incoming);
        let (ga2, gb2) = (ga.clone(), gb.clone());
        let (ba, bb) = (Arc::clone(&bytes), Arc::clone(&bytes));
        tokio::spawn(async move {
            while let Some(d) = a_out.recv().await {
                if ga.is_open() && gb.is_open() {
                    if !gap.is_zero() {
                        tokio::time::sleep(gap).await;
                    }
                    ba.fetch_add(u64::try_from(d.len()).unwrap_or(0), Ordering::SeqCst);
                    let _ = b_in.send(d).await;
                }
            }
        });
        tokio::spawn(async move {
            while let Some(d) = b_out.recv().await {
                if ga2.is_open() && gb2.is_open() {
                    bb.fetch_add(u64::try_from(d.len()).unwrap_or(0), Ordering::SeqCst);
                    let _ = a_in.send(d).await;
                }
            }
        });
        bytes
    }

    /// Minimal local WebSocket relay server for `#32` tests that counts
    /// forwarded binary bytes, active client sockets, and total accepted
    /// connections.
    struct TestWsRelay {
        url: String,
        bytes: Arc<std::sync::atomic::AtomicU64>,
        active: Arc<std::sync::atomic::AtomicUsize>,
        accepts: Arc<std::sync::atomic::AtomicUsize>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for TestWsRelay {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    async fn spawn_test_ws_relay() -> TestWsRelay {
        use futures_util::{SinkExt, StreamExt};
        use std::collections::HashMap;
        use std::sync::Mutex;
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        use tokio_tungstenite::tungstenite::Message;
        use totaldrop_proto::relay as wire;

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", listener.local_addr().unwrap());
        let bytes = Arc::new(AtomicU64::new(0));
        let active = Arc::new(AtomicUsize::new(0));
        let accepts = Arc::new(AtomicUsize::new(0));

        type Peers = Arc<Mutex<HashMap<[u8; 32], tokio::sync::mpsc::UnboundedSender<Vec<u8>>>>>;
        let peers: Peers = Arc::new(Mutex::new(HashMap::new()));
        let (srv_bytes, srv_active, srv_accepts, srv_peers) = (
            Arc::clone(&bytes),
            Arc::clone(&active),
            Arc::clone(&accepts),
            Arc::clone(&peers),
        );
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                srv_accepts.fetch_add(1, Ordering::SeqCst);
                let (bytes, active, peers) = (
                    Arc::clone(&srv_bytes),
                    Arc::clone(&srv_active),
                    Arc::clone(&srv_peers),
                );
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(
                        tokio_tungstenite::MaybeTlsStream::Plain(stream),
                    )
                    .await
                    else {
                        return;
                    };
                    let challenge = EndpointKey::generate().unwrap().public();
                    if ws
                        .send(Message::Binary(wire::challenge(&challenge).into()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                    let Some(Ok(Message::Binary(hello))) = ws.next().await else {
                        return;
                    };
                    let Some((key, _sig)) = wire::parse_hello(&hello) else {
                        return;
                    };
                    if ws.send(Message::Binary(wire::ok().into())).await.is_err() {
                        return;
                    }
                    active.fetch_add(1, Ordering::SeqCst);
                    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
                    peers.lock().unwrap().insert(key, tx);
                    loop {
                        tokio::select! {
                            msg = ws.next() => match msg {
                                Some(Ok(Message::Binary(b))) => {
                                    bytes.fetch_add(
                                        u64::try_from(b.len()).unwrap_or(0),
                                        Ordering::SeqCst,
                                    );
                                    if let Some((to, datagrams)) = wire::parse_frame(&b) {
                                        let mut batch = wire::Batch::new(&key);
                                        for d in datagrams {
                                            let _ = batch.push(d);
                                        }
                                        let fwd = batch.finish();
                                        let target = peers.lock().unwrap().get(&to).cloned();
                                        if let Some(t) = target {
                                            let _ = t.send(fwd);
                                        }
                                    }
                                }
                                Some(Ok(Message::Ping(p))) => {
                                    let _ = ws.send(Message::Pong(p)).await;
                                }
                                Some(Ok(Message::Pong(_))) => {}
                                _ => break,
                            },
                            Some(fwd) = rx.recv() => {
                                if ws.send(Message::Binary(fwd.into())).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    peers.lock().unwrap().remove(&key);
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        TestWsRelay {
            url,
            bytes,
            active,
            accepts,
            task,
        }
    }

    /// Two sides that start connected over a counting relay stand-in while
    /// their cuttable direct UDP sockets are cut off (#32).
    struct Relayed {
        sender: quinn::Connection,
        receiver: quinn::Connection,
        sender_ep: quinn::Endpoint,
        receiver_ep: quinn::Endpoint,
        sender_addr: SocketAddr,
        receiver_addr: SocketAddr,
        sender_fallback: crate::path::Fallback,
        receiver_fallback: crate::path::Fallback,
        send_gate: crate::relay::Gate,
        recv_gate: crate::relay::Gate,
        sender_cut: Arc<Cut>,
        receiver_cut: Arc<Cut>,
        relay_bytes: Arc<std::sync::atomic::AtomicU64>,
        sender_ctl: Option<(quinn::SendStream, quinn::RecvStream)>,
        receiver_ctl: Option<(quinn::SendStream, quinn::RecvStream)>,
    }

    async fn relayed_on(kind: Kind, gap: Duration) -> Relayed {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let (sender_cut, receiver_cut) = (Arc::new(Cut::default()), Arc::new(Cut::default()));
        // Direct UDP is blocked at setup so both sides connect via the relay.
        sender_cut.set(true, true);
        receiver_cut.set(true, true);
        let (sender_ep, sender_addr, pa, sender_fallback) =
            cuttable_endpoint(&ka, &kb, &sender_cut, kind);
        let (receiver_ep, receiver_addr, pb, receiver_fallback) =
            cuttable_endpoint(&kb, &ka, &receiver_cut, kind);
        let (send_gate, recv_gate) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        let relay_bytes = cross_counting(pa, pb, send_gate.clone(), recv_gate.clone(), gap);
        let wait = Duration::from_secs(10);
        // Empty direct list during initial setup connects over relay immediately
        // (zero 1.2 s delay in tests); real direct addresses are passed to
        // `spawn_migration` afterward.
        let to_sender = Paths {
            direct: Vec::new(),
            relay: Some(recv_gate.clone()),
            relay_only: false,
        };
        let to_receiver = Paths {
            direct: Vec::new(),
            relay: Some(send_gate.clone()),
            relay_only: false,
        };
        let (r, s) = tokio::join!(
            async {
                let conn = receiver_connection(&receiver_ep, &to_sender, wait)
                    .await
                    .unwrap();
                let (mut send, recv) = conn.open_bi().await.unwrap();
                send.write_all(b"x").await.unwrap();
                (conn, send, recv)
            },
            sender_connection(&sender_ep, &to_receiver, wait),
        );
        let (receiver_conn, r_send, r_recv) = r;
        let (sender_conn, s_send, mut s_recv) = s.unwrap();
        let mut x = [0u8; 1];
        s_recv.read_exact(&mut x).await.unwrap();
        assert_eq!(&x, b"x");
        assert!(crate::path::is_relay(sender_conn.remote_address()));
        assert!(crate::path::is_relay(receiver_conn.remote_address()));
        Relayed {
            sender: sender_conn,
            receiver: receiver_conn,
            sender_ep,
            receiver_ep,
            sender_addr,
            receiver_addr,
            sender_fallback,
            receiver_fallback,
            send_gate,
            recv_gate,
            sender_cut,
            receiver_cut,
            relay_bytes,
            sender_ctl: Some((s_send, s_recv)),
            receiver_ctl: Some((r_send, r_recv)),
        }
    }

    async fn wait_until(deadline: Duration, mut pred: impl FnMut() -> bool) -> bool {
        tokio::time::timeout(deadline, async {
            while !pred() {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await
        .is_ok()
    }

    impl Relayed {
        fn spawn_migrations(
            &self,
            sender_direct: Vec<SocketAddr>,
            receiver_direct: Vec<SocketAddr>,
            silence: Duration,
        ) -> (crate::path::Watch, crate::path::Watch) {
            let sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: self.sender_ep.clone(),
                conn: self.sender.clone(),
                direct: sender_direct,
                relay_only: false,
                fallback: self.sender_fallback.clone(),
                parker: None,
                gate: self.send_gate.clone(),
                role: MigrateRole::Responder,
                schedule: FAST_MIGRATE,
                silence,
                network_change: None,
            }));
            let receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: self.receiver_ep.clone(),
                conn: self.receiver.clone(),
                direct: receiver_direct,
                relay_only: false,
                fallback: self.receiver_fallback.clone(),
                parker: None,
                gate: self.recv_gate.clone(),
                role: MigrateRole::Initiator,
                schedule: FAST_MIGRATE,
                silence,
                network_change: None,
            }));
            (sender_watch, receiver_watch)
        }
    }

    async fn migrate_stream_on(kind: Kind) {
        use std::sync::atomic::Ordering;

        let r = relayed_on(kind, Duration::ZERO).await;
        let _watches = r.spawn_migrations(
            vec![r.receiver_addr],
            vec![r.sender_addr],
            crate::path::FALLBACK_SILENCE,
        );
        let (sender_id, receiver_id) = (r.sender.stable_id(), r.receiver.stable_id());

        let part1: Vec<u8> = (0..1024 * 1024u32).map(|i| (i % 251) as u8).collect();
        let warm: Vec<u8> = (0..64 * 1024u32)
            .map(|i| (i.wrapping_add(7) % 251) as u8)
            .collect();
        let part2: Vec<u8> = (0..4 * 1024 * 1024u32)
            .map(|i| (i.wrapping_add(19) % 251) as u8)
            .collect();

        let mut out = r.sender.open_uni().await.unwrap();
        out.write_all(&part1).await.unwrap();
        let mut incoming = r.receiver.accept_uni().await.unwrap();
        let mut got1 = vec![0u8; part1.len()];
        incoming.read_exact(&mut got1).await.unwrap();
        assert_eq!(got1, part1);
        let bytes_before_open = r.relay_bytes.load(Ordering::SeqCst);
        assert!(
            bytes_before_open >= u64::try_from(part1.len()).unwrap(),
            "first part did not travel over the relay ({bytes_before_open} bytes)"
        );

        // Open the direct path mid-transfer while the stream stays open.
        r.sender_cut.set(false, false);
        r.receiver_cut.set(false, false);
        assert!(
            wait_until(Duration::from_secs(10), || {
                r.sender_fallback.upgraded_peer().is_some()
                    && r.receiver_fallback.upgraded_peer().is_some()
            })
            .await,
            "relayed connection ({kind:?}) did not migrate to direct"
        );
        assert!(!r.sender_fallback.moved() && !r.receiver_fallback.moved());

        // Drain any pre-migration datagram already in flight on the relay pipe
        // by completing one small direct exchange, then measure strictly zero
        // growth across 4 MiB of payload.
        out.write_all(&warm).await.unwrap();
        let mut got_warm = vec![0u8; warm.len()];
        incoming.read_exact(&mut got_warm).await.unwrap();
        assert_eq!(got_warm, warm);

        let bytes_after_migration = r.relay_bytes.load(Ordering::SeqCst);
        let p2 = part2.clone();
        let write = tokio::spawn(async move {
            out.write_all(&p2).await.unwrap();
            out.finish().unwrap();
            out
        });
        let got2 = tokio::time::timeout(Duration::from_secs(15), incoming.read_to_end(usize::MAX))
            .await
            .expect("post-migration stream timed out")
            .unwrap();
        let _out = write.await.unwrap();
        assert_eq!(got2, part2);

        let bytes_at_end = r.relay_bytes.load(Ordering::SeqCst);
        assert_eq!(
            bytes_at_end, bytes_after_migration,
            "relay bytes grew after migration ({bytes_after_migration} -> {bytes_at_end}) on {kind:?}"
        );
        // Exact same QUIC connections stayed up throughout.
        assert_eq!(r.sender.stable_id(), sender_id);
        assert_eq!(r.receiver.stable_id(), receiver_id);
        assert!(crate::path::is_relay(r.sender.remote_address()));
        assert!(crate::path::is_relay(r.receiver.remote_address()));
    }

    /// #32 (acceptance criteria 1 & 2): a relayed transfer migrates to a
    /// direct path as soon as one opens without interrupting an active stream,
    /// and bytes sent through the relay do not grow after migration.
    #[tokio::test]
    async fn a_relayed_transfer_migrates_to_a_direct_path_and_stops_using_the_relay() {
        migrate_stream_on(Kind::V4).await;
    }

    /// #32 + #403: relay-to-direct migration works on dual-stack sockets,
    /// including migrating from IPv4-mapped `RELAY_PEER` onto a native IPv6
    /// direct path.
    #[tokio::test]
    async fn a_dual_stack_relayed_transfer_migrates_to_direct_v4_and_v6() {
        if !has_ipv6() {
            return;
        }
        migrate_stream_on(Kind::DualOverV4).await;
        migrate_stream_on(Kind::DualOverV6).await;
    }

    /// #32 (acceptance criterion 2 over real WebSocket `relay::Link`): once a
    /// relayed transfer migrates to a direct path, both sides park and close
    /// their relay WebSockets and zero further bytes reach the relay server.
    #[tokio::test]
    async fn real_relay_link_closes_and_sends_zero_bytes_after_migration() {
        use std::sync::atomic::Ordering;

        let ws_relay = spawn_test_ws_relay().await;
        let (ka, kb) = (
            Arc::new(EndpointKey::generate().unwrap()),
            Arc::new(EndpointKey::generate().unwrap()),
        );
        let (sender_cut, receiver_cut) = (Arc::new(Cut::default()), Arc::new(Cut::default()));
        sender_cut.set(true, true);
        receiver_cut.set(true, true);
        let (sender_ep, sender_addr, pa, sender_fallback) =
            cuttable_endpoint(&ka, &kb, &sender_cut, Kind::V4);
        let (receiver_ep, receiver_addr, pb, receiver_fallback) =
            cuttable_endpoint(&kb, &ka, &receiver_cut, Kind::V4);
        let (send_gate, recv_gate) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        let send_link = crate::relay::spawn(
            ws_relay.url.clone(),
            ka.clone(),
            kb.public(),
            pa,
            send_gate.clone(),
        );
        let recv_link = crate::relay::spawn(
            ws_relay.url.clone(),
            kb.clone(),
            ka.public(),
            pb,
            recv_gate.clone(),
        );

        let wait = Duration::from_secs(10);
        let to_sender = Paths {
            direct: Vec::new(),
            relay: Some(recv_gate.clone()),
            relay_only: false,
        };
        let to_receiver = Paths {
            direct: Vec::new(),
            relay: Some(send_gate.clone()),
            relay_only: false,
        };
        let (r, s) = tokio::join!(
            async {
                let conn = receiver_connection(&receiver_ep, &to_sender, wait)
                    .await
                    .unwrap();
                let (mut send, recv) = conn.open_bi().await.unwrap();
                send.write_all(b"x").await.unwrap();
                (conn, send, recv)
            },
            sender_connection(&sender_ep, &to_receiver, wait),
        );
        let (receiver_conn, _r_ctl, _r_in) = r;
        let (sender_conn, _s_ctl, mut s_in) = s.unwrap();
        let mut x = [0u8; 1];
        s_in.read_exact(&mut x).await.unwrap();

        let _sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
            endpoint: sender_ep.clone(),
            conn: sender_conn.clone(),
            direct: vec![receiver_addr],
            relay_only: false,
            fallback: sender_fallback.clone(),
            parker: Some(send_link.parker()),
            gate: send_gate,
            role: MigrateRole::Responder,
            schedule: FAST_MIGRATE,
            silence: crate::path::FALLBACK_SILENCE,
            network_change: None,
        }));
        let _receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
            endpoint: receiver_ep.clone(),
            conn: receiver_conn.clone(),
            direct: vec![sender_addr],
            relay_only: false,
            fallback: receiver_fallback.clone(),
            parker: Some(recv_link.parker()),
            gate: recv_gate,
            role: MigrateRole::Initiator,
            schedule: FAST_MIGRATE,
            silence: crate::path::FALLBACK_SILENCE,
            network_change: None,
        }));

        let first: Vec<u8> = (0..1024 * 1024u32).map(|i| (i % 251) as u8).collect();
        let rest: Vec<u8> = (0..3 * 1024 * 1024u32)
            .map(|i| (i.wrapping_add(31) % 251) as u8)
            .collect();
        let mut out = sender_conn.open_uni().await.unwrap();
        out.write_all(&first).await.unwrap();
        let mut incoming = receiver_conn.accept_uni().await.unwrap();
        let mut got1 = vec![0u8; first.len()];
        incoming.read_exact(&mut got1).await.unwrap();
        assert_eq!(got1, first);
        assert!(
            ws_relay.bytes.load(Ordering::SeqCst) >= u64::try_from(first.len()).unwrap(),
            "initial payload did not cross the WebSocket relay"
        );

        // Open direct UDP; wait until both sides migrate and both relay
        // WebSockets close on the server.
        sender_cut.set(false, false);
        receiver_cut.set(false, false);
        assert!(
            wait_until(Duration::from_secs(10), || {
                sender_fallback.upgraded_peer().is_some()
                    && receiver_fallback.upgraded_peer().is_some()
                    && ws_relay.active.load(Ordering::SeqCst) == 0
            })
            .await,
            "relay WebSockets did not close after migration (active={})",
            ws_relay.active.load(Ordering::SeqCst)
        );
        let bytes_after_close = ws_relay.bytes.load(Ordering::SeqCst);
        let accepts_after_close = ws_relay.accepts.load(Ordering::SeqCst);

        let payload = rest.clone();
        let writer = tokio::spawn(async move {
            out.write_all(&payload).await.unwrap();
            out.finish().unwrap();
            out
        });
        let got2 = tokio::time::timeout(Duration::from_secs(15), incoming.read_to_end(usize::MAX))
            .await
            .expect("post-migration stream timed out")
            .unwrap();
        let _out = writer.await.unwrap();
        assert_eq!(got2, rest);

        assert_eq!(
            ws_relay.bytes.load(Ordering::SeqCst),
            bytes_after_close,
            "WebSocket relay bytes grew after migration"
        );
        assert_eq!(
            ws_relay.accepts.load(Ordering::SeqCst),
            accepts_after_close,
            "parked relay link reconnected after migration"
        );
    }

    /// #32 + #185 + #435: full lifecycle over a real WebSocket `relay::Link`:
    /// `Relay` -> `UpgradedDirect` (WebSockets park & close, 0 bytes on relay)
    /// -> direct drops -> `UpgradedOnRelay` (parked WebSocket reconnects and
    /// carries data) -> direct heals -> `Step::Back` returns to `UpgradedDirect`
    /// with `#435` datagram replay.
    #[tokio::test]
    async fn real_relay_link_full_cycle_relay_to_direct_to_fallback_and_back() {
        use std::sync::atomic::Ordering;

        let ws_relay = spawn_test_ws_relay().await;
        let (ka, kb) = (
            Arc::new(EndpointKey::generate().unwrap()),
            Arc::new(EndpointKey::generate().unwrap()),
        );
        let (sender_cut, receiver_cut) = (Arc::new(Cut::default()), Arc::new(Cut::default()));
        sender_cut.set(true, true);
        receiver_cut.set(true, true);
        let (sender_ep, sender_addr, pa, sender_fallback) =
            cuttable_endpoint(&ka, &kb, &sender_cut, Kind::V4);
        let (receiver_ep, receiver_addr, pb, receiver_fallback) =
            cuttable_endpoint(&kb, &ka, &receiver_cut, Kind::V4);
        let (send_gate, recv_gate) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        let send_link = crate::relay::spawn(
            ws_relay.url.clone(),
            ka.clone(),
            kb.public(),
            pa,
            send_gate.clone(),
        );
        let recv_link = crate::relay::spawn(
            ws_relay.url.clone(),
            kb.clone(),
            ka.public(),
            pb,
            recv_gate.clone(),
        );

        let wait = Duration::from_secs(10);
        let to_sender = Paths {
            direct: Vec::new(),
            relay: Some(recv_gate.clone()),
            relay_only: false,
        };
        let to_receiver = Paths {
            direct: Vec::new(),
            relay: Some(send_gate.clone()),
            relay_only: false,
        };
        let (r, s) = tokio::join!(
            async {
                let conn = receiver_connection(&receiver_ep, &to_sender, wait)
                    .await
                    .unwrap();
                let (mut send, recv) = conn.open_bi().await.unwrap();
                send.write_all(b"x").await.unwrap();
                (conn, send, recv)
            },
            sender_connection(&sender_ep, &to_receiver, wait),
        );
        let (receiver_conn, _r_ctl, _r_in) = r;
        let (sender_conn, _s_ctl, mut s_in) = s.unwrap();
        let mut x = [0u8; 1];
        s_in.read_exact(&mut x).await.unwrap();

        // Sender watches with a short 1 s silence while receiver keeps 30 s so
        // cutting direct briefly moves sender onto the relay (`UpgradedOnRelay`)
        // while receiver keeps sending directly, exercising `Step::Back` +
        // `#435` replay when direct heals.
        let _sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
            endpoint: sender_ep.clone(),
            conn: sender_conn.clone(),
            direct: vec![receiver_addr],
            relay_only: false,
            fallback: sender_fallback.clone(),
            parker: Some(send_link.parker()),
            gate: send_gate,
            role: MigrateRole::Responder,
            schedule: FAST_MIGRATE,
            silence: Duration::from_secs(1),
            network_change: None,
        }));
        let _receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
            endpoint: receiver_ep.clone(),
            conn: receiver_conn.clone(),
            direct: vec![sender_addr],
            relay_only: false,
            fallback: receiver_fallback.clone(),
            parker: Some(recv_link.parker()),
            gate: recv_gate,
            role: MigrateRole::Initiator,
            schedule: FAST_MIGRATE,
            silence: Duration::from_secs(30),
            network_change: None,
        }));

        // 1. Relay phase.
        let part1 = vec![0x11u8; 256 * 1024];
        let mut out = sender_conn.open_uni().await.unwrap();
        out.write_all(&part1).await.unwrap();
        let mut incoming = receiver_conn.accept_uni().await.unwrap();
        let mut got1 = vec![0u8; part1.len()];
        incoming.read_exact(&mut got1).await.unwrap();
        assert_eq!(got1, part1);
        assert!(ws_relay.bytes.load(Ordering::SeqCst) >= u64::try_from(part1.len()).unwrap());

        // 2. Relay -> UpgradedDirect: both WebSockets close and 1 MiB flows directly.
        sender_cut.set(false, false);
        receiver_cut.set(false, false);
        assert!(
            wait_until(Duration::from_secs(10), || {
                sender_fallback.upgraded_peer().is_some()
                    && receiver_fallback.upgraded_peer().is_some()
                    && ws_relay.active.load(Ordering::SeqCst) == 0
            })
            .await,
            "full cycle did not migrate and close WebSockets"
        );
        let bytes_after_migrate = ws_relay.bytes.load(Ordering::SeqCst);
        let accepts_after_migrate = ws_relay.accepts.load(Ordering::SeqCst);

        let part2 = vec![0x22u8; 1024 * 1024];
        let p2 = part2.clone();
        let write2 = tokio::spawn(async move {
            out.write_all(&p2).await.unwrap();
            out
        });
        let mut got2 = vec![0u8; part2.len()];
        tokio::time::timeout(Duration::from_secs(15), incoming.read_exact(&mut got2))
            .await
            .expect("direct phase timed out")
            .unwrap();
        let mut out = write2.await.unwrap();
        assert_eq!(got2, part2);
        assert_eq!(ws_relay.bytes.load(Ordering::SeqCst), bytes_after_migrate);
        assert_eq!(
            ws_relay.accepts.load(Ordering::SeqCst),
            accepts_after_migrate
        );

        // 3. UpgradedDirect -> UpgradedOnRelay on sender: cut direct UDP while
        // writing so sender's parked WebSocket reconnects and queues `#435`
        // rerouted datagrams.
        sender_cut.set(true, true);
        receiver_cut.set(true, true);
        let part3 = vec![0x33u8; 512 * 1024];
        let p3 = part3.clone();
        let writer = tokio::spawn(async move {
            out.write_all(&p3).await.unwrap();
            out.finish().unwrap();
            out
        });
        assert!(
            wait_until(Duration::from_secs(10), || {
                sender_fallback.moved()
                    && ws_relay.accepts.load(Ordering::SeqCst) > accepts_after_migrate
                    && sender_fallback.rerouted_total() > 0
                    && ws_relay.bytes.load(Ordering::SeqCst) > bytes_after_migrate
            })
            .await,
            "sender did not fall back onto the parked WebSocket relay (moved={}, accepts={}, rerouted={}, bytes={} vs {})",
            sender_fallback.moved(),
            ws_relay.accepts.load(Ordering::SeqCst),
            sender_fallback.rerouted_total(),
            ws_relay.bytes.load(Ordering::SeqCst),
            bytes_after_migrate
        );

        // 4. Heal direct UDP -> receiver's direct packets wake sender via
        // `Step::Back`, `#435` replays rerouted datagrams, and transfer finishes.
        sender_cut.set(false, false);
        receiver_cut.set(false, false);
        let got3 = tokio::time::timeout(Duration::from_secs(15), incoming.read_to_end(usize::MAX))
            .await
            .expect("stream did not recover via Step::Back")
            .unwrap();
        let _out = writer.await.unwrap();
        assert_eq!(got3, part3);
        assert!(
            wait_until(Duration::from_secs(5), || {
                !sender_fallback.moved() && sender_fallback.replayed() > 0
            })
            .await,
            "sender did not return to UpgradedDirect with #435 replay (moved={}, replayed={})",
            sender_fallback.moved(),
            sender_fallback.replayed()
        );
    }

    /// #32 (acceptance criterion 3): Noise XXpsk3 + ML-KEM-768 session keys,
    /// verification words, peer certificate, and encrypted STREAM file
    /// transfer remain unchanged and uninterrupted across relay-to-direct
    /// migration.
    #[tokio::test]
    async fn keys_and_peer_verification_stay_unchanged_across_migration() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use totaldrop_crypto::identity::DeviceKeys;

        // Pace the relay gently (1 ms per datagram) so the 4 MiB file stays
        // in flight long enough for migration to fire mid-transfer deterministically.
        let mut r = relayed_on(Kind::V4, Duration::from_millis(1)).await;
        let (sk, rk) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let (sc, rc) = (
            crate::pairing::issue_certificate(&sk),
            crate::pairing::issue_certificate(&rk),
        );
        let psk = [0x42u8; 32];
        let mailbox_id = [0x24u8; 16];

        let (s_send, s_recv) = r.sender_ctl.take().unwrap();
        let (r_send, r_recv) = r.receiver_ctl.take().unwrap();
        let (s_chan, r_chan) = tokio::join!(
            crate::secure::handshake_on(
                s_send,
                s_recv,
                crate::secure::HandshakeInput {
                    keys: &sk,
                    peer: &rc,
                    psk,
                    mailbox_id,
                },
                false,
            ),
            crate::secure::handshake_on(
                r_send,
                r_recv,
                crate::secure::HandshakeInput {
                    keys: &rk,
                    peer: &sc,
                    psk,
                    mailbox_id,
                },
                true,
            ),
        );
        let s_chan = s_chan.unwrap();
        let mut r_chan = r_chan.unwrap();
        let words_before = (s_chan.verification, r_chan.verification);
        assert_eq!(words_before.0, words_before.1);
        let (sender_id, receiver_id) = (r.sender.stable_id(), r.receiver.stable_id());

        let _watches = r.spawn_migrations(
            vec![r.receiver_addr],
            vec![r.sender_addr],
            crate::path::FALLBACK_SILENCE,
        );

        let src_dir = tempfile::tempdir().unwrap();
        let dst_dir = tempfile::tempdir().unwrap();
        let file_path = src_dir.path().join("payload.bin");
        let file_bytes: Vec<u8> = (0..4 * 1024 * 1024u32)
            .map(|i| ((i.wrapping_mul(31)) % 251) as u8)
            .collect();
        std::fs::write(&file_path, &file_bytes).unwrap();
        let (entries, skipped) = crate::transfer::scan(std::slice::from_ref(&file_path)).unwrap();
        assert_eq!(skipped, 0);

        let opened = Arc::new(AtomicBool::new(false));
        let (sc_cut, rc_cut, opened_cb) = (
            r.sender_cut.clone(),
            r.receiver_cut.clone(),
            Arc::clone(&opened),
        );
        let progress: crate::transfer::Progress = Arc::new(move |done, _total| {
            if done >= 256 * 1024 && !opened_cb.swap(true, Ordering::SeqCst) {
                sc_cut.set(false, false);
                rc_cut.set(false, false);
            }
        });
        let stop = crate::Stop::new();
        let noop_progress: crate::transfer::Progress = Arc::new(|_, _| {});

        let (send_res, recv_res) = tokio::join!(
            crate::transfer::send_files_on(
                &r.sender,
                s_chan,
                &sk,
                entries,
                false,
                progress,
                &stop,
                Some(&r.sender_fallback),
            ),
            async {
                let offer = crate::transfer::receive_offer(&mut r_chan, &sc).await?;
                assert_eq!(r_chan.verification, words_before.1);
                crate::transfer::accept_on(
                    &r.receiver,
                    r_chan,
                    offer,
                    dst_dir.path(),
                    noop_progress,
                    &stop,
                    Some(&r.receiver_fallback),
                )
                .await
            },
        );
        let send_report = send_res.unwrap();
        let recv_report = recv_res.unwrap();
        assert_eq!(send_report.files_ok, 1);
        assert_eq!(send_report.files_failed, 0);
        assert_eq!(recv_report.files_ok, 1);
        assert_eq!(recv_report.files_failed, 0);
        assert!(
            opened.load(Ordering::SeqCst),
            "progress did not trigger cut open"
        );
        assert!(
            r.sender_fallback.upgraded_peer().is_some()
                && r.receiver_fallback.upgraded_peer().is_some(),
            "file transfer did not migrate to direct mid-transfer"
        );
        let total_relay_bytes = r.relay_bytes.load(Ordering::SeqCst);
        assert!(
            total_relay_bytes < u64::try_from(file_bytes.len()).unwrap(),
            "4 MiB STREAM file did not move off the relay mid-transfer ({total_relay_bytes} relay bytes)"
        );
        assert_eq!(r.sender.stable_id(), sender_id);
        assert_eq!(r.receiver.stable_id(), receiver_id);
        let received = std::fs::read(dst_dir.path().join("payload.bin")).unwrap();
        assert_eq!(received, file_bytes);
    }

    /// #32: migration succeeds when only one side knows the other's direct
    /// address (asymmetric NAT); the accepting side learns the peer's live UDP
    /// address from the authenticated direct probe.
    #[tokio::test]
    async fn migration_works_when_only_one_side_has_a_direct_address() {
        for initiator_dials in [true, false] {
            let r = relayed_on(Kind::V4, Duration::ZERO).await;
            let (sender_direct, receiver_direct) = if initiator_dials {
                (Vec::new(), vec![r.sender_addr])
            } else {
                (vec![r.receiver_addr], Vec::new())
            };
            let _watches = r.spawn_migrations(
                sender_direct,
                receiver_direct,
                crate::path::FALLBACK_SILENCE,
            );

            r.sender_cut.set(false, false);
            r.receiver_cut.set(false, false);
            assert!(
                wait_until(Duration::from_secs(10), || {
                    r.sender_fallback.upgraded_peer().is_some()
                        && r.receiver_fallback.upgraded_peer().is_some()
                })
                .await,
                "asymmetric migration failed (initiator_dials={initiator_dials})"
            );
            assert_eq!(r.sender_fallback.upgraded_peer(), Some(r.receiver_addr));
            assert_eq!(r.receiver_fallback.upgraded_peer(), Some(r.sender_addr));

            let mut out = r.sender.open_uni().await.unwrap();
            let payload = vec![0xABu8; 256 * 1024];
            out.write_all(&payload).await.unwrap();
            out.finish().unwrap();
            let mut incoming = r.receiver.accept_uni().await.unwrap();
            let got =
                tokio::time::timeout(Duration::from_secs(10), incoming.read_to_end(usize::MAX))
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(got, payload);
        }
    }

    /// #32: a broken one-way direct path never stalls or disrupts the active
    /// relayed transfer, even while direct probes actively arrive on the
    /// one-way UDP socket.
    #[tokio::test]
    async fn a_one_way_direct_path_does_not_interrupt_the_relayed_transfer() {
        let r = relayed_on(Kind::V4, Duration::from_millis(1)).await;
        let _watches = r.spawn_migrations(
            vec![r.receiver_addr],
            vec![r.sender_addr],
            crate::path::FALLBACK_SILENCE,
        );
        // Only sender -> receiver UDP gets through; return packets are dropped.
        r.sender_cut.set(false, true);
        r.receiver_cut.set(true, false);

        let part1: Vec<u8> = (0..128 * 1024u32).map(|i| (i % 251) as u8).collect();
        let part2: Vec<u8> = (0..256 * 1024u32)
            .map(|i| (i.wrapping_add(13) % 251) as u8)
            .collect();
        let mut out = r.sender.open_uni().await.unwrap();
        out.write_all(&part1).await.unwrap();
        let mut incoming = r.receiver.accept_uni().await.unwrap();
        let mut got1 = vec![0u8; part1.len()];
        incoming.read_exact(&mut got1).await.unwrap();
        assert_eq!(got1, part1);

        // Wait deterministically until direct UDP probes have actually reached
        // receiver over the one-way link while the relayed stream stays open.
        assert!(
            wait_until(Duration::from_secs(5), || {
                r.sender_cut.udp_sent() > 0 && r.receiver_cut.udp_rcvd() > 0
            })
            .await,
            "direct probes did not hit the one-way UDP socket"
        );

        let p2 = part2.clone();
        let writer = tokio::spawn(async move {
            out.write_all(&p2).await.unwrap();
            out.finish().unwrap();
            out
        });
        let got2 = tokio::time::timeout(Duration::from_secs(15), incoming.read_to_end(usize::MAX))
            .await
            .expect("one-way direct path stalled relayed transfer")
            .unwrap();
        let _out = writer.await.unwrap();
        assert_eq!(got2, part2);
        assert!(r.sender_fallback.upgraded_peer().is_none());
        assert!(r.receiver_fallback.upgraded_peer().is_none());
    }

    /// #32 + T6: a privacy-mode side (`relay_only: true`), in either role,
    /// sends zero direct UDP packets (not even handshake replies) and never
    /// migrates even while the peer actively probes its real UDP address.
    #[tokio::test]
    async fn privacy_mode_never_migrates_to_a_direct_path() {
        for receiver_private in [true, false] {
            let r = relayed_on(Kind::V4, Duration::ZERO).await;
            let _sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: r.sender_ep.clone(),
                conn: r.sender.clone(),
                direct: vec![r.receiver_addr],
                relay_only: !receiver_private,
                fallback: r.sender_fallback.clone(),
                parker: None,
                gate: r.send_gate.clone(),
                role: MigrateRole::Responder,
                schedule: FAST_MIGRATE,
                silence: crate::path::FALLBACK_SILENCE,
                network_change: None,
            }));
            let _receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: r.receiver_ep.clone(),
                conn: r.receiver.clone(),
                direct: vec![r.sender_addr],
                relay_only: receiver_private,
                fallback: r.receiver_fallback.clone(),
                parker: None,
                gate: r.recv_gate.clone(),
                role: MigrateRole::Initiator,
                schedule: FAST_MIGRATE,
                silence: crate::path::FALLBACK_SILENCE,
                network_change: None,
            }));

            let (privacy_cut, peer_cut) = if receiver_private {
                (&r.receiver_cut, &r.sender_cut)
            } else {
                (&r.sender_cut, &r.receiver_cut)
            };

            r.sender_cut.set(false, false);
            r.receiver_cut.set(false, false);

            // Prove the non-privacy peer actually probed the privacy-mode
            // socket; `PathState::RelayOnly` skips `self.inner.poll_recv`
            // altogether (#32 + T6), so `privacy_cut.udp_rcvd()` remains 0.
            assert!(
                wait_until(Duration::from_secs(5), || peer_cut.udp_sent() > 0).await,
                "peer did not probe privacy-mode socket (receiver_private={receiver_private})"
            );

            // Wait past another probe cycle to ensure no delayed reply or migration.
            let migrated = wait_until(Duration::from_millis(350), || {
                r.sender_fallback.upgraded_peer().is_some()
                    || r.receiver_fallback.upgraded_peer().is_some()
            })
            .await;
            assert!(
                !migrated,
                "privacy-mode peer migrated off the relay (receiver_private={receiver_private})"
            );
            assert_eq!(
                privacy_cut.udp_rcvd(),
                0,
                "privacy-mode side polled direct UDP packets (receiver_private={receiver_private})"
            );
            assert_eq!(
                privacy_cut.udp_sent(),
                0,
                "privacy-mode side emitted direct UDP packets (receiver_private={receiver_private})"
            );

            let payload = vec![0x5Au8; 256 * 1024];
            let mut out = r.sender.open_uni().await.unwrap();
            out.write_all(&payload).await.unwrap();
            out.finish().unwrap();
            let mut incoming = r.receiver.accept_uni().await.unwrap();
            let got =
                tokio::time::timeout(Duration::from_secs(10), incoming.read_to_end(usize::MAX))
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(got, payload);
            assert_eq!(privacy_cut.udp_sent(), 0);
            assert!(r.sender_fallback.upgraded_peer().is_none());
            assert!(r.receiver_fallback.upgraded_peer().is_none());
        }
    }

    /// #32: probing an older v0 peer (which never calls `endpoint.accept()`
    /// after setup while leaving its direct UDP socket open) times out cleanly
    /// without disturbing the active relayed transfer, in either direction.
    #[tokio::test]
    async fn migration_to_older_v0_peer_does_not_interrupt_relayed_transfer() {
        for older_is_sender in [true, false] {
            let r = relayed_on(Kind::V4, Duration::from_millis(1)).await;
            let short_sync = MigrateSchedule {
                sync: Duration::from_millis(350),
                ..FAST_MIGRATE
            };
            let _new_watch = if older_is_sender {
                crate::path::Watch::from_handle(spawn_migration(Migration {
                    endpoint: r.receiver_ep.clone(),
                    conn: r.receiver.clone(),
                    direct: vec![r.sender_addr],
                    relay_only: false,
                    fallback: r.receiver_fallback.clone(),
                    parker: None,
                    gate: r.recv_gate.clone(),
                    role: MigrateRole::Initiator,
                    schedule: short_sync,
                    silence: crate::path::FALLBACK_SILENCE,
                    network_change: None,
                }))
            } else {
                crate::path::Watch::from_handle(spawn_migration(Migration {
                    endpoint: r.sender_ep.clone(),
                    conn: r.sender.clone(),
                    direct: vec![r.receiver_addr],
                    relay_only: false,
                    fallback: r.sender_fallback.clone(),
                    parker: None,
                    gate: r.send_gate.clone(),
                    role: MigrateRole::Responder,
                    schedule: short_sync,
                    silence: crate::path::FALLBACK_SILENCE,
                    network_change: None,
                }))
            };

            let (new_cut, old_cut) = if older_is_sender {
                (&r.receiver_cut, &r.sender_cut)
            } else {
                (&r.sender_cut, &r.receiver_cut)
            };

            r.sender_cut.set(false, false);
            r.receiver_cut.set(false, false);

            let part1 = vec![0x41u8; 64 * 1024];
            let part2 = vec![0x42u8; 256 * 1024];
            let mut out = r.sender.open_uni().await.unwrap();
            out.write_all(&part1).await.unwrap();
            let mut incoming = r.receiver.accept_uni().await.unwrap();
            let mut got1 = vec![0u8; part1.len()];
            incoming.read_exact(&mut got1).await.unwrap();
            assert_eq!(got1, part1);

            // Prove probes actually reached the older peer's open UDP socket
            // and neither side spuriously upgraded across a full probe sync
            // timeout window.
            assert!(
                wait_until(Duration::from_secs(5), || {
                    new_cut.udp_sent() > 0 && old_cut.udp_rcvd() > 0
                })
                .await,
                "probes never reached older peer (older_is_sender={older_is_sender})"
            );
            assert!(
                !wait_until(Duration::from_millis(450), || {
                    r.sender_fallback.upgraded_peer().is_some()
                        || r.receiver_fallback.upgraded_peer().is_some()
                })
                .await,
                "older v0 peer should never trigger direct migration"
            );

            let p2 = part2.clone();
            let writer = tokio::spawn(async move {
                out.write_all(&p2).await.unwrap();
                out.finish().unwrap();
                out
            });
            let got2 =
                tokio::time::timeout(Duration::from_secs(15), incoming.read_to_end(usize::MAX))
                    .await
                    .expect("older v0 peer transfer stalled during probing")
                    .unwrap();
            let _out = writer.await.unwrap();
            assert_eq!(got2, part2);
            assert!(r.sender.close_reason().is_none());
            assert!(r.receiver.close_reason().is_none());
            assert!(r.sender_fallback.upgraded_peer().is_none());
            assert!(r.receiver_fallback.upgraded_peer().is_none());
        }
    }

    /// #32 + #185: after a relayed connection migrates onto a direct path, if
    /// that direct path later drops (Wi-Fi drops), `Fallback::watch` moves
    /// both sides back onto the relay and the transfer still completes.
    #[tokio::test]
    async fn a_migrated_connection_falls_back_to_the_relay_when_direct_drops_again() {
        use std::sync::atomic::Ordering;

        let r = relayed_on(Kind::V4, Duration::ZERO).await;
        let _watches = r.spawn_migrations(
            vec![r.receiver_addr],
            vec![r.sender_addr],
            Duration::from_secs(2),
        );

        let part1 = vec![0x11u8; 512 * 1024];
        let part2 = vec![0x22u8; 1024 * 1024];
        let part3 = vec![0x33u8; 1024 * 1024];

        let mut out = r.sender.open_uni().await.unwrap();
        out.write_all(&part1).await.unwrap();
        let mut incoming = r.receiver.accept_uni().await.unwrap();
        let mut got1 = vec![0u8; part1.len()];
        incoming.read_exact(&mut got1).await.unwrap();
        assert_eq!(got1, part1);

        // 1. Migrate relay -> direct.
        r.sender_cut.set(false, false);
        r.receiver_cut.set(false, false);
        assert!(
            wait_until(Duration::from_secs(10), || {
                r.sender_fallback.upgraded_peer().is_some()
                    && r.receiver_fallback.upgraded_peer().is_some()
            })
            .await,
            "initial relay -> direct migration did not occur"
        );
        out.write_all(&part2).await.unwrap();
        let mut got2 = vec![0u8; part2.len()];
        incoming.read_exact(&mut got2).await.unwrap();
        assert_eq!(got2, part2);
        let relay_before_drop = r.relay_bytes.load(Ordering::SeqCst);

        // 2. Drop the direct path again -> both sides fall back to relay.
        r.sender_cut.set(true, true);
        r.receiver_cut.set(true, true);
        let p3 = part3.clone();
        let writer = tokio::spawn(async move {
            out.write_all(&p3).await.unwrap();
            out.finish().unwrap();
            out
        });
        let got3 = tokio::time::timeout(Duration::from_secs(25), incoming.read_to_end(usize::MAX))
            .await
            .expect("migrated connection stalled when direct path dropped again")
            .unwrap();
        let _out = writer.await.unwrap();
        assert_eq!(got3, part3);
        assert!(r.sender_fallback.moved() && r.receiver_fallback.moved());
        assert!(
            r.relay_bytes.load(Ordering::SeqCst) > relay_before_drop,
            "fallback traffic did not return to the relay"
        );
    }

    /// #32: a probe carrying an unexpected marker (truncated, wrong tag, zero
    /// DCID count, or overflow DCID count) or dropping mid-commit
    /// (`TDM0` -> `TDA0`, no `TDG0`) is rejected with exact reason codes,
    /// reverts responder state from `RelayAcceptingDirect` back to `Relay`,
    /// leaves the active relayed transfer intact, and allows a later valid
    /// probe to migrate.
    #[tokio::test]
    async fn malformed_or_aborted_migration_probe_recovers_and_keeps_transfer_alive() {
        let r = relayed_on(Kind::V4, Duration::ZERO).await;
        // Start responder only (with no outbound dials) so we can drive raw
        // probe connections from the receiver endpoint manually first.
        let _sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
            endpoint: r.sender_ep.clone(),
            conn: r.sender.clone(),
            direct: Vec::new(),
            relay_only: false,
            fallback: r.sender_fallback.clone(),
            parker: None,
            gate: r.send_gate.clone(),
            role: MigrateRole::Responder,
            schedule: MigrateSchedule {
                sync: Duration::from_millis(300),
                ..FAST_MIGRATE
            },
            silence: crate::path::FALLBACK_SILENCE,
            network_change: None,
        }));

        r.sender_cut.set(false, false);
        r.receiver_cut.set(false, false);

        // 1. Truncated stream, wrong tag, count=0, and count>MAX_RELAY_TX_DCIDS
        // must all be closed with exact `ApplicationClosed("unexpected")`.
        let dummy_dcids = crate::path::MainDcids::from_slice(&[[0x11; 8], [0x22; 8]]);
        for kind in 0..4u8 {
            let bad_probe = r
                .receiver_ep
                .connect(r.sender_addr, SERVER_NAME)
                .unwrap()
                .await
                .unwrap();
            let req_binding = migrate_binding(
                &r.receiver,
                &bad_probe,
                totaldrop_crypto::Purpose::MigrateReq,
            )
            .unwrap();
            let payload = match kind {
                0 => b"NOPE".to_vec(),
                1 => encode_migrate_dcids(*b"NOPE", &req_binding, &dummy_dcids).unwrap(),
                2 => {
                    let mut p = Vec::with_capacity(MIGRATE_HEADER_LEN);
                    p.extend_from_slice(&MIGRATE_REQ);
                    p.extend_from_slice(&req_binding);
                    p.push(0);
                    p
                }
                _ => {
                    let mut p = Vec::with_capacity(MIGRATE_HEADER_LEN);
                    p.extend_from_slice(&MIGRATE_REQ);
                    p.extend_from_slice(&req_binding);
                    p.push(17);
                    p
                }
            };
            let (mut bad_send, _bad_recv) = bad_probe.open_bi().await.unwrap();
            bad_send.write_all(&payload).await.unwrap();
            let _ = bad_send.finish();
            let closed = tokio::time::timeout(Duration::from_secs(5), bad_probe.closed())
                .await
                .expect("responder did not close malformed probe");
            assert!(
                matches!(
                    closed,
                    quinn::ConnectionError::ApplicationClosed(ref close)
                        if close.reason.as_ref() == b"unexpected"
                ),
                "expected ApplicationClosed(\"unexpected\") for case {kind}, got {closed:?}"
            );
            assert!(r.sender_fallback.upgraded_peer().is_none());
        }

        // 2. Send valid `TDM0`, receive valid `TDA0`, then drop the probe
        // without sending `TDG0`: responder must revert
        // `RelayAcceptingDirect` -> `Relay`.
        let receiver_dcids = r
            .receiver_fallback
            .relay_tx_dcids()
            .expect("receiver has outgoing relay 1-RTT DCIDs");
        let half_probe = r
            .receiver_ep
            .connect(r.sender_addr, SERVER_NAME)
            .unwrap()
            .await
            .unwrap();
        let (mut half_send, mut half_recv) = half_probe.open_bi().await.unwrap();
        let half_req_binding = migrate_binding(
            &r.receiver,
            &half_probe,
            totaldrop_crypto::Purpose::MigrateReq,
        )
        .unwrap();
        let half_ack_binding = migrate_binding(
            &r.receiver,
            &half_probe,
            totaldrop_crypto::Purpose::MigrateAck,
        )
        .unwrap();
        let req_msg =
            encode_migrate_dcids(MIGRATE_REQ, &half_req_binding, &receiver_dcids).unwrap();
        half_send.write_all(&req_msg).await.unwrap();
        let ack_dcids = tokio::time::timeout(
            Duration::from_secs(5),
            read_migrate_dcids(&mut half_recv, MIGRATE_ACK, &half_ack_binding, b"failed"),
        )
        .await
        .unwrap()
        .expect("responder did not reply with valid TDA0 + DCIDs");
        assert!(!ack_dcids.is_empty());
        half_probe.close(0u32.into(), b"aborted");
        drop((half_send, half_recv, half_probe));

        // Relayed transfer still works right after the aborted probe.
        let msg = vec![0x77u8; 64 * 1024];
        let mut out = r.sender.open_uni().await.unwrap();
        out.write_all(&msg).await.unwrap();
        let mut incoming = r.receiver.accept_uni().await.unwrap();
        let mut got = vec![0u8; msg.len()];
        incoming.read_exact(&mut got).await.unwrap();
        assert_eq!(got, msg);
        assert!(r.sender_fallback.upgraded_peer().is_none());

        // 3. Now start the real initiator on receiver: responder recovered back
        // to `Relay` and accepts the real migration cleanly.
        let _receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
            endpoint: r.receiver_ep.clone(),
            conn: r.receiver.clone(),
            direct: vec![r.sender_addr],
            relay_only: false,
            fallback: r.receiver_fallback.clone(),
            parker: None,
            gate: r.recv_gate.clone(),
            role: MigrateRole::Initiator,
            schedule: FAST_MIGRATE,
            silence: crate::path::FALLBACK_SILENCE,
            network_change: None,
        }));
        assert!(
            wait_until(Duration::from_secs(10), || {
                r.sender_fallback.upgraded_peer().is_some()
                    && r.receiver_fallback.upgraded_peer().is_some()
            })
            .await,
            "responder did not recover to accept a valid migration after aborted probes"
        );

        let after = vec![0x88u8; 128 * 1024];
        out.write_all(&after).await.unwrap();
        out.finish().unwrap();
        let got_after =
            tokio::time::timeout(Duration::from_secs(10), incoming.read_to_end(usize::MAX))
                .await
                .unwrap()
                .unwrap();
        assert_eq!(got_after, after);
    }

    /// #32: the initiator never commits or parks its relay link when a probe
    /// returns an invalid `TDA0` marker, closes with `"failed"` instead of
    /// sending `TDO0`, or replies with an invalid `TDO0` marker after `TDG0`,
    /// preventing split-brain switchovers.
    #[tokio::test]
    async fn initiator_does_not_commit_or_park_relay_on_rejected_or_malformed_probe() {
        use std::sync::atomic::Ordering;

        let ws_relay = spawn_test_ws_relay().await;
        let (ka, kb) = (
            Arc::new(EndpointKey::generate().unwrap()),
            Arc::new(EndpointKey::generate().unwrap()),
        );
        let (sender_cut, receiver_cut) = (Arc::new(Cut::default()), Arc::new(Cut::default()));
        sender_cut.set(true, true);
        receiver_cut.set(true, true);
        let (sender_ep, sender_addr, pa, sender_fallback) =
            cuttable_endpoint(&ka, &kb, &sender_cut, Kind::V4);
        let (receiver_ep, receiver_addr, pb, receiver_fallback) =
            cuttable_endpoint(&kb, &ka, &receiver_cut, Kind::V4);
        let (send_gate, recv_gate) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        let send_link = crate::relay::spawn(
            ws_relay.url.clone(),
            ka.clone(),
            kb.public(),
            pa,
            send_gate.clone(),
        );
        let recv_link = crate::relay::spawn(
            ws_relay.url.clone(),
            kb.clone(),
            ka.public(),
            pb,
            recv_gate.clone(),
        );

        let wait = Duration::from_secs(10);
        let to_sender = Paths {
            direct: Vec::new(),
            relay: Some(recv_gate.clone()),
            relay_only: false,
        };
        let to_receiver = Paths {
            direct: Vec::new(),
            relay: Some(send_gate.clone()),
            relay_only: false,
        };
        let (r, s) = tokio::join!(
            async {
                let conn = receiver_connection(&receiver_ep, &to_sender, wait)
                    .await
                    .unwrap();
                let (mut send, recv) = conn.open_bi().await.unwrap();
                send.write_all(b"x").await.unwrap();
                (conn, send, recv)
            },
            sender_connection(&sender_ep, &to_receiver, wait),
        );
        let (receiver_conn, _r_ctl, _r_in) = r;
        let (sender_conn, _s_ctl, mut s_in) = s.unwrap();
        let mut x = [0u8; 1];
        s_in.read_exact(&mut x).await.unwrap();

        let _receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
            endpoint: receiver_ep.clone(),
            conn: receiver_conn.clone(),
            direct: vec![sender_addr],
            relay_only: false,
            fallback: receiver_fallback.clone(),
            parker: Some(recv_link.parker()),
            gate: recv_gate,
            role: MigrateRole::Initiator,
            schedule: FAST_MIGRATE,
            silence: crate::path::FALLBACK_SILENCE,
            network_change: None,
        }));

        sender_cut.set(false, false);
        receiver_cut.set(false, false);

        // 1. Mock responder answers `TDM0` with a wrong `TDA0` tag:
        // initiator closes the probe with exact `ApplicationClosed("unexpected")`
        // and stays on the relay.
        let p1 = tokio::time::timeout(Duration::from_secs(5), sender_ep.accept())
            .await
            .expect("initiator did not dial probe 1")
            .unwrap()
            .await
            .unwrap();
        let (mut p1_send, mut p1_recv) = p1.accept_bi().await.unwrap();
        let p1_req_binding =
            migrate_binding(&sender_conn, &p1, totaldrop_crypto::Purpose::MigrateReq).unwrap();
        let p1_ack_binding =
            migrate_binding(&sender_conn, &p1, totaldrop_crypto::Purpose::MigrateAck).unwrap();
        read_migrate_dcids(&mut p1_recv, MIGRATE_REQ, &p1_req_binding, b"failed")
            .await
            .unwrap();
        let bad_ack = encode_migrate_dcids(
            *b"BAD!",
            &p1_ack_binding,
            &crate::path::MainDcids::from_slice(&[[0x11; 8], [0x22; 8]]),
        )
        .unwrap();
        p1_send.write_all(&bad_ack).await.unwrap();
        let closed1 = tokio::time::timeout(Duration::from_secs(5), p1.closed())
            .await
            .expect("initiator did not close probe after invalid TDA0");
        assert!(
            matches!(
                closed1,
                quinn::ConnectionError::ApplicationClosed(ref close)
                    if close.reason.as_ref() == b"unexpected"
            ),
            "expected ApplicationClosed(\"unexpected\"), got {closed1:?}"
        );
        assert!(receiver_fallback.upgraded_peer().is_none());
        assert!(receiver_fallback.moved());

        // 2. Mock responder exchanges `TDM0` -> `TDA0` -> `TDG0`, then closes
        // with `b"failed"` instead of sending `TDO0`: initiator must NOT
        // commit or park its relay WebSocket.
        let sender_dcids = sender_fallback
            .relay_tx_dcids()
            .expect("sender has outgoing relay 1-RTT DCIDs");
        let p2 = tokio::time::timeout(Duration::from_secs(5), sender_ep.accept())
            .await
            .expect("initiator did not dial probe 2")
            .unwrap()
            .await
            .unwrap();
        let (mut p2_send, mut p2_recv) = p2.accept_bi().await.unwrap();
        let p2_req_binding =
            migrate_binding(&sender_conn, &p2, totaldrop_crypto::Purpose::MigrateReq).unwrap();
        let p2_ack_binding =
            migrate_binding(&sender_conn, &p2, totaldrop_crypto::Purpose::MigrateAck).unwrap();
        read_migrate_dcids(&mut p2_recv, MIGRATE_REQ, &p2_req_binding, b"failed")
            .await
            .unwrap();
        let valid_ack_p2 =
            encode_migrate_dcids(MIGRATE_ACK, &p2_ack_binding, &sender_dcids).unwrap();
        p2_send.write_all(&valid_ack_p2).await.unwrap();
        let mut go = [0u8; 4];
        p2_recv.read_exact(&mut go).await.unwrap();
        assert_eq!(go, MIGRATE_GO);
        p2.close(0u32.into(), b"failed");
        drop((p2_send, p2_recv, p2));

        // 3. Synchronize deterministically (no sleep): waiting for the
        // initiator to open the bi-stream on probe 3 proves probe 2's rejection
        // has already completed and reverted `AcceptGuard`. Reply with wrong
        // `TDO0` bytes (`b"BAD!"`) to also verify malformed commit rejection.
        let p3 = tokio::time::timeout(Duration::from_secs(5), sender_ep.accept())
            .await
            .expect("initiator did not retry probe 3 after rejected commit")
            .unwrap()
            .await
            .unwrap();
        let (mut p3_send, mut p3_recv) = p3.accept_bi().await.unwrap();
        let p3_req_binding =
            migrate_binding(&sender_conn, &p3, totaldrop_crypto::Purpose::MigrateReq).unwrap();
        let p3_ack_binding =
            migrate_binding(&sender_conn, &p3, totaldrop_crypto::Purpose::MigrateAck).unwrap();
        read_migrate_dcids(&mut p3_recv, MIGRATE_REQ, &p3_req_binding, b"failed")
            .await
            .unwrap();
        assert!(receiver_fallback.upgraded_peer().is_none());
        assert!(receiver_fallback.moved());
        assert_eq!(
            ws_relay.active.load(Ordering::SeqCst),
            2,
            "initiator parked its relay link after responder rejected commit"
        );
        let valid_ack_p3 =
            encode_migrate_dcids(MIGRATE_ACK, &p3_ack_binding, &sender_dcids).unwrap();
        p3_send.write_all(&valid_ack_p3).await.unwrap();
        p3_recv.read_exact(&mut go).await.unwrap();
        assert_eq!(go, MIGRATE_GO);
        p3_send.write_all(b"BAD!").await.unwrap();
        let _ = p3_send.finish();
        let closed3 = tokio::time::timeout(Duration::from_secs(5), p3.closed())
            .await
            .expect("initiator did not close probe after invalid TDO0");
        assert!(
            matches!(
                closed3,
                quinn::ConnectionError::ApplicationClosed(ref close)
                    if close.reason.as_ref() == b"unexpected"
            ),
            "expected ApplicationClosed(\"unexpected\"), got {closed3:?}"
        );
        assert!(receiver_fallback.upgraded_peer().is_none());
        assert!(receiver_fallback.moved());
        assert_eq!(ws_relay.active.load(Ordering::SeqCst), 2);

        // Relayed main connection still carries data cleanly without split-brain.
        let msg = vec![0x66u8; 64 * 1024];
        let mut out = sender_conn.open_uni().await.unwrap();
        out.write_all(&msg).await.unwrap();
        let mut incoming = receiver_conn.accept_uni().await.unwrap();
        let mut got = vec![0u8; msg.len()];
        incoming.read_exact(&mut got).await.unwrap();
        assert_eq!(got, msg);

        // 4. Start the real responder on sender: initiator retries and commits
        // cleanly, parking and closing both relay WebSockets.
        let _sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
            endpoint: sender_ep.clone(),
            conn: sender_conn.clone(),
            direct: vec![receiver_addr],
            relay_only: false,
            fallback: sender_fallback.clone(),
            parker: Some(send_link.parker()),
            gate: send_gate,
            role: MigrateRole::Responder,
            schedule: FAST_MIGRATE,
            silence: crate::path::FALLBACK_SILENCE,
            network_change: None,
        }));
        assert!(
            wait_until(Duration::from_secs(10), || {
                sender_fallback.upgraded_peer().is_some()
                    && receiver_fallback.upgraded_peer().is_some()
                    && ws_relay.active.load(Ordering::SeqCst) == 0
            })
            .await,
            "initiator did not recover and migrate once a valid responder started"
        );

        let after = vec![0x99u8; 128 * 1024];
        out.write_all(&after).await.unwrap();
        out.finish().unwrap();
        let got_after =
            tokio::time::timeout(Duration::from_secs(10), incoming.read_to_end(usize::MAX))
                .await
                .unwrap()
                .unwrap();
        assert_eq!(got_after, after);
    }

    /// #32: because the responder confirms commit via `TDO0` on the probe's
    /// reliable bidirectional QUIC stream (instead of unreliable
    /// `CONNECTION_CLOSE`), dropping the first UDP packets carrying `TDO0`
    /// recovers via QUIC PTO retransmission in both directions without
    /// split-brain or an 8-second fallback stall.
    #[tokio::test]
    async fn initiator_and_responder_commit_reliably_when_migrate_ok_packet_is_dropped() {
        use std::sync::atomic::Ordering;

        // Subtest A: real Initiator on receiver, mock Responder on sender drops
        // its first 2 outgoing UDP packets right before sending `TDO0`.
        {
            let ws_relay = spawn_test_ws_relay().await;
            let (ka, kb) = (
                Arc::new(EndpointKey::generate().unwrap()),
                Arc::new(EndpointKey::generate().unwrap()),
            );
            let (sender_cut, receiver_cut) = (Arc::new(Cut::default()), Arc::new(Cut::default()));
            sender_cut.set(true, true);
            receiver_cut.set(true, true);
            let (sender_ep, sender_addr, pa, sender_fallback) =
                cuttable_endpoint(&ka, &kb, &sender_cut, Kind::V4);
            let (receiver_ep, _receiver_addr, pb, receiver_fallback) =
                cuttable_endpoint(&kb, &ka, &receiver_cut, Kind::V4);
            let (send_gate, recv_gate) =
                (crate::relay::Gate::default(), crate::relay::Gate::default());
            let send_link = crate::relay::spawn(
                ws_relay.url.clone(),
                ka.clone(),
                kb.public(),
                pa,
                send_gate.clone(),
            );
            let recv_link = crate::relay::spawn(
                ws_relay.url.clone(),
                kb.clone(),
                ka.public(),
                pb,
                recv_gate.clone(),
            );

            let wait = Duration::from_secs(10);
            let to_sender = Paths {
                direct: Vec::new(),
                relay: Some(recv_gate.clone()),
                relay_only: false,
            };
            let to_receiver = Paths {
                direct: Vec::new(),
                relay: Some(send_gate.clone()),
                relay_only: false,
            };
            let (r, s) = tokio::join!(
                async {
                    let conn = receiver_connection(&receiver_ep, &to_sender, wait)
                        .await
                        .unwrap();
                    let (mut send, recv) = conn.open_bi().await.unwrap();
                    send.write_all(b"x").await.unwrap();
                    (conn, send, recv)
                },
                sender_connection(&sender_ep, &to_receiver, wait),
            );
            let (receiver_conn, _r_ctl, _r_in) = r;
            let (sender_conn, _s_ctl, mut s_in) = s.unwrap();
            let mut x = [0u8; 1];
            s_in.read_exact(&mut x).await.unwrap();

            sender_fallback.start_relay();
            let _receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: receiver_ep.clone(),
                conn: receiver_conn.clone(),
                direct: vec![sender_addr],
                relay_only: false,
                fallback: receiver_fallback.clone(),
                parker: Some(recv_link.parker()),
                gate: recv_gate,
                role: MigrateRole::Initiator,
                schedule: FAST_MIGRATE,
                silence: crate::path::FALLBACK_SILENCE,
                network_change: None,
            }));

            sender_cut.set(false, false);
            receiver_cut.set(false, false);

            let probe = tokio::time::timeout(Duration::from_secs(5), sender_ep.accept())
                .await
                .expect("initiator did not dial probe")
                .unwrap()
                .await
                .unwrap();
            let peer = crate::path::canonical(probe.remote_address());
            let (mut p_send, mut p_recv) = probe.accept_bi().await.unwrap();
            let req_binding =
                migrate_binding(&sender_conn, &probe, totaldrop_crypto::Purpose::MigrateReq)
                    .unwrap();
            let ack_binding =
                migrate_binding(&sender_conn, &probe, totaldrop_crypto::Purpose::MigrateAck)
                    .unwrap();
            let peer_dcids = read_migrate_dcids(&mut p_recv, MIGRATE_REQ, &req_binding, b"failed")
                .await
                .expect("valid TDM0 + DCIDs");
            let my_dcids = sender_fallback.relay_tx_dcids().unwrap();
            assert!(sender_fallback.accept_direct_upgrade(peer, peer_dcids));
            let ack = encode_migrate_dcids(MIGRATE_ACK, &ack_binding, &my_dcids).unwrap();
            p_send.write_all(&ack).await.unwrap();
            let mut go = [0u8; 4];
            p_recv.read_exact(&mut go).await.unwrap();
            assert_eq!(go, MIGRATE_GO);

            // Drop the next 2 outgoing UDP datagrams before emitting `TDO0` so
            // at least one `TDO0` transmission is guaranteed to be lost and
            // recovered by QUIC PTO retransmission.
            assert!(sender_fallback.finish_direct_upgrade(peer));
            send_link.parker().park(&sender_fallback);
            sender_cut.drop_next_outgoing(2);
            p_send.write_all(&MIGRATE_OK).await.unwrap();
            let _ = p_send.finish();

            let closed = tokio::time::timeout(Duration::from_secs(4), probe.closed())
                .await
                .expect("initiator stalled after dropped TDO0 packet");
            assert!(
                matches!(
                    closed,
                    quinn::ConnectionError::ApplicationClosed(ref close)
                        if close.reason.as_ref() == b"migrated"
                ),
                "expected ApplicationClosed(\"migrated\"), got {closed:?}"
            );
            assert_eq!(sender_cut.dropped_outgoing(), 2);
            assert!(
                wait_until(Duration::from_secs(4), || {
                    receiver_fallback.upgraded_peer().is_some()
                        && ws_relay.active.load(Ordering::SeqCst) == 0
                })
                .await,
                "initiator did not commit and park relay after TDO0 PTO recovery"
            );

            let relay_after = ws_relay.bytes.load(Ordering::SeqCst);
            let payload = vec![0x5Au8; 256 * 1024];
            let mut out = sender_conn.open_uni().await.unwrap();
            out.write_all(&payload).await.unwrap();
            out.finish().unwrap();
            let mut incoming = receiver_conn.accept_uni().await.unwrap();
            let got =
                tokio::time::timeout(Duration::from_secs(5), incoming.read_to_end(usize::MAX))
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(got, payload);
            assert_eq!(ws_relay.bytes.load(Ordering::SeqCst), relay_after);
        }

        // Subtest B: real Responder on sender, mock Initiator on receiver drops
        // its first 2 incoming UDP batches right before sending `TDG0` so the
        // real Responder's detached probe task must PTO-retransmit `TDO0`.
        {
            let ws_relay = spawn_test_ws_relay().await;
            let (ka, kb) = (
                Arc::new(EndpointKey::generate().unwrap()),
                Arc::new(EndpointKey::generate().unwrap()),
            );
            let (sender_cut, receiver_cut) = (Arc::new(Cut::default()), Arc::new(Cut::default()));
            sender_cut.set(true, true);
            receiver_cut.set(true, true);
            let (sender_ep, sender_addr, pa, sender_fallback) =
                cuttable_endpoint(&ka, &kb, &sender_cut, Kind::V4);
            let (receiver_ep, _receiver_addr, pb, receiver_fallback) =
                cuttable_endpoint(&kb, &ka, &receiver_cut, Kind::V4);
            let (send_gate, recv_gate) =
                (crate::relay::Gate::default(), crate::relay::Gate::default());
            let send_link = crate::relay::spawn(
                ws_relay.url.clone(),
                ka.clone(),
                kb.public(),
                pa,
                send_gate.clone(),
            );
            let recv_link = crate::relay::spawn(
                ws_relay.url.clone(),
                kb.clone(),
                ka.public(),
                pb,
                recv_gate.clone(),
            );

            let wait = Duration::from_secs(10);
            let to_sender = Paths {
                direct: Vec::new(),
                relay: Some(recv_gate.clone()),
                relay_only: false,
            };
            let to_receiver = Paths {
                direct: Vec::new(),
                relay: Some(send_gate.clone()),
                relay_only: false,
            };
            let (r, s) = tokio::join!(
                async {
                    let conn = receiver_connection(&receiver_ep, &to_sender, wait)
                        .await
                        .unwrap();
                    let (mut send, recv) = conn.open_bi().await.unwrap();
                    send.write_all(b"x").await.unwrap();
                    (conn, send, recv)
                },
                sender_connection(&sender_ep, &to_receiver, wait),
            );
            let (receiver_conn, _r_ctl, _r_in) = r;
            let (sender_conn, _s_ctl, mut s_in) = s.unwrap();
            let mut x = [0u8; 1];
            s_in.read_exact(&mut x).await.unwrap();

            receiver_fallback.start_relay();
            let _sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: sender_ep.clone(),
                conn: sender_conn.clone(),
                direct: Vec::new(),
                relay_only: false,
                fallback: sender_fallback.clone(),
                parker: Some(send_link.parker()),
                gate: send_gate,
                role: MigrateRole::Responder,
                schedule: FAST_MIGRATE,
                silence: crate::path::FALLBACK_SILENCE,
                network_change: None,
            }));

            sender_cut.set(false, false);
            receiver_cut.set(false, false);

            let probe = receiver_ep
                .connect(sender_addr, SERVER_NAME)
                .unwrap()
                .await
                .unwrap();
            let (mut p_send, mut p_recv) = probe.open_bi().await.unwrap();
            let my_dcids = receiver_fallback.relay_tx_dcids().unwrap();
            let req_binding = migrate_binding(
                &receiver_conn,
                &probe,
                totaldrop_crypto::Purpose::MigrateReq,
            )
            .unwrap();
            let ack_binding = migrate_binding(
                &receiver_conn,
                &probe,
                totaldrop_crypto::Purpose::MigrateAck,
            )
            .unwrap();
            let req = encode_migrate_dcids(MIGRATE_REQ, &req_binding, &my_dcids).unwrap();
            p_send.write_all(&req).await.unwrap();
            let peer_dcids = read_migrate_dcids(&mut p_recv, MIGRATE_ACK, &ack_binding, b"failed")
                .await
                .expect("valid TDA0 + DCIDs");
            assert!(receiver_fallback.accept_direct_upgrade(sender_addr, peer_dcids));

            // Drop the first 2 incoming UDP batches on receiver right before
            // sending `TDG0` so the responder's first `TDO0` packet is lost.
            receiver_cut.drop_next_incoming(2);
            p_send.write_all(&MIGRATE_GO).await.unwrap();
            let _ = p_send.finish();
            let mut ok_buf = [0u8; 4];
            tokio::time::timeout(Duration::from_secs(4), p_recv.read_exact(&mut ok_buf))
                .await
                .expect("real responder did not PTO-retransmit TDO0")
                .unwrap();
            assert_eq!(ok_buf, MIGRATE_OK);
            assert_eq!(receiver_cut.dropped_incoming(), 2);

            assert!(receiver_fallback.finish_direct_upgrade(sender_addr));
            recv_link.parker().park(&receiver_fallback);
            probe.close(0u32.into(), b"migrated");

            assert!(
                wait_until(Duration::from_secs(4), || {
                    sender_fallback.upgraded_peer().is_some()
                        && ws_relay.active.load(Ordering::SeqCst) == 0
                })
                .await,
                "real responder did not commit and park relay"
            );

            let relay_after = ws_relay.bytes.load(Ordering::SeqCst);
            let payload = vec![0xA5u8; 256 * 1024];
            let mut out = sender_conn.open_uni().await.unwrap();
            out.write_all(&payload).await.unwrap();
            out.finish().unwrap();
            let mut incoming = receiver_conn.accept_uni().await.unwrap();
            let got =
                tokio::time::timeout(Duration::from_secs(5), incoming.read_to_end(usize::MAX))
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(got, payload);
            assert_eq!(ws_relay.bytes.load(Ordering::SeqCst), relay_after);
        }
    }

    /// #32: if `TDO0` is dropped for longer than `sync`, the responder commits
    /// and parks its relay while the initiator's `AcceptGuard` reverts and stays
    /// on `Relay`. Because `spawn_migration` enters `Fallback::watch` on the
    /// responder after commit, `silence` moves the responder back onto the
    /// parked relay link so the transfer recovers without split-brain.
    #[tokio::test]
    async fn responder_recovers_to_parked_relay_when_tdo0_is_lost_past_sync() {
        use std::sync::atomic::Ordering;

        let ws_relay = spawn_test_ws_relay().await;
        let (ka, kb) = (
            Arc::new(EndpointKey::generate().unwrap()),
            Arc::new(EndpointKey::generate().unwrap()),
        );
        let (sender_cut, receiver_cut) = (Arc::new(Cut::default()), Arc::new(Cut::default()));
        sender_cut.set(true, true);
        receiver_cut.set(true, true);
        let (sender_ep, sender_addr, pa, sender_fallback) =
            cuttable_endpoint(&ka, &kb, &sender_cut, Kind::V4);
        let (receiver_ep, _receiver_addr, pb, receiver_fallback) =
            cuttable_endpoint(&kb, &ka, &receiver_cut, Kind::V4);
        let (send_gate, recv_gate) = (crate::relay::Gate::default(), crate::relay::Gate::default());
        let send_link = crate::relay::spawn(
            ws_relay.url.clone(),
            ka.clone(),
            kb.public(),
            pa,
            send_gate.clone(),
        );
        let _recv_link = crate::relay::spawn(
            ws_relay.url.clone(),
            kb.clone(),
            ka.public(),
            pb,
            recv_gate.clone(),
        );

        let wait = Duration::from_secs(10);
        let to_sender = Paths {
            direct: Vec::new(),
            relay: Some(recv_gate),
            relay_only: false,
        };
        let to_receiver = Paths {
            direct: Vec::new(),
            relay: Some(send_gate.clone()),
            relay_only: false,
        };
        let (r, s) = tokio::join!(
            async {
                let conn = receiver_connection(&receiver_ep, &to_sender, wait)
                    .await
                    .unwrap();
                let (mut send, recv) = conn.open_bi().await.unwrap();
                send.write_all(b"x").await.unwrap();
                (conn, send, recv)
            },
            sender_connection(&sender_ep, &to_receiver, wait),
        );
        let (receiver_conn, _r_ctl, _r_in) = r;
        let (sender_conn, _s_ctl, mut s_in) = s.unwrap();
        let mut x = [0u8; 1];
        s_in.read_exact(&mut x).await.unwrap();

        let schedule = MigrateSchedule {
            sync: Duration::from_millis(300),
            ..FAST_MIGRATE
        };
        let silence = Duration::from_millis(350);
        receiver_fallback.start_relay();
        let _sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
            endpoint: sender_ep.clone(),
            conn: sender_conn.clone(),
            direct: Vec::new(),
            relay_only: false,
            fallback: sender_fallback.clone(),
            parker: Some(send_link.parker()),
            gate: send_gate,
            role: MigrateRole::Responder,
            schedule,
            silence,
            network_change: None,
        }));

        sender_cut.set(false, false);
        receiver_cut.set(false, false);

        let probe = receiver_ep
            .connect(sender_addr, SERVER_NAME)
            .unwrap()
            .await
            .unwrap();
        let (mut p_send, mut p_recv) = probe.open_bi().await.unwrap();
        let my_dcids = receiver_fallback.relay_tx_dcids().unwrap();
        let req_binding = migrate_binding(
            &receiver_conn,
            &probe,
            totaldrop_crypto::Purpose::MigrateReq,
        )
        .unwrap();
        let ack_binding = migrate_binding(
            &receiver_conn,
            &probe,
            totaldrop_crypto::Purpose::MigrateAck,
        )
        .unwrap();
        let req = encode_migrate_dcids(MIGRATE_REQ, &req_binding, &my_dcids).unwrap();
        p_send.write_all(&req).await.unwrap();
        let peer_dcids = read_migrate_dcids(&mut p_recv, MIGRATE_ACK, &ack_binding, b"failed")
            .await
            .expect("valid TDA0 + DCIDs");
        assert!(receiver_fallback.accept_direct_upgrade(sender_addr, peer_dcids));

        // Drop all incoming direct UDP on the initiator BEFORE sending `TDG0`
        // so `TDG0` still reaches the responder, while every `TDO0` packet
        // (including PTO retransmissions) is dropped past `schedule.sync`.
        receiver_cut.set(false, true);
        p_send.write_all(&MIGRATE_GO).await.unwrap();
        let _ = p_send.finish();
        assert!(
            wait_until(Duration::from_secs(4), || {
                sender_fallback.upgraded_peer().is_some()
            })
            .await,
            "responder did not commit TDG0"
        );
        // Keep the direct path completely silent on both sides so `Fallback::watch`
        // moves the responder back onto the parked relay after `silence`.
        sender_cut.set(true, true);
        receiver_cut.set(true, true);

        let mut ok_buf = [0u8; 4];
        let sync_res = tokio::time::timeout(schedule.sync, p_recv.read_exact(&mut ok_buf)).await;
        assert!(
            sync_res.is_err(),
            "TDO0 should not arrive while direct UDP is cut: {sync_res:?}"
        );
        receiver_fallback.revert_direct_upgrade(sender_addr);
        probe.close(0u32.into(), b"timed out");
        assert!(
            receiver_fallback.upgraded_peer().is_none(),
            "initiator AcceptGuard must revert to Relay on sync timeout"
        );

        // With direct UDP silent, responder's `Fallback::watch` must move back
        // onto its parked relay link after `silence` so data continues flowing.
        let relay_before = ws_relay.bytes.load(Ordering::SeqCst);
        let payload = vec![0x3Cu8; 64 * 1024];
        let mut out = sender_conn.open_uni().await.unwrap();
        out.write_all(&payload).await.unwrap();
        out.finish().unwrap();
        let mut incoming = receiver_conn.accept_uni().await.unwrap();
        let got = tokio::time::timeout(Duration::from_secs(6), incoming.read_to_end(usize::MAX))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(got, payload);
        assert!(
            ws_relay.bytes.load(Ordering::SeqCst) > relay_before,
            "recovered transfer must resume over the parked WebSocket relay"
        );
    }

    /// T6 + #32: creating an endpoint with `relay_only = true` initializes
    /// `PathState::RelayOnly` *before* Quinn's `EndpointDriver` runs, so raw
    /// QUIC Initial and 1-RTT short-header UDP packets already queued in the
    /// kernel receive buffer before `endpoint_on` are never polled by
    /// `PathSocket` and trigger zero outgoing UDP packets (not even stateless
    /// resets).
    #[tokio::test]
    async fn privacy_mode_endpoint_drops_pre_queued_udp_packets_before_driver_runs() {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let attacker = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let victim = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let victim_addr = victim.local_addr().unwrap();

        // Craft a minimal QUIC v1 Initial (Long Header, >= 1200 B) and a 1-RTT
        // short-header packet, and queue both in `victim`'s kernel receive
        // buffer *before* `endpoint_on(..., true)` spawns `EndpointDriver`.
        let mut quic_initial = vec![0u8; 1200];
        let initial_prefix: [u8; 23] = [
            0xc0, 0x00, 0x00, 0x00, 0x01, 0x08, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
            0x08, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x00, 0x01,
        ];
        for (dst, src) in quic_initial.iter_mut().zip(initial_prefix) {
            *dst = src;
        }
        let mut short_hdr = [0u8; 48];
        for (dst, src) in short_hdr
            .iter_mut()
            .zip([0x40, 0xde, 0xad, 0xbe, 0xef, 0x01, 0x02, 0x03, 0x04])
        {
            *dst = src;
        }
        attacker.send_to(&quic_initial, victim_addr).unwrap();
        attacker.send_to(&short_hdr, victim_addr).unwrap();

        let cut = Arc::new(Cut::default());
        let inner = quinn::default_runtime()
            .unwrap()
            .wrap_udp_socket(victim)
            .unwrap();
        let (_ep, pipes, fallback) = endpoint_on(
            Arc::new(Cuttable {
                inner,
                cut: cut.clone(),
            }),
            &kb,
            &ka.public(),
            true,
        )
        .unwrap();
        assert!(fallback.moved());

        // Drive `EndpointDriver` via `pipes.incoming` so we prove it has
        // entered `PathSocket::poll_recv` both after startup and after a third
        // unsolicited direct UDP packet arrives, without ever polling `inner`.
        pipes.incoming.send(vec![0u8; 8]).await.unwrap();
        assert!(
            wait_until(Duration::from_secs(5), || {
                pipes.incoming.capacity() == pipes.incoming.max_capacity()
            })
            .await,
            "privacy-mode EndpointDriver did not process initial relay poll"
        );
        attacker.send_to(&quic_initial, victim_addr).unwrap();
        pipes.incoming.send(vec![0u8; 8]).await.unwrap();
        assert!(
            wait_until(Duration::from_secs(5), || {
                pipes.incoming.capacity() == pipes.incoming.max_capacity()
            })
            .await,
            "privacy-mode EndpointDriver did not process follow-up relay poll"
        );
        assert!(
            !wait_until(Duration::from_millis(50), || {
                cut.udp_rcvd() > 0 || cut.udp_sent() > 0
            })
            .await,
            "privacy-mode endpoint touched direct UDP socket on startup"
        );
        assert_eq!(
            cut.udp_rcvd(),
            0,
            "privacy-mode endpoint polled direct UDP packet(s) on startup"
        );
        assert_eq!(
            cut.udp_sent(),
            0,
            "privacy-mode endpoint leaked direct UDP packet(s) on startup"
        );
        attacker.set_nonblocking(true).unwrap();
        let mut reply = [0u8; 1500];
        assert!(
            matches!(
                attacker.recv_from(&mut reply),
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock
            ),
            "attacker socket received an unexpected UDP reply from privacy-mode endpoint"
        );
    }

    /// #32 (P3-B4): length-prefixed `TDM0`/`TDA0` DCID codec round-trips up to
    /// `MAX_RELAY_TX_DCIDS` (16) DCIDs with its 32-byte dual TLS 1.3 exporter
    /// channel binding and rejects zero count, overflow count, wrong tag,
    /// mismatched binding, and truncated payloads.
    #[test]
    fn migrate_dcids_codec_rejects_zero_overflow_truncated_and_wrong_tag() {
        let mut full = crate::path::MainDcids::empty();
        for i in 0..crate::path::MAX_RELAY_TX_DCIDS {
            let b = u8::try_from(i).unwrap();
            assert!(full.insert([b; crate::path::QUIC_CID_LEN]));
        }
        let binding = [0xA5u8; MIGRATE_BINDING_LEN];
        let mut wrong_binding = binding;
        wrong_binding[0] ^= 0x01;

        assert_eq!(
            encode_migrate_dcids(MIGRATE_REQ, &binding, &crate::path::MainDcids::empty()),
            Err(totaldrop_proto::quic::MigrateCodecError::InvalidCount)
        );
        let encoded = encode_migrate_dcids(MIGRATE_REQ, &binding, &full).unwrap();
        assert_eq!(
            encoded.len(),
            MIGRATE_HEADER_LEN + crate::path::MAX_RELAY_TX_DCIDS * crate::path::QUIC_CID_LEN
        );
        let hdr: [u8; MIGRATE_HEADER_LEN] = encoded
            .get(..MIGRATE_HEADER_LEN)
            .unwrap()
            .try_into()
            .unwrap();
        let count = decode_migrate_dcids_header(&hdr, MIGRATE_REQ, &binding).unwrap();
        assert_eq!(count, crate::path::MAX_RELAY_TX_DCIDS);
        let decoded =
            decode_migrate_dcids_body(encoded.get(MIGRATE_HEADER_LEN..).unwrap(), count).unwrap();
        assert_eq!(decoded, full);

        // Wrong tag or single-bit-flipped exporter binding must be rejected.
        assert_eq!(
            decode_migrate_dcids_header(&hdr, MIGRATE_ACK, &binding),
            None
        );
        assert_eq!(
            decode_migrate_dcids_header(&hdr, MIGRATE_REQ, &wrong_binding),
            None
        );

        let mut zero_hdr = hdr;
        zero_hdr[MIGRATE_HEADER_LEN - 1] = 0;
        assert_eq!(
            decode_migrate_dcids_header(&zero_hdr, MIGRATE_REQ, &binding),
            None
        );

        let mut overflow_hdr = hdr;
        overflow_hdr[MIGRATE_HEADER_LEN - 1] = 17;
        assert_eq!(
            decode_migrate_dcids_header(&overflow_hdr, MIGRATE_REQ, &binding),
            None
        );

        assert_eq!(
            decode_migrate_dcids_body(
                encoded
                    .get(MIGRATE_HEADER_LEN..encoded.len().saturating_sub(1))
                    .unwrap(),
                count
            ),
            None
        );
        assert_eq!(decode_migrate_dcids_body(&[], 0), None);
    }

    /// #32 / #858: `read_migrate_dcids` rejects both truncated header streams
    /// and truncated body streams over a real QUIC stream without panicking.
    #[tokio::test]
    async fn read_migrate_dcids_rejects_truncated_header_and_body_streams() {
        let (ka, kb) = (
            Arc::new(EndpointKey::generate().unwrap()),
            Arc::new(EndpointKey::generate().unwrap()),
        );
        let sa = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let sb = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr_a = sa.local_addr().unwrap();
        let (ep_a, _pa, _fa) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (ep_b, _pb, _fb) = endpoint(sb, &kb, &ka.public()).unwrap();

        let (conn_a, conn_b) = tokio::join!(
            async { ep_a.accept().await.unwrap().await.unwrap() },
            async { ep_b.connect(addr_a, SERVER_NAME).unwrap().await.unwrap() },
        );

        let binding = [0x5Au8; MIGRATE_BINDING_LEN];
        let mut dcids = crate::path::MainDcids::empty();
        assert!(dcids.insert([0x11u8; crate::path::QUIC_CID_LEN]));
        assert!(dcids.insert([0x22u8; crate::path::QUIC_CID_LEN]));
        let full_frame = encode_migrate_dcids(MIGRATE_REQ, &binding, &dcids).unwrap();

        // Case 1: stream closes mid-header.
        let (mut send1, _) = conn_b.open_bi().await.unwrap();
        send1
            .write_all(full_frame.get(..MIGRATE_HEADER_LEN - 3).unwrap())
            .await
            .unwrap();
        send1.finish().unwrap();
        let (_, mut recv1) = conn_a.accept_bi().await.unwrap();
        assert_eq!(
            read_migrate_dcids(&mut recv1, MIGRATE_REQ, &binding, b"failed").await,
            Err(&b"failed"[..])
        );

        // Case 2: header completes with count=2, stream closes mid-body.
        let (mut send2, _) = conn_b.open_bi().await.unwrap();
        send2
            .write_all(
                full_frame
                    .get(..MIGRATE_HEADER_LEN + crate::path::QUIC_CID_LEN + 3)
                    .unwrap(),
            )
            .await
            .unwrap();
        send2.finish().unwrap();
        let (_, mut recv2) = conn_a.accept_bi().await.unwrap();
        assert_eq!(
            read_migrate_dcids(&mut recv2, MIGRATE_REQ, &binding, b"failed").await,
            Err(&b"failed"[..])
        );
    }

    /// #32 (P3-B1, P3-B2): `dialable` excludes RFC 1112 `240.0.0.0/4`
    /// (including `RELAY_PEER`), `spawn_direct_sources` never dials
    /// `RELAY_PEER`, and accepting a direct probe with `probe_server`
    /// (`migration(false)`) prevents a colluding UDP observer + untrusted
    /// relay from migrating the probe onto `RELAY_PEER` or polluting
    /// `relay_tx_dcids`.
    #[tokio::test]
    async fn dialable_and_migration_never_dial_or_migrate_probe_onto_relay_peer() {
        // P3-B2: RFC 1112 240.0.0.0/4 and RELAY_PEER are never dialable.
        assert!(!dialable(crate::path::RELAY_PEER));
        assert!(!dialable("240.0.0.1:9".parse().unwrap()));
        assert!(!dialable("255.255.255.255:9".parse().unwrap()));

        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sender_addr = sa.local_addr().unwrap();
        let (sender_ep, pa, sender_fallback) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (receiver_ep, pb, _receiver_fallback) = endpoint(sb, &kb, &ka.public()).unwrap();

        let (mut a_out, a_in, mut b_out, b_in) =
            (pa.outgoing, pa.incoming, pb.outgoing, pb.incoming);
        let a_in_attacker = a_in.clone();
        let fwd_a = tokio::spawn(async move {
            while let Some(d) = a_out.recv().await {
                let _ = b_in.send(d).await;
            }
        });
        let fwd_b = tokio::spawn(async move {
            while let Some(d) = b_out.recv().await {
                let _ = a_in.send(d).await;
            }
        });

        let gate = crate::relay::Gate::default();
        gate.open();
        let relay_paths = Paths {
            direct: Vec::new(),
            relay: Some(gate.clone()),
            relay_only: false,
        };
        let wait = Duration::from_secs(10);
        let ((receiver_conn, _r_ctl), s_res) = tokio::join!(
            async {
                let conn = receiver_connection(&receiver_ep, &relay_paths, wait)
                    .await
                    .unwrap();
                let (mut send, _recv) = conn.open_bi().await.unwrap();
                send.write_all(b"x").await.unwrap();
                (conn, send)
            },
            sender_connection(&sender_ep, &relay_paths, wait),
        );
        let (sender_conn, _s_ctl, mut s_in) = s_res.unwrap();
        let mut x = [0u8; 1];
        s_in.read_exact(&mut x).await.unwrap();

        // P3-B2: `spawn_direct_sources` filters out `RELAY_PEER` (IPv4 and
        // IPv4-mapped) so it never dials the relay even if passed directly.
        {
            let (tx, _rx) = tokio::sync::mpsc::channel(4);
            let mut sources = tokio::task::JoinSet::new();
            let before = sender_ep.stats().outgoing_handshakes;
            spawn_direct_sources(
                &mut sources,
                &sender_ep,
                sender_fallback.probe_server(),
                &[
                    crate::path::RELAY_PEER,
                    crate::path::in_family(crate::path::RELAY_PEER, true),
                ],
                FAST_MIGRATE,
                tx,
            );
            // Only the accept task is spawned; all RELAY_PEER targets are
            // filtered out before any dial task is created.
            assert_eq!(
                sources.len(),
                1,
                "spawn_direct_sources spawned a dial task for RELAY_PEER"
            );
            assert!(
                !wait_until(Duration::from_millis(80), || {
                    sender_ep.stats().outgoing_handshakes > before
                })
                .await,
                "spawn_direct_sources dialed RELAY_PEER"
            );
            sources.abort_all();
            assert_eq!(
                sender_ep.stats().outgoing_handshakes,
                before,
                "spawn_direct_sources dialed RELAY_PEER"
            );
        }

        // P3-B1: build a loopback UDP spy proxy between receiver and sender.
        // Accept the direct probe with `probe_server` (`migration(false)`),
        // then intercept a genuine 1-RTT packet from the client probe and
        // inject it into sender's `from_relay` pipe (`RELAY_PEER`).
        let spy = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let spy_addr = spy.local_addr().unwrap();
        let (hold_tx, mut hold_rx) = tokio::sync::mpsc::channel::<bool>(1);
        let (captured_tx, mut captured_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(1);
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        let proxy_task = tokio::spawn(async move {
            let mut client_addr: Option<SocketAddr> = None;
            let mut held_pkt: Option<Vec<u8>> = None;
            let mut holding = false;
            let mut buf = vec![0u8; 2048];
            let mut release_rx = Some(release_rx);
            loop {
                tokio::select! {
                    Some(flag) = hold_rx.recv() => {
                        holding = flag;
                    }
                    Ok(()) = async {
                        match release_rx.as_mut() {
                            Some(rx) => rx.await,
                            None => std::future::pending().await,
                        }
                    } => {
                        release_rx = None;
                        holding = false;
                        if let Some(pkt) = held_pkt.take() {
                            let _ = spy.send_to(&pkt, sender_addr).await;
                        }
                    }
                    Ok((n, from)) = spy.recv_from(&mut buf) => {
                        let pkt = buf.get(..n).unwrap_or_default().to_vec();
                        if from == sender_addr {
                            if let Some(c) = client_addr {
                                let _ = spy.send_to(&pkt, c).await;
                            }
                        } else {
                            client_addr = Some(from);
                            if holding && held_pkt.is_none() && pkt.first().is_some_and(|b| b & 0x80 == 0) {
                                held_pkt = Some(pkt.clone());
                                let _ = captured_tx.send(pkt).await;
                            } else {
                                let _ = spy.send_to(&pkt, sender_addr).await;
                            }
                        }
                    }
                }
            }
        });

        let probe_server = sender_fallback
            .probe_server()
            .expect("endpoint_on sets probe_server");
        let (client_probe, server_probe) = tokio::join!(
            async {
                receiver_ep
                    .connect(spy_addr, SERVER_NAME)
                    .unwrap()
                    .await
                    .unwrap()
            },
            async {
                let inc = sender_ep.accept().await.unwrap();
                inc.accept_with(probe_server).unwrap().await.unwrap()
            },
        );
        assert_eq!(server_probe.remote_address(), spy_addr);
        let dcids_before = sender_fallback.relay_tx_dcids().unwrap();

        // Arm the UDP spy, send a genuine 1-RTT stream packet on `client_probe`,
        // and inject that packet into sender's `from_relay` (`RELAY_PEER`).
        hold_tx.send(true).await.unwrap();
        let (mut p_send, _p_recv) = client_probe.open_bi().await.unwrap();
        let secret = b"probe-1rtt-check";
        p_send.write_all(secret).await.unwrap();
        let captured = tokio::time::timeout(Duration::from_secs(5), captured_rx.recv())
            .await
            .expect("UDP spy did not capture 1-RTT probe packet")
            .unwrap();
        a_in_attacker.send(captured).await.unwrap();

        // Round-trip a datagram over `main_conn` through the relay to guarantee
        // sender's `EndpointDriver` already processed `captured` from `a_in`.
        let mut main_out = receiver_conn.open_uni().await.unwrap();
        main_out.write_all(b"sync").await.unwrap();
        main_out.finish().unwrap();
        let mut main_in = sender_conn.accept_uni().await.unwrap();
        let mut sync_buf = [0u8; 4];
        main_in.read_exact(&mut sync_buf).await.unwrap();
        assert_eq!(&sync_buf, b"sync");

        // `probe_server` has `migration(false)`: `server_probe` stayed on
        // `spy_addr` (did NOT migrate to `RELAY_PEER`) and emitted zero 1-RTT
        // packets to `RELAY_PEER`, so `relay_tx_dcids` is completely untouched.
        assert_eq!(
            server_probe.remote_address(),
            spy_addr,
            "direct probe migrated to RELAY_PEER via colluding observer + relay"
        );
        assert_eq!(
            sender_fallback.relay_tx_dcids().unwrap(),
            dcids_before,
            "direct probe polluted relay_tx_dcids via RELAY_PEER"
        );

        // Releasing the genuine UDP packet delivers the stream data normally.
        let _ = release_tx.send(());
        let (_s_send, mut s_recv) =
            tokio::time::timeout(Duration::from_secs(5), server_probe.accept_bi())
                .await
                .unwrap()
                .unwrap();
        let mut got = [0u8; 16];
        s_recv.read_exact(&mut got).await.unwrap();
        assert_eq!(&got, secret);

        proxy_task.abort();
        fwd_a.abort();
        fwd_b.abort();
    }

    /// #32: `TDM0` and `TDA0` carry direction-separated dual TLS 1.3 exporter
    /// channel bindings (`main_conn` + `probe`). Both responder and initiator
    /// must reject forged, reflected (wrong-direction), and cross-probe
    /// replayed bindings with `ApplicationClosed("unexpected")` without
    /// committing or parking the relay, and still migrate cleanly once a
    /// properly bound probe arrives.
    #[tokio::test]
    async fn migration_rejects_mismatched_reflected_and_cross_probe_exporter_bindings() {
        // Part A: real Responder on sender rejects forged, reflected
        // (`ack_binding` in `TDM0`), and cross-probe replayed bindings.
        {
            let r = relayed_on(Kind::V4, Duration::ZERO).await;
            let _sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: r.sender_ep.clone(),
                conn: r.sender.clone(),
                direct: Vec::new(),
                relay_only: false,
                fallback: r.sender_fallback.clone(),
                parker: None,
                gate: r.send_gate.clone(),
                role: MigrateRole::Responder,
                schedule: FAST_MIGRATE,
                silence: crate::path::FALLBACK_SILENCE,
                network_change: None,
            }));

            r.sender_cut.set(false, false);
            r.receiver_cut.set(false, false);

            let receiver_dcids = r
                .receiver_fallback
                .relay_tx_dcids()
                .expect("receiver has outgoing relay 1-RTT DCIDs");

            // Reference sibling probe used solely to produce a valid-looking
            // binding for a *different* probe handshake (cross-probe replay).
            let other_probe = r
                .receiver_ep
                .connect(r.sender_addr, SERVER_NAME)
                .unwrap()
                .await
                .unwrap();
            let cross_probe_binding = migrate_binding(
                &r.receiver,
                &other_probe,
                totaldrop_crypto::Purpose::MigrateReq,
            )
            .unwrap();
            other_probe.close(0u32.into(), b"unused");

            for case in 0..3u8 {
                let bad_probe = r
                    .receiver_ep
                    .connect(r.sender_addr, SERVER_NAME)
                    .unwrap()
                    .await
                    .unwrap();
                let bad_binding = match case {
                    // Forged binding.
                    0 => [0xEEu8; MIGRATE_BINDING_LEN],
                    // Reflected responder-direction binding sent in `TDM0`.
                    1 => migrate_binding(
                        &r.receiver,
                        &bad_probe,
                        totaldrop_crypto::Purpose::MigrateAck,
                    )
                    .unwrap(),
                    // Valid `TDM0` binding from a different probe connection.
                    _ => cross_probe_binding,
                };
                let (mut send, _recv) = bad_probe.open_bi().await.unwrap();
                let req = encode_migrate_dcids(MIGRATE_REQ, &bad_binding, &receiver_dcids).unwrap();
                send.write_all(&req).await.unwrap();
                let _ = send.finish();
                let closed = tokio::time::timeout(Duration::from_secs(5), bad_probe.closed())
                    .await
                    .expect("responder did not close probe with mismatched exporter binding");
                assert!(
                    matches!(
                        closed,
                        quinn::ConnectionError::ApplicationClosed(ref close)
                            if close.reason.as_ref() == b"unexpected"
                    ),
                    "case {case}: expected ApplicationClosed(\"unexpected\"), got {closed:?}"
                );
                assert!(r.sender_fallback.upgraded_peer().is_none());
            }

            // A properly bound probe still succeeds cleanly afterward.
            let _receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: r.receiver_ep.clone(),
                conn: r.receiver.clone(),
                direct: vec![r.sender_addr],
                relay_only: false,
                fallback: r.receiver_fallback.clone(),
                parker: None,
                gate: r.recv_gate.clone(),
                role: MigrateRole::Initiator,
                schedule: FAST_MIGRATE,
                silence: crate::path::FALLBACK_SILENCE,
                network_change: None,
            }));
            assert!(
                wait_until(Duration::from_secs(5), || {
                    r.sender_fallback.upgraded_peer().is_some()
                        && r.receiver_fallback.upgraded_peer().is_some()
                })
                .await,
                "legitimate migration failed after rejecting mismatched TDM0 bindings"
            );
        }

        // Part B: real Initiator on receiver rejects forged and reflected
        // (`req_binding` in `TDA0`) bindings without committing or parking.
        {
            let ws_relay = spawn_test_ws_relay().await;
            let (ka, kb) = (
                Arc::new(EndpointKey::generate().unwrap()),
                Arc::new(EndpointKey::generate().unwrap()),
            );
            let (sender_cut, receiver_cut) = (Arc::new(Cut::default()), Arc::new(Cut::default()));
            sender_cut.set(true, true);
            receiver_cut.set(true, true);
            let (sender_ep, sender_addr, pa, sender_fallback) =
                cuttable_endpoint(&ka, &kb, &sender_cut, Kind::V4);
            let (receiver_ep, _receiver_addr, pb, receiver_fallback) =
                cuttable_endpoint(&kb, &ka, &receiver_cut, Kind::V4);
            let (send_gate, recv_gate) =
                (crate::relay::Gate::default(), crate::relay::Gate::default());
            let _send_link = crate::relay::spawn(
                ws_relay.url.clone(),
                ka.clone(),
                kb.public(),
                pa,
                send_gate.clone(),
            );
            let recv_link = crate::relay::spawn(
                ws_relay.url.clone(),
                kb.clone(),
                ka.public(),
                pb,
                recv_gate.clone(),
            );

            let wait = Duration::from_secs(10);
            let to_sender = Paths {
                direct: Vec::new(),
                relay: Some(recv_gate.clone()),
                relay_only: false,
            };
            let to_receiver = Paths {
                direct: Vec::new(),
                relay: Some(send_gate),
                relay_only: false,
            };
            let (r, s) = tokio::join!(
                async {
                    let conn = receiver_connection(&receiver_ep, &to_sender, wait)
                        .await
                        .unwrap();
                    let (mut send, recv) = conn.open_bi().await.unwrap();
                    send.write_all(b"x").await.unwrap();
                    (conn, send, recv)
                },
                sender_connection(&sender_ep, &to_receiver, wait),
            );
            let (receiver_conn, _r_ctl, _r_in) = r;
            let (sender_conn, _s_ctl, mut s_in) = s.unwrap();
            let mut x = [0u8; 1];
            s_in.read_exact(&mut x).await.unwrap();

            let _receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: receiver_ep.clone(),
                conn: receiver_conn.clone(),
                direct: vec![sender_addr],
                relay_only: false,
                fallback: receiver_fallback.clone(),
                parker: Some(recv_link.parker()),
                gate: recv_gate,
                role: MigrateRole::Initiator,
                schedule: FAST_MIGRATE,
                silence: crate::path::FALLBACK_SILENCE,
                network_change: None,
            }));

            sender_cut.set(false, false);
            receiver_cut.set(false, false);

            let sender_dcids = sender_fallback
                .relay_tx_dcids()
                .expect("sender has outgoing relay 1-RTT DCIDs");

            for case in 0..2u8 {
                let p = tokio::time::timeout(Duration::from_secs(5), sender_ep.accept())
                    .await
                    .expect("initiator did not dial probe")
                    .unwrap()
                    .await
                    .unwrap();
                let (mut p_send, mut p_recv) = p.accept_bi().await.unwrap();
                let req_binding =
                    migrate_binding(&sender_conn, &p, totaldrop_crypto::Purpose::MigrateReq)
                        .unwrap();
                read_migrate_dcids(&mut p_recv, MIGRATE_REQ, &req_binding, b"failed")
                    .await
                    .unwrap();
                let bad_ack_binding = if case == 0 {
                    // Forged binding.
                    [0xDDu8; MIGRATE_BINDING_LEN]
                } else {
                    // Reflected initiator-direction binding sent in `TDA0`.
                    req_binding
                };
                let bad_ack =
                    encode_migrate_dcids(MIGRATE_ACK, &bad_ack_binding, &sender_dcids).unwrap();
                p_send.write_all(&bad_ack).await.unwrap();
                let closed = tokio::time::timeout(Duration::from_secs(5), p.closed())
                    .await
                    .expect("initiator did not close probe after mismatched TDA0 binding");
                assert!(
                    matches!(
                        closed,
                        quinn::ConnectionError::ApplicationClosed(ref close)
                            if close.reason.as_ref() == b"unexpected"
                    ),
                    "case {case}: expected ApplicationClosed(\"unexpected\"), got {closed:?}"
                );
                assert!(receiver_fallback.upgraded_peer().is_none());
                assert!(receiver_fallback.moved());
                assert_eq!(ws_relay.active.load(std::sync::atomic::Ordering::SeqCst), 2);
            }
        }
    }

    /// #32: a probe exporter binding derived from a *different* relayed
    /// transfer's `main_conn` (even when paired with the live `probe`) must be
    /// rejected with `ApplicationClosed("unexpected")` in both responder
    /// (`TDM0`) and initiator (`TDA0`) directions without committing migration.
    #[tokio::test]
    async fn migration_rejects_cross_transfer_exporter_binding() {
        let other = relayed_on(Kind::V4, Duration::ZERO).await;

        // Part A: Responder rejects a `TDM0` binding derived from `other.receiver`
        // (a separate transfer's `main_conn`) paired with the live `probe`.
        {
            let r = relayed_on(Kind::V4, Duration::ZERO).await;
            let _sender_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: r.sender_ep.clone(),
                conn: r.sender.clone(),
                direct: Vec::new(),
                relay_only: false,
                fallback: r.sender_fallback.clone(),
                parker: None,
                gate: r.send_gate.clone(),
                role: MigrateRole::Responder,
                schedule: FAST_MIGRATE,
                silence: crate::path::FALLBACK_SILENCE,
                network_change: None,
            }));

            r.sender_cut.set(false, false);
            r.receiver_cut.set(false, false);

            let receiver_dcids = r
                .receiver_fallback
                .relay_tx_dcids()
                .expect("receiver has outgoing relay 1-RTT DCIDs");

            let bad_probe = r
                .receiver_ep
                .connect(r.sender_addr, SERVER_NAME)
                .unwrap()
                .await
                .unwrap();
            let cross_transfer_binding = migrate_binding(
                &other.receiver,
                &bad_probe,
                totaldrop_crypto::Purpose::MigrateReq,
            )
            .unwrap();
            let (mut send, _recv) = bad_probe.open_bi().await.unwrap();
            let req = encode_migrate_dcids(MIGRATE_REQ, &cross_transfer_binding, &receiver_dcids)
                .unwrap();
            send.write_all(&req).await.unwrap();
            let _ = send.finish();
            let closed = tokio::time::timeout(Duration::from_secs(5), bad_probe.closed())
                .await
                .expect("responder did not close probe with cross-transfer binding");
            assert!(
                matches!(
                    closed,
                    quinn::ConnectionError::ApplicationClosed(ref close)
                        if close.reason.as_ref() == b"unexpected"
                ),
                "responder: expected ApplicationClosed(\"unexpected\"), got {closed:?}"
            );
            assert!(r.sender_fallback.upgraded_peer().is_none());
        }

        // Part B: Initiator rejects a `TDA0` binding derived from `other.sender`
        // (a separate transfer's `main_conn`) paired with the live `probe`.
        {
            let r = relayed_on(Kind::V4, Duration::ZERO).await;
            let _receiver_watch = crate::path::Watch::from_handle(spawn_migration(Migration {
                endpoint: r.receiver_ep.clone(),
                conn: r.receiver.clone(),
                direct: vec![r.sender_addr],
                relay_only: false,
                fallback: r.receiver_fallback.clone(),
                parker: None,
                gate: r.recv_gate.clone(),
                role: MigrateRole::Initiator,
                schedule: FAST_MIGRATE,
                silence: crate::path::FALLBACK_SILENCE,
                network_change: None,
            }));

            r.sender_cut.set(false, false);
            r.receiver_cut.set(false, false);

            let sender_dcids = r
                .sender_fallback
                .relay_tx_dcids()
                .expect("sender has outgoing relay 1-RTT DCIDs");

            let p = tokio::time::timeout(Duration::from_secs(5), r.sender_ep.accept())
                .await
                .expect("initiator did not dial probe")
                .unwrap()
                .await
                .unwrap();
            let (mut p_send, mut p_recv) = p.accept_bi().await.unwrap();
            let req_binding =
                migrate_binding(&r.sender, &p, totaldrop_crypto::Purpose::MigrateReq).unwrap();
            read_migrate_dcids(&mut p_recv, MIGRATE_REQ, &req_binding, b"failed")
                .await
                .unwrap();
            let cross_transfer_ack =
                migrate_binding(&other.sender, &p, totaldrop_crypto::Purpose::MigrateAck).unwrap();
            let bad_ack =
                encode_migrate_dcids(MIGRATE_ACK, &cross_transfer_ack, &sender_dcids).unwrap();
            p_send.write_all(&bad_ack).await.unwrap();
            let closed = tokio::time::timeout(Duration::from_secs(5), p.closed())
                .await
                .expect("initiator did not close probe after cross-transfer TDA0 binding");
            assert!(
                matches!(
                    closed,
                    quinn::ConnectionError::ApplicationClosed(ref close)
                        if close.reason.as_ref() == b"unexpected"
                ),
                "initiator: expected ApplicationClosed(\"unexpected\"), got {closed:?}"
            );
            assert!(r.receiver_fallback.upgraded_peer().is_none());
        }
    }

    fn is_quic_v1_retry(pkt: &[u8]) -> bool {
        pkt.first().is_some_and(|b| b & 0xF0 == 0xF0) && pkt.get(1..5) == Some(&[0, 0, 0, 1])
    }

    /// #920: unvalidated direct probes must receive a stateless QUIC Retry and
    /// must not consume an `in_flight` slot, so spoofed Initials cannot stall
    /// legitimate incoming direct-path migration probes.
    #[tokio::test]
    async fn direct_probe_issues_quic_retry_before_allocating_in_flight_slot() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let (ka, kb, ks) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sender_addr = sa.local_addr().unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let ss = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let (sender_ep, _sender_pipes, sender_fallback) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (receiver_ep, _receiver_pipes, _receiver_fallback) =
            endpoint(sb, &kb, &ka.public()).unwrap();
        let (spoof_ep, _spoof_pipes, _spoof_fallback) = endpoint(ss, &ks, &ka.public()).unwrap();

        sender_fallback.start_relay();
        let probe_server = sender_fallback
            .probe_server()
            .expect("endpoint_on sets probe_server");
        sender_ep.set_server_config(Some(probe_server.as_ref().clone()));

        let long_schedule = MigrateSchedule {
            handshake: Duration::from_secs(30),
            ..FAST_MIGRATE
        };
        let (tx, mut rx) = tokio::sync::mpsc::channel(MAX_OPEN_PROBES);
        let mut sources = tokio::task::JoinSet::new();
        spawn_direct_sources(
            &mut sources,
            &sender_ep,
            Some(probe_server),
            &[],
            long_schedule,
            tx,
        );

        let spoof_count = MAX_OPEN_PROBES + 4;
        let (retried_tx, mut retried_rx) = tokio::sync::mpsc::channel(spoof_count);
        let mut proxies = tokio::task::JoinSet::new();
        let mut spoof_connecting = Vec::with_capacity(spoof_count);
        for _ in 0..spoof_count {
            let proxy = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let proxy_addr = proxy.local_addr().unwrap();
            let retried_tx = retried_tx.clone();
            proxies.spawn(async move {
                let mut buf = vec![0u8; 2048];
                let (n, _client_addr) = proxy.recv_from(&mut buf).await.unwrap();
                let first_pkt = buf.get(..n).unwrap_or_default();
                proxy.send_to(first_pkt, sender_addr).await.unwrap();
                loop {
                    let (n, from) = proxy.recv_from(&mut buf).await.unwrap();
                    if from == sender_addr {
                        let reply = buf.get(..n).unwrap_or_default();
                        assert!(
                            is_quic_v1_retry(reply),
                            "expected QUIC v1 Retry for unvalidated probe, got header {:?}",
                            reply.get(..5)
                        );
                        let _ = retried_tx.send(()).await;
                        // Drop the Retry so the spoofed probe never validates its address.
                        break;
                    }
                }
            });
            spoof_connecting.push(spoof_ep.connect(proxy_addr, SERVER_NAME).unwrap());
        }
        drop(retried_tx);

        tokio::time::timeout(Duration::from_secs(5), async {
            for _ in 0..spoof_count {
                retried_rx
                    .recv()
                    .await
                    .expect("drop-proxy exited before observing Retry");
            }
        })
        .await
        .expect("timed out waiting for QUIC Retry replies to spoofed probes");

        assert_eq!(sender_ep.stats().accepted_handshakes, 0);

        // Transparent observer proxy for the legitimate receiver probe.
        let observer = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let observer_addr = observer.local_addr().unwrap();
        let legit_saw_retry = Arc::new(AtomicBool::new(false));
        let saw_retry_bg = legit_saw_retry.clone();
        proxies.spawn(async move {
            let mut client_addr: Option<SocketAddr> = None;
            let mut buf = vec![0u8; 2048];
            loop {
                let (n, from) = observer.recv_from(&mut buf).await.unwrap();
                let pkt = buf.get(..n).unwrap_or_default();
                if from == sender_addr {
                    if is_quic_v1_retry(pkt) {
                        saw_retry_bg.store(true, Ordering::Release);
                    }
                    if let Some(c) = client_addr {
                        let _ = observer.send_to(pkt, c).await;
                    }
                } else {
                    client_addr = Some(from);
                    let _ = observer.send_to(pkt, sender_addr).await;
                }
            }
        });

        let (client_res, server_res) = tokio::join!(
            tokio::time::timeout(Duration::from_secs(5), async {
                receiver_ep
                    .connect(observer_addr, SERVER_NAME)
                    .unwrap()
                    .await
            }),
            tokio::time::timeout(Duration::from_secs(5), rx.recv()),
        );
        let _client_probe = client_res
            .expect("legitimate probe timed out despite Retry freeing in_flight slots")
            .expect("legitimate probe failed");
        let server_probe = server_res
            .expect("server did not deliver validated probe within timeout")
            .expect("probe channel closed");

        assert!(
            legit_saw_retry.load(Ordering::Acquire),
            "legitimate probe did not observe a QUIC v1 Retry"
        );
        assert_eq!(server_probe.remote_address(), observer_addr);
        assert_eq!(sender_ep.stats().accepted_handshakes, 1);

        drop(spoof_connecting);
        sources.abort_all();
        proxies.abort_all();
        sender_ep.close(0u32.into(), b"done");
        receiver_ep.close(0u32.into(), b"done");
        spoof_ep.close(0u32.into(), b"done");
    }

    /// #920: when `probe_server` is absent, incoming direct probes must be
    /// refused immediately without emitting a QUIC Retry packet.
    #[tokio::test]
    async fn direct_probe_refuses_without_retry_when_probe_server_missing() {
        let (ka, kb) = (
            EndpointKey::generate().unwrap(),
            EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sender_addr = sa.local_addr().unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let (sender_ep, _sender_pipes, sender_fallback) = endpoint(sa, &ka, &kb.public()).unwrap();
        let (receiver_ep, _receiver_pipes, _receiver_fallback) =
            endpoint(sb, &kb, &ka.public()).unwrap();

        sender_fallback.start_relay();
        let probe_server = sender_fallback
            .probe_server()
            .expect("endpoint_on sets probe_server");
        sender_ep.set_server_config(Some(probe_server.as_ref().clone()));

        let (tx, _rx) = tokio::sync::mpsc::channel(MAX_OPEN_PROBES);
        let mut sources = tokio::task::JoinSet::new();
        spawn_direct_sources(&mut sources, &sender_ep, None, &[], FAST_MIGRATE, tx);

        let observer = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let observer_addr = observer.local_addr().unwrap();
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel::<Vec<u8>>();
        let proxy_task = tokio::spawn(async move {
            let mut client_addr: Option<SocketAddr> = None;
            let mut reply_tx = Some(reply_tx);
            let mut buf = vec![0u8; 2048];
            loop {
                let (n, from) = observer.recv_from(&mut buf).await.unwrap();
                let pkt = buf.get(..n).unwrap_or_default().to_vec();
                if from == sender_addr {
                    if let Some(tx) = reply_tx.take() {
                        let _ = tx.send(pkt.clone());
                    }
                    if let Some(c) = client_addr {
                        let _ = observer.send_to(&pkt, c).await;
                    }
                } else {
                    client_addr = Some(from);
                    let _ = observer.send_to(&pkt, sender_addr).await;
                }
            }
        });

        let _connecting = receiver_ep.connect(observer_addr, SERVER_NAME).unwrap();
        let reply = tokio::time::timeout(Duration::from_secs(5), reply_rx)
            .await
            .expect("timed out waiting for probe refusal response")
            .expect("observer proxy exited before receiving reply");

        assert!(
            !is_quic_v1_retry(&reply),
            "unexpected QUIC v1 Retry when probe_server is missing"
        );
        assert!(sender_ep.stats().refused_handshakes >= 1);
        assert_eq!(sender_ep.stats().accepted_handshakes, 0);

        sources.abort_all();
        proxy_task.abort();
        sender_ep.close(0u32.into(), b"done");
        receiver_ep.close(0u32.into(), b"done");
    }
}
