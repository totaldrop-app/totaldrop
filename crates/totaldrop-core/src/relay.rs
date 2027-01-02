// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Client side of the relay (spec section 6): address discovery and the
//! link that carries QUIC datagrams when no direct path works.

use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;
use totaldrop_proto::relay as wire;

use crate::error::{Error, Result};
use crate::path::{Fallback, RelayPipes};
use crate::transport::EndpointKey;

/// The project's relay.
pub const DEFAULT_RELAY: &str = "wss://relay.totaldrop.app/v0/relay";

/// The STUN server used to find this device's public address.
pub const DEFAULT_STUN: &str = wire::DEFAULT_STUN;

/// How long one discovery probe waits for its answer.
const PROBE_WAIT: Duration = Duration::from_millis(700);
/// How much longer a STUN round waits once one server has answered.
const AFTER_ANSWER: Duration = Duration::from_millis(150);
/// Maximum consecutive `recv_from` errors tolerated in one STUN probe round
/// before giving up (#428). Windows reports ICMP "port unreachable" from an
/// unresponsive STUN server as `WSAECONNRESET` on the shared UDP socket;
/// continuing lets another server's answer arrive, while capping consecutive
/// errors stops a broken socket from spinning until the probe deadline.
const MAX_RECV_ERRORS: usize = 16;

/// How often an idle relay link pings, so proxies keep it open.
const KEEPALIVE: Duration = Duration::from_secs(20);

/// How long a relay link may send with nothing at all coming back: no
/// datagram, no pong to the pings it sends meanwhile ([`LIVENESS`]). An active QUIC connection answers within a round
/// trip, so a link that stays silent this long is dead, and QUIC gives up
/// after 30 seconds.
const SILENCE: Duration = Duration::from_secs(10);

/// How often the link pings the relay while datagrams went out with nothing
/// back. The relay answers even when the other device is not there yet, so
/// a link that waits for it is not taken for a dead one (#185); a dead
/// socket answers nothing.
const LIVENESS: Duration = Duration::from_secs(2);

/// How long connecting and signing in to the relay may take.
const CONNECT_WAIT: Duration = Duration::from_secs(10);

/// How long a link waits before connecting again after losing the relay,
/// at first; it doubles up to [`RETRY_MAX`].
const RETRY_FIRST: Duration = Duration::from_millis(500);

/// The longest wait between two tries.
const RETRY_MAX: Duration = Duration::from_secs(4);

/// A connection that lasted this long counts as having worked: the next
/// wait starts again from [`RETRY_FIRST`].
const RETRY_RESET: Duration = Duration::from_secs(30);

/// What one side of a transfer may use the relay for, all its connections
/// together.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// From the first try on.
    time: Duration,
    /// Bytes sent.
    bytes: u64,
    /// Tries in a row that carried nothing from the other device.
    refused: u32,
    /// How long datagrams may go out with nothing at all coming back
    /// before the connection counts as dead.
    silence: Duration,
    /// How often an idle connection is pinged.
    keepalive: Duration,
    /// First wait before trying again.
    retry_first: Duration,
    /// Longest wait between two tries.
    retry_max: Duration,
}

/// Client link limits for the default hosted relay (`relay.totaldrop.app`)
/// until the `SESSION_BYTES` / `SESSION_TIME_MS` Worker cutover (ADR 0027,
/// protocol notes item 23, #189, #190). Keeping 32 GiB / 6 hours here prevents
/// cutting off slow uploads or expiring a parked fallback link while the
/// server still allows 6 hours; the upfront and post-connect `2 GiB` checks
/// live in `crates/totaldrop-core/src/lib.rs`.
const HOSTED_LIMITS: Limits = Limits {
    time: Duration::from_secs(6 * 60 * 60),
    bytes: 32 * 1024 * 1024 * 1024,
    refused: 10,
    silence: SILENCE,
    keepalive: KEEPALIVE,
    retry_first: RETRY_FIRST,
    retry_max: RETRY_MAX,
};

/// Client-side reconnect bounds for custom / self-hosted relays: defer byte
/// and time limits to the operator's server (`SESSION_BYTES` /
/// `SESSION_TIME_MS`, capped at 365 days to avoid monotonic-clock overflow),
/// stopping reconnects once the server refuses `refused` consecutive times.
const CUSTOM_LIMITS: Limits = Limits {
    time: Duration::from_secs(365 * 24 * 60 * 60),
    bytes: u64::MAX,
    refused: 10,
    silence: SILENCE,
    keepalive: KEEPALIVE,
    retry_first: RETRY_FIRST,
    retry_max: RETRY_MAX,
};

/// Baseline test limits matching the server code default (32 GiB / 6 hours,
/// protocol notes item 23, #189, #190).
#[cfg(test)]
const LIMITS: Limits = Limits {
    time: Duration::from_secs(6 * 60 * 60),
    bytes: 32 * 1024 * 1024 * 1024,
    refused: 10,
    silence: SILENCE,
    keepalive: KEEPALIVE,
    retry_first: RETRY_FIRST,
    retry_max: RETRY_MAX,
};

/// Whether `url` names the project's default hosted relay (`relay.totaldrop.app`),
/// failing closed on path, query, fragment, encoding, and userinfo variants.
pub(crate) fn is_hosted_relay(url: &str) -> bool {
    crate::relay_host_key(url)
        .is_some_and(|key| crate::relay_host_key(DEFAULT_RELAY).as_ref() == Some(&key))
}

fn limits_for_url(url: &str) -> Limits {
    if is_hosted_relay(url) {
        HOSTED_LIMITS
    } else {
        CUSTOM_LIMITS
    }
}

/// Check a relay URL the same way as a rendezvous server address:
/// `wss://`, or `ws://` only on this machine.
pub fn check_url(url: &str) -> Result<()> {
    crate::rendezvous::check_url(url)
        .map_err(|_| Error::Connect(crate::error::msg::INVALID_RELAY.into()))
}

/// Maximum time allowed for STUN DNS resolution.
const STUN_LOOKUP_TIMEOUT: Duration = Duration::from_secs(2);

/// Ask the STUN server `server` (`host:port`) which public addresses
/// `socket` has: over IPv4, and over IPv6 too when the socket is
/// dual-stack (#403). Both requests go out from one handle on the socket
/// QUIC will use, so each answer is the mapping the other device must aim
/// at, and one loop reads every answer and matches it to its request by
/// server address and transaction id: two readers on one socket would
/// take each other's answers. Once one server has answered, the other
/// gets [`AFTER_ANSWER`] more; a second round asks again only when
/// nothing answered. Empty when nothing answers (for example when UDP is
/// blocked). IPv6 is asked only where a dial would go out from an
/// announced address, so the hardware (EUI-64) address never reaches a
/// STUN server.
pub async fn discover(socket: &UdpSocket, server: &str) -> Vec<SocketAddr> {
    let Ok(Ok(found)) =
        tokio::time::timeout(STUN_LOOKUP_TIMEOUT, tokio::net::lookup_host(server)).await
    else {
        return Vec::new();
    };
    let found: Vec<SocketAddr> = found.collect();
    let ipv6 = socket.local_addr().is_ok_and(|a| a.is_ipv6());
    discover_at(socket, stun_targets(&found, ipv6)).await
}

/// The servers to ask: the first IPv4 address, and the first IPv6 one
/// when the socket is dual-stack and a dial there would go out from an
/// address this device announces (never its hardware, EUI-64, address).
fn stun_targets(found: &[SocketAddr], ipv6: bool) -> Vec<SocketAddr> {
    [
        found.iter().find(|a| a.is_ipv4()).copied(),
        found
            .iter()
            .find(|a| a.is_ipv6())
            .copied()
            .filter(|a| ipv6 && crate::transport::dialable(*a)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// [`discover`], asking each of `pending` once per round.
async fn discover_at(socket: &UdpSocket, pending: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let Ok(local) = socket.local_addr() else {
        return Vec::new();
    };
    let ipv6 = local.is_ipv6();
    // A dual-stack socket sends to IPv4 through IPv4-mapped addresses and
    // reports them as such; compare in canonical form.
    let Some(mut udp) = socket
        .try_clone()
        .ok()
        .filter(|c| c.set_nonblocking(true).is_ok())
        .and_then(|c| tokio::net::UdpSocket::from_std(c).ok())
    else {
        return Vec::new();
    };
    discover_rounds(&mut udp, pending, ipv6).await
}

/// Abstract UDP transport for STUN discovery so `discover_rounds` and
/// `collect_stun_replies` stay `Send` inside `tokio::spawn` without
/// higher-ranked closure lifetimes (#428).
trait StunSocket: Send {
    fn send_stun(
        &mut self,
        req: [u8; 20],
        target: SocketAddr,
    ) -> impl std::future::Future<Output = std::io::Result<()>> + Send;

    fn recv_stun(
        &mut self,
    ) -> impl std::future::Future<Output = std::io::Result<([u8; 512], usize, SocketAddr)>> + Send;
}

impl StunSocket for tokio::net::UdpSocket {
    async fn send_stun(&mut self, req: [u8; 20], target: SocketAddr) -> std::io::Result<()> {
        tokio::net::UdpSocket::send_to(self, &req, target)
            .await
            .map(|_| ())
    }

    async fn recv_stun(&mut self) -> std::io::Result<([u8; 512], usize, SocketAddr)> {
        let mut buf = [0u8; 512];
        let (n, from) = tokio::net::UdpSocket::recv_from(self, &mut buf).await?;
        Ok((buf, n, from))
    }
}

/// How one STUN probe round ended (#428).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StunRound {
    /// Every asked server answered, or the round's deadline elapsed.
    Completed,
    /// `recv_from` failed [`MAX_RECV_ERRORS`] times in a row, so the socket is
    /// unusable and another round must not be started.
    SocketBroken,
}

/// Run up to two STUN probe rounds over `pending`, stopping once a server
/// answers, none remain reachable, or [`StunRound::SocketBroken`] reports a
/// persistently failing socket (#428).
async fn discover_rounds<S: StunSocket>(
    udp: &mut S,
    mut pending: Vec<SocketAddr>,
    ipv6: bool,
) -> Vec<SocketAddr> {
    let mut seen = Vec::new();
    for _ in 0..2 {
        let mut asked: Vec<(SocketAddr, [u8; 12])> = Vec::new();
        for server in &pending {
            let mut id = [0u8; 12];
            if getrandom::fill(&mut id).is_err() {
                return seen;
            }
            // A family without a route fails here at once and is dropped.
            if udp
                .send_stun(
                    wire::stun_request(&id),
                    crate::path::in_family(*server, ipv6),
                )
                .await
                .is_ok()
            {
                asked.push((*server, id));
            }
        }
        pending.retain(|s| asked.iter().any(|(a, _)| a == s));
        let Some(deadline) = tokio::time::Instant::now().checked_add(PROBE_WAIT) else {
            return seen;
        };
        let outcome = collect_stun_replies(udp, asked, &mut pending, &mut seen, deadline).await;
        if outcome == StunRound::SocketBroken || pending.is_empty() || !seen.is_empty() {
            break;
        }
    }
    seen
}

/// Read STUN answers for `asked` until all have answered, `deadline` expires,
/// or [`MAX_RECV_ERRORS`] `recv_from` errors happen in a row (#428).
async fn collect_stun_replies<S: StunSocket>(
    udp: &mut S,
    mut asked: Vec<(SocketAddr, [u8; 12])>,
    pending: &mut Vec<SocketAddr>,
    seen: &mut Vec<SocketAddr>,
    mut deadline: tokio::time::Instant,
) -> StunRound {
    let mut errors = 0usize;
    while !asked.is_empty() {
        // `timeout_at` polls the socket before checking the clock, so a stream
        // of unmatched datagrams that keeps `recv` ready must not run past
        // `deadline` (#428).
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        let (buf, n, from) = match tokio::time::timeout_at(deadline, udp.recv_stun()).await {
            Ok(Ok(packet)) => {
                errors = 0;
                packet
            }
            Ok(Err(_)) => {
                errors = errors.saturating_add(1);
                if errors >= MAX_RECV_ERRORS {
                    return StunRound::SocketBroken;
                }
                continue;
            }
            Err(_) => break,
        };
        let from = crate::path::canonical(from);
        let answer = asked.iter().enumerate().find_map(|(i, (server, id))| {
            (*server == from)
                .then(|| buf.get(..n).and_then(|m| wire::parse_stun_response(m, id)))
                .flatten()
                .map(|addr| (i, addr))
        });
        if let Some((i, addr)) = answer {
            let (server, _) = asked.swap_remove(i);
            seen.push(crate::path::canonical(addr));
            pending.retain(|s| *s != server);
            // One answer is enough to go on with; the other family
            // gets only a short while more.
            if let Some(soon) = tokio::time::Instant::now().checked_add(AFTER_ANSWER) {
                deadline = deadline.min(soon);
            }
        }
    }
    StunRound::Completed
}

/// Holds a relay link back until a connection attempt needs the relay, so
/// that a transfer a direct path carries never contacts the relay at all.
#[derive(Debug, Clone, Default)]
pub struct Gate(Arc<GateInner>);

#[derive(Debug, Default)]
struct GateInner {
    notify: tokio::sync::Notify,
    opened: std::sync::atomic::AtomicBool,
}

impl Gate {
    /// Let the link connect. Calling it again does nothing.
    pub fn open(&self) {
        if !self
            .0
            .opened
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            // Stores a permit when the link is not waiting yet.
            self.0.notify.notify_one();
        }
    }

    /// Whether [`Gate::open`] was called.
    pub fn is_open(&self) -> bool {
        self.0.opened.load(std::sync::atomic::Ordering::SeqCst)
    }

    async fn opened(&self) {
        if !self.is_open() {
            self.0.notify.notified().await;
        }
    }
}

/// How long a parked link keeps a connection that carries nothing,
/// because its connection moved back to the direct path: then it closes
/// it, and connects again only if the connection moves once more.
const PARKED_IDLE: Duration = Duration::from_secs(30);

/// How often a parked link checks for [`PARKED_IDLE`].
const IDLE_CHECK: Duration = Duration::from_secs(1);

/// A relay link. It connects only once its [`Gate`] opens, and stops when
/// dropped.
#[derive(Debug)]
pub struct Link {
    task: tokio::task::JoinHandle<()>,
    park: Arc<Park>,
}

/// What [`Link::park`] and [`Link::reconnect_on`] tell the link's task.
#[derive(Debug, Default)]
struct Park {
    fallback: std::sync::OnceLock<Fallback>,
    network_change: std::sync::Mutex<Option<tokio::sync::watch::Receiver<u64>>>,
    notify: tokio::sync::Notify,
}

impl Park {
    /// Whether the link may carry datagrams now: always, unless it was
    /// parked for a direct connection that is on its direct path.
    fn carries(&self) -> bool {
        self.fallback.get().is_none_or(Fallback::moved)
    }

    /// Whether a queued outgoing datagram belongs to the current relay
    /// generation (not queued before leaving the relay path, #32).
    fn is_fresh(&self, datagram_gen: Option<u64>) -> bool {
        let Some(current) = self.fallback.get() else {
            return true;
        };
        datagram_gen.is_none_or(|g| g >= current.relay_gen())
    }

    fn take_network_change(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.network_change.lock().ok().and_then(|mut g| g.take())
    }
}

/// Rebuild a relay batch keeping only datagrams whose generation is still
/// fresh under `park` (#32).
fn rebuild_fresh_batch(
    peer: &[u8; 32],
    kept: Vec<(Vec<u8>, Option<u64>)>,
    carry: Option<(Vec<u8>, Option<u64>)>,
    park: &Park,
) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut batch = wire::Batch::new(peer);
    let mut fresh_carry = None;
    for (pkt, pkt_gen) in kept.into_iter().chain(carry) {
        if !park.is_fresh(pkt_gen) {
            continue;
        }
        if !batch.push(&pkt) {
            fresh_carry = Some(pkt);
            break;
        }
    }
    (batch.finish(), fresh_carry)
}

/// Handle that parks an already-running [`Link`] once its connection moves
/// onto a direct path (#32), without owning the link's lifetime.
#[derive(Debug, Clone)]
pub(crate) struct Parker(Arc<Park>);

impl Parker {
    /// Park the link for `fallback`. Call after the direct-path transition
    /// (for example, [`Fallback::finish_direct_upgrade`]) so `fallback.moved()`
    /// is already `false`; calling again once `!carries()` still wakes the
    /// link task immediately instead of waiting for `PARKED_IDLE`.
    pub(crate) fn park(&self, fallback: &Fallback) {
        if self.0.fallback.set(fallback.clone()).is_ok() || !self.0.carries() {
            self.0.notify.notify_one();
        }
    }
}

impl Link {
    /// Keep the link for `fallback`'s direct connection (#185): close any
    /// connection to the relay now, and from then on connect only while
    /// that connection has moved onto the relay. Datagrams queued
    /// meanwhile (such as the closing of a connection that lost the race)
    /// are dropped. Calling it again does nothing.
    pub fn park(&self, fallback: &Fallback) {
        self.parker().park(fallback);
    }

    /// Return a handle that can park this link later (#32).
    pub(crate) fn parker(&self) -> Parker {
        Parker(self.park.clone())
    }

    /// Reconnect to the relay at once when `change` signals that the
    /// system's active network changed (#32, decision 0018): a WebSocket
    /// bound to the old route stalls silently until [`SILENCE`], whereas a
    /// fresh sign-in with the same key replaces it immediately (#190).
    pub fn reconnect_on(&self, change: &crate::path::NetworkChange) {
        let rx = change.subscribe();
        if let Ok(mut slot) = self.park.network_change.lock()
            && slot.is_none()
        {
            *slot = Some(rx);
            drop(slot);
            self.park.notify.notify_one();
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Connect to the relay at `url` as `own`, and carry datagrams between the
/// pipes and the device with endpoint key `peer` until the link is dropped.
/// A lost or refused connection to the relay is tried again, with a growing
/// pause (#185): both relays end the other side's connection when one
/// side's closes, and QUIC rides out a short gap. The relay lets a new
/// sign-in with the same key replace a socket that died unnoticed (#190).
/// After [`Limits::refused`] tries in a row that carried nothing from the
/// peer, the link gives up. Failures are otherwise silent: the relay is only
/// one of the paths. A connection that dies without either end noticing
/// is given up once datagrams go out and nothing comes back for 10 seconds
/// ([`SILENCE`]).
pub fn spawn(
    url: String,
    own: Arc<EndpointKey>,
    peer: [u8; 32],
    pipes: RelayPipes,
    gate: Gate,
) -> Link {
    let limits = limits_for_url(&url);
    spawn_with(url, own, peer, pipes, gate, limits)
}

async fn network_changed(rx: &mut Option<tokio::sync::watch::Receiver<u64>>) {
    if let Some(r) = rx.as_mut()
        && r.changed().await.is_ok()
    {
        return;
    }
    *rx = None;
    std::future::pending().await
}

fn spawn_with(
    url: String,
    own: Arc<EndpointKey>,
    peer: [u8; 32],
    mut pipes: RelayPipes,
    gate: Gate,
    limits: Limits,
) -> Link {
    pipes.enable_gen_tracking();
    let park = Arc::new(Park::default());
    let parked = park.clone();
    let task = tokio::spawn(async move {
        let park = parked;
        gate.opened().await;
        let mut changes = park.take_network_change();
        if park.fallback.get().is_some() {
            // The gate opened because a parked link's connection moved:
            // what waited behind it belongs to the race that connection
            // won (such as the closing of the attempt that lost), not to
            // the connection, so it must not reach the other device under
            // the connection's address. A datagram the connection queued
            // in the meantime may go too; QUIC sends it again.
            pipes.drain_outgoing();
            // If `Fallback` opened the gate on a network change, consume
            // that signal so the first connection on the new route is not
            // dropped for it.
            if let Some(rx) = changes.as_mut() {
                rx.mark_unchanged();
            }
        }
        if check_url(&url).is_err() {
            return;
        }
        let Some(end) = tokio::time::Instant::now().checked_add(limits.time) else {
            return;
        };
        let mut sent = 0u64;
        let mut refused = 0u32;
        let mut resets = 0u32;
        let mut pause = limits.retry_first;
        loop {
            let started = tokio::time::Instant::now();
            if started >= end || sent >= limits.bytes || refused >= limits.refused {
                return;
            }
            if changes.is_none() {
                changes = park.take_network_change();
            }
            // A parked link waits for a datagram that has to go through the
            // relay before it connects.
            let first = if park.fallback.get().is_some() {
                let wanted = tokio::time::timeout_at(end, async {
                    while let Some((d, generation)) = pipes.recv_outgoing().await {
                        if park.carries() && park.is_fresh(generation) {
                            return Some((d, generation));
                        }
                    }
                    None
                })
                .await;
                match wanted {
                    Ok(Some(d)) => {
                        if changes.is_none() {
                            changes = park.take_network_change();
                        }
                        if let Some(rx) = changes.as_mut() {
                            rx.mark_unchanged();
                        }
                        Some(d)
                    }
                    _ => return,
                }
            } else {
                None
            };
            let mut carried = false;
            let ended = tokio::time::timeout_at(
                end,
                run(
                    &url,
                    &own,
                    peer,
                    Conn {
                        pipes: &mut pipes,
                        sent: &mut sent,
                        carried: &mut carried,
                        silence: limits.silence,
                        keepalive: limits.keepalive,
                        first,
                        park: &park,
                        changes: &mut changes,
                    },
                ),
            )
            .await;
            let mut reset_exhausted = false;
            let parked = match ended {
                // The endpoint is gone, or the time is up.
                Ok(Ok(Ended::Outgoing)) | Err(_) => return,
                Ok(Ok(Ended::Parked)) => true,
                Ok(Ok(Ended::NetworkChanged)) => {
                    // Count every network-change reconnect — signed in or
                    // dialing — against `resets` so a flapping network cannot
                    // sign in without bound (protocol note 22: at most
                    // `limits.refused` = 10 times per transfer).
                    if resets < limits.refused {
                        resets = resets.saturating_add(1);
                        refused = 0;
                        pause = limits.retry_first;
                        continue;
                    }
                    reset_exhausted = true;
                    false
                }
                Ok(Ok(Ended::Relay) | Err(_)) => false,
            };
            if carried && !reset_exhausted {
                refused = 0;
                if started.elapsed() >= RETRY_RESET {
                    pause = limits.retry_first;
                }
            } else if !parked {
                refused = refused.saturating_add(1);
            }
            if !parked {
                if changes.is_none() {
                    changes = park.take_network_change();
                }
                tokio::select! {
                    () = tokio::time::sleep(pause) => {
                        pause = pause.saturating_mul(2).min(limits.retry_max);
                    }
                    () = network_changed(&mut changes), if resets < limits.refused => {
                        resets = resets.saturating_add(1);
                        refused = 0;
                        pause = limits.retry_first;
                    }
                }
            }
        }
    });
    Link { task, park }
}

/// Why a connection to the relay ended without an error.
enum Ended {
    /// This side has nothing more to send: the endpoint was dropped.
    Outgoing,
    /// This side closed the connection because the link is parked on the
    /// direct path.
    Parked,
    /// The relay closed the connection, or stopped answering.
    Relay,
    /// The system's active network changed; reconnect over the new route.
    NetworkChanged,
}

/// The state one connection to the relay works with.
struct Conn<'a> {
    pipes: &'a mut RelayPipes,
    /// Bytes sent over all connections.
    sent: &'a mut u64,
    /// Set once a datagram from the other device came through.
    carried: &'a mut bool,
    silence: Duration,
    keepalive: Duration,
    /// A datagram (and its relay generation) to send as soon as the connection is up.
    first: Option<(Vec<u8>, Option<u64>)>,
    park: &'a Park,
    changes: &'a mut Option<tokio::sync::watch::Receiver<u64>>,
}

/// Close `ws`, waiting at most `wait`: a relay that stopped reading never
/// takes the close, and the link must not wait on it (#424). Whether the
/// close got through does not matter; the relay ends the connection when
/// the socket goes.
async fn close(ws: &mut crate::rendezvous::Ws, wait: Duration) {
    let _ = tokio::time::timeout(wait, ws.close(None)).await;
}

/// Ping the relay, waiting at most `wait`; `false` when the write did not
/// get through in time (#424).
async fn ping_within(ws: &mut crate::rendezvous::Ws, wait: Duration) -> Result<bool> {
    match tokio::time::timeout(wait, ws.send(Message::Ping(Vec::new().into()))).await {
        Ok(written) => written
            .map(|()| true)
            .map_err(|e| Error::Connect(format!("relay: {e}"))),
        Err(_) => Ok(false),
    }
}

fn optional_auth_header(
    own: &EndpointKey,
    pair: &str,
    now: std::time::SystemTime,
) -> Result<Option<String>> {
    let Ok(elapsed) = now.duration_since(std::time::UNIX_EPOCH) else {
        return Ok(None);
    };
    let now_secs = elapsed.as_secs();
    let connect_sig = own.sign(&wire::connect_signed_bytes(pair, now_secs))?;
    Ok(Some(wire::format_auth_header(
        &own.public(),
        now_secs,
        &connect_sig,
    )))
}

/// One connection to the relay. It ends when datagrams went out and
/// nothing came back for `silence`, and, once parked, when its connection
/// is on its direct path again: at once when parked, and after
/// [`PARKED_IDLE`] without sending later.
async fn run(url: &str, own: &EndpointKey, peer: [u8; 32], c: Conn<'_>) -> Result<Ended> {
    let Conn {
        pipes,
        sent,
        carried,
        silence,
        keepalive,
        first,
        park,
        changes,
    } = c;
    if !park.carries() {
        return Ok(Ended::Parked);
    }
    // Both sides meet under the name of their two keys.
    let pair = wire::pair_name(&own.public(), &peer);
    let url = format!("{}/{pair}", url.trim_end_matches('/'));
    let auth_header = optional_auth_header(own, &pair, std::time::SystemTime::now())?;
    let dial = tokio::time::timeout(CONNECT_WAIT, async {
        let mut ws = match auth_header.as_deref() {
            Some(header) => match crate::rendezvous::open_ws_with_headers_status(
                &url,
                wire::MAX_MESSAGE,
                &[(wire::AUTH_HEADER, header)],
            )
            .await
            {
                Ok(ws) => ws,
                Err((Some(403), _)) => {
                    // If the device clock is >60 s off, the relay rejects the signed
                    // Upgrade header with 403. Retry once without the header; TDR0
                    // still authenticates the socket (#78).
                    crate::rendezvous::open_ws_with_headers(&url, wire::MAX_MESSAGE, &[]).await?
                }
                Err((_, err)) => return Err(err),
            },
            None => {
                // Skip X-TotalDrop-Auth when the system clock is before the Unix
                // epoch; TDR0 still authenticates the socket (#78).
                crate::rendezvous::open_ws_with_headers(&url, wire::MAX_MESSAGE, &[]).await?
            }
        };
        let challenge = match ws.next().await {
            Some(Ok(Message::Binary(b))) => wire::parse_challenge(&b),
            _ => None,
        }
        .ok_or(Error::Connect("relay: no challenge".into()))?;
        let signature = own.sign(&wire::signed_bytes(&challenge))?;
        ws.send(Message::Binary(
            wire::hello(&own.public(), &signature).into(),
        ))
        .await
        .map_err(|e| Error::Connect(format!("relay: {e}")))?;
        match ws.next().await {
            Some(Ok(Message::Binary(b))) if wire::is_ok(&b) => Ok(ws),
            _ => Err(Error::Connect("relay refused the endpoint key".into())),
        }
    });
    let mut ws = tokio::select! {
        res = dial => res.map_err(|_| Error::Connect("relay: timed out".into()))??,
        () = network_changed(changes) => return Ok(Ended::NetworkChanged),
    };
    if !park.carries() {
        close(&mut ws, silence).await;
        return Ok(Ended::Parked);
    }
    // Since when datagrams went out with nothing coming back. A dead TCP
    // connection is not reported for minutes; this notices it in time.
    let mut unanswered: Option<tokio::time::Instant> = None;
    if let Some((d, first_gen)) = first
        && park.is_fresh(first_gen)
    {
        let message = wire::frame(&peer, &d);
        *sent = sent.saturating_add(u64::try_from(message.len()).unwrap_or(u64::MAX));
        unanswered = Some(tokio::time::Instant::now());
        match tokio::time::timeout(silence, ws.send(Message::Binary(message.into()))).await {
            Ok(written) => written.map_err(|e| Error::Connect(format!("relay: {e}")))?,
            Err(_) => return Ok(Ended::Relay),
        }
    }
    let mut last_out = tokio::time::Instant::now();

    let mut ping = tokio::time::interval(keepalive);
    ping.tick().await;
    let mut idle = tokio::time::interval(IDLE_CHECK);
    idle.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    idle.tick().await;
    let mut liveness = tokio::time::interval(LIVENESS);
    liveness.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    liveness.tick().await;
    let far = tokio::time::Instant::now()
        .checked_add(CUSTOM_LIMITS.time)
        .ok_or(Error::Connect("relay: time".into()))?;
    loop {
        let dead = unanswered
            .and_then(|t| t.checked_add(silence))
            .unwrap_or(far);
        tokio::select! {
            () = tokio::time::sleep_until(dead) => return Ok(Ended::Relay),
            out = pipes.recv_outgoing() => {
                let Some((first, first_gen)) = out else {
                    close(&mut ws, silence).await;
                    return Ok(Ended::Outgoing);
                };
                if !park.carries() || !park.is_fresh(first_gen) {
                    // Already on a direct path or queued before leaving the
                    // relay (even if a rapid fallback resumed carrying, #32).
                    continue;
                }
                // Send whatever else is already queued in the same message.
                let mut oldest_gen = first_gen;
                let mut batch = wire::Batch::new(&peer);
                batch.push(&first);
                let mut kept = vec![(first, first_gen)];
                let mut carry: Option<(Vec<u8>, Option<u64>)> = None;
                while let Ok((next, next_gen)) = pipes.try_recv_outgoing() {
                    if !park.carries() || !park.is_fresh(next_gen) {
                        continue;
                    }
                    if !batch.push(&next) {
                        carry = Some((next, next_gen));
                        break;
                    }
                    oldest_gen = match (oldest_gen, next_gen) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (Some(a), None) | (None, Some(a)) => Some(a),
                        (None, None) => None,
                    };
                    kept.push((next, next_gen));
                }
                if !park.carries() {
                    close(&mut ws, silence).await;
                    return Ok(Ended::Parked);
                }
                // Recheck generation right before the write so a `return_direct`
                // plus rapid fallback during batching drops stale packets (#32).
                let carry_stale = carry
                    .as_ref()
                    .is_some_and(|(_, pkt_gen)| !park.is_fresh(*pkt_gen));
                let (finished, fresh_carry) = if !park.is_fresh(oldest_gen) || carry_stale {
                    rebuild_fresh_batch(&peer, kept, carry, park)
                } else {
                    (batch.finish(), carry.map(|(d, _)| d))
                };
                if finished.len() <= 32 && fresh_carry.is_none() {
                    continue;
                }
                unanswered.get_or_insert_with(tokio::time::Instant::now);
                last_out = tokio::time::Instant::now();
                // A dead socket whose send buffer is full blocks the write.
                let write = async {
                    for message in [Some(finished), fresh_carry.map(|d| wire::frame(&peer, &d))]
                        .into_iter()
                        .flatten()
                    {
                        if message.len() > 32 {
                            *sent = sent.saturating_add(u64::try_from(message.len()).unwrap_or(u64::MAX));
                            ws.feed(Message::Binary(message.into()))
                                .await
                                .map_err(|e| Error::Connect(format!("relay: {e}")))?;
                        }
                    }
                    ws.flush()
                        .await
                        .map_err(|e| Error::Connect(format!("relay: {e}")))
                };
                match tokio::time::timeout(silence, write).await {
                    Ok(written) => written?,
                    Err(_) => return Ok(Ended::Relay),
                }
            }
            msg = ws.next() => match msg {
                // The relay reads the answer to learn how much it still
                // holds for this device (#190); it goes back at once.
                Some(Ok(Message::Binary(b))) if wire::is_probe(&b) => {
                    unanswered = None;
                    match tokio::time::timeout(silence, ws.send(Message::Binary(b))).await {
                        Ok(written) => written.map_err(|e| Error::Connect(format!("relay: {e}")))?,
                        Err(_) => return Ok(Ended::Relay),
                    }
                }
                Some(Ok(Message::Binary(b))) => {
                    if let Some((from, datagrams)) = wire::parse_frame(&b)
                        && from == peer
                    {
                        unanswered = None;
                        *carried = true;
                        for d in datagrams {
                            let _ = pipes.incoming.try_send(d.to_vec());
                        }
                    }
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => unanswered = None,
                _ => return Ok(Ended::Relay),
            },
            _ = liveness.tick(), if unanswered.is_some() => {
                if !ping_within(&mut ws, silence).await? {
                    return Ok(Ended::Relay);
                }
            }
            () = park.notify.notified() => {
                if !park.carries() {
                    close(&mut ws, silence).await;
                    return Ok(Ended::Parked);
                }
                if changes.is_none() {
                    *changes = park.take_network_change();
                }
            }
            () = network_changed(changes) => {
                // Drop the socket on the old route without waiting for a
                // close handshake that cannot cross a dead interface (#32).
                return Ok(Ended::NetworkChanged);
            }
            _ = idle.tick(), if park.fallback.get().is_some() => {
                if !park.carries() && last_out.elapsed() >= PARKED_IDLE {
                    close(&mut ws, silence).await;
                    return Ok(Ended::Parked);
                }
            }
            _ = ping.tick() => {
                // Like every other write here: a relay that stopped
                // reading must not hold the loop past `silence` (#424).
                if !ping_within(&mut ws, silence).await? {
                    return Ok(Ended::Relay);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// A STUN server on IPv4 loopback that first sends a stray answer with
    /// a wrong transaction id, then the real one, as `seen` (#403).
    async fn stun_server(seen: SocketAddr) -> SocketAddr {
        let server = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 512];
            while let Ok((n, from)) = server.recv_from(&mut buf).await {
                if let Some(id) = buf.get(..n).and_then(wire::parse_stun_request) {
                    let stray = wire::stun_response(&[0xee; 12], "198.51.100.9:9".parse().unwrap());
                    let _ = server.send_to(&stray, from).await;
                    let _ = server.send_to(&wire::stun_response(&id, seen), from).await;
                }
            }
        });
        addr
    }

    /// #403: the answer over IPv4 is found on the socket QUIC uses, also
    /// when it is dual-stack (it sends to a mapped address and hears back
    /// from one), and an answer to another request is not taken for it.
    #[tokio::test]
    async fn stun_finds_the_public_address_on_either_socket() {
        let seen: SocketAddr = "203.0.113.5:40000".parse().unwrap();
        let server = stun_server(seen).await;
        let plain = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        assert_eq!(discover(&plain, &server.to_string()).await, vec![seen]);
        let ours = crate::transport::bind_socket().unwrap();
        assert_eq!(discover(&ours, &server.to_string()).await, vec![seen]);
    }

    /// #403: nothing answering gives no address, within the two rounds.
    #[tokio::test]
    async fn stun_without_an_answer_gives_nothing() {
        let quiet = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let server = quiet.local_addr().unwrap().to_string();
        let ours = crate::transport::bind_socket().unwrap();
        let start = tokio::time::Instant::now();
        assert!(discover(&ours, &server).await.is_empty());
        assert!(start.elapsed() < PROBE_WAIT * 3);
    }

    /// #403: STUN over IPv6 goes out only where a dial would, so a
    /// hardware (EUI-64) source address never reaches the STUN server.
    #[test]
    fn stun_asks_only_where_a_dial_would() {
        let v4: SocketAddr = "192.0.2.1:3478".parse().unwrap();
        let link_local: SocketAddr = "[fe80::1]:3478".parse().unwrap();
        assert_eq!(stun_targets(&[v4, link_local], true), vec![v4]);
        let loopback: SocketAddr = "[::1]:3478".parse().unwrap();
        assert_eq!(stun_targets(&[v4, loopback], true), vec![v4, loopback]);
        assert_eq!(stun_targets(&[v4, loopback], false), vec![v4]);
    }

    /// #403: once one server has answered (IPv4, say), a silent one (an
    /// IPv6 server behind a dead route) holds `HINTS` back only briefly,
    /// not for two whole rounds.
    #[tokio::test]
    async fn a_silent_server_barely_delays_the_answer() {
        let seen: SocketAddr = "203.0.113.5:40000".parse().unwrap();
        let answers = stun_server(seen).await;
        let quiet = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let silent = quiet.local_addr().unwrap();
        let ours = crate::transport::bind_socket().unwrap();
        let start = tokio::time::Instant::now();
        assert_eq!(discover_at(&ours, vec![answers, silent]).await, vec![seen]);
        assert!(start.elapsed() < PROBE_WAIT / 2, "{:?}", start.elapsed());
    }

    enum FakeRecv {
        Reset,
        Packet(Vec<u8>, SocketAddr),
        ReplyToLast(SocketAddr, SocketAddr),
        SleepThenPacket(Duration, Vec<u8>, SocketAddr),
        Pending,
    }

    struct FakeStun {
        sends: usize,
        recvs: usize,
        last_id: [u8; 12],
        script: std::collections::VecDeque<FakeRecv>,
        tail: FakeRecv,
    }

    impl FakeStun {
        fn new(script: impl IntoIterator<Item = FakeRecv>, tail: FakeRecv) -> Self {
            Self {
                sends: 0,
                recvs: 0,
                last_id: [0u8; 12],
                script: script.into_iter().collect(),
                tail,
            }
        }
    }

    fn pack_datagram(bytes: &[u8], from: SocketAddr) -> ([u8; 512], usize, SocketAddr) {
        let mut buf = [0u8; 512];
        buf.get_mut(..bytes.len()).unwrap().copy_from_slice(bytes);
        (buf, bytes.len(), from)
    }

    impl StunSocket for FakeStun {
        async fn send_stun(&mut self, req: [u8; 20], _target: SocketAddr) -> std::io::Result<()> {
            self.sends = self.sends.saturating_add(1);
            self.last_id = wire::parse_stun_request(&req).unwrap();
            Ok(())
        }

        async fn recv_stun(&mut self) -> std::io::Result<([u8; 512], usize, SocketAddr)> {
            self.recvs = self.recvs.saturating_add(1);
            let action = self.script.pop_front().unwrap_or_else(|| match &self.tail {
                FakeRecv::Reset => FakeRecv::Reset,
                FakeRecv::Packet(p, from) => FakeRecv::Packet(p.clone(), *from),
                FakeRecv::ReplyToLast(seen, from) => FakeRecv::ReplyToLast(*seen, *from),
                FakeRecv::SleepThenPacket(d, p, from) => {
                    FakeRecv::SleepThenPacket(*d, p.clone(), *from)
                }
                FakeRecv::Pending => FakeRecv::Pending,
            });
            match action {
                FakeRecv::Reset => Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset)),
                FakeRecv::Packet(bytes, from) => Ok(pack_datagram(&bytes, from)),
                FakeRecv::ReplyToLast(seen, from) => {
                    let reply = wire::stun_response(&self.last_id, seen);
                    Ok(pack_datagram(&reply, from))
                }
                FakeRecv::SleepThenPacket(delay, bytes, from) => {
                    tokio::time::sleep(delay).await;
                    Ok(pack_datagram(&bytes, from))
                }
                FakeRecv::Pending => std::future::pending().await,
            }
        }
    }

    /// #428: on Windows, an unreachable STUN server makes the shared UDP
    /// socket report ICMP "port unreachable" as `ConnectionReset`
    /// (`WSAECONNRESET`); the receive loop keeps waiting so another server's
    /// answer is not lost.
    #[tokio::test(start_paused = true)]
    async fn stun_keeps_waiting_after_a_recv_error() {
        let dead: SocketAddr = "192.0.2.1:3478".parse().unwrap();
        let live: SocketAddr = "[2001:db8::2]:3478".parse().unwrap();
        let id_dead = [0x11; 12];
        let id_live = [0x22; 12];
        let seen_addr: SocketAddr = "[2001:db8::99]:40000".parse().unwrap();
        let stray = wire::stun_response(&[0xee; 12], "198.51.100.9:9".parse().unwrap());
        let reply = wire::stun_response(&id_live, seen_addr);

        let mut script = Vec::new();
        // MAX_RECV_ERRORS - 1 consecutive resets, then a stray datagram
        // (resets the consecutive counter), then one more reset before the
        // real STUN reply arrives.
        for _ in 1..MAX_RECV_ERRORS {
            script.push(FakeRecv::Reset);
        }
        script.push(FakeRecv::Packet(stray.to_vec(), live));
        script.push(FakeRecv::Reset);
        script.push(FakeRecv::Packet(reply.to_vec(), live));
        let mut fake = FakeStun::new(script, FakeRecv::Pending);

        let mut pending = vec![dead, live];
        let mut seen = Vec::new();
        let start = tokio::time::Instant::now();
        let deadline = start.checked_add(PROBE_WAIT).unwrap();

        let outcome = collect_stun_replies(
            &mut fake,
            vec![(dead, id_dead), (live, id_live)],
            &mut pending,
            &mut seen,
            deadline,
        )
        .await;

        assert_eq!(outcome, StunRound::Completed);
        assert_eq!(seen, vec![seen_addr]);
        assert_eq!(pending, vec![dead]);
        assert_eq!(fake.recvs, MAX_RECV_ERRORS.saturating_add(3));
        assert_eq!(start.elapsed(), AFTER_ANSWER);
    }

    /// #428: when a transient `recv_from` error and silence empty the first
    /// round, the second round still asks again and records the answer.
    #[tokio::test(start_paused = true)]
    async fn stun_recovers_in_second_round_after_recv_error_and_timeout() {
        let target: SocketAddr = "192.0.2.1:3478".parse().unwrap();
        let seen_addr: SocketAddr = "203.0.113.5:40000".parse().unwrap();
        let start = tokio::time::Instant::now();
        let mut fake = FakeStun::new(
            [
                FakeRecv::Reset,
                FakeRecv::Pending,
                FakeRecv::ReplyToLast(seen_addr, target),
            ],
            FakeRecv::Pending,
        );

        let got = discover_rounds(&mut fake, vec![target], false).await;

        assert_eq!(got, vec![seen_addr]);
        assert_eq!(fake.sends, 2);
        assert_eq!(fake.recvs, 3);
        assert_eq!(start.elapsed(), PROBE_WAIT);
    }

    /// #428: a broken socket that fails every `recv_from` returns
    /// `StunRound::SocketBroken` after `MAX_RECV_ERRORS` and aborts discovery
    /// without starting a second round.
    #[tokio::test(start_paused = true)]
    async fn stun_stops_after_repeated_recv_errors() {
        let target: SocketAddr = "192.0.2.1:3478".parse().unwrap();
        let start = tokio::time::Instant::now();
        let mut fake = FakeStun::new([], FakeRecv::Reset);

        let got = discover_rounds(&mut fake, vec![target], false).await;

        assert!(got.is_empty());
        assert_eq!(fake.sends, 1);
        assert_eq!(fake.recvs, MAX_RECV_ERRORS);
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    /// #428: because `timeout_at` polls the socket before checking the clock,
    /// a flood of unmatched UDP datagrams that stays continuously ready must
    /// still stop as soon as `deadline` is reached.
    #[tokio::test(start_paused = true)]
    async fn stun_stops_at_deadline_despite_unmatched_flood() {
        let target: SocketAddr = "192.0.2.1:3478".parse().unwrap();
        let stray = wire::stun_response(&[0xee; 12], "198.51.100.9:9".parse().unwrap());
        let mut pending = vec![target];
        let mut seen = Vec::new();
        let start = tokio::time::Instant::now();
        let deadline = start.checked_add(PROBE_WAIT).unwrap();
        let mut fake = FakeStun::new(
            [
                FakeRecv::SleepThenPacket(PROBE_WAIT / 2, stray.to_vec(), target),
                FakeRecv::SleepThenPacket(PROBE_WAIT / 2, stray.to_vec(), target),
            ],
            FakeRecv::Packet(stray.to_vec(), target),
        );

        let outcome = collect_stun_replies(
            &mut fake,
            vec![(target, [0x44; 12])],
            &mut pending,
            &mut seen,
            deadline,
        )
        .await;

        assert_eq!(outcome, StunRound::Completed);
        assert!(seen.is_empty());
        assert_eq!(pending, vec![target]);
        assert_eq!(fake.recvs, 2);
        assert_eq!(start.elapsed(), PROBE_WAIT);
    }

    /// #428: `discover` must remain `Send` across `.await` points so callers
    /// such as `tokio::spawn(PreparedSend::run_with(..))` compile cleanly.
    #[tokio::test]
    async fn stun_discover_future_is_send_in_tokio_spawn() {
        let seen: SocketAddr = "203.0.113.5:40000".parse().unwrap();
        let server = stun_server(seen).await;
        let ours = crate::transport::bind_socket().unwrap();
        let target = server.to_string();
        let got = tokio::spawn(async move { discover(&ours, &target).await })
            .await
            .unwrap();
        assert_eq!(got, vec![seen]);
    }

    /// A link whose gate stays shut never connects to the relay; once the
    /// gate opens, it does (#63).
    #[tokio::test]
    async fn link_connects_only_after_its_gate_opens() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let socket = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let (_endpoint, pipes, _) =
            crate::transport::endpoint(socket, &own, &peer.public()).unwrap();
        let gate = Gate::default();
        let _link = spawn(url, own, peer.public(), pipes, gate.clone());

        let early = tokio::time::timeout(Duration::from_millis(500), relay.accept()).await;
        assert!(
            early.is_err(),
            "the relay was contacted before it was needed"
        );

        gate.open();
        let late = tokio::time::timeout(Duration::from_secs(5), relay.accept()).await;
        assert!(late.is_ok_and(|r| r.is_ok()));
    }

    /// A link that loses its connection to the relay, or does not get one,
    /// connects again (#185): the relay ends the other side's connection
    /// too when one side's drops, so neither side may give up after one.
    #[tokio::test]
    async fn link_connects_again_after_losing_the_relay() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let socket = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let (_endpoint, pipes, _) =
            crate::transport::endpoint(socket, &own, &peer.public()).unwrap();
        let gate = Gate::default();
        gate.open();
        let link = spawn(url, own, peer.public(), pipes, gate);

        for _ in 0..3 {
            let (stream, _) = tokio::time::timeout(Duration::from_secs(5), relay.accept())
                .await
                .expect("the link did not connect again")
                .unwrap();
            drop(stream);
        }

        // Once dropped, the link stays away.
        drop(link);
        let after = tokio::time::timeout(Duration::from_secs(6), relay.accept()).await;
        assert!(after.is_err(), "a dropped link connected again");
    }

    /// A stand-in relay at `listener` that signs in whoever connects,
    /// without checking anything.
    async fn sign_in(listener: &tokio::net::TcpListener) -> crate::rendezvous::Ws {
        let (stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
            .await
            .expect("the link did not connect")
            .unwrap();
        let mut ws =
            tokio_tungstenite::accept_async(tokio_tungstenite::MaybeTlsStream::Plain(stream))
                .await
                .unwrap();
        ws.send(Message::Binary(wire::challenge(&[7; 32]).into()))
            .await
            .unwrap();
        let _hello = ws.next().await.unwrap().unwrap();
        ws.send(Message::Binary(wire::ok().into())).await.unwrap();
        ws
    }

    fn pipes() -> (tokio::sync::mpsc::Sender<Vec<u8>>, RelayPipes) {
        let (out_tx, outgoing) = tokio::sync::mpsc::channel(16);
        let (incoming, _) = tokio::sync::mpsc::channel(16);
        (
            out_tx,
            RelayPipes {
                outgoing,
                incoming,
                outgoing_gens: None,
            },
        )
    }

    /// Connecting again does not get round the relay's time limit: the
    /// link keeps it over all its connections.
    #[tokio::test]
    async fn link_keeps_the_time_limit_over_its_connections() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (_out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            time: Duration::from_millis(1200),
            bytes: u64::MAX,
            refused: u32::MAX,
            ..LIMITS
        };
        let _link = spawn_with(url, own, peer.public(), pipes, gate, limits);
        // Tries at 0 and 0.5 seconds; the next would be at 1.5.
        for _ in 0..2 {
            let (stream, _) = tokio::time::timeout(Duration::from_secs(5), relay.accept())
                .await
                .expect("the link did not connect again")
                .unwrap();
            drop(stream);
        }
        let after = tokio::time::timeout(Duration::from_secs(4), relay.accept()).await;
        assert!(after.is_err(), "the link connected after its time was up");
    }

    /// Connecting again does not get round the relay's byte limit either.
    #[tokio::test]
    async fn link_keeps_the_byte_limit_over_its_connections() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            time: Duration::from_secs(3600),
            bytes: 1000,
            refused: u32::MAX,
            ..LIMITS
        };
        let _link = spawn_with(url, own, peer.public(), pipes, gate, limits);
        let mut ws = sign_in(&relay).await;
        out.send(vec![1; 1200]).await.unwrap();
        let frame = ws.next().await.unwrap().unwrap();
        assert!(frame.len() > 1200);
        drop(ws);
        let after = tokio::time::timeout(Duration::from_secs(3), relay.accept()).await;
        assert!(
            after.is_err(),
            "the link connected after its bytes were spent"
        );
    }

    /// A connection that died without either end noticing (NAT rebinding,
    /// a Wi-Fi switch) is dropped once datagrams go out and nothing at all
    /// comes back for `silence`, and the link connects again; the relay
    /// lets the new sign-in replace the dead socket (#190). Before, the
    /// link kept writing into the dead socket past QUIC's idle timeout.
    #[tokio::test]
    async fn link_connects_again_when_the_relay_goes_silent() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            silence: Duration::from_secs(1),
            ..LIMITS
        };
        let _link = spawn_with(url, own, peer.public(), pipes, gate, limits);
        let mut ws = sign_in(&relay).await;
        // Nothing sent, nothing owed: a quiet link is not dropped.
        let quiet = tokio::time::timeout(Duration::from_secs(2), relay.accept()).await;
        assert!(quiet.is_err(), "an idle link connected again");
        // Datagrams go out; the relay takes them and never answers.
        out.send(vec![1; 100]).await.unwrap();
        let _frame = ws.next().await.unwrap().unwrap();
        let again = tokio::time::timeout(Duration::from_secs(4), relay.accept()).await;
        assert!(
            again.is_ok_and(|r| r.is_ok()),
            "the link stayed on a silent relay"
        );
        drop(ws);
    }

    /// #424: a link whose relay stops reading is given up within
    /// `silence` and connects again, also when the write that finds the
    /// send buffer full is the keepalive ping. The relay here keeps
    /// pinging (so the link counts it as alive and writes nothing else)
    /// but reads nothing, so the link's answers fill its send buffer.
    /// Before, the keepalive ping was written without a time limit and
    /// the connection loop stayed in it until the kernel gave up on the
    /// TCP connection (minutes): the link neither connected again nor
    /// read anything.
    #[tokio::test]
    async fn link_connects_again_when_a_ping_finds_the_relay_stuck() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (_out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            silence: Duration::from_secs(1),
            keepalive: Duration::from_millis(200),
            ..LIMITS
        };
        let _link = spawn_with(url, own, peer.public(), pipes, gate, limits);
        let mut ws = sign_in(&relay).await;
        let pinging = tokio::spawn(async move {
            while ws.send(Message::Ping(vec![0; 125].into())).await.is_ok() {}
        });
        // Within a few `silence`s, not SILENCE (10 s): the ping waits for
        // the link's own limit. `sign_in` gives up after 5 seconds.
        let _again = sign_in(&relay).await;
        pinging.abort();
    }

    /// #424: closing a connection to a relay that stopped reading does
    /// not hold the link either. A parked link closes its connection at
    /// once; when its connection then moves onto the relay, it connects
    /// again. Before, the close waited without a time limit for the full
    /// send buffer to drain, so the link never connected again.
    #[tokio::test]
    async fn a_parked_link_does_not_wait_on_a_stuck_close() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            silence: Duration::from_secs(1),
            ..LIMITS
        };
        let link = spawn_with(url, own, peer.public(), pipes, gate, limits);
        let mut ws = sign_in(&relay).await;
        // As above: the link's answers to these pings fill its send buffer.
        let pinging = tokio::spawn(async move {
            while ws.send(Message::Ping(vec![0; 125].into())).await.is_ok() {}
        });
        // No event says the buffer is full. Too short a wait could only let
        // the test pass without the fix (the close would go through), never
        // fail with it; without the fix it failed every time with this one.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let fallback = Fallback::new(tokio::sync::mpsc::channel(1).0);
        link.park(&fallback);
        // Parked on the direct path, the link closes; then the connection
        // moves onto the relay and keeps sending to it. The pause only makes
        // the link see the park before the move, so that it closes (without
        // the fix it then failed every time); if it sees the move first, it
        // writes a datagram instead, which is bounded too, and the next
        // datagram brings it back all the same.
        tokio::time::sleep(Duration::from_millis(300)).await;
        fallback.set_moved(true);
        let sending = tokio::spawn(async move {
            while out.send(vec![2; 100]).await.is_ok() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        });
        // `sign_in` gives up after 5 seconds.
        let _again = sign_in(&relay).await;
        sending.abort();
        pinging.abort();
    }

    /// A link that waits on the relay for the other device stays: the relay
    /// drops its datagrams while the other device is not there, but answers
    /// its pings (#185 review). Before, the link took the missing answers
    /// for a dead socket and connected again after `silence`, and the
    /// relay then also ended the other device's fresh connection.
    #[tokio::test]
    async fn link_waiting_for_the_other_device_stays() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            silence: Duration::from_secs(3),
            ..LIMITS
        };
        let _link = spawn_with(url, own, peer.public(), pipes, gate, limits);
        let mut ws = sign_in(&relay).await;
        // The relay reads everything, so it answers pings, and forwards
        // nothing.
        let reader = tokio::spawn(async move { while let Some(Ok(_)) = ws.next().await {} });
        let sending = tokio::spawn(async move {
            loop {
                if out.send(vec![1; 100]).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        });
        let again = tokio::time::timeout(Duration::from_secs(8), relay.accept()).await;
        sending.abort();
        reader.abort();
        assert!(
            again.is_err(),
            "a link that the relay answers connected again"
        );
    }

    /// A parked link (#185) closes the connection it has at once, sends
    /// nothing to the relay while its connection is direct, and connects
    /// again, with the waiting datagram, as soon as the connection moves
    /// onto the relay.
    #[tokio::test]
    async fn a_parked_link_connects_only_while_moved() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let link = spawn_with(url, own, peer.public(), pipes, gate, LIMITS);
        let mut ws = sign_in(&relay).await;

        let fallback = Fallback::new(tokio::sync::mpsc::channel(1).0);
        link.park(&fallback);
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "parking left the connection open");

        // On the direct path: what is queued goes nowhere.
        out.send(vec![1; 100]).await.unwrap();
        let early = tokio::time::timeout(Duration::from_secs(3), relay.accept()).await;
        assert!(
            early.is_err(),
            "a parked link connected for a direct connection"
        );

        fallback.set_moved(true);
        out.send(vec![2; 100]).await.unwrap();
        let mut ws = sign_in(&relay).await;
        let frame = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Binary(b))) => break b,
                    Some(Ok(_)) => {}
                    other => panic!("no datagram: {other:?}"),
                }
            }
        })
        .await
        .expect("the waiting datagram was not sent");
        let (to, datagrams) = wire::parse_frame(&frame).unwrap();
        assert_eq!(to, peer.public());
        assert_eq!(datagrams, vec![&[2u8; 100][..]]);

        // Back on the direct path, the idle connection closes after
        // PARKED_IDLE, not a keep-alive later (#185 review).
        fallback.set_moved(false);
        let started = tokio::time::Instant::now();
        let closed = tokio::time::timeout(PARKED_IDLE + Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "an idle parked link stayed connected");
        assert!(started.elapsed() < PARKED_IDLE + IDLE_CHECK + Duration::from_secs(2));
    }

    /// What waited behind a parked link's shut gate belongs to the race
    /// its connection won; when the connection moves, it is dropped, not
    /// sent to the other device under the connection's address (#185
    /// review).
    #[tokio::test]
    async fn a_parked_link_drops_what_waited_behind_its_gate() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        let link = spawn_with(url, own, peer.public(), pipes, gate.clone(), LIMITS);
        let fallback = Fallback::new(tokio::sync::mpsc::channel(1).0);
        link.park(&fallback);
        out.send(vec![1; 100]).await.unwrap();

        fallback.set_moved(true);
        gate.open();
        tokio::time::sleep(Duration::from_millis(200)).await;
        out.send(vec![2; 100]).await.unwrap();
        let mut ws = sign_in(&relay).await;
        let frame = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Binary(b))) => break b,
                    Some(Ok(_)) => {}
                    other => panic!("no datagram: {other:?}"),
                }
            }
        })
        .await
        .expect("the connection's datagram was not sent");
        let (_, datagrams) = wire::parse_frame(&frame).unwrap();
        assert_eq!(datagrams, vec![&[2u8; 100][..]]);
    }

    /// The link sends each relay probe straight back, unchanged and in
    /// order, between datagrams, so the relay knows the device has read
    /// everything before it (#190). A near miss is not a probe: it is
    /// dropped and the link stays.
    #[tokio::test]
    async fn link_sends_probes_back() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (_out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let _link = spawn_with(url, own, peer.public(), pipes, gate, LIMITS);
        let mut ws = sign_in(&relay).await;
        let (first, second) = (wire::probe(&[5; 16]), wire::probe(&[6; 16]));
        let near = [b"TDR0probX".as_slice(), &[5; 16]].concat();
        for m in [
            wire::frame(&peer.public(), &[1; 50]),
            near,
            first.clone(),
            wire::frame(&peer.public(), &[2; 50]),
            second.clone(),
        ] {
            ws.send(Message::Binary(m.into())).await.unwrap();
        }
        for want in [first, second] {
            let back = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    match ws.next().await {
                        Some(Ok(Message::Binary(b))) => break Some(b),
                        Some(Ok(_)) => {}
                        _ => break None,
                    }
                }
            })
            .await
            .expect("the link did not send the probe back")
            .expect("the link went away");
            assert_eq!(back.as_ref(), want.as_slice());
        }
        let again = tokio::time::timeout(Duration::from_secs(1), relay.accept()).await;
        assert!(again.is_err(), "the link connected again");
    }

    /// A relay that keeps refusing the link is not tried for ever: after
    /// `refused` tries in a row without peer data, the link gives up.
    #[tokio::test]
    async fn link_gives_up_on_a_relay_that_keeps_refusing() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (_out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            time: Duration::from_secs(3600),
            bytes: u64::MAX,
            refused: 3,
            ..LIMITS
        };
        let _link = spawn_with(url, own, peer.public(), pipes, gate, limits);
        // Tries at 0, 0.5 and 1.5 seconds; the next would be at 3.5.
        for _ in 0..3 {
            let (stream, _) = tokio::time::timeout(Duration::from_secs(5), relay.accept())
                .await
                .expect("the link did not try again")
                .unwrap();
            drop(stream);
        }
        let after = tokio::time::timeout(Duration::from_secs(4), relay.accept()).await;
        assert!(after.is_err(), "the link kept trying a relay that refuses");
    }

    /// #460: a relay that accepts sign-in and then stops reading without
    /// carrying data is counted against `refused` too, while a session that
    /// carried a peer datagram resets the counter.
    #[tokio::test]
    async fn link_gives_up_on_a_relay_that_stalls_after_signing_in() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out_tx, outgoing) = tokio::sync::mpsc::channel(16);
        let (incoming, mut in_rx) = tokio::sync::mpsc::channel(16);
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            time: Duration::from_secs(3600),
            bytes: u64::MAX,
            refused: 3,
            silence: Duration::from_millis(300),
            keepalive: Duration::from_millis(80),
            retry_first: Duration::from_millis(50),
            retry_max: Duration::from_millis(200),
        };
        let _link = spawn_with(
            url,
            own,
            peer.public(),
            RelayPipes {
                outgoing,
                incoming,
                outgoing_gens: None,
            },
            gate,
            limits,
        );

        // Two failed tries, then a session that carries a peer datagram:
        // `refused` resets to 0, so three more stalled sessions are allowed.
        for _ in 0..2 {
            let (stream, _) = tokio::time::timeout(Duration::from_secs(5), relay.accept())
                .await
                .expect("the link did not try again")
                .unwrap();
            drop(stream);
        }
        let mut healthy = sign_in(&relay).await;
        healthy
            .send(Message::Binary(
                wire::frame(&peer.public(), &[9; 32]).into(),
            ))
            .await
            .unwrap();
        assert_eq!(in_rx.recv().await.as_deref(), Some(&[9u8; 32][..]));
        drop(healthy);

        // Now the relay signs in and stops reading on three sessions in a row.
        let mut tasks = Vec::new();
        for _ in 0..3 {
            let mut ws = sign_in(&relay).await;
            tasks.push(tokio::spawn(async move {
                while ws.send(Message::Ping(vec![0; 125].into())).await.is_ok() {}
            }));
        }
        let gave_up = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                () = out_tx.closed() => true,
                _ = relay.accept() => false,
            }
        })
        .await;
        for t in tasks {
            t.abort();
        }
        assert_eq!(
            gave_up,
            Ok(true),
            "the link did not give up after three stalled sign-ins"
        );
    }

    /// #460: closing a relay session because our own link parked on the
    /// direct path neither spends one of `refused` nor resets a prior fault,
    /// and a parked reconnect whose `first` datagram goes unanswered counts
    /// as dead within `silence`.
    #[tokio::test]
    async fn parking_neither_spends_nor_resets_refused_tries() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            time: Duration::from_secs(3600),
            bytes: u64::MAX,
            refused: 2,
            silence: Duration::from_millis(300),
            keepalive: KEEPALIVE,
            retry_first: Duration::from_millis(50),
            retry_max: Duration::from_millis(200),
        };
        let link = spawn_with(url, own, peer.public(), pipes, gate, limits);

        // First try fails (`refused` = 1 of 2).
        let (stream, _) = tokio::time::timeout(Duration::from_secs(5), relay.accept())
            .await
            .expect("the link did not connect")
            .unwrap();
        drop(stream);

        // Second session signs in and is closed by our own `park()`, with no
        // peer data carried: `refused` stays 1 (neither 2 nor 0).
        let mut ws = sign_in(&relay).await;
        let fallback = Fallback::new(tokio::sync::mpsc::channel(1).0);
        link.park(&fallback);
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => {}
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "parking did not close the connection");

        // Moving onto the relay still connects (`refused` was not spent). On
        // this session the relay signs in, reads `first`, and then stays
        // silent: `first` arms `unanswered`, so the session ends after
        // `silence`, brings `refused` to 2 of 2, and the link gives up
        // (`refused` was not reset by parking either).
        fallback.set_moved(true);
        out.send(vec![1; 64]).await.unwrap();
        let mut stalled = sign_in(&relay).await;
        let _first = tokio::time::timeout(Duration::from_secs(5), stalled.next())
            .await
            .expect("the waiting datagram was not sent")
            .unwrap()
            .unwrap();

        let gave_up = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                () = out.closed() => true,
                _ = relay.accept() => false,
            }
        })
        .await;
        drop(stalled);
        assert_eq!(
            gave_up,
            Ok(true),
            "parking reset or stalled the retry limit"
        );
    }

    /// #32: an open relay link whose underlying network changes drops the
    /// stalled socket and signs in again at once instead of waiting out
    /// `SILENCE`, including when `reconnect_on` was set after the initial
    /// sign-in (as `standby` does when the relay won the path race).
    #[tokio::test]
    async fn link_reconnects_at_once_when_the_network_changes() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (_out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let link = spawn_with(url, own, peer.public(), pipes, gate, LIMITS);
        let _old_ws = sign_in(&relay).await;
        let change = crate::path::NetworkChange::new();
        link.reconnect_on(&change);
        change.notify();
        let _new_ws = tokio::time::timeout(Duration::from_secs(2), sign_in(&relay))
            .await
            .expect("the link did not reconnect at once on network change");
    }

    /// #32 review: when `gate` opened earlier (e.g. after `RELAY_DELAY` when a
    /// direct path won) and `NetworkChange::notify()` wakes the parked link,
    /// the fresh WebSocket opened on the new network is kept instead of being
    /// torn down by the same notification.
    #[tokio::test]
    async fn parked_link_keeps_its_new_connection_on_network_change() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let link = spawn_with(url, own, peer.public(), pipes, gate, LIMITS);
        let mut first_ws = sign_in(&relay).await;
        let fallback = Fallback::new(tokio::sync::mpsc::channel(1).0);
        let change = crate::path::NetworkChange::new();
        link.park(&fallback);
        link.reconnect_on(&change);
        // Wait deterministically for the parked link to close `first_ws`,
        // populate `changes`, and enter its `pipes.outgoing.recv()` wait by
        // draining a throwaway datagram while `fallback` is still direct.
        tokio::time::timeout(Duration::from_secs(2), async {
            while first_ws.next().await.is_some() {}
        })
        .await
        .expect("parked link did not close the initial relay socket");
        drop(first_ws);
        out.send(vec![0; 8]).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while out.capacity() < out.max_capacity() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("parked link did not enter its outgoing wait loop");

        fallback.set_moved(true);
        change.notify();
        out.send(vec![7; 64]).await.unwrap();

        let _fresh_ws = tokio::time::timeout(Duration::from_secs(2), sign_in(&relay))
            .await
            .expect("the parked link did not connect on network change");
        let extra = tokio::time::timeout(Duration::from_millis(400), relay.accept()).await;
        assert!(
            extra.is_err(),
            "the parked link dropped its fresh connection for the same network change"
        );
    }

    /// #32 review: a flapping network counts signed-in `NetworkChanged`
    /// reconnects against `resets` (`limits.refused`, protocol note 22) so the
    /// link cannot sign in without bound even when each session signed in.
    #[tokio::test]
    async fn flapping_network_caps_signed_in_reconnects_at_refused_limit() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let limits = Limits {
            time: Duration::from_secs(3600),
            bytes: u64::MAX,
            refused: 2,
            silence: Duration::from_secs(5),
            keepalive: KEEPALIVE,
            retry_first: Duration::from_millis(30),
            retry_max: Duration::from_millis(60),
        };
        let link = spawn_with(url, own, peer.public(), pipes, gate, limits);
        let change = crate::path::NetworkChange::new();
        link.reconnect_on(&change);

        // Initial sign-in + 2 immediate network-change resets + 1 final
        // backoff reconnect before `refused` hits `limits.refused` (2).
        for _ in 0..4 {
            let _ws = tokio::time::timeout(Duration::from_secs(2), sign_in(&relay))
                .await
                .expect("expected relay sign-in before cap");
            change.notify();
        }
        let gave_up = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::select! {
                () = out.closed() => true,
                _ = relay.accept() => false,
            }
        })
        .await;
        assert_eq!(
            gave_up,
            Ok(true),
            "flapping network reconnected past the per-transfer reset cap"
        );
    }

    #[test]
    fn hosted_and_custom_relay_limits_match_adr_0027() {
        let hosted = limits_for_url(DEFAULT_RELAY);
        assert_eq!(hosted.bytes, 32 * 1024 * 1024 * 1024);
        assert_eq!(hosted.time, Duration::from_secs(6 * 60 * 60));

        let custom = limits_for_url("wss://relay.example.com/v0/relay");
        assert_eq!(custom.bytes, u64::MAX);
        assert_eq!(custom.time, Duration::from_secs(365 * 24 * 60 * 60));
        assert!(
            tokio::time::Instant::now()
                .checked_add(custom.time)
                .is_some()
        );
    }

    /// #32: once a relayed connection migrates onto a direct path, parking the
    /// active link via [`Link::parker`] closes the relay WebSocket immediately,
    /// drops stale queued datagrams without contacting the relay, and still
    /// lets the link reconnect if the migrated direct path later falls back.
    #[tokio::test]
    async fn parker_closes_active_link_and_drops_queued_datagrams_until_fallback() {
        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let link = spawn_with(url, own, peer.public(), pipes, gate, LIMITS);
        let parker = link.parker();
        let mut ws = sign_in(&relay).await;

        out.send(vec![1; 64]).await.unwrap();
        let frame = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Binary(b))) => break b,
                    Some(Ok(_)) => {}
                    other => panic!("no pre-migration datagram: {other:?}"),
                }
            }
        })
        .await
        .expect("pre-migration datagram was not forwarded");
        let (_, datagrams) = wire::parse_frame(&frame).unwrap();
        assert_eq!(datagrams, vec![&[1u8; 64][..]]);

        let fallback = Fallback::new(tokio::sync::mpsc::channel(1).0);
        let direct_peer: SocketAddr = "192.0.2.55:4433".parse().unwrap();
        fallback.start_relay();
        assert!(fallback.accept_direct_upgrade(
            direct_peer,
            crate::path::MainDcids::from_slice(&[[0x11; 8]])
        ));
        assert!(fallback.finish_direct_upgrade(direct_peer));
        parker.park(&fallback);

        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(Message::Binary(_))) => {
                        panic!("relay received a datagram after migration parked the link");
                    }
                    Some(Ok(_)) => {}
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "parker left the relay WebSocket open");

        // Stale datagrams queued while on the migrated direct path are dropped
        // and never reopen the relay WebSocket.
        out.send(vec![2; 64]).await.unwrap();
        let reopened = tokio::time::timeout(Duration::from_millis(500), relay.accept()).await;
        assert!(
            reopened.is_err(),
            "parked link reconnected while on migrated direct path"
        );

        // If the migrated direct path later falls back onto the relay, the
        // parked link reconnects immediately and carries traffic again.
        fallback.set_moved(true);
        out.send(vec![3; 64]).await.unwrap();
        let mut ws2 = sign_in(&relay).await;
        let frame2 = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws2.next().await {
                    Some(Ok(Message::Binary(b))) => break b,
                    Some(Ok(_)) => {}
                    other => panic!("no post-fallback datagram: {other:?}"),
                }
            }
        })
        .await
        .expect("fallback datagram was not forwarded");
        let (_, datagrams2) = wire::parse_frame(&frame2).unwrap();
        assert_eq!(datagrams2, vec![&[3u8; 64][..]]);
    }

    /// #32: if a datagram is queued before an upgrade and fallback resumes
    /// before the relay task wakes, the generation tag discards the stale
    /// pre-upgrade datagram while forwarding post-fallback traffic.
    #[tokio::test]
    async fn stale_pre_upgrade_datagram_discarded_after_rapid_fallback() {
        use quinn::{AsyncUdpSocket, Runtime};

        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let udp = quinn::TokioRuntime
            .wrap_udp_socket(std::net::UdpSocket::bind("127.0.0.1:0").unwrap())
            .unwrap();
        let (socket, pipes, fallback) = crate::path::PathSocket::new(udp);
        let gate = Gate::default();
        gate.open();
        let link = spawn_with(url, own, peer.public(), pipes, gate, LIMITS);
        let parker = link.parker();
        let mut ws = sign_in(&relay).await;

        let to_relay = |payload: &[u8]| {
            socket
                .try_send(&quinn::udp::Transmit {
                    destination: crate::path::RELAY_PEER,
                    ecn: None,
                    contents: payload,
                    segment_size: None,
                    src_ip: None,
                })
                .unwrap();
        };

        // Wait until the active session is established by sending one warmup packet.
        to_relay(&[1; 64]);
        let warmup = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Binary(b))) => break b,
                    Some(Ok(_)) => {}
                    other => panic!("no warmup datagram: {other:?}"),
                }
            }
        })
        .await
        .expect("warmup datagram was not forwarded");
        assert_eq!(wire::parse_frame(&warmup).unwrap().1, vec![&[1u8; 64][..]]);

        // Queue stale pre-upgrade datagram, upgrade + park, and immediately fall
        // back onto the relay without yielding so the relay task sees
        // `carries() == true` again when it wakes.
        let direct_peer: SocketAddr = "192.0.2.56:4433".parse().unwrap();
        fallback.start_relay();
        to_relay(&[2; 64]);
        assert!(fallback.accept_direct_upgrade(
            direct_peer,
            crate::path::MainDcids::from_slice(&[[0x22; 8]])
        ));
        assert!(fallback.finish_direct_upgrade(direct_peer));
        parker.park(&fallback);
        fallback.set_moved(true);
        to_relay(&[3; 64]);

        let frame = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Binary(b))) => break b,
                    Some(Ok(_)) => {}
                    other => panic!("no post-fallback datagram: {other:?}"),
                }
            }
        })
        .await
        .expect("post-fallback datagram was not forwarded");
        let (_, datagrams) = wire::parse_frame(&frame).unwrap();
        assert_eq!(datagrams, vec![&[3u8; 64][..]]);
    }

    #[test]
    fn rebuild_fresh_batch_drops_stale_packets_after_return_direct() {
        let (_tx, _rx) = tokio::sync::mpsc::channel(4);
        let fb = crate::path::Fallback::new(_tx);
        let direct_peer: SocketAddr = "192.0.2.56:4433".parse().unwrap();
        fb.start_relay();
        let old_gen = fb.relay_gen();

        let park = Park {
            fallback: std::sync::OnceLock::new(),
            network_change: std::sync::Mutex::new(None),
            notify: tokio::sync::Notify::new(),
        };
        assert!(park.fallback.set(fb.clone()).is_ok());

        // Move back to direct (bumping relay generation) and immediately back
        // onto relay so `carries()` is true again while `old_gen` is stale.
        assert!(fb.accept_direct_upgrade(
            direct_peer,
            crate::path::MainDcids::from_slice(&[[0x33; 8]])
        ));
        assert!(fb.finish_direct_upgrade(direct_peer));
        let new_gen = fb.relay_gen();
        assert!(new_gen > old_gen);
        fb.set_moved(true);

        let peer = [0xabu8; 32];
        // All stale: produces an empty header-only frame (len == 32) and no carry.
        let (empty_frame, empty_carry) = rebuild_fresh_batch(
            &peer,
            vec![(vec![0x11; 32], Some(old_gen))],
            Some((vec![0x22; 32], Some(old_gen))),
            &park,
        );
        assert_eq!(empty_frame.len(), 32);
        assert!(empty_carry.is_none());

        // Mixed stale + fresh: drops old_gen packets and keeps only new_gen packets.
        let (mixed_frame, mixed_carry) = rebuild_fresh_batch(
            &peer,
            vec![
                (vec![0x11; 32], Some(old_gen)),
                (vec![0x33; 32], Some(new_gen)),
            ],
            Some((vec![0x44; 32], Some(new_gen))),
            &park,
        );
        assert!(mixed_carry.is_none());
        let (_, datagrams) = wire::parse_frame(&mixed_frame).unwrap();
        assert_eq!(datagrams, vec![&[0x33u8; 32][..], &[0x44u8; 32][..]]);
    }

    /// #78: the client signs `CONNECT_CONTEXT || pair_name || "." || unix_secs`
    /// with its endpoint key and sends `X-TotalDrop-Auth` on HTTP Upgrade,
    /// while still completing the `TDR0` challenge -> hello -> ok exchange.
    #[tokio::test]
    #[allow(clippy::result_large_err)] // fixed by tungstenite's handshake callback
    async fn link_sends_valid_connect_auth_header_on_upgrade() {
        use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let expected_pair = wire::pair_name(&own.public(), &peer.public());
        let (_out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let _link = spawn_with(url, Arc::clone(&own), peer.public(), pipes, gate, LIMITS);

        let (stream, _) = tokio::time::timeout(Duration::from_secs(5), relay.accept())
            .await
            .expect("the link did not connect")
            .unwrap();
        let mut captured: Option<(String, String)> = None;
        let callback = |req: &Request, resp: Response| {
            let path = req.uri().path().to_owned();
            let auth = req
                .headers()
                .get(wire::AUTH_HEADER)
                .and_then(|v| v.to_str().ok())
                .unwrap()
                .to_owned();
            captured = Some((path, auth));
            Ok(resp)
        };
        let mut ws = tokio_tungstenite::accept_hdr_async(
            tokio_tungstenite::MaybeTlsStream::Plain(stream),
            callback,
        )
        .await
        .unwrap();

        let (path, auth) = captured.unwrap();
        assert_eq!(path, format!("/v0/relay/{expected_pair}"));
        let (key, ts, sig) = wire::parse_auth_header(&auth).expect("valid auth header");
        assert_eq!(key, own.public());
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!(now_secs.abs_diff(ts) <= wire::CONNECT_AUTH_SKEW_SECS);
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
            .verify(&wire::connect_signed_bytes(&expected_pair, ts), &sig)
            .expect("Ed25519 upgrade signature must verify");

        // The TDR0 challenge -> hello -> ok handshake remains intact.
        let challenge = EndpointKey::generate().unwrap().public();
        ws.send(Message::Binary(wire::challenge(&challenge).into()))
            .await
            .unwrap();
        let hello = match ws.next().await.unwrap().unwrap() {
            Message::Binary(b) => wire::parse_hello(&b).unwrap(),
            other => panic!("expected binary hello, got {other:?}"),
        };
        assert_eq!(hello.0, own.public());
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, hello.0)
            .verify(&wire::signed_bytes(&challenge), &hello.1)
            .expect("TDR0 hello signature must verify");
        ws.send(Message::Binary(wire::ok().into())).await.unwrap();
    }

    /// #78: when the relay returns HTTP 403 to the signed Upgrade (e.g. device
    /// clock >60 s off), the client retries once without `X-TotalDrop-Auth` and
    /// completes the `TDR0` challenge -> hello -> ok exchange.
    #[tokio::test]
    #[allow(clippy::result_large_err)] // fixed by tungstenite's handshake callback
    async fn link_retries_without_auth_header_after_403() {
        use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};

        let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v0/relay", relay.local_addr().unwrap());
        let (own, peer) = (
            Arc::new(EndpointKey::generate().unwrap()),
            EndpointKey::generate().unwrap(),
        );
        let (_out, pipes) = pipes();
        let gate = Gate::default();
        gate.open();
        let _link = spawn_with(url, Arc::clone(&own), peer.public(), pipes, gate, LIMITS);

        // First attempt carries X-TotalDrop-Auth; reject it with HTTP 403.
        let (stream1, _) = tokio::time::timeout(Duration::from_secs(5), relay.accept())
            .await
            .expect("first connect did not arrive")
            .unwrap();
        let mut saw_auth = false;
        let err = tokio_tungstenite::accept_hdr_async(
            tokio_tungstenite::MaybeTlsStream::Plain(stream1),
            |req: &Request, _resp: Response| {
                saw_auth = req.headers().contains_key(wire::AUTH_HEADER);
                let mut r = ErrorResponse::new(None);
                *r.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
                Err::<Response, ErrorResponse>(r)
            },
        )
        .await;
        assert!(err.is_err());
        assert!(saw_auth, "first attempt must send X-TotalDrop-Auth");

        // Second attempt omits X-TotalDrop-Auth and completes TDR0 sign-in.
        let (stream2, _) = tokio::time::timeout(Duration::from_secs(5), relay.accept())
            .await
            .expect("unsigned fallback did not arrive")
            .unwrap();
        let mut second_had_auth = true;
        let mut ws = tokio_tungstenite::accept_hdr_async(
            tokio_tungstenite::MaybeTlsStream::Plain(stream2),
            |req: &Request, resp: Response| {
                second_had_auth = req.headers().contains_key(wire::AUTH_HEADER);
                Ok(resp)
            },
        )
        .await
        .unwrap();
        assert!(
            !second_had_auth,
            "fallback attempt must omit X-TotalDrop-Auth"
        );

        let challenge = EndpointKey::generate().unwrap().public();
        ws.send(Message::Binary(wire::challenge(&challenge).into()))
            .await
            .unwrap();
        let hello = match ws.next().await.unwrap().unwrap() {
            Message::Binary(b) => wire::parse_hello(&b).unwrap(),
            other => panic!("expected binary hello, got {other:?}"),
        };
        assert_eq!(hello.0, own.public());
        ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, hello.0)
            .verify(&wire::signed_bytes(&challenge), &hello.1)
            .expect("TDR0 hello signature must verify");
        ws.send(Message::Binary(wire::ok().into())).await.unwrap();
    }

    #[test]
    fn optional_auth_header_skips_pre_epoch_clock() {
        let own = EndpointKey::generate().unwrap();
        let peer = EndpointKey::generate().unwrap();
        let pair = wire::pair_name(&own.public(), &peer.public());

        let pre_epoch = std::time::UNIX_EPOCH - Duration::from_secs(1);
        assert!(
            optional_auth_header(&own, &pair, pre_epoch)
                .unwrap()
                .is_none()
        );

        let valid = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let header = optional_auth_header(&own, &pair, valid)
            .unwrap()
            .expect("valid post-epoch timestamp must produce X-TotalDrop-Auth");
        let parsed = wire::parse_auth_header(&header).expect("header must parse cleanly");
        assert_eq!(parsed.0, own.public());
        assert_eq!(parsed.1, 1_700_000_000);
    }
}
