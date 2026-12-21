// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! One QUIC socket, two kinds of path.
//!
//! [`PathSocket`] is what the QUIC endpoint sends and receives through. It
//! passes ordinary datagrams to the real UDP socket, so direct paths work as
//! before, and it sends datagrams addressed to [`RELAY_PEER`] through the
//! relay instead. Datagrams the relay delivers appear to come from
//! [`RELAY_PEER`]. QUIC therefore treats the relay as one more address of the
//! other device, and the existing race between paths picks whichever answers
//! first.
//!
//! Every endpoint talks to exactly one peer (endpoint keys are single-use),
//! so one stand-in address is enough.
//!
//! A direct connection can also move onto the relay once it is up
//! ([`Fallback`]): from then on, datagrams for its address go through the
//! relay, and datagrams from the relay appear to come from that address.
//! Conversely, a connection that started on [`RELAY_PEER`] can migrate to a
//! verified direct address when one opens (#32): outgoing datagrams for
//! [`RELAY_PEER`] go directly to that address, incoming short-header datagrams
//! from it matching the peer's authenticated `main_conn` destination CIDs
//! appear to come from [`RELAY_PEER`], and the relay link is parked. QUIC sees
//! the same address throughout, so neither side has to migrate at the QUIC
//! layer, and keys and peer verification remain unchanged (#185, #32).

use std::collections::VecDeque;
use std::io::{self, IoSliceMut};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::task::{Context, Poll};
use std::time::Duration;

use quinn::udp::{EcnCodepoint, RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, UdpPoller};
use tokio::sync::mpsc;

/// The stand-in address of the other device through the relay. 240.0.0.0/4
/// is reserved (RFC 1112) and never routed, so it cannot collide with a real
/// address.
pub const RELAY_PEER: SocketAddr =
    SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(240, 84, 68, 1), 1));

/// Whether `addr` is [`RELAY_PEER`]. On a dual-stack socket (#403) QUIC
/// reports IPv4 addresses as IPv4-mapped IPv6 ones (`::ffff:a.b.c.d`), the
/// stand-in among them, so every comparison with it goes through here.
pub fn is_relay(addr: SocketAddr) -> bool {
    canonical(addr) == RELAY_PEER
}

/// `addr` with an IPv4-mapped IPv6 address turned back into IPv4.
pub fn canonical(addr: SocketAddr) -> SocketAddr {
    SocketAddr::new(addr.ip().to_canonical(), addr.port())
}

/// `addr` as a socket of the given family reports it: IPv4 addresses
/// become IPv4-mapped IPv6 ones on an IPv6 (dual-stack) socket, as quinn
/// does for the addresses it dials.
pub fn in_family(addr: SocketAddr, ipv6: bool) -> SocketAddr {
    match addr {
        SocketAddr::V4(a) if ipv6 => {
            SocketAddr::V6(SocketAddrV6::new(a.ip().to_ipv6_mapped(), a.port(), 0, 0))
        }
        _ => addr,
    }
}

/// Datagrams waiting for the relay in each direction. QUIC handles loss, so a
/// full queue simply drops.
const QUEUE: usize = 1024;

/// Per-datagram relay generation tags paired with [`RelayPipes::outgoing`] (#32).
/// `None` until [`RelayPipes::enable_gen_tracking`] is called by `relay::spawn_with`,
/// so callers reading `outgoing` directly incur zero allocation and never drift.
pub(crate) type OutgoingGens = Arc<Mutex<Option<VecDeque<u64>>>>;

/// The relay's side of a [`PathSocket`]: datagrams to forward, and a way to
/// hand over the ones that arrive.
#[derive(Debug)]
pub struct RelayPipes {
    /// Datagrams QUIC sent to [`RELAY_PEER`].
    pub outgoing: mpsc::Receiver<Vec<u8>>,
    /// Datagrams from the other device, to deliver to QUIC.
    pub incoming: mpsc::Sender<Vec<u8>>,
    /// Optional generation tag queue paired in FIFO order with `outgoing` so
    /// stale pre-upgrade datagrams are discarded even after rapid fallback (#32).
    pub(crate) outgoing_gens: Option<OutgoingGens>,
}

impl RelayPipes {
    pub(crate) fn enable_gen_tracking(&mut self) {
        if let Some(gens) = &self.outgoing_gens
            && let Ok(mut slot) = gens.lock()
            && slot.is_none()
        {
            let existing = self.outgoing.len();
            let mut q = VecDeque::with_capacity(QUEUE);
            q.resize(existing, 0);
            *slot = Some(q);
        }
    }

    pub(crate) async fn recv_outgoing(&mut self) -> Option<(Vec<u8>, Option<u64>)> {
        std::future::poll_fn(|cx| {
            let mut gens = self.outgoing_gens.as_ref().and_then(|q| q.lock().ok());
            match self.outgoing.poll_recv(cx) {
                Poll::Ready(Some(bytes)) => {
                    let generation = gens
                        .as_mut()
                        .and_then(|slot| slot.as_mut())
                        .and_then(VecDeque::pop_front);
                    Poll::Ready(Some((bytes, generation)))
                }
                Poll::Ready(None) => Poll::Ready(None),
                Poll::Pending => Poll::Pending,
            }
        })
        .await
    }

    pub(crate) fn try_recv_outgoing(
        &mut self,
    ) -> Result<(Vec<u8>, Option<u64>), mpsc::error::TryRecvError> {
        let mut gens = self.outgoing_gens.as_ref().and_then(|q| q.lock().ok());
        self.outgoing.try_recv().map(|bytes| {
            let generation = gens
                .as_mut()
                .and_then(|slot| slot.as_mut())
                .and_then(VecDeque::pop_front);
            (bytes, generation)
        })
    }

    pub(crate) fn drain_outgoing(&mut self) {
        while self.try_recv_outgoing().is_ok() {}
    }
}

/// How long a direct connection may go without a single datagram from the
/// other device before it moves onto the relay (#185). Both sides send a
/// keep-alive every 2 seconds when they have nothing else to send, so this
/// is four of them lost in a row. Should only one direction die, the side
/// that stops hearing moves first; the other then stops hearing too and
/// follows one wait later, well within QUIC's 30-second idle timeout.
pub const FALLBACK_SILENCE: Duration = Duration::from_secs(8);

/// How many of the last datagrams sent through the relay while moved a
/// side sends again on the direct path when it comes back (#435). One that
/// reaches the other device and asks for an acknowledgement is enough: the
/// acknowledgement resets QUIC's doubled wait and shows everything older as
/// lost, which QUIC then resends at once. What a sender sends while its
/// path is gone is mostly such probes; a few allow for one being lost, or
/// being a bare acknowledgement.
const REPLAY: usize = 4;

/// How long one datagram sent again may wait for room in the socket.
const REPLAY_WAIT: Duration = Duration::from_millis(100);

/// How often [`Fallback::watch`] looks at the clock.
const WATCH_TICK: Duration = Duration::from_millis(500);

/// A tick this much later than due means this device itself was paused
/// (an app frozen in the background): the quiet was its own, not the
/// path's.
const PAUSED: Duration = Duration::from_secs(2);

/// Moves a direct connection onto the relay when its path goes quiet: a
/// Wi-Fi that drops, a NAT mapping that expires, a network that lets the
/// handshake through and then stops carrying anything (#185). It moves
/// back as soon as a datagram comes from the direct address again, so a
/// peer that was only paused, or did not move itself, brings the
/// connection back. Cloning shares the state.
#[derive(Debug, Clone)]
pub struct Fallback(Arc<FallbackState>);

/// Maximum number of local connection ID reset tokens remembered per
/// single-use endpoint (#512). Quinn issues up to eight active CIDs at a
/// time; keeping more covers CID rotation while bounding memory.
const MAX_RESET_TOKENS: usize = 32;

/// [`quinn::crypto::HmacKey`] for an endpoint's stateless-reset key that
/// remembers the 16-byte reset tokens derived from it (#512).
pub(crate) struct ResetTokens {
    key: ring::hmac::Key,
    issued: Mutex<VecDeque<[u8; 16]>>,
}

impl core::fmt::Debug for ResetTokens {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ResetTokens").finish_non_exhaustive()
    }
}

impl ResetTokens {
    pub(crate) fn new() -> Result<Arc<Self>, crate::error::Error> {
        let mut raw = [0u8; 64];
        getrandom::fill(&mut raw).map_err(|_| crate::error::Error::Random)?;
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &raw);
        zeroize::Zeroize::zeroize(&mut raw);
        Ok(Arc::new(Self {
            key,
            issued: Mutex::new(VecDeque::with_capacity(MAX_RESET_TOKENS)),
        }))
    }

    /// Whether `segment` is an outgoing QUIC stateless reset carrying one of
    /// this endpoint's reset tokens in its last 16 bytes (RFC 9000, section
    /// 10.3).
    fn is_reset(&self, segment: &[u8]) -> bool {
        if segment.len() < MIN_RESET_LEN || segment.first().is_some_and(|b| b & 0x80 != 0) {
            return false;
        }
        let Some(tail) = segment
            .len()
            .checked_sub(16)
            .and_then(|i| segment.get(i..))
            .and_then(|s| <[u8; 16]>::try_from(s).ok())
        else {
            return false;
        };
        self.issued
            .lock()
            .is_ok_and(|issued| issued.iter().any(|t| t == &tail))
    }
}

impl quinn::crypto::HmacKey for ResetTokens {
    fn sign(&self, data: &[u8], out: &mut [u8]) {
        let tag = ring::hmac::sign(&self.key, data);
        out.copy_from_slice(tag.as_ref());
        if let Some(token) = tag
            .as_ref()
            .get(..16)
            .and_then(|s| <[u8; 16]>::try_from(s).ok())
            && let Ok(mut issued) = self.issued.lock()
            && !issued.contains(&token)
        {
            if issued.len() >= MAX_RESET_TOKENS {
                issued.pop_front();
            }
            issued.push_back(token);
        }
    }

    fn signature_len(&self) -> usize {
        32
    }

    fn verify(&self, data: &[u8], signature: &[u8]) -> Result<(), quinn::crypto::CryptoError> {
        ring::hmac::verify(&self.key, data, signature).map_err(|_| quinn::crypto::CryptoError)
    }
}

pub(crate) use totaldrop_proto::quic::QUIC_CID_LEN;
use totaldrop_proto::quic::{DCID_END, MIN_SHORT_PKT_LEN, gro_segments, short_header_dcid};

/// Minimum length in bytes of a QUIC stateless reset packet (RFC 9000, section
/// 10.3: 1 header byte + at least 4 unpredictable bytes + 16-byte reset token).
const MIN_RESET_LEN: usize = 21;

/// Maximum number of distinct DCIDs tracked per closing endpoint while
/// distinguishing the winning connection from any draining dual-dial loser.
const MAX_TRACKED_DCIDS: usize = 8;

/// Generates random [`QUIC_CID_LEN`]-byte QUIC Connection IDs so both sides'
/// short-header destination CIDs have an enforced, known length (#555, #32).
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct FixedCidGenerator;

impl quinn::ConnectionIdGenerator for FixedCidGenerator {
    fn generate_cid(&mut self) -> quinn::ConnectionId {
        let mut buf = [0u8; QUIC_CID_LEN];
        if getrandom::fill(&mut buf).is_err() {
            // Unreachable once `ResetTokens::new` has verified OS entropy at
            // endpoint creation; fall back to `SystemRandom` rather than zeros.
            let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut buf);
        }
        quinn::ConnectionId::new(&buf)
    }

    fn cid_len(&self) -> usize {
        QUIC_CID_LEN
    }

    fn cid_lifetime(&self) -> Option<Duration> {
        None
    }
}

/// Maximum number of post-drain `CONNECTION_CLOSE` replays sent for a single
/// stopped session, spaced at power-of-two incoming packet counts (`1, 2, 4,
/// 8, 16, 32`) per RFC 9000, section 10.2.1 (#512).
const MAX_CLOSE_REPLAYS: u8 = 6;

#[derive(Debug, Clone, Copy)]
struct SeenDcid {
    dcid: [u8; QUIC_CID_LEN],
    pre_arm_packets: u32,
}

/// Saved `CONNECTION_CLOSE` state for a stopped session (#512, #555).
#[derive(Debug, Default)]
struct Closing {
    /// Canonical address of the authenticated peer whose connection is
    /// closing with `stopped`.
    peer: Option<SocketAddr>,
    /// Short-header packet counts per DCID observed during
    /// [`Fallback::watch_closing`] (while stream resets and `Control::Cancel`
    /// go out on the winning connection before `conn.close`).
    seen: Vec<SeenDcid>,
    /// Saved `(dcid, pre_arm_packets, packet)` sent to `peer` after arming,
    /// re-sent in place of post-drain stateless resets (RFC 9000, section
    /// 10.2.1). If a losing dual-dial connection transmits first after arming,
    /// the winning connection's `CONNECTION_CLOSE` has a higher
    /// `pre_arm_packets` rank and replaces it as soon as `conn.close` sends.
    saved: Option<([u8; QUIC_CID_LEN], u32, Vec<u8>)>,
    /// Number of post-drain datagrams from `peer` that triggered a stateless
    /// reset check.
    post_drain_hits: u32,
    /// Number of `saved` replays sent so far (at most [`MAX_CLOSE_REPLAYS`]).
    replays_sent: u8,
}

/// Maximum number of distinct outgoing 1-RTT `RELAY_PEER` destination CIDs
/// recorded per endpoint (#32). Once full, earlier entries are never evicted:
/// with direct-probe QUIC migration disabled (`ServerConfig::migration(false)`)
/// and `RELAY_PEER` excluded from direct dials, an untrusted relay cannot forge
/// TLS 1.3 handshakes to mint new 1-RTT connections, and the worst-case number
/// of setup connections stays strictly below 16 so losing `State::Closed`
/// connections can never evict `main_conn`'s DCIDs.
pub(crate) const MAX_RELAY_TX_DCIDS: usize = totaldrop_proto::quic::MAX_MIGRATE_DCIDS;

/// Bounded non-evicting inline set of up to [`MAX_RELAY_TX_DCIDS`] distinct
/// 8-byte QUIC destination CIDs stamped by our own endpoint onto outgoing
/// non-reset 1-RTT packets addressed to [`RELAY_PEER`] (#32). Stored inline so
/// receive-path matching in [`PathState`] needs zero heap allocations and zero
/// locks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MainDcids {
    ids: [[u8; QUIC_CID_LEN]; MAX_RELAY_TX_DCIDS],
    len: u8,
}

impl MainDcids {
    pub(crate) const fn empty() -> Self {
        Self {
            ids: [[0u8; QUIC_CID_LEN]; MAX_RELAY_TX_DCIDS],
            len: 0,
        }
    }

    pub(crate) fn as_slice(&self) -> &[[u8; QUIC_CID_LEN]] {
        self.ids.get(..usize::from(self.len)).unwrap_or_default()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) fn is_full(&self) -> bool {
        usize::from(self.len) >= MAX_RELAY_TX_DCIDS
    }

    pub(crate) fn contains(&self, dcid: &[u8; QUIC_CID_LEN]) -> bool {
        self.as_slice().contains(dcid)
    }

    /// Insert `dcid` if not already present and capacity remains. Never evicts
    /// earlier entries once full.
    pub(crate) fn insert(&mut self, dcid: [u8; QUIC_CID_LEN]) -> bool {
        if self.contains(&dcid) {
            return false;
        }
        let idx = usize::from(self.len);
        if let Some(slot) = self.ids.get_mut(idx) {
            *slot = dcid;
            self.len = self.len.saturating_add(1);
            true
        } else {
            false
        }
    }

    #[cfg(test)]
    pub(crate) fn from_slice(slice: &[[u8; QUIC_CID_LEN]]) -> Self {
        let mut out = Self::empty();
        for &id in slice {
            out.insert(id);
        }
        out
    }
}

/// Explicit routing state of [`PathSocket`] for the active connection
/// (#185, #32).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathState {
    /// Before any fallback watch or relay-to-direct migration runs:
    /// `RELAY_PEER` goes through the relay and everything else goes over UDP.
    Initial,
    /// Privacy mode (`relay_only`): only `RELAY_PEER` traffic is carried; all
    /// direct UDP sends and receives are dropped silently so the socket emits
    /// zero direct UDP packets (not even QUIC stateless resets, T6).
    RelayOnly,
    /// Started direct at `peer`; currently sending directly (#185).
    Direct(SocketAddr),
    /// Started direct at `peer`; moved onto the relay after silence (#185).
    DirectOnRelay(SocketAddr),
    /// Started on `RELAY_PEER`; watching for a direct path to open (#32).
    Relay,
    /// Started on `RELAY_PEER`; this side verified a direct probe with `peer`
    /// and rewrites incoming `main_conn` short-header packets carrying `dcids`
    /// from `peer` to `RELAY_PEER` while keeping outgoing `RELAY_PEER`
    /// datagrams on the relay until the commit handshake completes (#32).
    RelayAcceptingDirect { peer: SocketAddr, dcids: MainDcids },
    /// Started on `RELAY_PEER` and migrated to `peer` (#32): outgoing
    /// `RELAY_PEER` datagrams go directly to `peer`, incoming `main_conn`
    /// short-header datagrams carrying `dcids` from `peer` appear as
    /// `RELAY_PEER`, and the relay link is parked.
    UpgradedDirect { peer: SocketAddr, dcids: MainDcids },
    /// Started on `RELAY_PEER`, migrated to `peer`, and later moved back onto
    /// the relay after `peer` went silent (#32, #185).
    UpgradedOnRelay { peer: SocketAddr, dcids: MainDcids },
}

impl PathState {
    fn direct(self) -> Option<SocketAddr> {
        match self {
            Self::Initial | Self::RelayOnly | Self::Relay | Self::RelayAcceptingDirect { .. } => {
                None
            }
            Self::Direct(p)
            | Self::DirectOnRelay(p)
            | Self::UpgradedDirect { peer: p, .. }
            | Self::UpgradedOnRelay { peer: p, .. } => Some(p),
        }
    }

    fn moved(self) -> bool {
        matches!(
            self,
            Self::RelayOnly
                | Self::DirectOnRelay(_)
                | Self::Relay
                | Self::RelayAcceptingDirect { .. }
                | Self::UpgradedOnRelay { .. }
        )
    }

    fn relay_source(self) -> SocketAddr {
        match self {
            Self::Direct(p) | Self::DirectOnRelay(p) => p,
            Self::Initial
            | Self::RelayOnly
            | Self::Relay
            | Self::RelayAcceptingDirect { .. }
            | Self::UpgradedDirect { .. }
            | Self::UpgradedOnRelay { .. } => RELAY_PEER,
        }
    }
}

/// How [`PathSocket::send_one`] routes one outgoing `Transmit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SendRoute {
    /// Drop the datagram silently without touching the direct UDP socket
    /// (`PathState::RelayOnly`, T6).
    Drop,
    /// Send directly via `self.inner.try_send(transmit)` unchanged.
    Direct,
    /// Send through `self.to_relay` without recording for `#435` replay.
    Relay { relay_gen: u64 },
    /// Send through `self.to_relay` and keep the last [`REPLAY`] segments to
    /// replay directly to `replay_dest` when coming back (#435).
    RelayAndRecord {
        replay_dest: SocketAddr,
        keep_src_ip: bool,
        relay_gen: u64,
    },
    /// Rewrite `destination` to `target` (clearing `src_ip`) and send directly
    /// via `self.inner.try_send` (#32).
    RewriteDirect(SocketAddr),
}

#[derive(Debug)]
struct Routing {
    state: PathState,
    /// Bounded non-evicting set of distinct 8-byte destination CIDs stamped by
    /// our own Quinn endpoint onto outgoing 1-RTT short-header packets
    /// addressed to `RELAY_PEER` (excluding stateless resets). Exchanged over
    /// the Ed25519-pinned TLS 1.3 direct probe so each side knows the exact
    /// `main_conn` DCIDs the other side sends, immune to off-path UDP floods,
    /// untrusted relay frames, and losing `State::Closed` connections (#32).
    relay_tx_dcids: MainDcids,
}

impl Routing {
    fn new(relay_only: bool) -> Self {
        Self {
            state: if relay_only {
                PathState::RelayOnly
            } else {
                PathState::Initial
            },
            relay_tx_dcids: MainDcids::empty(),
        }
    }
}

#[derive(Debug)]
struct FallbackState {
    /// Explicit routing state and DCID sets shared between [`PathSocket`],
    /// [`Fallback::watch`], and relay-to-direct migration (#185, #32).
    routing: RwLock<Routing>,
    /// When a datagram from the direct path last arrived, in milliseconds
    /// after `start`.
    heard: AtomicU64,
    /// When the connection last moved onto the relay, likewise.
    moved_at: AtomicU64,
    start: tokio::time::Instant,
    /// The queue to the relay link; closed once the link has given up
    /// (refused, unreachable, or out of its limits) or was never started.
    relay: mpsc::Sender<Vec<u8>>,
    /// The last [`REPLAY`] datagrams sent through the relay while moved,
    /// as QUIC gave them (#435).
    rerouted: Mutex<VecDeque<Rerouted>>,
    /// How many datagrams were sent again on coming back, for tests.
    replayed: AtomicU64,
    /// How many datagrams went through the relay while moved, for tests.
    #[cfg(test)]
    rerouted_total: AtomicU64,
    /// The real UDP socket, to send `rerouted` again on coming back.
    socket: OnceLock<Arc<dyn AsyncUdpSocket>>,
    /// Server configuration with QUIC peer migration disabled (`migration(false)`)
    /// used exclusively for direct migration probes so an active probe cannot
    /// be migrated onto `RELAY_PEER` or a spoofed address (#32).
    probe_server: OnceLock<Arc<quinn::ServerConfig>>,
    /// Stateless-reset tokens issued by the QUIC endpoint on this socket.
    reset_tokens: Option<Arc<ResetTokens>>,
    /// Monotonic generation incremented whenever the connection leaves the
    /// relay path so queued pre-upgrade relay datagrams are discarded even
    /// after a rapid fallback back onto the relay (#32).
    relay_gen: AtomicU64,
    /// Set by [`Fallback::watch_closing`] while a stop notice is being sent so
    /// outgoing short-header packets identify the winning connection's DCID.
    watching_closing: AtomicBool,
    /// Fast-path flag set once [`Fallback::finish_closing`] arms post-drain
    /// replay.
    closing_armed: AtomicBool,
    /// Saved `CONNECTION_CLOSE` packet for post-drain peers (#512).
    closing: Mutex<Closing>,
    /// Woken when a post-drain packet from the peer has been answered with
    /// the saved `CONNECTION_CLOSE` (#512).
    answered: tokio::sync::Notify,
}

impl Fallback {
    #[cfg(test)]
    pub(crate) fn new(relay: mpsc::Sender<Vec<u8>>) -> Self {
        Self::with_reset_tokens(relay, None)
    }

    #[cfg(test)]
    pub(crate) fn with_reset_tokens(
        relay: mpsc::Sender<Vec<u8>>,
        reset_tokens: Option<Arc<ResetTokens>>,
    ) -> Self {
        Self::with_options(relay, reset_tokens, false)
    }

    pub(crate) fn with_options(
        relay: mpsc::Sender<Vec<u8>>,
        reset_tokens: Option<Arc<ResetTokens>>,
        relay_only: bool,
    ) -> Self {
        Self(Arc::new(FallbackState {
            routing: RwLock::new(Routing::new(relay_only)),
            heard: AtomicU64::new(0),
            moved_at: AtomicU64::new(0),
            start: tokio::time::Instant::now(),
            relay,
            rerouted: Mutex::new(VecDeque::with_capacity(REPLAY)),
            replayed: AtomicU64::new(0),
            #[cfg(test)]
            rerouted_total: AtomicU64::new(0),
            socket: OnceLock::new(),
            probe_server: OnceLock::new(),
            reset_tokens,
            relay_gen: AtomicU64::new(0),
            watching_closing: AtomicBool::new(false),
            closing_armed: AtomicBool::new(false),
            closing: Mutex::new(Closing::default()),
            answered: tokio::sync::Notify::new(),
        }))
    }

    /// Attach the endpoint's `migration(false)` server config for `#32` direct
    /// probes.
    pub(crate) fn set_probe_server(&self, server: Arc<quinn::ServerConfig>) {
        let _ = self.0.probe_server.set(server);
    }

    /// Return the endpoint's `migration(false)` server config for `#32` direct
    /// probes.
    pub(crate) fn probe_server(&self) -> Option<Arc<quinn::ServerConfig>> {
        self.0.probe_server.get().cloned()
    }

    /// Begin or update watching outgoing short-header packets to `peer` so the
    /// winning connection's DCID accumulates packet rank ahead of any losing
    /// dual-dial connection still draining on the same socket (#555). Kept
    /// `seen` counts survive address updates when a peer's NAT rebinds.
    pub(crate) fn watch_closing(&self, peer: SocketAddr) {
        if self.0.reset_tokens.is_none() {
            return;
        }
        let peer = canonical(peer);
        if let Ok(mut closing) = self.0.closing.lock()
            && !self.0.closing_armed.load(Ordering::Acquire)
        {
            closing.peer = Some(peer);
            self.0.watching_closing.store(true, Ordering::Release);
        }
    }

    /// Either arm post-drain `CONNECTION_CLOSE` replay (`arm == true`) right
    /// before `conn.close` or clear the watch state when the peer already
    /// acknowledged the stop (`arm == false`) (#512, #555).
    pub(crate) fn finish_closing(&self, arm: bool, peer: SocketAddr) {
        if self.0.reset_tokens.is_none() {
            return;
        }
        let Ok(mut closing) = self.0.closing.lock() else {
            return;
        };
        if !arm {
            if !self.0.closing_armed.load(Ordering::Acquire) {
                self.0.watching_closing.store(false, Ordering::Release);
                *closing = Closing::default();
            }
            return;
        }
        closing.peer = Some(canonical(peer));
        self.0.closing_armed.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn arm_closing(&self, peer: SocketAddr) {
        self.finish_closing(true, peer);
    }

    /// Whether [`Fallback::finish_closing`] armed post-drain linger for a stop
    /// whose cancel notice had not been acknowledged by the peer.
    pub(crate) fn lingers(&self) -> bool {
        self.0.closing_armed.load(Ordering::Acquire)
    }

    /// Wait until at least one post-drain packet from the closing peer has
    /// been answered with the saved `CONNECTION_CLOSE` (#512).
    pub(crate) async fn answered(&self) {
        let notified = self.0.answered.notified();
        tokio::pin!(notified);
        // Register before checking, so a replay in between is not missed.
        notified.as_mut().enable();
        if self.0.closing.lock().is_ok_and(|c| c.replays_sent > 0) {
            return;
        }
        notified.await;
    }

    /// Record that a saved post-drain `CONNECTION_CLOSE` replay succeeded on
    /// the direct UDP socket and wake [`Self::answered`] (#32).
    fn record_close_replay_sent(&self, destination: SocketAddr) {
        let notified = self.0.closing.lock().is_ok_and(|mut c| {
            if c.peer != Some(canonical(destination)) || c.replays_sent >= MAX_CLOSE_REPLAYS {
                return false;
            }
            c.post_drain_hits = c.post_drain_hits.saturating_add(1);
            c.replays_sent = c.replays_sent.saturating_add(1);
            true
        });
        if notified {
            self.0.answered.notify_waiters();
        }
    }

    /// Inspect an outgoing `transmit` while watching or armed (#512, #555).
    /// Returns `None` for normal packets (counting outgoing short-header
    /// segments, including UDP GSO batches, while watching and saving the
    /// winning connection's `CONNECTION_CLOSE` once armed) and
    /// `Some(replacement)` when `transmit` is a stateless reset that should be
    /// replaced with `CONNECTION_CLOSE` (or dropped when `None`).
    fn on_send(&self, transmit: &Transmit) -> Option<Option<Vec<u8>>> {
        let armed = self.0.closing_armed.load(Ordering::Acquire);
        if !armed && !self.0.watching_closing.load(Ordering::Acquire) {
            return None;
        }
        if armed
            && transmit.segment_size.is_none()
            && self
                .0
                .reset_tokens
                .as_ref()
                .is_some_and(|rt| rt.is_reset(transmit.contents))
        {
            let replacement = self.0.closing.lock().ok().and_then(|mut c| {
                // Never answer third-party addresses with the saved packet or
                // a stateless reset: a single-use endpoint talks only to its
                // authenticated peer.
                //
                // RFC 9000, section 10.3 requires a stateless reset to be
                // smaller than the packet that triggered it so an attacker
                // cannot amplify traffic toward a spoofed source address. Here
                // the saved 1-RTT `CONNECTION_CLOSE` (which may carry ACK
                // ranges and exceed a 21-byte trigger) is sent *only* to the
                // address already authenticated during the TLS/Noise handshake
                // (`c.peer`), with exponential packet-count backoff capped at
                // `MAX_CLOSE_REPLAYS` (6 packets total, RFC 9000, section
                // 10.2.1), so it cannot be used as an unauthenticated
                // amplifier (#555).
                if c.peer != Some(canonical(transmit.destination)) {
                    return None;
                }
                let (_, _, saved) = c.saved.as_ref()?;
                let saved = saved.clone();
                let next_hits = c.post_drain_hits.saturating_add(1);
                // Exponential packet-count backoff (RFC 9000, section 10.2.1)
                // also guarantees that two drained endpoints stop after two
                // exchanges instead of ping-ponging.
                if !next_hits.is_power_of_two() || c.replays_sent >= MAX_CLOSE_REPLAYS {
                    c.post_drain_hits = next_hits;
                    return None;
                }
                // Wait to increment `replays_sent` / `post_drain_hits` and wake
                // `answered()` until `send_one` returns `Ok(())` so a
                // `WouldBlock` error does not release the lingering endpoint
                // early or burn a backoff slot (#32).
                Some(saved)
            });
            return Some(replacement);
        }
        if transmit.contents.len() >= MIN_SHORT_PKT_LEN
            && let Ok(mut closing) = self.0.closing.lock()
            && closing.peer == Some(canonical(transmit.destination))
        {
            let armed_now = self.0.closing_armed.load(Ordering::Acquire);
            if !armed_now {
                let seg_len = transmit
                    .segment_size
                    .unwrap_or(transmit.contents.len())
                    .max(1);
                for seg in transmit.contents.chunks(seg_len) {
                    if seg.len() >= MIN_SHORT_PKT_LEN
                        && seg.first().is_some_and(|b| b & 0x80 == 0)
                        && let Some(dcid) = seg
                            .get(1..DCID_END)
                            .and_then(|s| <[u8; QUIC_CID_LEN]>::try_from(s).ok())
                    {
                        if let Some(entry) = closing.seen.iter_mut().find(|e| e.dcid == dcid) {
                            entry.pre_arm_packets = entry.pre_arm_packets.saturating_add(1);
                        } else if closing.seen.len() < MAX_TRACKED_DCIDS {
                            closing.seen.push(SeenDcid {
                                dcid,
                                pre_arm_packets: 1,
                            });
                        }
                    }
                }
            } else if transmit.segment_size.is_none()
                && transmit.contents.first().is_some_and(|b| b & 0x80 == 0)
                && let Some(dcid) = transmit
                    .contents
                    .get(1..DCID_END)
                    .and_then(|s| <[u8; QUIC_CID_LEN]>::try_from(s).ok())
            {
                let rank = closing
                    .seen
                    .iter()
                    .find(|e| e.dcid == dcid)
                    .map_or(0, |e| e.pre_arm_packets);
                let save = match &closing.saved {
                    None => true,
                    Some((prev_dcid, prev_rank, _)) => prev_dcid == &dcid || rank > *prev_rank,
                };
                if save {
                    closing.saved = Some((dcid, rank, transmit.contents.to_vec()));
                }
            }
        }
        None
    }

    /// Note one segment sent through the relay while moved, to replay directly
    /// to `destination` when coming back (#435).
    fn rerouted(
        &self,
        destination: SocketAddr,
        ecn: Option<EcnCodepoint>,
        src_ip: Option<IpAddr>,
        segment: &[u8],
    ) {
        #[cfg(test)]
        self.0.rerouted_total.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut kept) = self.0.rerouted.lock() {
            if kept.len() >= REPLAY {
                kept.pop_front();
            }
            kept.push_back(Rerouted {
                destination,
                // Sent again with QUIC's own ECN mark: without it QUIC
                // would take the acknowledged copy for a network that
                // clears marks and turn ECN off.
                ecn,
                src_ip,
                datagram: segment.to_vec(),
            });
        }
    }

    /// How many datagrams went through the relay while moved so far.
    #[cfg(test)]
    pub(crate) fn rerouted_total(&self) -> u64 {
        self.0.rerouted_total.load(Ordering::Acquire)
    }

    /// How many datagrams were sent again on coming back so far.
    #[cfg(test)]
    pub(crate) fn replayed(&self) -> u64 {
        self.0.replayed.load(Ordering::Acquire)
    }

    /// Back on the direct path: send the last datagrams that went to the
    /// relay again, directly (#435). While moved, the other side may not
    /// have been on the relay at all (it never moved), so they were lost;
    /// and while the path was gone QUIC doubled its wait before each
    /// resend, so without this the transfer stands still until its next
    /// resend, 10 seconds or more. These are QUIC's own packets, already
    /// encrypted: the other side takes a copy it has seen as a duplicate
    /// and drops it (RFC 9000, section 12.3).
    async fn replay(&self) {
        let kept = match self.0.rerouted.lock() {
            Ok(mut kept) => std::mem::take(&mut *kept),
            Err(_) => return,
        };
        let Some(socket) = self.0.socket.get() else {
            return;
        };
        let direct = self.direct().map(canonical);
        let mut poller = None;
        for r in &kept {
            // Only to the address watched now: one QUIC left meanwhile may
            // belong to someone else by now.
            if Some(canonical(r.destination)) != direct {
                continue;
            }
            let transmit = Transmit {
                destination: r.destination,
                ecn: r.ecn,
                contents: &r.datagram,
                segment_size: None,
                src_ip: r.src_ip,
            };
            // Best effort, briefly: a socket that stays full drops it, as
            // the network could, and QUIC's own resend still follows.
            let _ = tokio::time::timeout(REPLAY_WAIT, async {
                loop {
                    match socket.try_send(&transmit) {
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            let p = poller.get_or_insert_with(|| socket.clone().create_io_poller());
                            if std::future::poll_fn(|cx| p.as_mut().poll_writable(cx))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                        Ok(()) => {
                            self.0.replayed.fetch_add(1, Ordering::AcqRel);
                            return;
                        }
                        Err(_) => return,
                    }
                }
            })
            .await;
        }
    }

    /// Current explicit routing state.
    fn state(&self) -> PathState {
        self.0
            .routing
            .read()
            .map_or(PathState::Initial, |r| r.state)
    }

    /// Move onto the relay at `now`. What was kept from an earlier move
    /// is not sent again after this one.
    fn move_now(&self, now: u64) {
        if let Ok(mut kept) = self.0.rerouted.lock() {
            kept.clear();
        }
        self.0.moved_at.store(now, Ordering::Release);
        if let Ok(mut r) = self.0.routing.write() {
            r.state = match r.state {
                PathState::Direct(p) | PathState::DirectOnRelay(p) => PathState::DirectOnRelay(p),
                PathState::UpgradedDirect { peer, dcids }
                | PathState::UpgradedOnRelay { peer, dcids } => {
                    PathState::UpgradedOnRelay { peer, dcids }
                }
                other => other,
            };
        }
    }

    fn return_direct(&self) {
        if let Ok(mut r) = self.0.routing.write() {
            let was_moved = r.state.moved();
            r.state = match r.state {
                PathState::DirectOnRelay(p) => PathState::Direct(p),
                PathState::UpgradedOnRelay { peer, dcids } => {
                    PathState::UpgradedDirect { peer, dcids }
                }
                other => other,
            };
            if was_moved && !r.state.moved() {
                self.0.relay_gen.fetch_add(1, Ordering::AcqRel);
            }
        }
    }

    /// Track a Quinn-observed peer address migration onto `remote`.
    ///
    /// Design note (#32 Parts 2/3): if an upgraded (`UpgradedDirect`) QUIC
    /// client later undergoes a NAT rebind while the QUIC server keeps its
    /// address, `quinn-proto` migrates the server to the client's new address
    /// (`UpgradedDirect` -> `Direct(remote)`) and calls `update_rem_cid()` to
    /// rotate the server's outgoing DCID to a fresh CID not present in the
    /// client's frozen `MainDcids` snapshot. Because `quinn::Connection` does
    /// not expose per-connection local CIDs, the client discards packets
    /// carrying the rotated CID until `FALLBACK_SILENCE` (8 s) moves it to
    /// `UpgradedOnRelay`; full bidirectional relay recovery then completes
    /// within ~2 * `FALLBACK_SILENCE` (~16 s, well inside QUIC's 30 s idle
    /// timeout) once the server also moves to `DirectOnRelay` (`poll_relay`
    /// does not filter by `dcids`), and the transfer finishes over the relay.
    fn follow_direct(&self, remote: SocketAddr) {
        if let Ok(mut r) = self.0.routing.write() {
            r.state = match r.state {
                PathState::Initial | PathState::Direct(_) | PathState::UpgradedDirect { .. } => {
                    PathState::Direct(remote)
                }
                PathState::DirectOnRelay(_) | PathState::UpgradedOnRelay { .. } => {
                    PathState::DirectOnRelay(remote)
                }
                other => other,
            };
        }
    }

    /// Lock the socket into privacy mode (`relay_only`): only `RELAY_PEER`
    /// traffic is sent or received; direct UDP sends and receives are dropped
    /// silently so the device emits zero direct UDP packets (T6).
    pub(crate) fn set_relay_only(&self) {
        if let Ok(mut r) = self.0.routing.write() {
            r.state = PathState::RelayOnly;
        }
    }

    /// Mark a relayed connection as watching for a direct path to open (#32).
    pub(crate) fn start_relay(&self) {
        if let Ok(mut r) = self.0.routing.write()
            && r.state == PathState::Initial
        {
            r.state = PathState::Relay;
        }
    }

    /// Begin accepting incoming `main_conn` packets carrying one of `dcids`
    /// (received over the Ed25519-pinned TLS 1.3 direct probe) from `peer` as
    /// `RELAY_PEER` while keeping outgoing `RELAY_PEER` packets on the relay
    /// until the commit handshake finishes (#32).
    pub(crate) fn accept_direct_upgrade(&self, peer: SocketAddr, dcids: MainDcids) -> bool {
        let peer = canonical(peer);
        if is_relay(peer) || dcids.is_empty() {
            return false;
        }
        if let Ok(mut r) = self.0.routing.write()
            && r.state == PathState::Relay
        {
            r.state = PathState::RelayAcceptingDirect { peer, dcids };
            return true;
        }
        false
    }

    /// Revert [`Self::accept_direct_upgrade`] if the probe commit handshake
    /// fails, times out, or is cancelled before completing (#32).
    pub(crate) fn revert_direct_upgrade(&self, peer: SocketAddr) {
        let peer = canonical(peer);
        if let Ok(mut r) = self.0.routing.write()
            && matches!(r.state, PathState::RelayAcceptingDirect { peer: p, .. } if p == peer)
        {
            r.state = PathState::Relay;
        }
    }

    /// Complete `#32` migration onto `peer`: outgoing `RELAY_PEER` traffic
    /// goes directly to `peer`, and incoming `main_conn` short-header packets
    /// from `peer` carrying its authenticated `dcids` appear as `RELAY_PEER`.
    pub(crate) fn finish_direct_upgrade(&self, peer: SocketAddr) -> bool {
        let peer = canonical(peer);
        let upgraded = if let Ok(mut r) = self.0.routing.write()
            && let PathState::RelayAcceptingDirect { peer: p, dcids } = r.state
            && p == peer
        {
            r.state = PathState::UpgradedDirect { peer: p, dcids };
            self.0.relay_gen.fetch_add(1, Ordering::AcqRel);
            self.0.heard.store(self.now(), Ordering::Release);
            true
        } else {
            false
        };
        if upgraded && let Ok(mut kept) = self.0.rerouted.lock() {
            kept.clear();
        }
        upgraded
    }

    /// Monotonic relay generation incremented whenever the connection leaves
    /// the relay path (#32).
    pub(crate) fn relay_gen(&self) -> u64 {
        self.0.relay_gen.load(Ordering::Acquire)
    }

    /// The verified direct address a relayed connection migrated to, while it
    /// is actively carrying traffic directly (#32).
    #[cfg(test)]
    pub(crate) fn upgraded_peer(&self) -> Option<SocketAddr> {
        match self.state() {
            PathState::UpgradedDirect { peer, .. } => Some(peer),
            _ => None,
        }
    }

    /// Record the destination CID from an outgoing 1-RTT short-header packet
    /// addressed to `RELAY_PEER` (excluding stateless resets and Long Header
    /// packets). Because only our own Quinn endpoint produces these transmits
    /// and the bounded set is non-evicting once full, neither off-path UDP
    /// floods, untrusted relay frames, nor losing `State::Closed` connections
    /// can evict `main_conn`'s DCIDs (#32).
    fn record_relay_tx(&self, transmit: &Transmit) {
        let seg_len = transmit
            .segment_size
            .unwrap_or(transmit.contents.len())
            .max(1);
        let Some(seg) = transmit
            .contents
            .get(..seg_len.min(transmit.contents.len()))
        else {
            return;
        };
        if transmit.segment_size.is_none()
            && self
                .0
                .reset_tokens
                .as_ref()
                .is_some_and(|rt| rt.is_reset(seg))
        {
            return;
        }
        let Some(dcid) = short_header_dcid(seg) else {
            return;
        };
        if self.0.routing.read().is_ok_and(|r| {
            r.state == PathState::RelayOnly
                || r.relay_tx_dcids.contains(&dcid)
                || r.relay_tx_dcids.is_full()
        }) {
            return;
        }
        if let Ok(mut r) = self.0.routing.write()
            && r.state != PathState::RelayOnly
        {
            r.relay_tx_dcids.insert(dcid);
        }
    }

    /// Return the non-evicting set of outgoing 1-RTT destination CIDs this
    /// endpoint stamped onto packets addressed to `RELAY_PEER` (#32).
    pub(crate) fn relay_tx_dcids(&self) -> Option<MainDcids> {
        let r = self.0.routing.read().ok()?;
        (!r.relay_tx_dcids.is_empty()).then_some(r.relay_tx_dcids)
    }

    fn now(&self) -> u64 {
        u64::try_from(self.0.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn record_heard(&self) {
        self.0.heard.store(self.now(), Ordering::Release);
    }

    fn direct(&self) -> Option<SocketAddr> {
        self.state().direct()
    }

    /// Decide how [`PathSocket::send_one`] should route an outgoing datagram.
    fn route_send(&self, destination: SocketAddr, ipv6: bool) -> SendRoute {
        let (state, relay_gen) = self
            .0
            .routing
            .read()
            .map_or((PathState::Initial, 0), |r| (r.state, self.relay_gen()));
        if is_relay(destination) {
            match state {
                PathState::UpgradedDirect { peer, .. } => {
                    SendRoute::RewriteDirect(in_family(peer, ipv6))
                }
                PathState::UpgradedOnRelay { peer, .. } => SendRoute::RelayAndRecord {
                    replay_dest: in_family(peer, ipv6),
                    keep_src_ip: false,
                    relay_gen,
                },
                PathState::Initial
                | PathState::RelayOnly
                | PathState::Direct(_)
                | PathState::DirectOnRelay(_)
                | PathState::Relay
                | PathState::RelayAcceptingDirect { .. } => SendRoute::Relay { relay_gen },
            }
        } else if state == PathState::RelayOnly {
            SendRoute::Drop
        } else if let PathState::DirectOnRelay(p) = state
            && canonical(destination) == canonical(p)
        {
            SendRoute::RelayAndRecord {
                replay_dest: destination,
                keep_src_ip: true,
                relay_gen,
            }
        } else {
            SendRoute::Direct
        }
    }

    /// The address datagrams from the relay appear to come from: the
    /// watched direct address once a direct watch runs, whether or not this
    /// side moved, so that QUIC never sees a second address for the other
    /// device (quinn drops a client's packets from one and migrates a
    /// server to it); otherwise the stand-in.
    fn relay_source(&self) -> SocketAddr {
        self.state().relay_source()
    }

    /// Process datagrams just received on the real UDP socket: update `heard`
    /// for `#185` fallback, and rewrite migrated `main_conn` short-header
    /// packets (matching the authenticated `dcids` embedded in `PathState`)
    /// from `peer` to `RELAY_PEER`, splitting any mixed UDP GRO batch safely
    /// (#32).
    fn on_inner_recv(
        &self,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
        count: usize,
        ipv6: bool,
    ) -> usize {
        let cap = bufs.len().min(meta.len());
        let count = count.min(cap);
        if count == 0 {
            return 0;
        }
        let state = self.state();
        match state {
            PathState::Initial | PathState::Relay => count,
            PathState::RelayOnly => 0,
            PathState::Direct(direct) | PathState::DirectOnRelay(direct) => {
                let direct_canon = canonical(direct);
                if meta
                    .get(..count)
                    .is_some_and(|ms| ms.iter().any(|m| canonical(m.addr) == direct_canon))
                {
                    self.record_heard();
                }
                count
            }
            PathState::RelayAcceptingDirect { peer, dcids }
            | PathState::UpgradedDirect { peer, dcids }
            | PathState::UpgradedOnRelay { peer, dcids } => {
                let prefer_probe_if_full = matches!(state, PathState::RelayAcceptingDirect { .. });
                let peer_canon = canonical(peer);
                let relay_addr = in_family(RELAY_PEER, ipv6);
                let is_main = |seg: &[u8]| -> bool {
                    short_header_dcid(seg).is_some_and(|d| dcids.contains(&d))
                };
                let mut out_count = count;
                let mut heard_main = false;

                for i in 0..count {
                    let Some(orig_meta) = meta.get(i).copied() else {
                        continue;
                    };
                    if canonical(orig_meta.addr) != peer_canon {
                        continue;
                    }
                    let (len, stride) = match bufs.get(i) {
                        Some(buf) => {
                            let len = orig_meta.len.min(buf.as_ref().len());
                            (len, orig_meta.stride.max(1))
                        }
                        None => continue,
                    };
                    if len == 0 {
                        continue;
                    }

                    enum BatchClass {
                        AllMain,
                        NoMain,
                        Mixed {
                            main_bytes: Vec<u8>,
                            main_count: usize,
                            other_bytes: Vec<u8>,
                            other_count: usize,
                        },
                    }
                    let class = {
                        let Some(slice) = bufs.get(i).and_then(|b| b.as_ref().get(..len)) else {
                            continue;
                        };
                        if len <= stride {
                            if is_main(slice) {
                                BatchClass::AllMain
                            } else {
                                BatchClass::NoMain
                            }
                        } else {
                            let mut has_main = false;
                            let mut has_other = false;
                            for seg in gro_segments(slice, stride) {
                                if is_main(seg) {
                                    has_main = true;
                                } else {
                                    has_other = true;
                                }
                            }
                            if has_main && !has_other {
                                BatchClass::AllMain
                            } else if !has_main {
                                BatchClass::NoMain
                            } else {
                                let mut main_bytes = Vec::with_capacity(len);
                                let mut main_count = 0usize;
                                let mut other_bytes = Vec::with_capacity(len);
                                let mut other_count = 0usize;
                                for seg in gro_segments(slice, stride) {
                                    if is_main(seg) {
                                        main_bytes.extend_from_slice(seg);
                                        main_count = main_count.saturating_add(1);
                                    } else {
                                        other_bytes.extend_from_slice(seg);
                                        other_count = other_count.saturating_add(1);
                                    }
                                }
                                BatchClass::Mixed {
                                    main_bytes,
                                    main_count,
                                    other_bytes,
                                    other_count,
                                }
                            }
                        }
                    };

                    match class {
                        BatchClass::NoMain => {}
                        BatchClass::AllMain => {
                            if let Some(m) = meta.get_mut(i) {
                                m.addr = relay_addr;
                                m.dst_ip = None;
                            }
                            heard_main = true;
                        }
                        BatchClass::Mixed {
                            main_bytes,
                            main_count,
                            other_bytes,
                            other_count,
                        } => {
                            let main_meta = RecvMeta {
                                addr: relay_addr,
                                len: main_bytes.len(),
                                stride: if main_count <= 1 {
                                    main_bytes.len()
                                } else {
                                    stride
                                },
                                ecn: orig_meta.ecn,
                                dst_ip: None,
                            };
                            let other_meta = RecvMeta {
                                addr: orig_meta.addr,
                                len: other_bytes.len(),
                                stride: if other_count <= 1 {
                                    other_bytes.len()
                                } else {
                                    stride
                                },
                                ecn: orig_meta.ecn,
                                dst_ip: orig_meta.dst_ip,
                            };
                            let can_split = out_count < cap
                                && bufs
                                    .get(out_count)
                                    .is_some_and(|b| b.as_ref().len() >= other_bytes.len());
                            if can_split {
                                if let Some(dst) = bufs
                                    .get_mut(i)
                                    .and_then(|b| b.as_mut().get_mut(..main_bytes.len()))
                                {
                                    dst.copy_from_slice(&main_bytes);
                                }
                                if let Some(m) = meta.get_mut(i) {
                                    *m = main_meta;
                                }
                                if let Some(dst) = bufs
                                    .get_mut(out_count)
                                    .and_then(|b| b.as_mut().get_mut(..other_bytes.len()))
                                {
                                    dst.copy_from_slice(&other_bytes);
                                }
                                if let Some(m) = meta.get_mut(out_count) {
                                    *m = other_meta;
                                }
                                out_count = out_count.saturating_add(1);
                                heard_main = true;
                            } else if prefer_probe_if_full {
                                // Preserve probe control packets during sync;
                                // QUIC retransmits any dropped main packet.
                                if let Some(dst) = bufs
                                    .get_mut(i)
                                    .and_then(|b| b.as_mut().get_mut(..other_bytes.len()))
                                {
                                    dst.copy_from_slice(&other_bytes);
                                }
                                if let Some(m) = meta.get_mut(i) {
                                    *m = other_meta;
                                }
                            } else {
                                if let Some(dst) = bufs
                                    .get_mut(i)
                                    .and_then(|b| b.as_mut().get_mut(..main_bytes.len()))
                                {
                                    dst.copy_from_slice(&main_bytes);
                                }
                                if let Some(m) = meta.get_mut(i) {
                                    *m = main_meta;
                                }
                                heard_main = true;
                            }
                        }
                    }
                }

                if heard_main {
                    self.record_heard();
                }
                out_count
            }
        }
    }

    /// Whether the connection currently goes through the relay.
    pub fn moved(&self) -> bool {
        self.state().moved()
    }

    /// Set the watched direct address directly, for unit tests.
    #[cfg(test)]
    pub(crate) fn set_direct(&self, peer: SocketAddr) {
        if let Ok(mut r) = self.0.routing.write() {
            r.state = match r.state {
                PathState::DirectOnRelay(_) => PathState::DirectOnRelay(peer),
                _ => PathState::Direct(peer),
            };
        }
    }

    /// Say whether the connection is on the relay, as a watch would.
    #[cfg(test)]
    pub(crate) fn set_moved(&self, moved: bool) {
        if let Ok(mut r) = self.0.routing.write() {
            let was_moved = r.state.moved();
            r.state = match (r.state, moved) {
                (PathState::Initial, true) => PathState::Relay,
                (PathState::Relay, false) => PathState::Initial,
                (PathState::Direct(p), true) => PathState::DirectOnRelay(p),
                (PathState::DirectOnRelay(p), false) => PathState::Direct(p),
                (PathState::UpgradedDirect { peer, dcids }, true) => {
                    PathState::UpgradedOnRelay { peer, dcids }
                }
                (PathState::UpgradedOnRelay { peer, dcids }, false) => {
                    PathState::UpgradedDirect { peer, dcids }
                }
                (other, _) => other,
            };
            if was_moved && !r.state.moved() {
                self.0.relay_gen.fetch_add(1, Ordering::AcqRel);
            }
        }
    }

    /// Watch the direct (or relay-upgraded) connection `conn` until it closes.
    /// Once nothing came from its direct address for `silence`, send its
    /// datagrams through the relay instead and open `gate`; as soon as
    /// something comes from the direct address again (the other side never
    /// moved, or was only paused), send directly again. Once both sides moved,
    /// nothing goes to the direct address any more, so the connection stays on
    /// the relay. For a connection that started direct, the address follows
    /// QUIC's, so a peer whose NAT mapping changed is not taken for a silent
    /// one.
    pub async fn watch(
        &self,
        conn: quinn::Connection,
        gate: crate::relay::Gate,
        silence: Duration,
    ) {
        self.watch_with(conn, gate, silence, None).await;
    }

    /// Like [`Fallback::watch`], also moving onto the relay at once when
    /// `network_change` signals that the system's active network changed
    /// (decision 0018, step 3). Should the direct path still carry packets,
    /// the next datagram heard after `LATE` brings the connection back.
    pub async fn watch_with(
        &self,
        conn: quinn::Connection,
        gate: crate::relay::Gate,
        silence: Duration,
        network_change: Option<NetworkChange>,
    ) {
        let changes = network_change.as_ref().map(NetworkChange::subscribe);
        self.watch_subscribed(conn, gate, silence, changes).await;
    }

    async fn watch_subscribed(
        &self,
        conn: quinn::Connection,
        gate: crate::relay::Gate,
        silence: Duration,
        mut changes: Option<tokio::sync::watch::Receiver<u64>>,
    ) {
        let silence = u64::try_from(silence.as_millis()).unwrap_or(u64::MAX);
        let mut tick = tokio::time::interval(WATCH_TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last = self.now();
        loop {
            let changed = async {
                match changes.as_mut() {
                    Some(rx) => rx.changed().await.is_ok(),
                    None => std::future::pending().await,
                }
            };
            let network_changed = tokio::select! {
                biased;
                _ = tick.tick() => false,
                ok = changed => {
                    if !ok {
                        changes = None;
                        continue;
                    }
                    true
                }
            };
            if conn.close_reason().is_some() {
                return;
            }
            let now = self.now();
            let remote = conn.remote_address();
            if network_changed {
                if (!is_relay(remote) || self.direct().is_some()) && !self.0.relay.is_closed() {
                    if !self.moved() {
                        if !is_relay(remote) && self.direct() != Some(remote) {
                            self.follow_direct(remote);
                        }
                        self.move_now(now);
                        gate.open();
                    } else {
                        self.0.moved_at.store(now, Ordering::Release);
                    }
                }
                continue;
            }
            let seen = Seen {
                now,
                last_tick: last,
                remote,
                direct: self.direct(),
                heard: self.0.heard.load(Ordering::Acquire),
                moved: self.moved(),
                moved_at: self.0.moved_at.load(Ordering::Acquire),
                link: !self.0.relay.is_closed(),
            };
            last = now;
            match step(&seen, silence) {
                Step::Wait => {}
                Step::Follow(remote) => {
                    self.follow_direct(remote);
                    if self.0.watching_closing.load(Ordering::Acquire) {
                        self.watch_closing(remote);
                    }
                    self.0.heard.store(now, Ordering::Release);
                }
                Step::Recount(heard) => self.0.heard.store(heard, Ordering::Release),
                Step::Move => {
                    // Mark the move before the link can deliver anything;
                    // outgoing datagrams wait in the queue until it is up.
                    self.move_now(now);
                    gate.open();
                }
                // The relay link closes itself once it has been idle.
                Step::Back => {
                    self.return_direct();
                    // Holds this loop for at most REPLAY × REPLAY_WAIT
                    // (0.4 s), well inside a tick's worth of slack; the
                    // next tick checks the close and the address as usual.
                    self.replay().await;
                }
            }
        }
    }
}

/// Tells [`Fallback::watch_with`] that the system's active network changed
/// (decision 0018, step 3), so a direct connection moves onto the relay at
/// once instead of waiting out [`FALLBACK_SILENCE`]. Cloning shares the
/// signal.
#[derive(Debug, Clone)]
pub struct NetworkChange(tokio::sync::watch::Sender<u64>);

impl Default for NetworkChange {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkChange {
    /// Create an unnotified signal.
    pub fn new() -> Self {
        Self(tokio::sync::watch::channel(0).0)
    }

    /// Signal that the active network changed.
    pub fn notify(&self) {
        self.0.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub(crate) fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        let mut rx = self.0.subscribe();
        rx.mark_unchanged();
        rx
    }
}

/// A datagram sent through the relay while moved, kept to send again.
#[derive(Debug)]
struct Rerouted {
    destination: SocketAddr,
    ecn: Option<EcnCodepoint>,
    src_ip: Option<IpAddr>,
    datagram: Vec<u8>,
}

/// After this device's own pause, how long it waits for the other side
/// before moving: short, since the other side's QUIC idle timer kept
/// running meanwhile.
const AFTER_PAUSE: u64 = 2_000;

/// How long after a move a datagram from the direct address can still be
/// one that was on its way before: it does not bring the side back.
const LATE: u64 = 500;

/// What [`Fallback::watch`] sees at one tick, times in milliseconds.
#[derive(Debug, Clone, Copy)]
struct Seen {
    now: u64,
    last_tick: u64,
    /// QUIC's remote address for the connection.
    remote: SocketAddr,
    /// The address watched so far.
    direct: Option<SocketAddr>,
    heard: u64,
    moved: bool,
    moved_at: u64,
    /// Whether the relay link still runs.
    link: bool,
}

/// What one tick decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Wait,
    /// Watch this address from now on (the first tick, or QUIC moved).
    Follow(SocketAddr),
    /// This device was paused: count the silence from this time instead.
    Recount(u64),
    Move,
    Back,
}

fn step(s: &Seen, silence: u64) -> Step {
    if s.direct != Some(s.remote) && !is_relay(s.remote) {
        return Step::Follow(s.remote);
    }
    if s.direct.is_none() {
        return Step::Wait;
    }
    let paused = u64::try_from(WATCH_TICK.saturating_add(PAUSED).as_millis()).unwrap_or(u64::MAX);
    if !s.link {
        // Nothing would carry the connection on the relay: the direct
        // path is the only chance left.
        return if s.moved { Step::Back } else { Step::Wait };
    }
    if s.moved {
        // A datagram that was already on its way when the side moved does
        // not show the direct path working again.
        return if s.heard > s.moved_at.saturating_add(LATE) {
            Step::Back
        } else {
            Step::Wait
        };
    }
    if s.now.saturating_sub(s.last_tick) >= paused {
        // The quiet was this device's own, not the path's.
        let from = s.now.saturating_sub(silence.saturating_sub(AFTER_PAUSE));
        return Step::Recount(from.max(s.heard));
    }
    if s.now.saturating_sub(s.heard) >= silence {
        Step::Move
    } else {
        Step::Wait
    }
}

/// A background path task ([`Fallback::watch`] or relay-to-direct migration)
/// that runs until dropped.
#[derive(Debug)]
pub struct Watch(tokio::task::JoinHandle<()>);

impl Watch {
    /// Run `fallback.watch(conn, gate, silence)` in the background.
    pub fn spawn(
        fallback: &Fallback,
        conn: quinn::Connection,
        gate: crate::relay::Gate,
        silence: Duration,
    ) -> Self {
        Self::spawn_with(fallback, conn, gate, silence, None)
    }

    /// Run `fallback.watch_with(conn, gate, silence, network_change)` in the
    /// background.
    pub fn spawn_with(
        fallback: &Fallback,
        conn: quinn::Connection,
        gate: crate::relay::Gate,
        silence: Duration,
        network_change: Option<NetworkChange>,
    ) -> Self {
        let fallback = fallback.clone();
        // Subscribe before spawning so a `notify()` called immediately after
        // `spawn_with` returns is never missed.
        let changes = network_change.as_ref().map(NetworkChange::subscribe);
        Self(tokio::spawn(async move {
            fallback
                .watch_subscribed(conn, gate, silence, changes)
                .await;
        }))
    }

    /// Wrap a background migration/watch task handle so it aborts on drop.
    pub(crate) fn from_handle(handle: tokio::task::JoinHandle<()>) -> Self {
        Self(handle)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A UDP socket that also reaches the other device through the relay.
#[derive(Debug)]
pub struct PathSocket {
    inner: Arc<dyn AsyncUdpSocket>,
    to_relay: mpsc::Sender<Vec<u8>>,
    outgoing_gens: OutgoingGens,
    from_relay: Mutex<mpsc::Receiver<Vec<u8>>>,
    fallback: Fallback,
    /// Whether `inner` is an IPv6 (dual-stack) socket, so that datagrams
    /// from the relay carry a source address in its family.
    ipv6: bool,
}

#[derive(Debug)]
struct ReadyPoller;

impl UdpPoller for ReadyPoller {
    fn poll_writable(self: Pin<&mut Self>, _cx: &mut Context) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl PathSocket {
    /// Wrap `inner` without stateless-reset token tracking, for unit tests.
    #[cfg(test)]
    pub(crate) fn new(inner: Arc<dyn AsyncUdpSocket>) -> (Arc<Self>, RelayPipes, Fallback) {
        Self::build(inner, None, false)
    }

    #[cfg(test)]
    pub(crate) fn with_reset_tokens(
        inner: Arc<dyn AsyncUdpSocket>,
        reset_tokens: Arc<ResetTokens>,
    ) -> (Arc<Self>, RelayPipes, Fallback) {
        Self::build(inner, Some(reset_tokens), false)
    }

    pub(crate) fn with_options(
        inner: Arc<dyn AsyncUdpSocket>,
        reset_tokens: Arc<ResetTokens>,
        relay_only: bool,
    ) -> (Arc<Self>, RelayPipes, Fallback) {
        Self::build(inner, Some(reset_tokens), relay_only)
    }

    fn build(
        inner: Arc<dyn AsyncUdpSocket>,
        reset_tokens: Option<Arc<ResetTokens>>,
        relay_only: bool,
    ) -> (Arc<Self>, RelayPipes, Fallback) {
        let (to_relay, outgoing) = mpsc::channel(QUEUE);
        let (incoming, from_relay) = mpsc::channel(QUEUE);
        let outgoing_gens = Arc::new(Mutex::new(None));
        let fallback = Fallback::with_options(to_relay.clone(), reset_tokens, relay_only);
        let _ = fallback.0.socket.set(inner.clone());
        let ipv6 = inner.local_addr().is_ok_and(|a| a.is_ipv6());
        (
            Arc::new(Self {
                inner,
                to_relay,
                outgoing_gens: outgoing_gens.clone(),
                from_relay: Mutex::new(from_relay),
                fallback: fallback.clone(),
                ipv6,
            }),
            RelayPipes {
                outgoing,
                incoming,
                outgoing_gens: Some(outgoing_gens),
            },
            fallback,
        )
    }

    fn send_one(&self, transmit: &Transmit, record_rerouted: bool) -> io::Result<()> {
        match self.fallback.route_send(transmit.destination, self.ipv6) {
            SendRoute::Drop => Ok(()),
            SendRoute::Direct => self.inner.try_send(transmit),
            SendRoute::Relay { relay_gen } => {
                self.fallback.record_relay_tx(transmit);
                self.relay_send(transmit, relay_gen);
                Ok(())
            }
            SendRoute::RelayAndRecord {
                replay_dest,
                keep_src_ip,
                relay_gen,
            } => {
                self.relay_send(transmit, relay_gen);
                if record_rerouted {
                    let size = transmit
                        .segment_size
                        .unwrap_or(transmit.contents.len())
                        .max(1);
                    let src_ip = if keep_src_ip { transmit.src_ip } else { None };
                    for segment in transmit.contents.chunks(size) {
                        self.fallback
                            .rerouted(replay_dest, transmit.ecn, src_ip, segment);
                    }
                }
                Ok(())
            }
            SendRoute::RewriteDirect(target) => {
                let rewritten = Transmit {
                    destination: target,
                    ecn: transmit.ecn,
                    contents: transmit.contents,
                    segment_size: transmit.segment_size,
                    src_ip: None,
                };
                self.inner.try_send(&rewritten)
            }
        }
    }

    fn relay_send(&self, transmit: &Transmit, generation: u64) {
        let size = transmit
            .segment_size
            .unwrap_or(transmit.contents.len())
            .max(1);
        for segment in transmit.contents.chunks(size) {
            // A full queue or a missing relay drops the datagram, as a busy
            // network would; QUIC retransmits. Hold `outgoing_gens` across the
            // non-blocking enqueue so `recv_outgoing` observes FIFO parity (#32).
            if let Ok(mut slot) = self.outgoing_gens.lock()
                && self.to_relay.try_send(segment.to_vec()).is_ok()
                && let Some(gens) = slot.as_mut()
            {
                gens.push_back(generation);
            }
        }
    }

    fn poll_relay(
        &self,
        cx: &mut Context,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<usize> {
        let Ok(mut rx) = self.from_relay.lock() else {
            return Poll::Pending;
        };
        loop {
            match rx.poll_recv(cx) {
                Poll::Ready(Some(datagram)) => {
                    let (Some(buf), Some(m)) = (bufs.first_mut(), meta.first_mut()) else {
                        return Poll::Pending;
                    };
                    if datagram.len() > buf.len() {
                        // Larger than QUIC can take: drop it and look again.
                        continue;
                    }
                    if let Some(dst) = buf.get_mut(..datagram.len()) {
                        dst.copy_from_slice(&datagram);
                    }
                    *m = RecvMeta {
                        addr: in_family(self.fallback.relay_source(), self.ipv6),
                        len: datagram.len(),
                        stride: datagram.len(),
                        ecn: None,
                        dst_ip: None,
                    };
                    return Poll::Ready(1);
                }
                // No relay link (any more): only the direct path is left.
                Poll::Ready(None) | Poll::Pending => return Poll::Pending,
            }
        }
    }
}

impl AsyncUdpSocket for PathSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        if self.fallback.state() == PathState::RelayOnly {
            return Box::pin(ReadyPoller);
        }
        self.inner.clone().create_io_poller()
    }

    fn try_send(&self, transmit: &Transmit) -> io::Result<()> {
        if let Some(saved) = self.fallback.on_send(transmit) {
            // Post-drain packet after `close_stopped` (#512): answer with
            // the saved `CONNECTION_CLOSE` instead of a stateless reset
            // (RFC 9000, section 10.2.1), or drop the reset if none fits.
            if let Some(contents) = saved {
                let replacement = Transmit {
                    destination: transmit.destination,
                    ecn: None,
                    contents: &contents,
                    segment_size: None,
                    src_ip: transmit.src_ip,
                };
                self.send_one(&replacement, false)?;
                self.fallback.record_close_replay_sent(transmit.destination);
                return Ok(());
            }
            return Ok(());
        }
        self.send_one(transmit, true)
    }

    fn poll_recv(
        &self,
        cx: &mut Context,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        // Bound consecutive discarded UDP batches so Quinn's `EndpointDriver`
        // always returns to service `handle_events()`, release
        // `EndpointInner::state`, and yield fairly to Tokio instead of
        // spinning forever (T6, #32).
        const MAX_DROPPED_BATCHES: usize = 8;
        let mut dropped = 0usize;
        loop {
            if let Poll::Ready(n) = self.poll_relay(cx, bufs, meta) {
                return Poll::Ready(Ok(n));
            }
            // `PathState::RelayOnly` is terminal (T6): skip `self.inner`
            // altogether so an unsolicited UDP flood cannot spin
            // `EndpointDriver` under `EndpointInner::state` and an OS error on
            // the unused local UDP socket (e.g., `ENETDOWN`) cannot terminate
            // the relay-only endpoint. `self.poll_relay` already registered
            // `cx`'s waker on `from_relay`.
            if self.fallback.state() == PathState::RelayOnly {
                return Poll::Pending;
            }
            match self.inner.poll_recv(cx, bufs, meta) {
                Poll::Ready(Ok(n)) => {
                    let out = self.fallback.on_inner_recv(bufs, meta, n, self.ipv6);
                    if out == 0 && n > 0 {
                        dropped = dropped.saturating_add(1);
                        if dropped >= MAX_DROPPED_BATCHES {
                            cx.waker().wake_by_ref();
                            return Poll::Pending;
                        }
                        continue;
                    }
                    return Poll::Ready(Ok(out));
                }
                other => return other,
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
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

/// Internal hooks for `fuzz/fuzz_targets/path_migration.rs` (#844).
///
/// Gated behind the non-default `fuzzing` feature so the production API and
/// default coverage footprint stay unchanged.
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
#[allow(
    missing_docs,
    reason = "Feature-gated fuzz hooks, not public API (#844)."
)]
pub mod fuzzing {
    use super::*;

    pub use quinn::udp::{EcnCodepoint, RecvMeta};

    /// Mirror of `PathState` for driving `Fallback::on_inner_recv` across all
    /// routing states from an external fuzz harness.
    #[derive(Debug, Clone)]
    pub enum FuzzPathState {
        Initial,
        RelayOnly,
        Direct(SocketAddr),
        DirectOnRelay(SocketAddr),
        Relay,
        RelayAcceptingDirect {
            peer: SocketAddr,
            dcids: Vec<[u8; QUIC_CID_LEN]>,
        },
        UpgradedDirect {
            peer: SocketAddr,
            dcids: Vec<[u8; QUIC_CID_LEN]>,
        },
        UpgradedOnRelay {
            peer: SocketAddr,
            dcids: Vec<[u8; QUIC_CID_LEN]>,
        },
    }

    /// Build a bounded non-evicting `MainDcids` set from `slice` and return its
    /// retained entries so the harness can assert exact DCID-matching invariants.
    pub fn build_main_dcids(slice: &[[u8; QUIC_CID_LEN]]) -> Vec<[u8; QUIC_CID_LEN]> {
        let mut set = MainDcids::empty();
        for &id in slice {
            let was_present = set.contains(&id);
            let was_full = set.is_full();
            let inserted = set.insert(id);
            if was_present || was_full {
                debug_assert!(!inserted);
            } else {
                debug_assert!(inserted);
                debug_assert!(set.contains(&id));
            }
        }
        set.as_slice().to_vec()
    }

    /// Run `Fallback::on_inner_recv` in `state` and return `(out_count, heard,
    /// accepted_dcids)` so the fuzz target can assert all routing and privacy
    /// invariants.
    pub fn run_on_inner_recv(
        state: FuzzPathState,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
        count: usize,
        ipv6: bool,
    ) -> (usize, bool, Vec<[u8; QUIC_CID_LEN]>) {
        let (tx, _rx) = mpsc::channel(1);
        let relay_only = matches!(state, FuzzPathState::RelayOnly);
        let fb = Fallback::with_options(tx, None, relay_only);

        let build_dcids = |ids: &[[u8; QUIC_CID_LEN]]| -> MainDcids {
            let mut set = MainDcids::empty();
            for &id in ids {
                set.insert(id);
            }
            set
        };

        let mut accepted = Vec::new();
        let target_state = match state {
            FuzzPathState::Initial => PathState::Initial,
            FuzzPathState::RelayOnly => PathState::RelayOnly,
            FuzzPathState::Direct(peer) => PathState::Direct(peer),
            FuzzPathState::DirectOnRelay(peer) => PathState::DirectOnRelay(peer),
            FuzzPathState::Relay => PathState::Relay,
            FuzzPathState::RelayAcceptingDirect { peer, dcids } => {
                let set = build_dcids(&dcids);
                accepted = set.as_slice().to_vec();
                PathState::RelayAcceptingDirect { peer, dcids: set }
            }
            FuzzPathState::UpgradedDirect { peer, dcids } => {
                let set = build_dcids(&dcids);
                accepted = set.as_slice().to_vec();
                PathState::UpgradedDirect { peer, dcids: set }
            }
            FuzzPathState::UpgradedOnRelay { peer, dcids } => {
                let set = build_dcids(&dcids);
                accepted = set.as_slice().to_vec();
                PathState::UpgradedOnRelay { peer, dcids: set }
            }
        };

        if let Ok(mut r) = fb.0.routing.write() {
            r.state = target_state;
        }
        fb.0.heard.store(u64::MAX, Ordering::Release);
        let out = fb.on_inner_recv(bufs, meta, count, ipv6);
        let heard = fb.0.heard.load(Ordering::Acquire) != u64::MAX;
        (out, heard, accepted)
    }
}

#[cfg(test)]
#[allow(clippy::panic, clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const A: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 7), 4000));
    const B: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 8), 4001));
    const SILENCE: u64 = 8_000;

    fn seen() -> Seen {
        Seen {
            now: 20_000,
            last_tick: 19_500,
            remote: A,
            direct: Some(A),
            heard: 19_000,
            moved: false,
            moved_at: 0,
            link: true,
        }
    }

    #[test]
    fn the_first_tick_follows_quic() {
        let s = Seen {
            direct: None,
            ..seen()
        };
        assert_eq!(step(&s, SILENCE), Step::Follow(A));
    }

    /// A peer whose NAT mapping changed is followed, not taken for a
    /// silent one (#185 review); also while moved.
    #[test]
    fn a_new_address_is_followed() {
        for moved in [false, true] {
            let s = Seen {
                remote: B,
                heard: 0,
                moved,
                ..seen()
            };
            assert_eq!(step(&s, SILENCE), Step::Follow(B));
        }
        // QUIC never sees the stand-in once a watch runs; if it did, the
        // watched address stays.
        let s = Seen {
            remote: RELAY_PEER,
            ..seen()
        };
        assert_eq!(step(&s, SILENCE), Step::Wait);
    }

    /// #403: a moved connection's datagrams go to the relay, and the
    /// direct address counts as heard, whichever family a platform reports
    /// the address in.
    #[tokio::test]
    async fn a_moved_address_matches_in_either_family() {
        let (tx, _rx) = mpsc::channel(1);
        let f = Fallback::new(tx);
        f.set_direct(in_family(A, true));
        f.set_moved(true);
        assert!(matches!(
            f.route_send(A, false),
            SendRoute::RelayAndRecord { .. }
        ));
        assert!(matches!(
            f.route_send(in_family(A, true), true),
            SendRoute::RelayAndRecord { .. }
        ));
        assert_eq!(f.route_send(B, false), SendRoute::Direct);
        let mut raw = [0u8; 4];
        let mut bufs = [IoSliceMut::new(&mut raw)];
        let mut meta = [RecvMeta {
            addr: A,
            len: 1,
            stride: 1,
            ecn: None,
            dst_ip: None,
        }];
        f.0.heard.store(0, Ordering::Release);
        tokio::time::sleep(Duration::from_millis(5)).await;
        assert_eq!(f.on_inner_recv(&mut bufs, &mut meta, 1, false), 1);
        assert!(f.0.heard.load(Ordering::Acquire) > 0);
    }

    /// #435: coming back sends the last [`REPLAY`] datagrams that went to
    /// the relay again, directly, one segment each, and only once; what
    /// went directly or to the stand-in is not kept.
    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn coming_back_sends_the_last_rerouted_datagrams_again() {
        let peer = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let to = peer.local_addr().unwrap();
        let own = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let inner = quinn::default_runtime()
            .unwrap()
            .wrap_udp_socket(own)
            .unwrap();
        let (socket, _pipes, f) = PathSocket::new(inner);
        // A new socket is not known to be writable until polled.
        let mut poller = socket.clone().create_io_poller();
        std::future::poll_fn(|cx| poller.as_mut().poll_writable(cx))
            .await
            .unwrap();
        f.set_direct(to);
        let send = |contents: &[u8], segment_size: Option<usize>, destination| {
            socket
                .try_send(&Transmit {
                    destination,
                    ecn: None,
                    contents,
                    segment_size,
                    src_ip: None,
                })
                .unwrap();
        };
        let mut buf = [0u8; 16];
        let mut recv = || {
            let n = peer.recv(&mut buf).ok()?;
            buf.get(..n).map(<[u8]>::to_vec)
        };
        // Direct, before the move: sent, not kept.
        send(b"d", None, to);
        assert_eq!(recv().as_deref(), Some(&b"d"[..]));
        f.set_moved(true);
        send(b"1", None, to);
        send(b"2", None, to);
        send(b"r", None, RELAY_PEER);
        // Two segments in one transmit, as with GSO.
        send(b"3a3b", Some(2), to);
        send(b"4", None, to);
        send(b"5", None, to);
        assert_eq!(recv(), None, "a moved side sent directly");
        f.set_moved(false);
        f.replay().await;
        let mut again = Vec::new();
        while let Some(d) = recv() {
            again.push(d);
        }
        assert_eq!(again, [&b"3a"[..], b"3b", b"4", b"5"]);
        assert_eq!(f.replayed(), 4);
        f.replay().await;
        assert_eq!(recv(), None, "sent again twice");

        // A new move forgets what an earlier one kept.
        f.move_now(1);
        send(b"6", None, to);
        f.move_now(2);
        send(b"7", None, to);
        f.set_moved(false);
        f.replay().await;
        assert_eq!(recv().as_deref(), Some(&b"7"[..]));
        assert_eq!(recv(), None, "kept from an earlier move");

        // Kept for an address QUIC has left since: not sent there.
        let other = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        other
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        f.move_now(3);
        send(b"8", None, to);
        f.set_direct(other.local_addr().unwrap());
        f.set_moved(false);
        f.replay().await;
        assert_eq!(recv(), None, "sent again to an address left");
        let mut b = [0u8; 4];
        assert!(other.recv(&mut b).is_err(), "sent to the new address");
        assert_eq!(f.replayed(), 5);
    }

    /// #403: on a dual-stack socket QUIC reports the stand-in as an
    /// IPv4-mapped address; it is still the stand-in, not a new address.
    #[test]
    fn the_mapped_stand_in_is_the_relay() {
        let mapped = in_family(RELAY_PEER, true);
        assert!(mapped.is_ipv6());
        assert!(is_relay(RELAY_PEER) && is_relay(mapped));
        assert!(!is_relay(A) && !is_relay(in_family(A, true)));
        assert_eq!(canonical(mapped), RELAY_PEER);
        assert_eq!(in_family(RELAY_PEER, false), RELAY_PEER);
        let v6 = SocketAddr::new(
            std::net::Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into(),
            9,
        );
        assert_eq!(in_family(v6, true), v6);
        assert_eq!(canonical(v6), v6);
        let s = Seen {
            remote: mapped,
            direct: Some(in_family(A, true)),
            ..seen()
        };
        assert_eq!(step(&s, SILENCE), Step::Wait);
    }

    #[test]
    fn it_moves_only_after_the_whole_silence() {
        let just_short = Seen {
            heard: 20_000 - SILENCE + 1,
            ..seen()
        };
        assert_eq!(step(&just_short, SILENCE), Step::Wait);
        let quiet = Seen {
            heard: 20_000 - SILENCE,
            ..seen()
        };
        assert_eq!(step(&quiet, SILENCE), Step::Move);
    }

    /// A late tick means this device was paused: its silence is not the
    /// path's, so it waits a little more instead of moving at once
    /// (#185 review).
    #[test]
    fn a_pause_of_its_own_is_not_silence() {
        let late = Seen {
            last_tick: 20_000 - 2_500,
            heard: 0,
            ..seen()
        };
        let Step::Recount(heard) = step(&late, SILENCE) else {
            panic!("a late tick moved");
        };
        assert_eq!(heard, 20_000 - SILENCE + AFTER_PAUSE);
        let later = Seen {
            now: 20_000 + AFTER_PAUSE,
            last_tick: 20_000 + AFTER_PAUSE - 500,
            heard,
            ..seen()
        };
        assert_eq!(step(&later, SILENCE), Step::Move);
        // A tick just under the bound is not late.
        let on_time = Seen {
            last_tick: 20_000 - 2_499,
            heard: 0,
            ..seen()
        };
        assert_eq!(step(&on_time, SILENCE), Step::Move);
    }

    #[test]
    fn it_comes_back_only_when_heard_after_moving() {
        let moved = Seen {
            moved: true,
            moved_at: 18_000,
            heard: 18_000,
            ..seen()
        };
        assert_eq!(step(&moved, SILENCE), Step::Wait);
        // A datagram already on its way when the side moved.
        let late = Seen {
            heard: 18_000 + LATE,
            ..moved
        };
        assert_eq!(step(&late, SILENCE), Step::Wait);
        let heard = Seen {
            heard: 18_001 + LATE,
            ..moved
        };
        assert_eq!(step(&heard, SILENCE), Step::Back);
    }

    /// With the relay link gone (refused, unreachable, out of its limits)
    /// the side does not move, and a side that moved goes back: the
    /// direct path is the only chance left (#185 review).
    #[test]
    fn without_a_relay_link_it_stays_direct() {
        let quiet = Seen {
            heard: 0,
            link: false,
            ..seen()
        };
        assert_eq!(step(&quiet, SILENCE), Step::Wait);
        let moved = Seen {
            moved: true,
            moved_at: 18_000,
            ..quiet
        };
        assert_eq!(step(&moved, SILENCE), Step::Back);
    }

    /// Counting afresh after a pause never forgets a datagram heard since
    /// (#185 review).
    #[test]
    fn a_pause_does_not_forget_what_was_heard() {
        let late = Seen {
            last_tick: 20_000 - 3_000,
            heard: 19_900,
            ..seen()
        };
        assert_eq!(step(&late, SILENCE), Step::Recount(19_900));
    }

    #[tokio::test]
    async fn post_drain_close_replay_guards_peer_dcid_and_backoff() {
        use quinn::crypto::HmacKey;

        let peer: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let stranger: SocketAddr = "198.51.100.99:5000".parse().unwrap();
        let tokens = ResetTokens::new().unwrap();
        let (tx, _rx) = mpsc::channel(4);
        let fb = Fallback::with_reset_tokens(tx, Some(tokens.clone()));
        fb.arm_closing(peer);

        // A 240-byte short-header CONNECTION_CLOSE carrying multi-range ACKs
        // with winning DCID `[1; 8]`.
        let mut close_pkt = vec![0x40u8; 240];
        close_pkt[1..9].copy_from_slice(&[1u8; 8]);
        assert!(
            fb.on_send(&Transmit {
                destination: peer,
                ecn: None,
                contents: &close_pkt,
                segment_size: None,
                src_ip: None,
            })
            .is_none()
        );

        // A losing dual-dial connection with DCID `[2; 8]` on the same peer
        // address cannot overwrite the saved packet.
        let mut losing_pkt = vec![0x40u8; 48];
        losing_pkt[1..9].copy_from_slice(&[2u8; 8]);
        assert!(
            fb.on_send(&Transmit {
                destination: peer,
                ecn: None,
                contents: &losing_pkt,
                segment_size: None,
                src_ip: None,
            })
            .is_none()
        );

        // Build a 21-byte minimum stateless reset carrying a valid token.
        let mut sig = [0u8; 32];
        tokens.sign(b"cid-0", &mut sig);
        let mut reset = [0x40u8; 21];
        reset[5..21].copy_from_slice(&sig[..16]);

        // Spoofed third-party source address: reset is dropped (`Some(None)`),
        // nothing is reflected, and `answered` is not woken.
        assert_eq!(
            fb.on_send(&Transmit {
                destination: stranger,
                ecn: None,
                contents: &reset,
                segment_size: None,
                src_ip: None,
            }),
            Some(None)
        );
        assert!(
            tokio::time::timeout(Duration::ZERO, fb.answered())
                .await
                .is_err()
        );

        // Legitimate peer: even a 21-byte reset gets the 240-byte saved close
        // on power-of-two hits `1, 2, 4, 8, 16, 32` (6 total) and drops all
        // others (so two drained endpoints stop after hit 2 instead of looping).
        let mut sent_at = Vec::new();
        for hit in 1..=70u32 {
            let out = fb.on_send(&Transmit {
                destination: peer,
                ecn: None,
                contents: &reset,
                segment_size: None,
                src_ip: None,
            });
            match out {
                Some(Some(pkt)) => {
                    assert_eq!(pkt, close_pkt);
                    fb.record_close_replay_sent(peer);
                    sent_at.push(hit);
                }
                Some(None) => {}
                None => panic!("stateless reset was not intercepted at hit {hit}"),
            }
        }
        assert_eq!(sent_at, vec![1, 2, 4, 8, 16, 32]);
        fb.answered().await;
    }

    #[test]
    fn winning_dcid_replaces_losing_connection_even_when_loser_sends_first() {
        use quinn::ConnectionIdGenerator;
        use quinn::crypto::HmacKey;

        // `FixedCidGenerator` enforces `QUIC_CID_LEN` (8-byte) CIDs.
        let mut generator = FixedCidGenerator;
        assert_eq!(generator.cid_len(), QUIC_CID_LEN);
        let cid_a = generator.generate_cid();
        let cid_b = generator.generate_cid();
        assert_eq!(cid_a.len(), QUIC_CID_LEN);
        assert_ne!(cid_a, cid_b);

        // Without `ResetTokens`, `PathSocket::new` / `Fallback::new` never
        // arms post-drain linger.
        let peer: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let (plain_tx, _plain_rx) = mpsc::channel(1);
        let plain_fb = Fallback::new(plain_tx);
        plain_fb.watch_closing(peer);
        plain_fb.finish_closing(true, peer);
        assert!(!plain_fb.lingers());

        // Dual-dial race (#555): the winning connection (`[1; 8]`) sends a
        // 2-segment UDP GSO batch (`segment_size: Some(80)`) before the peer's
        // NAT rebinds to `rebound_peer` (with zero packets sent after rebind),
        // while a losing connection (`[2; 8]`) sends a single stray packet and
        // then transmits *first* right after `finish_closing(true, rebound_peer)`.
        let rebound_peer: SocketAddr = "192.0.2.10:6000".parse().unwrap();
        let tokens = ResetTokens::new().unwrap();
        let (tx, _rx) = mpsc::channel(4);
        let fb = Fallback::with_reset_tokens(tx, Some(tokens.clone()));
        fb.watch_closing(peer);

        let send_to = |dest: SocketAddr, pkt: &[u8], segment_size: Option<usize>| {
            fb.on_send(&Transmit {
                destination: dest,
                ecn: None,
                contents: pkt,
                segment_size,
                src_ip: None,
            })
        };

        let mut gso_batch = vec![0x41u8; 160];
        gso_batch[1..9].copy_from_slice(&[1u8; 8]);
        gso_batch[80] = 0x42;
        gso_batch[81..89].copy_from_slice(&[1u8; 8]);
        assert!(send_to(peer, &gso_batch, Some(80)).is_none());

        // Peer NAT rebinds before stop; accumulated `seen` rank (`2`) survives
        // even when 0 new packets leave on the winning connection during stop.
        fb.watch_closing(rebound_peer);
        let mut losing_pkt_pre = vec![0x40u8; 44];
        losing_pkt_pre[1..9].copy_from_slice(&[2u8; 8]);
        assert!(send_to(rebound_peer, &losing_pkt_pre, None).is_none());

        fb.finish_closing(true, rebound_peer);
        assert!(fb.lingers());

        // 1. Losing connection (`[2; 8]`) transmits FIRST after arming.
        let mut losing_pkt_first = vec![0x43u8; 44];
        losing_pkt_first[1..9].copy_from_slice(&[2u8; 8]);
        assert!(send_to(rebound_peer, &losing_pkt_first, None).is_none());

        // 2. Winning connection (`[1; 8]`) sends its `CONNECTION_CLOSE` SECOND.
        let mut winner_close = vec![0x44u8; 120];
        winner_close[1..9].copy_from_slice(&[1u8; 8]);
        assert!(send_to(rebound_peer, &winner_close, None).is_none());

        // 3. Losing connection (`[2; 8]`) transmits AGAIN THIRD: ignored.
        let mut losing_pkt_later = vec![0x45u8; 44];
        losing_pkt_later[1..9].copy_from_slice(&[2u8; 8]);
        assert!(send_to(rebound_peer, &losing_pkt_later, None).is_none());

        // Post-drain stateless reset replays the winner's `CONNECTION_CLOSE`.
        let mut sig = [0u8; 32];
        tokens.sign(b"cid-winner", &mut sig);
        let mut reset = [0x40u8; MIN_RESET_LEN];
        reset[5..MIN_RESET_LEN].copy_from_slice(&sig[..16]);
        assert_eq!(
            send_to(rebound_peer, &reset, None),
            Some(Some(winner_close))
        );
    }

    #[test]
    fn answered_registers_waiter_before_checking_replays_sent() {
        let (tx, _rx) = mpsc::channel(1);
        let fb = Fallback::new(tx);
        let guard = fb.0.closing.lock().unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(2));

        let fb_waiter = fb.clone();
        let b_waiter = Arc::clone(&barrier);
        let handle = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            rt.block_on(async move {
                b_waiter.wait();
                assert!(
                    tokio::time::timeout(Duration::from_secs(2), fb_waiter.answered())
                        .await
                        .is_ok(),
                    "answered() lost a notify_waiters() fired before checking replays_sent"
                );
            });
        });

        // Wait until the waiter thread is actively running right before `answered()`,
        // then give it time to execute `enable()` and park on `closing.lock()`.
        barrier.wait();
        std::thread::sleep(Duration::from_millis(50));
        // Fire `notify_waiters()` WITHOUT incrementing `replays_sent`: the waiter
        // can only wake if `enable()` registered it before blocking on `closing.lock()`.
        fb.0.answered.notify_waiters();
        drop(guard);

        handle.join().unwrap();
    }

    fn short_packet(dcid: [u8; QUIC_CID_LEN], len: usize, fill: u8) -> Vec<u8> {
        let mut pkt = vec![fill; len.max(MIN_SHORT_PKT_LEN)];
        pkt[0] = 0x40;
        pkt[1..DCID_END].copy_from_slice(&dcid);
        pkt
    }

    /// #32: explicit [`PathState`] transitions for relay-to-direct migration,
    /// dual-stack IPv6 upgrades, post-migration fallback onto the relay, and
    /// NAT rebind (`follow_direct`) after upgrade.
    #[test]
    fn relay_upgrade_state_transitions_and_routing() {
        let (tx, _rx) = mpsc::channel(4);
        let fb = Fallback::new(tx.clone());
        let dcids = MainDcids::from_slice(&[[0x11; QUIC_CID_LEN], [0x22; QUIC_CID_LEN]]);
        assert!(!fb.moved());
        assert_eq!(fb.relay_source(), RELAY_PEER);

        fb.start_relay();
        assert!(fb.moved());
        assert_eq!(
            fb.route_send(RELAY_PEER, false),
            SendRoute::Relay { relay_gen: 0 }
        );
        assert_eq!(fb.route_send(A, false), SendRoute::Direct);

        // `RELAY_PEER` (IPv4 or IPv4-mapped) and empty DCID sets are rejected.
        assert!(!fb.accept_direct_upgrade(RELAY_PEER, dcids));
        assert!(!fb.accept_direct_upgrade(in_family(RELAY_PEER, true), dcids));
        assert!(!fb.accept_direct_upgrade(A, MainDcids::empty()));

        // Accept a probe, revert on failed sync, then commit.
        assert!(fb.accept_direct_upgrade(in_family(A, true), dcids));
        assert!(fb.moved());
        assert_eq!(fb.direct(), None);
        assert_eq!(
            fb.route_send(RELAY_PEER, false),
            SendRoute::Relay { relay_gen: 0 }
        );
        assert_eq!(fb.route_send(A, false), SendRoute::Direct);
        // Accepting a second upgrade while already accepting is refused.
        assert!(!fb.accept_direct_upgrade(B, dcids));

        fb.revert_direct_upgrade(B); // wrong peer does not revert
        assert_eq!(
            fb.state(),
            PathState::RelayAcceptingDirect { peer: A, dcids }
        );
        fb.revert_direct_upgrade(A);
        assert_eq!(fb.state(), PathState::Relay);

        assert!(fb.accept_direct_upgrade(A, dcids));
        assert_eq!(fb.direct(), None);
        assert!(!fb.finish_direct_upgrade(B)); // wrong peer refused
        assert!(fb.finish_direct_upgrade(A));
        assert!(!fb.moved());
        assert_eq!(fb.direct(), Some(A));
        assert_eq!(fb.upgraded_peer(), Some(A));
        assert_eq!(fb.relay_source(), RELAY_PEER);
        assert_eq!(
            fb.route_send(RELAY_PEER, false),
            SendRoute::RewriteDirect(A)
        );
        assert_eq!(
            fb.route_send(in_family(RELAY_PEER, true), true),
            SendRoute::RewriteDirect(in_family(A, true))
        );

        // Post-migration silence moves back onto the relay and records for replay.
        fb.move_now(1000);
        assert!(fb.moved());
        assert_eq!(fb.upgraded_peer(), None);
        assert_eq!(
            fb.route_send(in_family(RELAY_PEER, true), true),
            SendRoute::RelayAndRecord {
                replay_dest: in_family(A, true),
                keep_src_ip: false,
                relay_gen: 1,
            }
        );
        fb.return_direct();
        assert!(!fb.moved());
        assert_eq!(fb.upgraded_peer(), Some(A));

        // If Quinn migrates `conn.remote_address()` after a peer NAT rebind
        // (`A -> B`), `follow_direct` moves `UpgradedDirect`/`UpgradedOnRelay`
        // to `Direct(B)`/`DirectOnRelay(B)` so `Fallback::watch` does not loop
        // forever returning `Step::Follow(B)`.
        fb.follow_direct(B);
        assert_eq!(fb.state(), PathState::Direct(B));
        assert_eq!(fb.relay_source(), B);

        let fb_moved = Fallback::new(tx.clone());
        fb_moved.start_relay();
        assert!(fb_moved.accept_direct_upgrade(A, dcids));
        assert!(fb_moved.finish_direct_upgrade(A));
        fb_moved.move_now(500);
        fb_moved.follow_direct(B);
        assert_eq!(fb_moved.state(), PathState::DirectOnRelay(B));
        assert!(fb_moved.moved());

        // Migrating onto a native IPv6 peer address.
        let v6: SocketAddr = "[2001:db8::5]:4433".parse().unwrap();
        let initiator = Fallback::new(tx);
        initiator.start_relay();
        assert!(initiator.accept_direct_upgrade(v6, dcids));
        assert!(initiator.moved());
        assert!(initiator.finish_direct_upgrade(v6));
        assert!(!initiator.moved());
        assert_eq!(
            initiator.route_send(in_family(RELAY_PEER, true), true),
            SendRoute::RewriteDirect(v6)
        );
        assert_eq!(initiator.upgraded_peer(), Some(v6));

        // `step` on an un-upgraded relay connection never panics or moves;
        // once upgraded, `step` watches `direct` without following `RELAY_PEER`.
        let unupgraded = Seen {
            remote: RELAY_PEER,
            direct: None,
            heard: 0,
            ..seen()
        };
        assert_eq!(step(&unupgraded, SILENCE), Step::Wait);
        let upgraded_quiet = Seen {
            remote: RELAY_PEER,
            direct: Some(A),
            heard: 20_000 - SILENCE,
            ..seen()
        };
        assert_eq!(step(&upgraded_quiet, SILENCE), Step::Move);
        let upgraded_back = Seen {
            remote: RELAY_PEER,
            direct: Some(A),
            moved: true,
            moved_at: 18_000,
            heard: 18_001 + LATE,
            ..seen()
        };
        assert_eq!(step(&upgraded_back, SILENCE), Step::Back);
    }

    /// #32: `PathSocket::send_one` records only our own endpoint's outgoing
    /// 1-RTT short-header DCIDs addressed to `RELAY_PEER` in a non-evicting
    /// bounded set (`MAX_RELAY_TX_DCIDS = 16`), ignoring stateless resets
    /// (`ResetTokens::is_reset`), Long Header packets, and direct UDP traffic
    /// so neither off-path UDP floods, untrusted relays, nor losing
    /// `State::Closed` connections can pollute or evict `main_conn` DCIDs.
    #[tokio::test]
    async fn relay_tx_dcids_ignores_stateless_resets_long_headers_and_direct_udp_floods() {
        use quinn::crypto::HmacKey;

        let peer = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let peer_addr = peer.local_addr().unwrap();
        let own = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let inner = quinn::default_runtime()
            .unwrap()
            .wrap_udp_socket(own)
            .unwrap();
        let tokens = ResetTokens::new().unwrap();
        let (socket, _pipes, fb) = PathSocket::with_reset_tokens(inner, tokens.clone());
        assert_eq!(fb.relay_tx_dcids(), None);

        let cid_initial: [u8; QUIC_CID_LEN] = [0x10; QUIC_CID_LEN];
        let cid_active: [u8; QUIC_CID_LEN] = [0x20; QUIC_CID_LEN];
        let pkt0 = short_packet(cid_initial, 40, 0x01);
        let pkt1 = short_packet(cid_active, 40, 0x02);
        socket
            .try_send(&Transmit {
                destination: RELAY_PEER,
                ecn: None,
                contents: &pkt0,
                segment_size: None,
                src_ip: None,
            })
            .unwrap();
        assert_eq!(
            fb.relay_tx_dcids(),
            Some(MainDcids::from_slice(&[cid_initial]))
        );

        socket
            .try_send(&Transmit {
                destination: RELAY_PEER,
                ecn: None,
                contents: &pkt1,
                segment_size: None,
                src_ip: None,
            })
            .unwrap();
        assert_eq!(
            fb.relay_tx_dcids(),
            Some(MainDcids::from_slice(&[cid_initial, cid_active]))
        );

        // 200 direct UDP sends (e.g. off-path Initial closes or direct probes)
        // actually reach the loopback peer and never touch `relay_tx_dcids`.
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut poller = socket.clone().create_io_poller();
        let mut recv_buf = [0u8; 64];
        for n in 0..200u16 {
            let mut dcid = [0u8; QUIC_CID_LEN];
            dcid[..2].copy_from_slice(&n.to_be_bytes());
            let direct_pkt = short_packet(dcid, 40, 0x33);
            let transmit = Transmit {
                destination: peer_addr,
                ecn: None,
                contents: &direct_pkt,
                segment_size: None,
                src_ip: None,
            };
            loop {
                match socket.try_send(&transmit) {
                    Ok(()) => break,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        std::future::poll_fn(|cx| poller.as_mut().poll_writable(cx))
                            .await
                            .unwrap();
                    }
                    Err(e) => panic!("direct UDP send {n} failed: {e}"),
                }
            }
            let Ok(len) = peer.recv(&mut recv_buf) else {
                panic!("loopback peer did not receive direct UDP packet {n}");
            };
            assert_eq!(recv_buf.get(..len), Some(direct_pkt.as_slice()));
        }
        assert_eq!(
            fb.relay_tx_dcids(),
            Some(MainDcids::from_slice(&[cid_initial, cid_active]))
        );

        // 200 Long Header packets and 200 stateless resets addressed to
        // `RELAY_PEER` (e.g. triggered by a malicious relay injecting forged
        // frames) never overwrite `relay_tx_dcids`.
        let mut long_hdr = vec![0xC0u8; 64];
        long_hdr[1..DCID_END].copy_from_slice(&[0xEE; QUIC_CID_LEN]);
        for n in 0..200u16 {
            socket
                .try_send(&Transmit {
                    destination: RELAY_PEER,
                    ecn: None,
                    contents: &long_hdr,
                    segment_size: None,
                    src_ip: None,
                })
                .unwrap();
            let mut sig = [0u8; 32];
            tokens.sign(&n.to_be_bytes(), &mut sig);
            let mut reset = [0x40u8; MIN_RESET_LEN + 8];
            reset[1..3].copy_from_slice(&n.to_be_bytes());
            let tail = reset.len().saturating_sub(16);
            reset[tail..].copy_from_slice(&sig[..16]);
            socket
                .try_send(&Transmit {
                    destination: RELAY_PEER,
                    ecn: None,
                    contents: &reset,
                    segment_size: None,
                    src_ip: None,
                })
                .unwrap();
        }
        assert_eq!(
            fb.relay_tx_dcids(),
            Some(MainDcids::from_slice(&[cid_initial, cid_active]))
        );

        // Even 32 additional distinct 1-RTT `RELAY_PEER` DCIDs (e.g., losing
        // `State::Closed` connections) saturate the 16-slot set without ever
        // evicting `cid_initial` or `cid_active` (P3-B4).
        for n in 0..32u16 {
            let mut loser_cid = [0x99u8; QUIC_CID_LEN];
            loser_cid[..2].copy_from_slice(&n.to_be_bytes());
            let pkt = short_packet(loser_cid, 40, 0x05);
            socket
                .try_send(&Transmit {
                    destination: RELAY_PEER,
                    ecn: None,
                    contents: &pkt,
                    segment_size: None,
                    src_ip: None,
                })
                .unwrap();
        }
        let recorded = fb.relay_tx_dcids().unwrap();
        assert_eq!(recorded.as_slice().len(), MAX_RELAY_TX_DCIDS);
        assert!(recorded.contains(&cid_initial));
        assert!(recorded.contains(&cid_active));
    }

    /// #32: `on_inner_recv` rewrites only packets carrying the exact
    /// authenticated `dcids` embedded in `PathState` (including RFC 9287
    /// greased fixed bit packets), leaves winning/losing probe CIDs, Long
    /// Header packets, and spoofed DCIDs untouched without refreshing `heard`,
    /// and splits mixed UDP GRO batches cleanly.
    #[test]
    fn on_inner_recv_uses_authoritative_cids_and_splits_mixed_gro_batches() {
        let (tx, _rx) = mpsc::channel(4);
        let fb = Fallback::new(tx);
        let main_dcid: [u8; QUIC_CID_LEN] = [0xA1; QUIC_CID_LEN];
        let prev_main_dcid: [u8; QUIC_CID_LEN] = [0xA2; QUIC_CID_LEN];
        let probe_dcid: [u8; QUIC_CID_LEN] = [0xB1; QUIC_CID_LEN];
        let losing_probe_dcid: [u8; QUIC_CID_LEN] = [0xB2; QUIC_CID_LEN];

        fb.start_relay();
        assert!(fb.accept_direct_upgrade(A, MainDcids::from_slice(&[main_dcid, prev_main_dcid])));

        // During `RelayAcceptingDirect`: only authenticated `dcids` rewrite
        // (including RFC 9287 packets with the QUIC fixed bit greased to 0, as
        // `quinn` sends on ~50% of 1-RTT packets); probe CIDs, Long Header
        // packets, spoofed random DCIDs (or STUN/PCP noise), and packets from
        // `B` stay untouched.
        let mut main_pkt = short_packet(main_dcid, 40, 0x33);
        let mut probe_pkt = short_packet(probe_dcid, 40, 0x44);
        let mut long_hdr = vec![0xC0u8; 40];
        long_hdr[1..DCID_END].copy_from_slice(&main_dcid);
        let mut greased_main_pkt = short_packet(main_dcid, 40, 0x55);
        greased_main_pkt[0] = 0x01; // RFC 9287 greased fixed bit
        let mut stranger = short_packet(main_dcid, 40, 0x56);
        let mut spoofed_dcid = short_packet([0xFE; QUIC_CID_LEN], 40, 0x57);
        let mut bufs = [
            IoSliceMut::new(&mut main_pkt),
            IoSliceMut::new(&mut probe_pkt),
            IoSliceMut::new(&mut long_hdr),
            IoSliceMut::new(&mut greased_main_pkt),
            IoSliceMut::new(&mut stranger),
            IoSliceMut::new(&mut spoofed_dcid),
        ];
        let mut meta = [
            RecvMeta {
                addr: A,
                len: 40,
                stride: 40,
                ecn: Some(EcnCodepoint::Ect0),
                dst_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            },
            RecvMeta {
                addr: A,
                len: 40,
                stride: 40,
                ecn: None,
                dst_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            },
            RecvMeta {
                addr: A,
                len: 40,
                stride: 40,
                ecn: None,
                dst_ip: None,
            },
            RecvMeta {
                addr: A,
                len: 40,
                stride: 40,
                ecn: None,
                dst_ip: None,
            },
            RecvMeta {
                addr: B,
                len: 40,
                stride: 40,
                ecn: None,
                dst_ip: None,
            },
            RecvMeta {
                addr: A,
                len: 40,
                stride: 40,
                ecn: None,
                dst_ip: None,
            },
        ];
        assert_eq!(fb.on_inner_recv(&mut bufs, &mut meta, 6, false), 6);
        assert_eq!(meta[0].addr, RELAY_PEER);
        assert_eq!(meta[0].dst_ip, None);
        assert_eq!(meta[0].ecn, Some(EcnCodepoint::Ect0));
        assert_eq!(meta[1].addr, A);
        assert_eq!(meta[2].addr, A);
        assert_eq!(meta[3].addr, RELAY_PEER);
        assert_eq!(meta[4].addr, B);
        assert_eq!(meta[5].addr, A);

        // Mixed UDP GRO batch (40B main segment + 32B probe segment in slot 0):
        // splits cleanly across slots 0 and 1 with valid strides.
        let mut gro = vec![0u8; 128];
        let seg_main = short_packet(main_dcid, 40, 0x61);
        let seg_probe = short_packet(probe_dcid, 32, 0x62);
        gro[..40].copy_from_slice(&seg_main);
        gro[40..72].copy_from_slice(&seg_probe);
        let mut spare = vec![0u8; 128];
        let mut bufs = [IoSliceMut::new(&mut gro), IoSliceMut::new(&mut spare)];
        let mut meta = [
            RecvMeta {
                addr: A,
                len: 72,
                stride: 40,
                ecn: None,
                dst_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            },
            RecvMeta::default(),
        ];
        assert_eq!(fb.on_inner_recv(&mut bufs, &mut meta, 1, false), 2);
        assert_eq!(meta[0].addr, RELAY_PEER);
        assert_eq!(meta[0].len, 40);
        assert_eq!(meta[0].stride, 40);
        assert_eq!(meta[0].dst_ip, None);
        assert_eq!(&bufs[0][..40], seg_main.as_slice());
        assert_eq!(meta[1].addr, A);
        assert_eq!(meta[1].len, 32);
        assert_eq!(meta[1].stride, 32);
        assert_eq!(meta[1].dst_ip, Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert_eq!(&bufs[1][..32], seg_probe.as_slice());

        // When no spare slot exists during `RelayAcceptingDirect`, probe wins.
        let mut gro_tight = vec![0u8; 128];
        gro_tight[..40].copy_from_slice(&seg_main);
        gro_tight[40..72].copy_from_slice(&seg_probe);
        let mut bufs = [IoSliceMut::new(&mut gro_tight)];
        let mut meta = [RecvMeta {
            addr: A,
            len: 72,
            stride: 40,
            ecn: None,
            dst_ip: None,
        }];
        assert_eq!(fb.on_inner_recv(&mut bufs, &mut meta, 1, false), 1);
        assert_eq!(meta[0].addr, A);
        assert_eq!(&bufs[0][..meta[0].len], seg_probe.as_slice());

        // Once in `UpgradedDirect`, both authenticated DCIDs rewrite to
        // IPv4-mapped `RELAY_PEER` on a dual-stack socket, while winning AND
        // losing dual-dial probe CIDs (and spoofed DCIDs) stay untouched and
        // do not refresh `heard`.
        assert!(fb.finish_direct_upgrade(A));
        let mut pkt_main_1 = short_packet(main_dcid, 40, 0x71);
        let mut pkt_main_2 = short_packet(prev_main_dcid, 40, 0x72);
        let mut pkt_loser_probe = short_packet(losing_probe_dcid, 40, 0x73);
        let mut pkt_spoof = short_packet([0xFD; QUIC_CID_LEN], 40, 0x74);
        let mut bufs = [
            IoSliceMut::new(&mut pkt_main_1),
            IoSliceMut::new(&mut pkt_main_2),
            IoSliceMut::new(&mut pkt_loser_probe),
            IoSliceMut::new(&mut pkt_spoof),
        ];
        let mut meta = [
            RecvMeta {
                addr: in_family(A, true),
                len: 40,
                stride: 40,
                ecn: None,
                dst_ip: None,
            },
            RecvMeta {
                addr: in_family(A, true),
                len: 40,
                stride: 40,
                ecn: None,
                dst_ip: None,
            },
            RecvMeta {
                addr: in_family(A, true),
                len: 40,
                stride: 40,
                ecn: None,
                dst_ip: None,
            },
            RecvMeta {
                addr: in_family(A, true),
                len: 40,
                stride: 40,
                ecn: None,
                dst_ip: None,
            },
        ];
        assert_eq!(fb.on_inner_recv(&mut bufs, &mut meta, 4, true), 4);
        assert_eq!(meta[0].addr, in_family(RELAY_PEER, true));
        assert_eq!(meta[1].addr, in_family(RELAY_PEER, true));
        assert_eq!(meta[2].addr, in_family(A, true));
        assert_eq!(meta[3].addr, in_family(A, true));

        // Spoofed/loser packets alone do NOT refresh `heard`.
        fb.0.heard.store(0, Ordering::Release);
        let mut only_spoof = short_packet([0xFC; QUIC_CID_LEN], 40, 0x75);
        let mut bufs = [IoSliceMut::new(&mut only_spoof)];
        let mut meta = [RecvMeta {
            addr: in_family(A, true),
            len: 40,
            stride: 40,
            ecn: None,
            dst_ip: None,
        }];
        assert_eq!(fb.on_inner_recv(&mut bufs, &mut meta, 1, true), 1);
        assert_eq!(fb.0.heard.load(Ordering::Acquire), 0);
    }

    /// #32 + #512: after migrating a relayed connection onto a direct address,
    /// `close_stopped` still saves `CONNECTION_CLOSE` addressed to
    /// `RELAY_PEER` and replays it directly over UDP (zero bytes to the relay).
    #[tokio::test]
    async fn post_drain_close_replay_works_after_relay_upgrade() {
        use quinn::crypto::HmacKey;

        let peer = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let peer_addr = peer.local_addr().unwrap();
        let own = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let inner = quinn::default_runtime()
            .unwrap()
            .wrap_udp_socket(own)
            .unwrap();
        let tokens = ResetTokens::new().unwrap();
        let (socket, mut pipes, fb) = PathSocket::with_reset_tokens(inner, tokens.clone());
        let mut poller = socket.clone().create_io_poller();
        std::future::poll_fn(|cx| poller.as_mut().poll_writable(cx))
            .await
            .unwrap();

        fb.start_relay();
        assert!(
            fb.accept_direct_upgrade(peer_addr, MainDcids::from_slice(&[[0x12; QUIC_CID_LEN]]))
        );
        assert!(fb.finish_direct_upgrade(peer_addr));
        fb.watch_closing(RELAY_PEER);
        fb.finish_closing(true, RELAY_PEER);

        let close_pkt = short_packet([0x12; QUIC_CID_LEN], 64, 0x99);
        socket
            .try_send(&Transmit {
                destination: RELAY_PEER,
                ecn: None,
                contents: &close_pkt,
                segment_size: None,
                src_ip: None,
            })
            .unwrap();

        let mut buf = [0u8; 128];
        let n = peer.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], close_pkt.as_slice());
        assert!(
            pipes.outgoing.try_recv().is_err(),
            "upgraded close went to the relay"
        );

        let mut sig = [0u8; 32];
        tokens.sign(b"cid-upgraded", &mut sig);
        let mut reset = [0x40u8; MIN_RESET_LEN];
        reset[5..MIN_RESET_LEN].copy_from_slice(&sig[..16]);
        socket
            .try_send(&Transmit {
                destination: RELAY_PEER,
                ecn: None,
                contents: &reset,
                segment_size: None,
                src_ip: None,
            })
            .unwrap();

        let n = peer.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], close_pkt.as_slice());
        assert!(
            pipes.outgoing.try_recv().is_err(),
            "post-drain close replay went to the relay"
        );
        fb.answered().await;
    }

    /// #32 + T6: `PathState::RelayOnly` forwards only `RELAY_PEER` traffic and
    /// drops all direct UDP sends and receives silently.
    #[test]
    fn relay_only_state_drops_all_direct_udp_sends_and_receives() {
        let (tx, _rx) = mpsc::channel(4);
        let fb = Fallback::new(tx);
        fb.set_relay_only();
        assert_eq!(fb.state(), PathState::RelayOnly);
        assert!(fb.moved());
        assert_eq!(fb.direct(), None);
        assert_eq!(fb.relay_source(), RELAY_PEER);
        assert_eq!(
            fb.route_send(RELAY_PEER, false),
            SendRoute::Relay { relay_gen: 0 }
        );
        assert_eq!(
            fb.route_send(in_family(RELAY_PEER, true), true),
            SendRoute::Relay { relay_gen: 0 }
        );
        assert_eq!(fb.route_send(A, false), SendRoute::Drop);
        assert_eq!(fb.route_send(in_family(A, true), true), SendRoute::Drop);
        assert!(!fb.accept_direct_upgrade(A, MainDcids::from_slice(&[[0x11; QUIC_CID_LEN]])));
        let mut pkt = [0x40u8; 40];
        let mut bufs = [IoSliceMut::new(&mut pkt)];
        let mut meta = [RecvMeta {
            addr: A,
            len: 40,
            stride: 40,
            ecn: None,
            dst_ip: None,
        }];
        assert_eq!(fb.on_inner_recv(&mut bufs, &mut meta, 1, false), 0);
        fb.record_relay_tx(&Transmit {
            destination: RELAY_PEER,
            ecn: None,
            contents: &pkt,
            segment_size: None,
            src_ip: None,
        });
        assert_eq!(fb.relay_tx_dcids(), None);
    }

    /// #32 + T6: in `PathState::RelayOnly`, `PathSocket::poll_recv` skips
    /// `self.inner` completely so an unsolicited UDP flood never spins
    /// `EndpointDriver` under `EndpointInner::state`, an OS error on the
    /// unused UDP socket (e.g., `ErrorKind::NetworkDown`) never kills the
    /// endpoint, and queued relay datagrams still arrive.
    #[test]
    fn relay_only_poll_recv_skips_inner_udp_socket_and_errors() {
        use std::sync::atomic::AtomicUsize;
        use std::task::{Wake, Waker};

        #[derive(Debug)]
        struct AlwaysReadyUdp {
            polls: Arc<AtomicUsize>,
            fail: bool,
        }

        #[derive(Debug)]
        struct ReadyPoller;
        impl UdpPoller for ReadyPoller {
            fn poll_writable(self: Pin<&mut Self>, _cx: &mut Context) -> Poll<io::Result<()>> {
                Poll::Ready(Ok(()))
            }
        }

        impl AsyncUdpSocket for AlwaysReadyUdp {
            fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
                Box::pin(ReadyPoller)
            }
            fn try_send(&self, _transmit: &Transmit) -> io::Result<()> {
                Ok(())
            }
            fn poll_recv(
                &self,
                _cx: &mut Context,
                bufs: &mut [IoSliceMut<'_>],
                meta: &mut [RecvMeta],
            ) -> Poll<io::Result<usize>> {
                self.polls.fetch_add(1, Ordering::SeqCst);
                if self.fail {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::NetworkDown,
                        "interface down",
                    )));
                }
                if let (Some(buf), Some(m)) = (bufs.first_mut(), meta.first_mut()) {
                    if let Some(dst) = buf.get_mut(..40) {
                        dst.fill(0x40);
                    }
                    *m = RecvMeta {
                        addr: A,
                        len: 40,
                        stride: 40,
                        ecn: None,
                        dst_ip: None,
                    };
                    return Poll::Ready(Ok(1));
                }
                Poll::Pending
            }
            fn local_addr(&self) -> io::Result<SocketAddr> {
                Ok("127.0.0.1:4433".parse().unwrap())
            }
        }

        struct CountingWake(AtomicUsize);
        impl Wake for CountingWake {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
            fn wake_by_ref(self: &Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        // Case 1: UDP flood on inner socket is never polled and never self-wakes.
        let polls = Arc::new(AtomicUsize::new(0));
        let inner = Arc::new(AlwaysReadyUdp {
            polls: polls.clone(),
            fail: false,
        });
        let tokens = ResetTokens::new().unwrap();
        let (socket, pipes, _fb) = PathSocket::with_options(inner, tokens, true);

        let wakes = Arc::new(CountingWake(AtomicUsize::new(0)));
        let waker = Waker::from(wakes.clone());
        let mut cx = Context::from_waker(&waker);
        let mut buf = [0u8; 64];
        let mut bufs = [IoSliceMut::new(&mut buf)];
        let mut meta = [RecvMeta::default()];

        let result = socket.poll_recv(&mut cx, &mut bufs, &mut meta);
        assert!(matches!(result, Poll::Pending));
        assert_eq!(polls.load(Ordering::SeqCst), 0);
        assert_eq!(wakes.0.load(Ordering::SeqCst), 0);

        // Relay traffic still delivers immediately while `inner` stays untouched.
        pipes.incoming.try_send(b"relay-ok".to_vec()).unwrap();
        let delivered = socket.poll_recv(&mut cx, &mut bufs, &mut meta);
        assert!(matches!(delivered, Poll::Ready(Ok(1))));
        assert_eq!(meta[0].addr, RELAY_PEER);
        assert_eq!(meta[0].len, 8);
        assert_eq!(polls.load(Ordering::SeqCst), 0);

        // Case 2: Fatal OS error (`NetworkDown`) on `inner` never fails `RelayOnly` poll_recv.
        let err_polls = Arc::new(AtomicUsize::new(0));
        let err_inner = Arc::new(AlwaysReadyUdp {
            polls: err_polls.clone(),
            fail: true,
        });
        let err_tokens = ResetTokens::new().unwrap();
        let (err_socket, _err_pipes, _err_fb) =
            PathSocket::with_options(err_inner, err_tokens, true);
        let err_result = err_socket.poll_recv(&mut cx, &mut bufs, &mut meta);
        assert!(matches!(err_result, Poll::Pending));
        assert_eq!(err_polls.load(Ordering::SeqCst), 0);
    }

    /// #32 + T6: in terminal `PathState::RelayOnly`, `create_io_poller`
    /// reports write readiness directly without polling `self.inner`, so an
    /// unusable UDP socket never blocks `RELAY_PEER` transmits.
    #[test]
    fn relay_only_io_poller_reports_ready_without_polling_inner_udp() {
        use std::sync::atomic::AtomicUsize;

        #[derive(Debug)]
        struct FailingPoller(Arc<AtomicUsize>);
        impl UdpPoller for FailingPoller {
            fn poll_writable(self: Pin<&mut Self>, _cx: &mut Context) -> Poll<io::Result<()>> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Poll::Ready(Err(io::Error::new(
                    io::ErrorKind::NetworkDown,
                    "interface down",
                )))
            }
        }

        #[derive(Debug)]
        struct FailingUdp(Arc<AtomicUsize>);
        impl AsyncUdpSocket for FailingUdp {
            fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
                Box::pin(FailingPoller(self.0.clone()))
            }
            fn try_send(&self, _transmit: &Transmit) -> io::Result<()> {
                panic!("RelayOnly must not send on inner UDP");
            }
            fn poll_recv(
                &self,
                _cx: &mut Context,
                _bufs: &mut [IoSliceMut<'_>],
                _meta: &mut [RecvMeta],
            ) -> Poll<io::Result<usize>> {
                Poll::Pending
            }
            fn local_addr(&self) -> io::Result<SocketAddr> {
                Ok("127.0.0.1:4433".parse().unwrap())
            }
        }

        let inner_polls = Arc::new(AtomicUsize::new(0));
        let tokens = ResetTokens::new().unwrap();
        let (socket, mut pipes, _fb) =
            PathSocket::with_options(Arc::new(FailingUdp(inner_polls.clone())), tokens, true);
        let mut poller = socket.clone().create_io_poller();
        let mut cx = Context::from_waker(std::task::Waker::noop());
        assert!(matches!(
            poller.as_mut().poll_writable(&mut cx),
            Poll::Ready(Ok(()))
        ));
        assert_eq!(inner_polls.load(Ordering::SeqCst), 0);

        // Before `enable_gen_tracking()`, direct `outgoing` consumers incur zero allocation.
        socket
            .try_send(&Transmit {
                destination: RELAY_PEER,
                ecn: None,
                contents: b"pre-track",
                segment_size: None,
                src_ip: None,
            })
            .unwrap();
        assert!(
            pipes
                .outgoing_gens
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .is_none()
        );
        assert_eq!(pipes.outgoing.try_recv().unwrap(), b"pre-track");

        pipes.enable_gen_tracking();
        socket
            .try_send(&Transmit {
                destination: RELAY_PEER,
                ecn: None,
                contents: b"relay-tx",
                segment_size: None,
                src_ip: None,
            })
            .unwrap();
        let (queued, generation) = pipes.try_recv_outgoing().unwrap();
        assert_eq!(queued, b"relay-tx");
        assert_eq!(generation, Some(0));

        // Filling past `QUEUE` drops only the tail packets and keeps
        // `outgoing_gens` strictly 1:1 in FIFO order with `outgoing`.
        for idx in 0..QUEUE.saturating_add(8) {
            let payload = u32::try_from(idx).unwrap().to_be_bytes();
            socket
                .try_send(&Transmit {
                    destination: RELAY_PEER,
                    ecn: None,
                    contents: &payload,
                    segment_size: None,
                    src_ip: None,
                })
                .unwrap();
        }
        assert_eq!(
            pipes
                .outgoing_gens
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .len(),
            QUEUE
        );
        for idx in 0..QUEUE {
            let expected = u32::try_from(idx).unwrap().to_be_bytes();
            let (pkt, pkt_gen) = pipes.try_recv_outgoing().unwrap();
            assert_eq!(pkt.as_slice(), expected.as_slice());
            assert_eq!(pkt_gen, Some(0));
        }
        assert!(pipes.try_recv_outgoing().is_err());
        assert!(
            pipes
                .outgoing_gens
                .as_ref()
                .unwrap()
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .is_empty()
        );
    }

    /// #32 + #435: an upgraded connection that temporarily falls back to the
    /// relay (`UpgradedOnRelay`) records rerouted `RELAY_PEER` datagrams with
    /// `keep_src_ip: false` and replays them directly to the upgraded `peer`
    /// upon returning to `UpgradedDirect`.
    #[tokio::test]
    #[allow(clippy::unwrap_used, reason = "unit test fixture setup")]
    async fn upgraded_on_relay_replays_rerouted_datagrams_to_peer() {
        let peer = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        let to = peer.local_addr().unwrap();
        let own = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let inner = quinn::default_runtime()
            .unwrap()
            .wrap_udp_socket(own)
            .unwrap();
        let (socket, _pipes, fb) = PathSocket::new(inner);
        let mut poller = socket.clone().create_io_poller();
        std::future::poll_fn(|cx| poller.as_mut().poll_writable(cx))
            .await
            .unwrap();

        let dcids = MainDcids::from_slice(&[[0x33; QUIC_CID_LEN]]);
        fb.start_relay();
        assert!(fb.accept_direct_upgrade(to, dcids));
        assert!(fb.finish_direct_upgrade(to));

        let send = |contents: &[u8], segment_size: Option<usize>| {
            socket
                .try_send(&Transmit {
                    destination: RELAY_PEER,
                    ecn: None,
                    contents,
                    segment_size,
                    src_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
                })
                .unwrap();
        };
        let mut buf = [0u8; 16];
        let mut recv = || {
            let n = peer.recv(&mut buf).ok()?;
            buf.get(..n).map(<[u8]>::to_vec)
        };

        // Move back onto relay (`UpgradedOnRelay`), send a GSO batch and single
        // packet to `RELAY_PEER`, confirm nothing went directly yet.
        fb.move_now(100);
        send(b"a1a2", Some(2));
        send(b"b3", None);
        assert_eq!(recv(), None, "UpgradedOnRelay must not send directly");

        // Wrong-peer `finish_direct_upgrade` must not clear recorded replay datagrams.
        assert!(!fb.finish_direct_upgrade(B));

        // Return to `UpgradedDirect` and replay once to `to`.
        fb.return_direct();
        fb.replay().await;
        let mut got = Vec::new();
        while let Some(d) = recv() {
            got.push(d);
        }
        assert_eq!(got, [&b"a1"[..], b"a2", b"b3"]);
        assert_eq!(fb.replayed(), 3);
        fb.replay().await;
        assert_eq!(recv(), None, "replayed twice");
    }

    #[tokio::test]
    async fn post_drain_close_replay_waits_for_send_one_ok_on_wouldblock() {
        use quinn::crypto::HmacKey;
        use std::sync::atomic::AtomicBool;

        #[derive(Debug)]
        struct ReadyPoller;
        impl UdpPoller for ReadyPoller {
            fn poll_writable(self: Pin<&mut Self>, _cx: &mut Context) -> Poll<io::Result<()>> {
                Poll::Ready(Ok(()))
            }
        }

        #[derive(Debug)]
        struct FlakyUdp {
            block_next: AtomicBool,
            sent: Mutex<Vec<Vec<u8>>>,
        }
        impl AsyncUdpSocket for FlakyUdp {
            fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
                Box::pin(ReadyPoller)
            }
            fn try_send(&self, transmit: &Transmit) -> io::Result<()> {
                if self.block_next.swap(false, Ordering::SeqCst) {
                    return Err(io::Error::from(io::ErrorKind::WouldBlock));
                }
                self.sent.lock().unwrap().push(transmit.contents.to_vec());
                Ok(())
            }
            fn poll_recv(
                &self,
                _cx: &mut Context,
                _bufs: &mut [IoSliceMut<'_>],
                _meta: &mut [RecvMeta],
            ) -> Poll<io::Result<usize>> {
                Poll::Pending
            }
            fn local_addr(&self) -> io::Result<SocketAddr> {
                Ok("127.0.0.1:4433".parse().unwrap())
            }
        }

        let peer: SocketAddr = "192.0.2.10:5000".parse().unwrap();
        let tokens = ResetTokens::new().unwrap();
        let udp = Arc::new(FlakyUdp {
            block_next: AtomicBool::new(false),
            sent: Mutex::new(Vec::new()),
        });
        let (socket, _pipes, fb) = PathSocket::with_reset_tokens(udp.clone(), tokens.clone());
        fb.arm_closing(peer);

        let mut close_pkt = vec![0x40u8; 64];
        close_pkt[1..9].copy_from_slice(&[7u8; 8]);
        socket
            .try_send(&Transmit {
                destination: peer,
                ecn: None,
                contents: &close_pkt,
                segment_size: None,
                src_ip: None,
            })
            .unwrap();

        let mut sig = [0u8; 32];
        tokens.sign(b"cid-0", &mut sig);
        let mut reset = [0x40u8; 21];
        reset[5..21].copy_from_slice(&sig[..16]);
        let reset_tx = Transmit {
            destination: peer,
            ecn: None,
            contents: &reset,
            segment_size: None,
            src_ip: None,
        };

        // First replay hits `WouldBlock`: error propagates, `answered()` does not
        // wake, and the power-of-two slot is not consumed.
        udp.block_next.store(true, Ordering::SeqCst);
        let err = socket.try_send(&reset_tx).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
        assert!(
            tokio::time::timeout(Duration::ZERO, fb.answered())
                .await
                .is_err()
        );
        assert_eq!(udp.sent.lock().unwrap().len(), 1);

        // Retry after socket becomes writable: sends the saved `CONNECTION_CLOSE`
        // and wakes `answered()`.
        socket.try_send(&reset_tx).unwrap();
        let sent = udp.sent.lock().unwrap().clone();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent.last().map(Vec::as_slice), Some(close_pkt.as_slice()));
        fb.answered().await;
    }
}
