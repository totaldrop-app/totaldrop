// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Async SOCKS5h proxy connector for rendezvous and relay WebSockets
//! (spec section 6, #39).
//!
//! Hostnames are always sent verbatim to the proxy (`ATYP = 0x03`) so the local
//! operating system never performs DNS lookups for clearnet or `.onion` server
//! addresses.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use totaldrop_proto::proxy::{
    AuthMethod, BoundAddrKind, encode_connect_request, encode_greeting, encode_userpass_auth,
    parse_connect_reply_header, parse_greeting_reply, parse_proxy_url, parse_userpass_reply,
};
use zeroize::{Zeroize, Zeroizing};

pub use totaldrop_proto::proxy::{ProxyError, ReplyCode, is_onion_host, validate_onion_v3};

/// Maximum duration for TCP connect plus SOCKS5h greeting, auth, and `CONNECT`
/// handshake (generous enough for Tor circuit setup).
const PROXY_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

/// Validated SOCKS5h proxy configuration.
///
/// Credentials, if present, are redacted in [`core::fmt::Debug`] and wiped from
/// memory on [`Drop`].
#[derive(Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
}

impl core::fmt::Debug for ProxyConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ProxyConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("auth", &self.username.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

impl Drop for ProxyConfig {
    fn drop(&mut self) {
        if let Some(u) = &mut self.username {
            u.zeroize();
        }
        if let Some(p) = &mut self.password {
            p.zeroize();
        }
    }
}

impl ProxyConfig {
    /// Parse a SOCKS5 proxy URL (`socks5h://[user:pass@]host:port[/]` or
    /// `socks5://[user:pass@]host:port[/]`, always normalized to remote DNS).
    pub fn parse(url: &str) -> core::result::Result<Self, ProxyError> {
        let mut parsed = parse_proxy_url(url)?;
        let (username, password) = match parsed.auth.take() {
            Some((u, p)) => (Some(u), Some(p)),
            None => (None, None),
        };
        Ok(Self {
            host: std::mem::take(&mut parsed.host),
            port: parsed.port,
            username,
            password,
        })
    }

    /// Like [`ProxyConfig::parse`], taking ownership of `raw` and wiping it
    /// from memory before returning (whether parsing succeeds or fails; #39).
    pub fn parse_owned(mut raw: String) -> core::result::Result<Self, ProxyError> {
        let res = Self::parse(raw.trim());
        raw.zeroize();
        res
    }

    /// Proxy host (IPv4 literal, unbracketed IPv6 literal, or hostname).
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Whether this proxy runs on the local machine (`localhost`, `127.0.0.0/8`,
    /// or `::1`).
    #[must_use]
    pub fn is_loopback(&self) -> bool {
        self.host.eq_ignore_ascii_case("localhost")
            || self
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }

    /// Proxy TCP port.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Whether RFC 1929 username/password credentials are configured.
    #[must_use]
    pub fn has_auth(&self) -> bool {
        self.username.is_some() && self.password.is_some()
    }
}

/// Open a TCP stream tunnelled through `proxy` to `(target_host, target_port)`
/// using RFC 1928 SOCKS5h (`ATYP = 0x03` for all hostnames, zero local DNS).
pub(crate) async fn connect_tcp(
    proxy: &ProxyConfig,
    target_host: &str,
    target_port: u16,
) -> core::result::Result<TcpStream, String> {
    tokio::time::timeout(
        PROXY_HANDSHAKE_TIMEOUT,
        connect_tcp_inner(proxy, target_host, target_port),
    )
    .await
    .map_err(|_| "SOCKS5h handshake timed out".to_owned())?
}

async fn connect_tcp_inner(
    proxy: &ProxyConfig,
    target_host: &str,
    target_port: u16,
) -> core::result::Result<TcpStream, String> {
    let mut stream = TcpStream::connect((proxy.host(), proxy.port()))
        .await
        .map_err(|e| format!("could not reach proxy: {e}"))?;
    let _ = stream.set_nodelay(true);

    // 1. RFC 1928 method selection greeting.
    let greeting = encode_greeting(proxy.has_auth());
    stream
        .write_all(&greeting)
        .await
        .map_err(|e| format!("SOCKS5 greeting write failed: {e}"))?;
    let mut greeting_reply = [0u8; 2];
    stream
        .read_exact(&mut greeting_reply)
        .await
        .map_err(|e| format!("SOCKS5 greeting reply failed: {e}"))?;
    let method =
        parse_greeting_reply(&greeting_reply, proxy.has_auth()).map_err(|e| e.to_string())?;

    // 2. Optional RFC 1929 username/password subnegotiation.
    if method == AuthMethod::UserPass {
        let (Some(user), Some(pass)) = (proxy.username.as_deref(), proxy.password.as_deref())
        else {
            return Err(ProxyError::InvalidCredentials.to_string());
        };
        let auth_req = Zeroizing::new(encode_userpass_auth(user, pass).map_err(|e| e.to_string())?);
        let write_res = stream.write_all(&auth_req).await;
        drop(auth_req);
        write_res.map_err(|e| format!("SOCKS5 auth write failed: {e}"))?;
        let mut auth_reply = [0u8; 2];
        stream
            .read_exact(&mut auth_reply)
            .await
            .map_err(|e| format!("SOCKS5 auth reply failed: {e}"))?;
        parse_userpass_reply(&auth_reply).map_err(|e| e.to_string())?;
    }

    // 3. RFC 1928 CONNECT request (ATYP = 0x03 for all hostnames, zero DNS).
    let connect_req =
        encode_connect_request(target_host, target_port).map_err(|e| e.to_string())?;
    stream
        .write_all(&connect_req)
        .await
        .map_err(|e| format!("SOCKS5 CONNECT write failed: {e}"))?;

    // 4. Read exact reply header + BND.ADDR + BND.PORT.
    let mut header = [0u8; 4];
    stream
        .read_exact(&mut header)
        .await
        .map_err(|e| format!("SOCKS5 CONNECT reply failed: {e}"))?;
    match parse_connect_reply_header(&header).map_err(|e| e.to_string())? {
        BoundAddrKind::Ipv4 => {
            let mut rest = [0u8; 6];
            stream
                .read_exact(&mut rest)
                .await
                .map_err(|e| format!("SOCKS5 IPv4 bound address read failed: {e}"))?;
        }
        BoundAddrKind::Ipv6 => {
            let mut rest = [0u8; 18];
            stream
                .read_exact(&mut rest)
                .await
                .map_err(|e| format!("SOCKS5 IPv6 bound address read failed: {e}"))?;
        }
        BoundAddrKind::Domain => {
            let mut len_buf = [0u8; 1];
            stream
                .read_exact(&mut len_buf)
                .await
                .map_err(|e| format!("SOCKS5 domain length read failed: {e}"))?;
            let rem = usize::from(len_buf[0]).saturating_add(2);
            let mut rest = vec![0u8; rem];
            stream
                .read_exact(&mut rest)
                .await
                .map_err(|e| format!("SOCKS5 domain bound address read failed: {e}"))?;
        }
    }

    Ok(stream)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn proxy_config_redacts_debug_and_exposes_accessors() {
        let cfg = ProxyConfig::parse("socks5h://toruser:torpass@127.0.0.1:9050").unwrap();
        assert_eq!(cfg.host(), "127.0.0.1");
        assert_eq!(cfg.port(), 9050);
        assert!(cfg.has_auth());
        let dbg = format!("{cfg:?}");
        assert!(dbg.contains("[redacted]"), "{dbg}");
        assert!(!dbg.contains("toruser"), "{dbg}");
        assert!(!dbg.contains("torpass"), "{dbg}");

        let no_auth = ProxyConfig::parse("socks5://[::1]:9150").unwrap();
        assert_eq!(no_auth.host(), "::1");
        assert_eq!(no_auth.port(), 9150);
        assert!(!no_auth.has_auth());
    }

    /// Spawn a loopback mock SOCKS5h server answering one connection and
    /// relaying data to `echo_backend` (if `reply` starts with `[0x05, 0x00]`).
    async fn spawn_one_shot_proxy(
        expected_auth: Option<(&'static str, &'static str)>,
        greeting_override: Option<[u8; 2]>,
        auth_reply_override: Option<[u8; 2]>,
        connect_reply: Vec<u8>,
    ) -> (
        std::net::SocketAddr,
        tokio::task::JoinHandle<Option<(u8, String, u16)>>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut g = [0u8; 3];
            sock.read_exact(&mut g).await.unwrap();
            assert_eq!(g[0], 0x05);
            assert_eq!(g[1], 0x01);

            if let Some(ov) = greeting_override {
                let _ = sock.write_all(&ov).await;
                return None;
            }

            if let Some((exp_u, exp_p)) = expected_auth {
                assert_eq!(g[2], 0x02);
                sock.write_all(&[0x05, 0x02]).await.unwrap();
                let mut hdr = [0u8; 2];
                sock.read_exact(&mut hdr).await.unwrap();
                assert_eq!(hdr[0], 0x01);
                let mut u = vec![0u8; usize::from(hdr[1])];
                sock.read_exact(&mut u).await.unwrap();
                let mut plen = [0u8; 1];
                sock.read_exact(&mut plen).await.unwrap();
                let mut p = vec![0u8; usize::from(plen[0])];
                sock.read_exact(&mut p).await.unwrap();
                let reply = auth_reply_override.unwrap_or_else(|| {
                    if u == exp_u.as_bytes() && p == exp_p.as_bytes() {
                        [0x01, 0x00]
                    } else {
                        [0x01, 0x01]
                    }
                });
                sock.write_all(&reply).await.unwrap();
                if reply != [0x01, 0x00] {
                    return None;
                }
            } else {
                assert_eq!(g[2], 0x00);
                sock.write_all(&[0x05, 0x00]).await.unwrap();
            }

            let mut req_hdr = [0u8; 4];
            sock.read_exact(&mut req_hdr).await.unwrap();
            assert_eq!(&req_hdr[..3], &[0x05, 0x01, 0x00]);
            let atyp = req_hdr[3];
            let host = match atyp {
                0x01 => {
                    let mut ip = [0u8; 4];
                    sock.read_exact(&mut ip).await.unwrap();
                    std::net::Ipv4Addr::from(ip).to_string()
                }
                0x03 => {
                    let mut len = [0u8; 1];
                    sock.read_exact(&mut len).await.unwrap();
                    let mut dom = vec![0u8; usize::from(len[0])];
                    sock.read_exact(&mut dom).await.unwrap();
                    String::from_utf8(dom).unwrap()
                }
                0x04 => {
                    let mut ip = [0u8; 16];
                    sock.read_exact(&mut ip).await.unwrap();
                    std::net::Ipv6Addr::from(ip).to_string()
                }
                _ => panic!("unexpected atyp {atyp}"),
            };
            let mut port_b = [0u8; 2];
            sock.read_exact(&mut port_b).await.unwrap();
            let port = u16::from_be_bytes(port_b);

            sock.write_all(&connect_reply).await.unwrap();
            if connect_reply.get(1) == Some(&0x00) {
                let mut msg = [0u8; 4];
                if sock.read_exact(&mut msg).await.is_ok() {
                    let _ = sock.write_all(&msg).await;
                }
            }
            Some((atyp, host, port))
        });
        (addr, handle)
    }

    #[tokio::test]
    async fn connect_tcp_forwards_domain_atyp03_and_handles_all_bound_addr_types() {
        let onion = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2dqd.onion";
        for reply in [
            vec![0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0x1f, 0x90],
            {
                let mut v = vec![0x05, 0x00, 0x00, 0x04];
                v.extend_from_slice(&[0u8; 18]);
                v
            },
            vec![
                0x05, 0x00, 0x00, 0x03, 5, b'p', b'r', b'o', b'x', b'y', 0x00, 0x50,
            ],
        ] {
            let (addr, server) = spawn_one_shot_proxy(None, None, None, reply).await;
            let cfg = ProxyConfig::parse(&format!("socks5h://{addr}")).unwrap();
            let mut stream = connect_tcp(&cfg, onion, 80).await.unwrap();
            stream.write_all(b"ping").await.unwrap();
            let mut echo = [0u8; 4];
            stream.read_exact(&mut echo).await.unwrap();
            assert_eq!(&echo, b"ping");
            let seen = server.await.unwrap().unwrap();
            assert_eq!(seen, (0x03, onion.to_owned(), 80));
        }
    }

    #[tokio::test]
    async fn connect_tcp_userpass_auth_succeeds_and_rejects_wrong_password() {
        let ok_reply = vec![0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0];
        let (addr, server) =
            spawn_one_shot_proxy(Some(("alice", "secret")), None, None, ok_reply.clone()).await;
        let cfg = ProxyConfig::parse(&format!("socks5h://alice:secret@{addr}")).unwrap();
        let mut stream = connect_tcp(&cfg, "example.onion", 80).await.unwrap();
        stream.write_all(b"hi!!").await.unwrap();
        let mut echo = [0u8; 4];
        stream.read_exact(&mut echo).await.unwrap();
        assert_eq!(&echo, b"hi!!");
        assert_eq!(
            server.await.unwrap(),
            Some((0x03, "example.onion".into(), 80))
        );

        // Wrong password must fail closed.
        let (addr, server) =
            spawn_one_shot_proxy(Some(("alice", "secret")), None, None, ok_reply).await;
        let bad_cfg = ProxyConfig::parse(&format!("socks5h://alice:wrong@{addr}")).unwrap();
        let err = connect_tcp(&bad_cfg, "example.onion", 80)
            .await
            .unwrap_err();
        assert!(err.contains("authentication failed"), "{err}");
        assert_eq!(server.await.unwrap(), None);
    }

    #[tokio::test]
    async fn connect_tcp_surfaces_refusals_and_unreachable_proxy_errors() {
        // Greeting rejected (0xFF).
        let (addr, server) = spawn_one_shot_proxy(None, Some([0x05, 0xFF]), None, Vec::new()).await;
        let cfg = ProxyConfig::parse(&format!("socks5h://{addr}")).unwrap();
        let err = connect_tcp(&cfg, "example.com", 443).await.unwrap_err();
        assert!(err.contains("authentication methods"), "{err}");
        server.await.unwrap();

        // CONNECT rejected with ConnectionRefused (0x05).
        let (addr, server) = spawn_one_shot_proxy(
            None,
            None,
            None,
            vec![0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0],
        )
        .await;
        let cfg = ProxyConfig::parse(&format!("socks5h://{addr}")).unwrap();
        let err = connect_tcp(&cfg, "example.com", 443).await.unwrap_err();
        assert!(err.contains("connection refused"), "{err}");
        server.await.unwrap();

        // Unreachable proxy port fails immediately.
        let closed_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = closed_listener.local_addr().unwrap();
        drop(closed_listener);
        let cfg = ProxyConfig::parse(&format!("socks5h://{closed_addr}")).unwrap();
        let err = connect_tcp(&cfg, "example.com", 443).await.unwrap_err();
        assert!(err.contains("could not reach proxy"), "{err}");
    }
}
