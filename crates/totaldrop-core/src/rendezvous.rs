// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Client side of the rendezvous mailbox (spec section 5).

use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};
use totaldrop_proto::limits::RENDEZVOUS_IO_TIMEOUT;
use totaldrop_proto::wire::{ClientMessage, MAX_MAILBOX_BODY, Mood, ServerMessage};
use zeroize::Zeroize;

use crate::error::{Error, Result};
use crate::proxy::ProxyConfig;

/// The project's rendezvous server.
pub const DEFAULT_SERVER: &str = "wss://rendezvous.totaldrop.app";

/// What the check below says about a server address it refuses.
pub(crate) const BAD_ADDRESS: [&str; 7] = [
    "invalid server address",
    "the server address must not contain a user name",
    "unencrypted ws:// is only allowed for a server on this machine",
    "unencrypted ws:// loopback target is not allowed over a remote proxy",
    "the server address must start with wss://",
    "an .onion server address requires a SOCKS5h proxy",
    "invalid v3 .onion server address",
];

/// What a rendezvous server answers when the code's number is not (or no
/// longer) in use: mistyped, expired or already taken.
pub(crate) const CODE_NOT_IN_USE: [&str; 3] =
    ["unknown nameplate", "nameplate full", "mailbox expired"];

/// What a rendezvous server answers when this client opened too many
/// connections in a short time (#394).
pub(crate) const RATE_LIMITED: &str = "too many requests";

/// Parse and validate a WebSocket server URL against TotalDrop's transport
/// policy, returning `(is_wss, host, port)` without performing any DNS lookup.
///
/// - Without a proxy (`has_proxy = false`): only `wss://` (non-`.onion`) and
///   loopback `ws://` are allowed. Any `.onion` host (even `wss://`) is
///   rejected fail-closed so OS DNS can never leak `.onion` lookups.
/// - With a SOCKS5h proxy (`has_proxy = true`): `.onion` hosts must be valid
///   canonical Tor v3 addresses (allowed over `ws://` or `wss://`). Clearnet
///   hosts still require `wss://`; plain `ws://` is allowed only for loopback
///   or validated v3 `.onion`.
fn parse_ws_target(
    url: &str,
    has_proxy: bool,
    allow_loopback_ws: bool,
) -> Result<(bool, String, u16)> {
    // Parse exactly as the WebSocket client will, so a URL such as
    // `ws://localhost@evil.example` cannot pass for a local one.
    let uri: tokio_tungstenite::tungstenite::http::Uri = url
        .parse()
        .map_err(|_| Error::Rendezvous("invalid server address".into()))?;
    let has_userinfo = uri.authority().is_some_and(|a| a.as_str().contains('@'));
    if has_userinfo {
        return Err(Error::Rendezvous(
            "the server address must not contain a user name".into(),
        ));
    }
    let is_wss = match uri.scheme_str() {
        Some("wss") => true,
        Some("ws") => false,
        _ => {
            return Err(Error::Rendezvous(
                "the server address must start with wss://".into(),
            ));
        }
    };
    let Some(authority) = uri.authority() else {
        return Err(Error::Rendezvous("invalid server address".into()));
    };
    let Some(host) = uri.host().filter(|h| !h.is_empty()) else {
        return Err(Error::Rendezvous("invalid server address".into()));
    };
    let host_port = authority.as_str();
    let written_port = host_port
        .rsplit(']')
        .next()
        .is_some_and(|tail| tail.contains(':'));
    let port = match uri.port_u16() {
        Some(0) => return Err(Error::Rendezvous("invalid server address".into())),
        Some(p) => p,
        None if written_port => return Err(Error::Rendezvous("invalid server address".into())),
        None if is_wss => 443,
        None => 80,
    };

    if crate::proxy::is_onion_host(host) {
        if !has_proxy {
            return Err(Error::Rendezvous(
                "an .onion server address requires a SOCKS5h proxy".into(),
            ));
        }
        crate::proxy::validate_onion_v3(host)
            .map_err(|_| Error::Rendezvous("invalid v3 .onion server address".into()))?;
        return Ok((is_wss, host.to_owned(), port));
    }

    if !is_wss {
        let is_loopback = matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1");
        if !is_loopback {
            return Err(Error::Rendezvous(
                "unencrypted ws:// is only allowed for a server on this machine".into(),
            ));
        }
        if !allow_loopback_ws {
            return Err(Error::Rendezvous(
                "unencrypted ws:// loopback target is not allowed over a remote proxy".into(),
            ));
        }
    }
    Ok((is_wss, host.to_owned(), port))
}

/// Unencrypted `ws://` is accepted only for a server on this machine, for
/// development and tests. Everything else must be `wss://` (TLS 1.3).
pub fn check_url(url: &str) -> Result<()> {
    check_url_with_proxy(url, false)
}

/// Like [`check_url`], additionally allowing validated Tor v3 `.onion`
/// addresses (over `ws://` or `wss://`) when `has_proxy` is true.
pub(crate) fn check_url_with_proxy(url: &str, has_proxy: bool) -> Result<()> {
    parse_ws_target(url, has_proxy, true).map(|_| ())
}

fn tls_config() -> Result<Arc<rustls::ClientConfig>> {
    // Outer TLS only; post-quantum confidentiality is provided by Noise XXpsk3 + ML-KEM-768.
    // Moving to aws-lc-rs introduces a C/CMake build across Android, Flatpak, and Linux cross
    // architectures and will be tracked in its own decision record (#851).
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| Error::Rendezvous(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// The rendezvous endpoint that hands out nameplates.
pub const ALLOCATE_PATH: &str = "/v0/allocate";

/// The rendezvous endpoint of one mailbox.
pub fn mailbox_path(nameplate: u32) -> String {
    format!("/v0/mailbox/{nameplate}")
}

/// How long opening a WebSocket or sending one frame may take (#767).
const CONNECT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long opening a WebSocket upgrade over a SOCKS5h proxy (such as Tor) may
/// take after the proxy TCP tunnel opens (#39).
const PROXY_CONNECT_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// How long `ALLOCATE` and `CLAIM` wait for a server reply (covers the 2 s
/// attack-wave delay plus transient Worker retries; #767).
const RPC_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// How often a waiting client pings the server, so idle connections are not
/// dropped by proxies along the way. A silent server that misses a Pong for
/// a full keepalive interval is treated as dead (#767).
const KEEPALIVE: std::time::Duration = std::time::Duration::from_secs(20);

/// How long `CLOSE` waits for the server to end the connection.
const CLOSE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

pub(crate) type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

fn join(server: &str, path: &str) -> String {
    format!("{}{path}", server.trim_end_matches('/'))
}

async fn open_via(url: &str, proxy: Option<&ProxyConfig>) -> Result<Ws> {
    open_ws_via(url, MAX_MAILBOX_BODY.saturating_add(1024), proxy).await
}

/// Open a WebSocket to `url`, which must pass [`check_url`], accepting
/// messages up to `max` bytes.
#[allow(dead_code)]
pub(crate) async fn open_ws(url: &str, max: usize) -> Result<Ws> {
    open_ws_via(url, max, None).await
}

/// Open a WebSocket to `url`, optionally tunnelled through a SOCKS5h `proxy`
/// (`ATYP = 0x03`, zero local DNS lookup, zero direct fallback on error).
pub(crate) async fn open_ws_via(url: &str, max: usize, proxy: Option<&ProxyConfig>) -> Result<Ws> {
    let allow_loopback_ws = proxy.is_none_or(ProxyConfig::is_loopback);
    let (is_wss, host, port) = parse_ws_target(url, proxy.is_some(), allow_loopback_ws)?;
    let mut config = WebSocketConfig::default();
    config.max_message_size = Some(max);
    config.max_frame_size = Some(max);
    let connector = if is_wss {
        Connector::Rustls(tls_config()?)
    } else {
        Connector::Plain
    };
    let (ws, _) = match proxy {
        Some(proxy_cfg) => {
            let stream = crate::proxy::connect_tcp(proxy_cfg, &host, port)
                .await
                .map_err(|e| Error::Rendezvous(format!("proxy: {e}")))?;
            tokio::time::timeout(
                PROXY_CONNECT_WAIT,
                tokio_tungstenite::client_async_tls_with_config(
                    url,
                    stream,
                    Some(config),
                    Some(connector),
                ),
            )
            .await
            .map_err(|_| Error::Rendezvous("connection timed out".into()))?
            .map_err(|e| Error::Rendezvous(e.to_string()))?
        }
        None => tokio::time::timeout(
            CONNECT_WAIT,
            tokio_tungstenite::connect_async_tls_with_config(
                url,
                Some(config),
                true,
                Some(connector),
            ),
        )
        .await
        .map_err(|_| Error::Rendezvous("connection timed out".into()))?
        .map_err(|e| Error::Rendezvous(e.to_string()))?,
    };
    Ok(ws)
}

async fn write_within(ws: &mut Ws, msg: Message, wait: std::time::Duration) -> Result<()> {
    match tokio::time::timeout(wait, ws.send(msg)).await {
        Ok(written) => written.map_err(|e| Error::Rendezvous(e.to_string())),
        Err(_) => Err(Error::RendezvousTimeout),
    }
}

async fn send(ws: &mut Ws, msg: ClientMessage) -> Result<()> {
    write_within(
        ws,
        Message::Binary(msg.encode().into()),
        RENDEZVOUS_IO_TIMEOUT,
    )
    .await
}

/// Wait for the next server message, pinging while idle and failing if the
/// server leaves a ping unanswered for a full keepalive interval (#767).
async fn recv(ws: &mut Ws) -> Result<ServerMessage> {
    recv_with(ws, KEEPALIVE, RENDEZVOUS_IO_TIMEOUT).await.0
}

#[cfg(test)]
async fn recv_with_keepalive(ws: &mut Ws, keepalive: std::time::Duration) -> Result<ServerMessage> {
    recv_with(ws, keepalive, RENDEZVOUS_IO_TIMEOUT).await.0
}

/// Wait for the next server message; the boolean says whether `ws` may still
/// be written to (`false` once a write failed or timed out, a keepalive ping
/// went unanswered, or the stream closed).
async fn recv_with(
    ws: &mut Ws,
    keepalive: std::time::Duration,
    io_timeout: std::time::Duration,
) -> (Result<ServerMessage>, bool) {
    let mut ping = tokio::time::interval(keepalive);
    ping.tick().await;
    let mut awaiting_pong = false;
    loop {
        tokio::select! {
            frame = ws.next() => match frame {
                Some(Ok(Message::Binary(b))) => {
                    return match ServerMessage::decode(&b) {
                        Ok(ServerMessage::Error { reason }) => {
                            (Err(Error::Rendezvous(reason)), false)
                        }
                        Ok(msg) => (Ok(msg), true),
                        Err(e) => (Err(e.into()), true),
                    };
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {
                    awaiting_pong = false;
                }
                Some(Ok(Message::Close(_))) | None => {
                    return (Err(Error::Rendezvous("connection closed".into())), false);
                }
                Some(Ok(_)) => return (Err(Error::Protocol("unexpected rendezvous frame")), true),
                Some(Err(e)) => return (Err(Error::Rendezvous(e.to_string())), false),
            },
            _ = ping.tick() => {
                if awaiting_pong {
                    return (Err(Error::Rendezvous("connection timed out".into())), false);
                }
                // A server that stopped reading must not hold a waiting
                // client in a full send buffer (#459).
                if let Err(e) = write_within(ws, Message::Ping(Vec::new().into()), io_timeout).await
                {
                    return (Err(e), false);
                }
                awaiting_pong = true;
            }
        }
    }
}

/// A reserved nameplate and the token that lets its holder claim it first.
/// The token is zeroized when dropped (#767).
#[derive(Clone)]
pub struct Allocation {
    /// The nameplate, the number at the start of the code.
    pub nameplate: u32,
    token: [u8; 16],
}

impl Drop for Allocation {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

impl core::fmt::Debug for Allocation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Allocation")
            .field("nameplate", &self.nameplate)
            .finish_non_exhaustive()
    }
}

/// `ALLOCATE`: reserve a nameplate on `server`.
pub async fn allocate(server: &str) -> Result<Allocation> {
    allocate_via(server, None).await
}

/// `ALLOCATE`: reserve a nameplate on `server`, optionally via SOCKS5h `proxy`.
pub async fn allocate_via(server: &str, proxy: Option<&ProxyConfig>) -> Result<Allocation> {
    let mut ws = open_via(&join(server, ALLOCATE_PATH), proxy).await?;
    send(&mut ws, ClientMessage::Allocate).await?;
    let (reply, writable) = match tokio::time::timeout(
        RPC_WAIT,
        recv_with(&mut ws, KEEPALIVE, RENDEZVOUS_IO_TIMEOUT),
    )
    .await
    {
        Ok(res) => res,
        Err(_) => (Err(Error::Rendezvous("connection timed out".into())), false),
    };
    if writable {
        let _ = tokio::time::timeout(CLOSE_WAIT, ws.close(None)).await;
    }
    match reply? {
        ServerMessage::Allocated { nameplate, token } => Ok(Allocation { nameplate, token }),
        _ => Err(Error::Protocol("expected allocated")),
    }
}

/// A claimed mailbox on the rendezvous server.
pub struct Mailbox {
    ws: Option<Ws>,
    /// The mailbox ID (CPace session ID).
    pub id: [u8; 16],
}

impl core::fmt::Debug for Mailbox {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Mailbox(..)")
    }
}

impl Mailbox {
    /// Claim `nameplate` on `server`. The allocator passes its token; the
    /// other side passes `None`.
    pub async fn claim(server: &str, nameplate: u32, token: Option<&Allocation>) -> Result<Self> {
        Self::claim_via(server, nameplate, token, None).await
    }

    /// Claim `nameplate` on `server`, optionally via SOCKS5h `proxy`.
    pub async fn claim_via(
        server: &str,
        nameplate: u32,
        token: Option<&Allocation>,
        proxy: Option<&ProxyConfig>,
    ) -> Result<Self> {
        let mut ws = open_via(&join(server, &mailbox_path(nameplate)), proxy).await?;
        send(
            &mut ws,
            ClientMessage::Claim {
                nameplate,
                token: token.map(|a| a.token),
            },
        )
        .await?;
        let reply = tokio::time::timeout(RPC_WAIT, recv(&mut ws))
            .await
            .map_err(|_| Error::Rendezvous("connection timed out".into()))??;
        match reply {
            ServerMessage::Claimed { mailbox } => Ok(Self {
                ws: Some(ws),
                id: mailbox,
            }),
            _ => Err(Error::Protocol("expected claimed")),
        }
    }

    /// `ADD`: post a message to the other side.
    pub async fn add(&mut self, phase: &str, body: Vec<u8>) -> Result<()> {
        let ws = self
            .ws
            .as_mut()
            .ok_or_else(|| Error::Rendezvous("connection closed".into()))?;
        let sent = send(
            ws,
            ClientMessage::Add {
                phase: phase.to_owned(),
                body,
            },
        )
        .await;
        if sent.is_err() {
            self.ws = None;
        }
        sent
    }

    /// Wait for the other side's next message, which must be of `phase`.
    pub async fn expect(&mut self, phase: &str) -> Result<Vec<u8>> {
        self.expect_within(phase, KEEPALIVE, RENDEZVOUS_IO_TIMEOUT)
            .await
    }

    async fn expect_within(
        &mut self,
        phase: &str,
        keepalive: std::time::Duration,
        io_timeout: std::time::Duration,
    ) -> Result<Vec<u8>> {
        let ws = self
            .ws
            .as_mut()
            .ok_or_else(|| Error::Rendezvous("connection closed".into()))?;
        let (reply, writable) = recv_with(ws, keepalive, io_timeout).await;
        if !writable {
            self.ws = None;
        }
        match reply? {
            ServerMessage::Message { phase: p, body } if p == phase => Ok(body),
            ServerMessage::Message { .. } => Err(Error::Protocol("unexpected mailbox phase")),
            ServerMessage::PeerClosed { mood: Mood::Scary } => Err(Error::WrongCode),
            ServerMessage::PeerClosed { .. } => Err(Error::PeerLeft),
            _ => Err(Error::Protocol("unexpected rendezvous message")),
        }
    }

    /// `CLOSE`: leave the mailbox.
    ///
    /// The server ends the connection once it has handled `CLOSE`, so this
    /// waits for that before hanging up itself; the whole call takes at
    /// most [`CLOSE_WAIT`]. Against the production server, hanging up at
    /// once sometimes cost both the last `ADD` and the `CLOSE`: the other
    /// side got a `lonely` `peer_closed` without our hints (#191). Probably
    /// the socket was dropped with unread data, so it was reset and frames
    /// not yet forwarded were discarded; that part is not confirmed.
    pub async fn close(mut self, mood: Mood) {
        let Some(mut ws) = self.ws.take() else {
            return;
        };
        let now = tokio::time::Instant::now();
        let deadline = now.checked_add(CLOSE_WAIT).unwrap_or(now);
        let mut sent_close = false;
        let _ = tokio::time::timeout_at(deadline, async {
            send(&mut ws, ClientMessage::Close { mood }).await?;
            sent_close = true;
            // Whatever still arrives (such as the other side's
            // `peer_closed`) no longer matters; only the end does.
            while let Some(Ok(frame)) = ws.next().await {
                if matches!(frame, Message::Close(_)) {
                    break;
                }
            }
            Ok::<(), Error>(())
        })
        .await;
        if sent_close {
            let _ = tokio::time::timeout_at(deadline, ws.close(None)).await;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    async fn next_client(ws: &mut Ws) -> Option<ClientMessage> {
        loop {
            match ws.next().await {
                Some(Ok(Message::Binary(b))) => return Some(ClientMessage::decode(&b).unwrap()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    }

    /// A stand-in mailbox: grants a claim, waits for `CLOSE`, then reports
    /// whether the client hung up within `grace` before it closes itself.
    async fn close_server(
        listener: tokio::net::TcpListener,
        grace: std::time::Duration,
        server_closes: bool,
        pause_after_close: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> bool {
        let (stream, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(MaybeTlsStream::Plain(stream))
            .await
            .unwrap();
        assert!(matches!(
            next_client(&mut ws).await,
            Some(ClientMessage::Claim { .. })
        ));
        let claimed = ServerMessage::Claimed { mailbox: [7; 16] };
        ws.send(Message::Binary(claimed.encode().into()))
            .await
            .unwrap();
        assert!(matches!(
            next_client(&mut ws).await,
            Some(ClientMessage::Close { .. })
        ));
        if let Some(paused) = pause_after_close
            && !paused.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            tokio::time::pause();
        }
        // The client must stay until the server has handled CLOSE.
        let hung_up = match tokio::time::timeout(grace, ws.next()).await {
            Ok(Some(Ok(Message::Close(_))) | None | Some(Err(_))) => true,
            Ok(Some(Ok(_))) => panic!("nothing else expected after CLOSE"),
            Err(_) => false,
        };
        if server_closes && !hung_up {
            let _ = ws.close(None).await;
        }
        hung_up
    }

    #[tokio::test]
    async fn close_waits_for_the_server_to_end_the_connection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = format!("ws://{}", listener.local_addr().unwrap());
        let stand_in = tokio::spawn(close_server(
            listener,
            std::time::Duration::from_millis(500),
            true,
            None,
        ));
        let mailbox = Mailbox::claim(&server, 5, None).await.unwrap();
        let started = tokio::time::Instant::now();
        mailbox.close(Mood::Happy).await;
        assert!(
            !stand_in.await.unwrap(),
            "the client hung up before the server"
        );
        assert!(
            started.elapsed() < CLOSE_WAIT,
            "close returned only at its time limit"
        );
    }

    #[tokio::test]
    async fn close_gives_up_on_a_server_that_never_ends_the_connection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = format!("ws://{}", listener.local_addr().unwrap());
        let paused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stand_in = tokio::spawn(close_server(
            listener,
            CLOSE_WAIT.saturating_add(std::time::Duration::from_secs(1)),
            false,
            Some(std::sync::Arc::clone(&paused)),
        ));
        let mailbox = Mailbox::claim(&server, 5, None).await.unwrap();
        let started = tokio::time::Instant::now();
        mailbox.close(Mood::Happy).await;
        let waited = started.elapsed();
        if paused.swap(true, std::sync::atomic::Ordering::SeqCst) {
            tokio::time::resume();
        }
        assert!(waited >= CLOSE_WAIT, "close did not wait for the server");
        assert!(
            waited < CLOSE_WAIT.saturating_add(std::time::Duration::from_secs(1)),
            "close waited too long"
        );
        assert!(stand_in.await.unwrap(), "close never hung up");
    }

    /// #459: a waiting mailbox whose server stops reading fails within the
    /// write time limit when a keep-alive ping finds the send buffer full,
    /// instead of hanging until the kernel drops the TCP connection.
    ///
    /// Saturates the client's TCP send buffer deterministically before calling
    /// `expect_within`, so the first keep-alive ping is guaranteed to hit a
    /// full send buffer on every OS regardless of loopback buffer size (rather
    /// than racing `keepalive` against filling the buffer and hitting the
    /// unanswered-pong branch on Windows).
    #[tokio::test]
    async fn expect_gives_up_when_a_ping_finds_the_server_stuck() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = format!("ws://{}", listener.local_addr().unwrap());
        let stuck = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(MaybeTlsStream::Plain(stream))
                .await
                .unwrap();
            assert!(matches!(
                next_client(&mut ws).await,
                Some(ClientMessage::Claim { .. })
            ));
            let claimed = ServerMessage::Claimed { mailbox: [7; 16] };
            ws.send(Message::Binary(claimed.encode().into()))
                .await
                .unwrap();
            // Stop reading while keeping the TCP connection open.
            std::future::pending::<()>().await;
        });
        let mut mailbox = Mailbox::claim(&server, 5, None).await.unwrap();
        let ws = mailbox.ws.as_mut().unwrap();
        let chunk = vec![0u8; 64 * 1024];
        let mut saturated = false;
        for _ in 0..1024 {
            match write_within(
                ws,
                Message::Binary(chunk.clone().into()),
                std::time::Duration::from_millis(50),
            )
            .await
            {
                Ok(()) => {}
                Err(Error::RendezvousTimeout) => {
                    saturated = true;
                    break;
                }
                Err(e) => panic!("unexpected error while filling send buffer: {e}"),
            }
        }
        assert!(saturated, "could not saturate loopback TCP send buffer");

        let outcome = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            mailbox.expect_within(
                "pake",
                std::time::Duration::from_millis(50),
                std::time::Duration::from_millis(200),
            ),
        )
        .await;
        assert!(
            matches!(outcome, Ok(Err(Error::RendezvousTimeout))),
            "keep-alive ping hung on a server that stopped reading: {outcome:?}"
        );
        assert!(
            mailbox.ws.is_none(),
            "timed-out socket must be dropped, not reused"
        );
        let closed = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            mailbox.close(Mood::Lonely),
        )
        .await;
        stuck.abort();
        assert!(closed.is_ok(), "close waited on an already dropped socket");
    }

    #[test]
    fn url_policy() {
        assert!(check_url("wss://rendezvous.totaldrop.app/v0").is_ok());
        assert!(check_url("ws://127.0.0.1:4000").is_ok());
        assert!(check_url("ws://localhost:4000/v0").is_ok());
        assert!(check_url("ws://[::1]:4000").is_ok());
        assert!(check_url("ws://example.com").is_err());
        assert!(check_url("ws://127.0.0.1.evil.com").is_err());
        assert!(check_url("http://127.0.0.1").is_err());
        assert!(check_url("ws://localhost:4000@evil.com/").is_err());
        assert!(check_url("ws://127.0.0.1@evil.com").is_err());
        assert!(check_url("wss:///v0").is_err());
        assert!(check_url("wss://example.com:0/v0").is_err());
        assert!(check_url("wss://example.com:65536/v0").is_err());
        assert!(check_url("wss://example.com:/v0").is_err());

        let valid_v3 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2dqd.onion";
        // Without a proxy, EVERY .onion URL is rejected (including wss:// and uppercase/trailing dot).
        for url in [
            format!("ws://{valid_v3}"),
            format!("wss://{valid_v3}"),
            format!("wss://{valid_v3}."),
            "wss://FACEBOOKCOREWWWI.ONION".into(),
        ] {
            let err = check_url_with_proxy(&url, false).unwrap_err();
            assert!(err.is_bad_server_address(), "{url}: {err}");
        }
        // With a proxy: valid v3 .onion allowed over ws:// and wss:// (with or without explicit port).
        assert!(check_url_with_proxy(&format!("ws://{valid_v3}"), true).is_ok());
        assert!(check_url_with_proxy(&format!("ws://{valid_v3}:4000/v0"), true).is_ok());
        assert!(check_url_with_proxy(&format!("wss://{valid_v3}/v0"), true).is_ok());
        // With a proxy: clearnet ws:// is STILL forbidden; invalid .onion rejected with BAD_ADDRESS.
        assert!(
            check_url_with_proxy("ws://example.com", true)
                .unwrap_err()
                .is_bad_server_address()
        );
        for bad_onion in [
            "ws://facebookcorewwwi.onion",
            "ws://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2eqd.onion",
            "ws://sub.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2dqd.onion",
            "ws://AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAM2DQD.ONION",
            "ws://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2dqd.onion.",
        ] {
            let err = check_url_with_proxy(bad_onion, true).unwrap_err();
            assert!(err.is_bad_server_address(), "{bad_onion}: {err}");
        }
    }

    #[tokio::test]
    async fn allocate_and_claim_via_socks5h_onion_uses_atyp03_without_dns() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let onion = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2dqd.onion";
        // Local mock rendezvous backend answering 1 allocate + 1 claim.
        let backend = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let backend_addr = backend.local_addr().unwrap();
        let backend_task = tokio::spawn(async move {
            // Connection 1: ALLOCATE
            let (s1, _) = backend.accept().await.unwrap();
            let mut ws1 = tokio_tungstenite::accept_async(MaybeTlsStream::Plain(s1))
                .await
                .unwrap();
            assert!(matches!(
                next_client(&mut ws1).await,
                Some(ClientMessage::Allocate)
            ));
            ws1.send(Message::Binary(
                ServerMessage::Allocated {
                    nameplate: 42,
                    token: [3; 16],
                }
                .encode()
                .into(),
            ))
            .await
            .unwrap();
            let _ = ws1.close(None).await;

            // Connection 2: CLAIM
            let (s2, _) = backend.accept().await.unwrap();
            let mut ws2 = tokio_tungstenite::accept_async(MaybeTlsStream::Plain(s2))
                .await
                .unwrap();
            assert!(matches!(
                next_client(&mut ws2).await,
                Some(ClientMessage::Claim { nameplate: 42, .. })
            ));
            ws2.send(Message::Binary(
                ServerMessage::Claimed { mailbox: [9; 16] }.encode().into(),
            ))
            .await
            .unwrap();
            assert!(matches!(
                next_client(&mut ws2).await,
                Some(ClientMessage::Close { .. })
            ));
            let _ = ws2.close(None).await;
        });

        // Loopback mock SOCKS5h proxy routing ATYP=0x03 `onion:80` -> `backend_addr`.
        let proxy_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy_listener.local_addr().unwrap();
        let seen_hosts = Arc::new(std::sync::Mutex::new(Vec::<(u8, String, u16)>::new()));
        let seen_clone = Arc::clone(&seen_hosts);
        let proxy_task = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut client, _) = proxy_listener.accept().await.unwrap();
                let seen = Arc::clone(&seen_clone);
                tokio::spawn(async move {
                    let mut g = [0u8; 3];
                    client.read_exact(&mut g).await.unwrap();
                    assert_eq!(g, [0x05, 0x01, 0x00]);
                    client.write_all(&[0x05, 0x00]).await.unwrap();
                    let mut hdr = [0u8; 4];
                    client.read_exact(&mut hdr).await.unwrap();
                    assert_eq!(hdr, [0x05, 0x01, 0x00, 0x03]);
                    let mut dlen = [0u8; 1];
                    client.read_exact(&mut dlen).await.unwrap();
                    let mut dom = vec![0u8; usize::from(dlen[0])];
                    client.read_exact(&mut dom).await.unwrap();
                    let mut pb = [0u8; 2];
                    client.read_exact(&mut pb).await.unwrap();
                    let host = String::from_utf8(dom).unwrap();
                    let port = u16::from_be_bytes(pb);
                    seen.lock().unwrap().push((hdr[3], host, port));
                    let mut upstream = TcpStream::connect(backend_addr).await.unwrap();
                    client
                        .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 80])
                        .await
                        .unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                });
            }
        });

        let proxy_cfg = ProxyConfig::parse(&format!("socks5h://{proxy_addr}")).unwrap();
        let server_url = format!("ws://{onion}");
        let alloc = allocate_via(&server_url, Some(&proxy_cfg)).await.unwrap();
        assert_eq!(alloc.nameplate, 42);
        let mb = Mailbox::claim_via(&server_url, alloc.nameplate, Some(&alloc), Some(&proxy_cfg))
            .await
            .unwrap();
        assert_eq!(mb.id, [9; 16]);
        mb.close(Mood::Happy).await;

        proxy_task.await.unwrap();
        backend_task.await.unwrap();
        {
            let recorded = seen_hosts.lock().unwrap();
            assert_eq!(recorded.len(), 2);
            for entry in recorded.iter() {
                assert_eq!(entry, &(0x03, onion.to_owned(), 80));
            }
        }

        // Unreachable proxy MUST fail closed without ever contacting a direct loopback server.
        let direct_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let direct_addr = direct_listener.local_addr().unwrap();
        let dead_proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_addr = dead_proxy.local_addr().unwrap();
        drop(dead_proxy);
        let dead_cfg = ProxyConfig::parse(&format!("socks5h://{dead_addr}")).unwrap();
        let err = allocate_via(&format!("ws://{direct_addr}"), Some(&dead_cfg))
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::Rendezvous(ref m) if m.starts_with("proxy:")),
            "{err:?}"
        );
        assert!(
            tokio::time::timeout(
                std::time::Duration::from_millis(50),
                direct_listener.accept()
            )
            .await
            .is_err(),
            "proxy failure fell back to a direct TCP connection!"
        );
    }

    #[tokio::test]
    async fn recv_times_out_when_server_ignores_keepalive_pings() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/mailbox/1", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            // Upgrade and then hold TCP open without reading or answering pings.
            let _ws = tokio_tungstenite::accept_async(MaybeTlsStream::Plain(stream))
                .await
                .unwrap();
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        });
        let mut ws = open_via(&url, None).await.unwrap();
        let started = tokio::time::Instant::now();
        let err = recv_with_keepalive(&mut ws, std::time::Duration::from_millis(60))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Rendezvous(ref m) if m == "connection timed out"));
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        server.abort();
    }

    #[tokio::test]
    async fn allocate_and_claim_time_out_against_silent_server() {
        let listener =
            std::sync::Arc::new(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
        let base = format!("ws://{}", listener.local_addr().unwrap());

        for is_allocate in [true, false] {
            let paused = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let saw_request = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let listener = std::sync::Arc::clone(&listener);
            let server_paused = std::sync::Arc::clone(&paused);
            let server_saw = std::sync::Arc::clone(&saw_request);
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = tokio_tungstenite::accept_async(MaybeTlsStream::Plain(stream))
                    .await
                    .unwrap();
                let expected = if is_allocate {
                    matches!(next_client(&mut ws).await, Some(ClientMessage::Allocate))
                } else {
                    matches!(
                        next_client(&mut ws).await,
                        Some(ClientMessage::Claim { .. })
                    )
                };
                assert!(expected, "unexpected RPC frame");
                server_saw.store(true, std::sync::atomic::Ordering::SeqCst);
                if !server_paused.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    tokio::time::pause();
                }
                std::future::pending::<()>().await;
            });

            let started = tokio::time::Instant::now();
            let err = if is_allocate {
                allocate(&base).await.unwrap_err()
            } else {
                Mailbox::claim(&base, 1, None).await.unwrap_err()
            };
            let waited = started.elapsed();
            if paused.swap(true, std::sync::atomic::Ordering::SeqCst) {
                tokio::time::resume();
            }
            server.abort();
            let _ = server.await;
            assert!(
                saw_request.load(std::sync::atomic::Ordering::SeqCst),
                "server never received the RPC frame before timeout"
            );
            assert!(
                waited >= RPC_WAIT,
                "RPC timed out before RPC_WAIT ({waited:?})"
            );
            assert!(matches!(err, Error::Rendezvous(ref m) if m == "connection timed out"));
        }
    }

    #[tokio::test]
    async fn loopback_ws_requires_no_proxy_or_loopback_proxy() {
        let remote = ProxyConfig::parse("socks5h://proxy.example.com:1080").unwrap();
        let remote_ip = ProxyConfig::parse("socks5h://192.0.2.10:1080").unwrap();
        let local_v4 = ProxyConfig::parse("socks5h://127.0.0.1:9050").unwrap();
        let local_v6 = ProxyConfig::parse("socks5h://[::1]:9050").unwrap();
        let local_name = ProxyConfig::parse("socks5h://localhost:9050").unwrap();

        assert!(!remote.is_loopback());
        assert!(!remote_ip.is_loopback());
        assert!(local_v4.is_loopback());
        assert!(local_v6.is_loopback());
        assert!(local_name.is_loopback());

        for url in [
            "ws://127.0.0.1:4000/v0/allocate",
            "ws://localhost:4000/v0/allocate",
            "ws://[::1]:4000/v0/allocate",
        ] {
            for proxy in [&remote, &remote_ip] {
                let err = open_ws_via(url, 4096, Some(proxy)).await.unwrap_err();
                assert!(
                    matches!(err, Error::Rendezvous(ref m) if m.contains("remote proxy")),
                    "{url} via {proxy:?}: {err:?}"
                );
                assert!(
                    err.is_bad_server_address(),
                    "expected is_bad_server_address() for {url} via {proxy:?}: {err:?}"
                );
            }
            assert!(parse_ws_target(url, true, true).is_ok(), "{url}");
            assert!(parse_ws_target(url, false, true).is_ok(), "{url}");
        }
        // Validated v3 .onion over ws:// remains permitted over a remote proxy.
        let onion =
            "ws://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2dqd.onion/v0/allocate";
        assert!(parse_ws_target(onion, true, false).is_ok());
    }
}
