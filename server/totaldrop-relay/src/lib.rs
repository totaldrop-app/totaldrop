// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
//! The TotalDrop relay (spec section 6).
//!
//! It does two jobs, both described in [`totaldrop_proto::relay`]:
//!
//! - **address discovery**: a STUN responder (Binding requests only) that
//!   tells a device the address and port it saw, for relays that are run
//!   without a separate STUN server;
//! - **forwarding** on WebSocket: devices sign in with a single-use endpoint
//!   key, and the relay passes QUIC datagrams between keys.
//!
//! What crosses the relay is already encrypted end to end. The relay keeps
//! nothing on disk and logs nothing about clients: no addresses, no keys, no
//! traffic. Each connection is capped in rate and idle time, and each pair is
//! capped in total bytes per key and total lifetime across reconnects, kept in
//! memory under a random-keyed hash until the pair's window expires.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{Notify, Semaphore, mpsc, oneshot};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use totaldrop_proto::relay as wire;

/// The WebSocket path of forwarding.
pub const PATH: &str = "/v0/relay";

/// How long the WebSocket handshake, signing in and every write may take.
const IO_TIMEOUT: Duration = Duration::from_secs(10);
/// Pause after a transient `accept()` or `recv_from()` error to avoid a busy loop.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(50);
/// Time to let the writer task send its RFC 6455 Close frame after `leave()`.
const CLOSE_FLUSH: Duration = Duration::from_millis(500);

/// Open sockets on one pair waiting to sign in without `X-TotalDrop-Auth`
/// (matches `MAX_WAITING` in `server/relay-worker`, #78).
const MAX_WAITING: usize = 2;
/// Maximum authenticated sockets (signed-in or pre-authenticated) per key on
/// one pair (matches `MAX_SOCKETS_PER_KEY` in `server/relay-worker`, #78).
const MAX_SOCKETS_PER_KEY: usize = 16;
/// Maximum authenticated sockets (or unsigned sockets) on one pair (matches
/// `MAX_SOCKETS` in `server/relay-worker`, #78).
const MAX_SOCKETS: usize = 32;
/// Hard total ceiling of all open/CLOSING sockets on one pair (matches
/// `MAX_TOTAL_SOCKETS` in `server/relay-worker`, #78).
const MAX_TOTAL_SOCKETS: usize = 64;
/// Bounded wait for a client's Close reply or TCP EOF after a server-initiated
/// Close frame so lingering sockets remain counted against ceilings without
/// pinning tasks indefinitely (#78).
const CLOSE_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Limits. The defaults suit one small server.
#[derive(Debug, Clone)]
pub struct Config {
    /// Devices connected at once.
    pub max_clients: usize,
    /// Pairs whose byte and time totals are kept in memory at once.
    pub max_pairs: usize,
    /// Bytes per second one device may send through the relay.
    pub rate: u64,
    /// Bytes one key may send on a pair in total, across reconnects.
    pub session_bytes: u64,
    /// How long one pair may use the relay, from its first sign-in.
    pub session_time: Duration,
    /// A connection that sends no datagram for this long is closed; pings do
    /// not count.
    pub idle: Duration,
    /// Datagrams queued for one device before more are dropped.
    pub queue: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_clients: 2_000,
            max_pairs: 100_000,
            rate: 8 * 1024 * 1024,
            // Self-hosted relays keep the generous 32 GiB / 6 h default
            // (ADR 0027's 2 GiB / 2 h cap applies to hosted relay.totaldrop.app;
            // operators can override via SESSION_BYTES / SESSION_TIME_MS,
            // matching server/relay-worker).
            session_bytes: 32 * 1024 * 1024 * 1024,
            session_time: Duration::from_secs(6 * 60 * 60),
            idle: Duration::from_secs(60),
            queue: 1_024,
        }
    }
}

/// Upper bound on `SESSION_TIME_MS` overrides (365 days) so
/// `Instant::checked_add(cfg.session_time)` can never overflow on any platform
/// and silently reject all incoming sessions.
const MAX_SESSION_TIME_MS: u64 = 365 * 24 * 60 * 60 * 1_000;

impl Config {
    /// Default limits with optional `SESSION_BYTES` (bytes) and
    /// `SESSION_TIME_MS` (milliseconds, capped at 365 days) overrides from the
    /// process environment (ADR 0027, matching `server/relay-worker`). Missing,
    /// zero, out-of-range, or invalid values keep the defaults.
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_env_with(|key| std::env::var(key).ok())
    }

    fn from_env_with(mut get: impl FnMut(&str) -> Option<String>) -> Self {
        let mut cfg = Self::default();
        if let Some(bytes) = get("SESSION_BYTES").and_then(|v| parse_positive_u64(&v)) {
            cfg.session_bytes = bytes;
        }
        if let Some(ms) = get("SESSION_TIME_MS")
            .and_then(|v| parse_positive_u64(&v))
            .filter(|&ms| ms <= MAX_SESSION_TIME_MS)
        {
            cfg.session_time = Duration::from_millis(ms);
        }
        cfg
    }
}

fn parse_positive_u64(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().filter(|&n| n > 0)
}

type Outbox = mpsc::Sender<Vec<u8>>;

/// The two endpoint keys a pair path names.
type Pair = ([u8; 32], [u8; 32]);

/// Random-keyed HMAC digest of a pair or endpoint key, so raw public keys do
/// not stay in memory after their sockets close.
type Tag = [u8; 32];

fn hmac_key() -> std::io::Result<ring::hmac::Key> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|e| std::io::Error::other(format!("OS randomness unavailable: {e}")))?;
    Ok(ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &secret))
}

fn pair_tag(secret: &ring::hmac::Key, pair: &Pair) -> Tag {
    let mut ctx = ring::hmac::Context::with_key(secret);
    ctx.update(b"totaldrop relay pair v0");
    ctx.update(&pair.0);
    ctx.update(&pair.1);
    let mut out = [0u8; 32];
    if let Some(b) = ctx.sign().as_ref().get(..32) {
        out.copy_from_slice(b);
    }
    out
}

fn key_tag(secret: &ring::hmac::Key, key: &[u8; 32]) -> Tag {
    let mut ctx = ring::hmac::Context::with_key(secret);
    ctx.update(b"totaldrop relay key v0");
    ctx.update(key);
    let mut out = [0u8; 32];
    if let Some(b) = ctx.sign().as_ref().get(..32) {
        out.copy_from_slice(b);
    }
    out
}

/// One signed-in connection.
#[derive(Debug)]
struct Client {
    /// Connection number, so a connection removes only its own entry.
    id: u64,
    /// The pair it signed in on: a datagram reaches a key only on the same
    /// pair.
    pair: Pair,
    pair_tag: Tag,
    pair_gen: u64,
    outbox: Outbox,
    /// Ends the connection: it was replaced, or the other side left.
    end: Arc<Notify>,
}

/// Running totals for one pair across reconnects (#190).
#[derive(Debug)]
struct PairRecord {
    generation: u64,
    started: Instant,
    keys: (Tag, Tag),
    /// Bytes sent by `(pair.0, pair.1)`.
    sent: (u64, u64),
    /// Set once either key exceeds `Config::session_bytes`.
    over: bool,
    /// Signed-in sockets currently open on this pair.
    live: u8,
    /// Non-zero stamp matching the latest entry in `State::inactive` while
    /// `live == 0`; `0` while at least one socket is open.
    inactive_stamp: u64,
}

type OrderEntry = (Tag, u64, Instant, (Tag, Tag));

#[derive(Debug, Default)]
struct State {
    clients: HashMap<[u8; 32], Client>,
    pairs: HashMap<Tag, PairRecord>,
    /// Pairs in creation order, so expired entries sit at the front.
    order: VecDeque<OrderEntry>,
    /// Inactive non-`over` pairs (`live == 0 && !over`) in FIFO disconnect
    /// order for amortized `O(1)` eviction without scanning `order` (#190, #1044).
    inactive: VecDeque<(Tag, u64, u64)>,
    /// Inactive `over`-limit pairs (`live == 0 && over`), evicted only after
    /// `inactive` is empty so reconnect rate limits survive pressure while
    /// never refusing new legitimate transfers (#1044).
    inactive_over: VecDeque<(Tag, u64, u64)>,
    /// Which pair each single-use key signed in on: `(pair_tag, gen, started)`.
    key_pair: HashMap<Tag, (Tag, u64, Instant)>,
    next_gen: u64,
    inactive_seq: u64,
}

impl State {
    fn drop_entry(&mut self, (ptag, generation, _, ktags): OrderEntry) {
        if self
            .pairs
            .get(&ptag)
            .is_some_and(|r| r.generation == generation)
        {
            self.pairs.remove(&ptag);
        }
        for kt in [ktags.0, ktags.1] {
            if self
                .key_pair
                .get(&kt)
                .is_some_and(|&(_, g, _)| g == generation)
            {
                self.key_pair.remove(&kt);
            }
        }
    }

    fn note_inactive(&mut self, ptag: Tag) {
        self.inactive_seq = self.inactive_seq.wrapping_add(1).max(1);
        let stamp = self.inactive_seq;
        let is_over = if let Some(rec) = self.pairs.get_mut(&ptag)
            && rec.live == 0
        {
            rec.inactive_stamp = stamp;
            let entry = (ptag, rec.generation, stamp);
            if rec.over {
                self.inactive_over.push_back(entry);
                true
            } else {
                self.inactive.push_back(entry);
                false
            }
        } else {
            return;
        };
        let cap = self.pairs.len().saturating_mul(2).max(64);
        if is_over {
            if self.inactive_over.len() > cap {
                let pairs = &self.pairs;
                self.inactive_over.retain(|&(pt, g, st)| {
                    pairs.get(&pt).is_some_and(|r| {
                        r.generation == g && r.live == 0 && r.inactive_stamp == st && r.over
                    })
                });
            }
        } else if self.inactive.len() > cap {
            let pairs = &self.pairs;
            self.inactive.retain(|&(pt, g, st)| {
                pairs.get(&pt).is_some_and(|r| {
                    r.generation == g && r.live == 0 && r.inactive_stamp == st && !r.over
                })
            });
        }
    }

    fn trim_stale_inactive(&mut self) {
        while let Some(&(ptag, generation, stamp)) = self.inactive.front() {
            let valid = self.pairs.get(&ptag).is_some_and(|r| {
                r.generation == generation && r.live == 0 && r.inactive_stamp == stamp && !r.over
            });
            if valid {
                break;
            }
            self.inactive.pop_front();
        }
        while let Some(&(ptag, generation, stamp)) = self.inactive_over.front() {
            let valid = self.pairs.get(&ptag).is_some_and(|r| {
                r.generation == generation && r.live == 0 && r.inactive_stamp == stamp && r.over
            });
            if valid {
                break;
            }
            self.inactive_over.pop_front();
        }
    }

    fn sweep(&mut self, now: Instant, session_time: Duration) {
        while let Some(&(_, _, started, _)) = self.order.front() {
            if now.saturating_duration_since(started) < session_time {
                break;
            }
            if let Some(entry) = self.order.pop_front() {
                self.drop_entry(entry);
            }
        }
        self.trim_stale_inactive();
    }

    /// Free inactive pair slots when `pairs.len() >= max_pairs` (#190, #1044).
    /// Reconnect rate limiting is best-effort once the table is full: non-`over`
    /// inactive pairs are evicted first, falling back to `over`-limit inactive
    /// pairs so new legitimate transfers are never locked out while any inactive
    /// slot exists.
    fn make_room(&mut self, max_pairs: usize) {
        while self.pairs.len() >= max_pairs {
            let next = if let Some(entry) = self.pop_valid_inactive(false) {
                entry
            } else if let Some(entry) = self.pop_valid_inactive(true) {
                entry
            } else {
                break;
            };
            let (ptag, generation) = next;
            if let Some(rec) = self.pairs.remove(&ptag) {
                for kt in [rec.keys.0, rec.keys.1] {
                    if self
                        .key_pair
                        .get(&kt)
                        .is_some_and(|&(_, g, _)| g == generation)
                    {
                        self.key_pair.remove(&kt);
                    }
                }
            }
        }
        if self.order.len() > max_pairs.saturating_mul(2).max(64) {
            let pairs = &self.pairs;
            self.order
                .retain(|&(pt, g, _, _)| pairs.get(&pt).is_some_and(|r| r.generation == g));
        }
    }

    fn pop_valid_inactive(&mut self, want_over: bool) -> Option<(Tag, u64)> {
        let queue = if want_over {
            &mut self.inactive_over
        } else {
            &mut self.inactive
        };
        while let Some((ptag, generation, stamp)) = queue.pop_front() {
            let valid = self.pairs.get(&ptag).is_some_and(|r| {
                r.generation == generation
                    && r.live == 0
                    && r.inactive_stamp == stamp
                    && r.over == want_over
            });
            if valid {
                return Some((ptag, generation));
            }
        }
        None
    }
}

#[derive(Debug, Default)]
struct PairSockets {
    total: usize,
    auth_total: usize,
    by_key: HashMap<Tag, usize>,
}

#[derive(Debug, Default)]
struct WaitingState {
    unsigned: HashMap<Tag, VecDeque<(u64, Arc<Notify>)>>,
    preauth: HashMap<(Tag, Tag), (u64, Arc<Notify>)>,
    sockets: HashMap<Tag, PairSockets>,
}

impl WaitingState {
    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.unsigned.is_empty() && self.preauth.is_empty() && self.sockets.is_empty()
    }
}

/// Tracks one open (or lingering `CLOSING`) WebSocket against per-pair and
/// per-key ceilings matching `server/relay-worker` (#78).
struct PairSocketGuard {
    waiting: Arc<std::sync::Mutex<WaitingState>>,
    ptag: Tag,
    auth_key: Option<Tag>,
}

impl PairSocketGuard {
    /// Marks an unsigned socket as authenticated once it passes `TDR0` sign-in,
    /// enforcing the same per-key and per-pair ceilings as pre-auth Upgrade (#78).
    fn promote_auth(&mut self, ktag: Tag) -> bool {
        if self.auth_key.is_some() {
            return true;
        }
        let mut state = lock_waiting(&self.waiting);
        let entry = state.sockets.entry(self.ptag).or_default();
        let own_auth = entry.by_key.get(&ktag).copied().unwrap_or(0);
        if own_auth >= MAX_SOCKETS_PER_KEY
            || entry.auth_total >= MAX_SOCKETS
            || entry.total > MAX_TOTAL_SOCKETS
        {
            return false;
        }
        entry.auth_total = entry.auth_total.saturating_add(1);
        let count = entry.by_key.entry(ktag).or_insert(0);
        *count = count.saturating_add(1);
        self.auth_key = Some(ktag);
        true
    }
}

impl Drop for PairSocketGuard {
    fn drop(&mut self) {
        let mut state = lock_waiting(&self.waiting);
        let remove_pair = if let Some(entry) = state.sockets.get_mut(&self.ptag) {
            entry.total = entry.total.saturating_sub(1);
            if let Some(ktag) = self.auth_key {
                entry.auth_total = entry.auth_total.saturating_sub(1);
                let remove_key = if let Some(count) = entry.by_key.get_mut(&ktag) {
                    *count = count.saturating_sub(1);
                    *count == 0
                } else {
                    false
                };
                if remove_key {
                    entry.by_key.remove(&ktag);
                }
            }
            entry.total == 0
        } else {
            false
        };
        if remove_pair {
            state.sockets.remove(&self.ptag);
        }
    }
}

/// Sends an RFC 6455 Close frame and waits (bounded by `CLOSE_HANDSHAKE_TIMEOUT`)
/// for the peer's Close reply or TCP EOF so lingering `CLOSING` sockets remain
/// counted against the per-pair ceilings just like Durable Object `getWebSockets()`.
async fn close_and_wait(
    ws: &mut tokio_tungstenite::WebSocketStream<TcpStream>,
    code: CloseCode,
    reason: &'static str,
) {
    let _ = tokio::time::timeout(
        Duration::from_secs(1),
        ws.send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        }))),
    )
    .await;
    let _ = tokio::time::timeout(CLOSE_HANDSHAKE_TIMEOUT, async {
        while let Some(Ok(msg)) = ws.next().await {
            if matches!(msg, Message::Close(_)) {
                break;
            }
        }
    })
    .await;
}

fn lock_state(state: &std::sync::Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn lock_waiting(
    waiting: &std::sync::Mutex<WaitingState>,
) -> std::sync::MutexGuard<'_, WaitingState> {
    waiting
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

enum WaitingSlot {
    Unsigned { ptag: Tag },
    Preauth { ptag: Tag, ktag: Tag },
}

/// Removes a waiting socket (unsigned or pre-authenticated) from
/// `Relay::waiting` on drop and deletes empty pair entries so the maps
/// never leak (#78).
struct WaitingGuard {
    waiting: Arc<std::sync::Mutex<WaitingState>>,
    slot: WaitingSlot,
    id: u64,
}

impl Drop for WaitingGuard {
    fn drop(&mut self) {
        let mut state = lock_waiting(&self.waiting);
        match self.slot {
            WaitingSlot::Unsigned { ptag } => {
                if let Some(queue) = state.unsigned.get_mut(&ptag) {
                    queue.retain(|(id, _)| *id != self.id);
                    if queue.is_empty() {
                        state.unsigned.remove(&ptag);
                    }
                }
            }
            WaitingSlot::Preauth { ptag, ktag } => {
                if state
                    .preauth
                    .get(&(ptag, ktag))
                    .is_some_and(|(id, _)| *id == self.id)
                {
                    state.preauth.remove(&(ptag, ktag));
                }
            }
        }
    }
}

/// A running relay.
#[derive(Debug, Clone)]
pub struct Relay {
    state: Arc<std::sync::Mutex<State>>,
    waiting: Arc<std::sync::Mutex<WaitingState>>,
    secret: Arc<ring::hmac::Key>,
    next: Arc<std::sync::atomic::AtomicU64>,
    accepted: Arc<std::sync::atomic::AtomicU64>,
    forwarded: Arc<std::sync::atomic::AtomicU64>,
    slots: Arc<Semaphore>,
    config: Arc<Config>,
}

impl Relay {
    /// A relay with the given limits. Fails closed if OS randomness for the
    /// per-process HMAC key is unavailable.
    pub fn new(config: Config) -> std::io::Result<Self> {
        Ok(Self {
            state: Arc::default(),
            waiting: Arc::default(),
            secret: Arc::new(hmac_key()?),
            next: Arc::default(),
            accepted: Arc::default(),
            forwarded: Arc::default(),
            slots: Arc::new(Semaphore::new(config.max_clients)),
            config: Arc::new(config),
        })
    }

    /// Devices signed in right now, for tests and health checks.
    pub async fn client_count(&self) -> usize {
        lock_state(&self.state).clients.len()
    }

    /// Pairs whose running totals are currently held in memory, for tests.
    pub async fn pair_count(&self) -> usize {
        lock_state(&self.state).pairs.len()
    }

    /// TCP connections accepted since start: one total, for tests.
    pub fn connections_accepted(&self) -> u64 {
        self.accepted.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Bytes of datagrams forwarded since start: one total, nothing per
    /// client, for tests and health checks.
    pub fn forwarded_bytes(&self) -> u64 {
        self.forwarded.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Periodically forget expired pair records even when no new traffic
    /// arrives.
    async fn sweep_loop(&self) {
        let step = self
            .config
            .session_time
            .checked_div(2)
            .unwrap_or(Duration::from_secs(60))
            .clamp(Duration::from_millis(50), Duration::from_secs(60));
        let mut ticker = tokio::time::interval(step);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            lock_state(&self.state).sweep(Instant::now(), self.config.session_time);
        }
    }

    /// Answer STUN Binding requests on `socket` until the task is dropped.
    pub async fn discovery(socket: UdpSocket) {
        let mut buf = [0u8; 548];
        loop {
            let Ok((n, from)) = socket.recv_from(&mut buf).await else {
                tokio::time::sleep(ACCEPT_BACKOFF).await;
                continue;
            };
            if let Some(id) = buf.get(..n).and_then(wire::parse_stun_request) {
                let _ = socket.send_to(&wire::stun_response(&id, from), from).await;
            }
        }
    }

    /// Accept WebSocket connections on `listener` and sweep expired pair
    /// records until the task is dropped.
    pub async fn serve(self, listener: TcpListener) {
        let sweeping = self.clone();
        tokio::join!(self.accept_loop(listener), sweeping.sweep_loop());
    }

    async fn accept_loop(self, listener: TcpListener) {
        loop {
            let Ok((stream, _addr)) = listener.accept().await else {
                tokio::time::sleep(ACCEPT_BACKOFF).await;
                continue;
            };
            self.accepted
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Ok(permit) = self.slots.clone().try_acquire_owned() else {
                // Over capacity: drop the connection without reading it.
                drop(stream);
                continue;
            };
            let relay = self.clone();
            tokio::spawn(async move {
                relay.handle(stream).await;
                drop(permit);
            });
        }
    }

    // The handshake callback's error type is fixed by tungstenite.
    #[allow(clippy::result_large_err)]
    async fn handle(&self, stream: TcpStream) {
        let _ = stream.set_nodelay(true);
        let mut ws_config = WebSocketConfig::default();
        ws_config.max_message_size = Some(wire::MAX_MESSAGE);
        ws_config.max_frame_size = Some(wire::MAX_MESSAGE);
        let mut parsed_pair: Option<Pair> = None;
        let mut preauth_key: Option<[u8; 32]> = None;
        let mut waiting_guard: Option<WaitingGuard> = None;
        let mut socket_guard: Option<PairSocketGuard> = None;
        let mut wait_evict: Option<(Arc<Notify>, CloseCode, &'static str)> = None;
        let callback = |req: &Request, resp: Response| {
            let resp = refuse_browsers(req, resp)?;
            // `/v0/relay/<pair>` names the only two keys that may sign in here,
            // and the only two that datagrams may pass between (as on the
            // Cloudflare relay). Any other path is refused with 404 before upgrading (#768).
            let Some((pair_str, pair)) = req
                .uri()
                .path()
                .strip_prefix(PATH)
                .and_then(|rest| rest.strip_prefix('/'))
                .and_then(|s| wire::parse_pair_name(s).map(|p| (s, p)))
            else {
                return Err(http_error(StatusCode::NOT_FOUND, Some("not found\n")));
            };
            let ptag = pair_tag(&self.secret, &pair);
            let mut auth_headers = req.headers().get_all(wire::AUTH_HEADER).iter();
            match (auth_headers.next(), auth_headers.next()) {
                (Some(_), Some(_)) => {
                    return Err(http_error(StatusCode::FORBIDDEN, None));
                }
                (Some(raw), None) => {
                    let Some(now_secs) = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .map(|d| d.as_secs())
                    else {
                        return Err(http_error(StatusCode::FORBIDDEN, None));
                    };
                    let Some(key) = verify_connect_auth(pair_str, pair, raw, now_secs) else {
                        return Err(http_error(StatusCode::FORBIDDEN, None));
                    };
                    let now = Instant::now();
                    let ktag = key_tag(&self.secret, &key);
                    {
                        let state = lock_state(&self.state);
                        if state.clients.get(&key).is_some_and(|old| old.pair != pair) {
                            return Err(http_error(StatusCode::FORBIDDEN, None));
                        }
                        if let Some(&(bound, _, started)) = state.key_pair.get(&ktag)
                            && now.saturating_duration_since(started) < self.config.session_time
                            && bound != ptag
                        {
                            return Err(http_error(StatusCode::FORBIDDEN, None));
                        }
                        if let Some(rec) = state.pairs.get(&ptag)
                            && now.saturating_duration_since(rec.started) < self.config.session_time
                            && rec.over
                        {
                            return Err(http_error(StatusCode::FORBIDDEN, None));
                        }
                    }
                    let mut waiting = lock_waiting(&self.waiting);
                    let (total, auth_total, own_auth) =
                        waiting.sockets.get(&ptag).map_or((0, 0, 0), |s| {
                            (
                                s.total,
                                s.auth_total,
                                s.by_key.get(&ktag).copied().unwrap_or(0),
                            )
                        });
                    // Enforce per-key fairness and hard pair ceilings before
                    // closing any live waiter so a 409 never disrupts one (#78).
                    if own_auth >= MAX_SOCKETS_PER_KEY
                        || auth_total >= MAX_SOCKETS
                        || total >= MAX_TOTAL_SOCKETS
                    {
                        return Err(http_error(StatusCode::CONFLICT, None));
                    }
                    let entry = waiting.sockets.entry(ptag).or_default();
                    entry.total = entry.total.saturating_add(1);
                    entry.auth_total = entry.auth_total.saturating_add(1);
                    let count = entry.by_key.entry(ktag).or_insert(0);
                    *count = count.saturating_add(1);
                    socket_guard = Some(PairSocketGuard {
                        waiting: Arc::clone(&self.waiting),
                        ptag,
                        auth_key: Some(ktag),
                    });
                    preauth_key = Some(key);
                    let wait_id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let evict = Arc::new(Notify::new());
                    if let Some((_, prev_evict)) = waiting
                        .preauth
                        .insert((ptag, ktag), (wait_id, Arc::clone(&evict)))
                    {
                        prev_evict.notify_one();
                    }
                    let live_unsigned = waiting.unsigned.get(&ptag).map_or(0, VecDeque::len);
                    if (live_unsigned >= MAX_WAITING || total >= MAX_SOCKETS)
                        && let Some(queue) = waiting.unsigned.get_mut(&ptag)
                        && let Some((_, victim)) = queue.pop_front()
                    {
                        victim.notify_one();
                    }
                    waiting_guard = Some(WaitingGuard {
                        waiting: Arc::clone(&self.waiting),
                        slot: WaitingSlot::Preauth { ptag, ktag },
                        id: wait_id,
                    });
                    wait_evict = Some((evict, CloseCode::Normal, "replaced"));
                }
                (None, _) => {
                    let mut waiting = lock_waiting(&self.waiting);
                    let total = waiting.sockets.get(&ptag).map_or(0, |s| s.total);
                    let live_unsigned = waiting.unsigned.get(&ptag).map_or(0, VecDeque::len);
                    if live_unsigned >= MAX_WAITING || total >= MAX_SOCKETS {
                        return Err(http_error(StatusCode::CONFLICT, None));
                    }
                    waiting.sockets.entry(ptag).or_default().total = total.saturating_add(1);
                    socket_guard = Some(PairSocketGuard {
                        waiting: Arc::clone(&self.waiting),
                        ptag,
                        auth_key: None,
                    });
                    let wait_id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let evict = Arc::new(Notify::new());
                    waiting
                        .unsigned
                        .entry(ptag)
                        .or_default()
                        .push_back((wait_id, Arc::clone(&evict)));
                    waiting_guard = Some(WaitingGuard {
                        waiting: Arc::clone(&self.waiting),
                        slot: WaitingSlot::Unsigned { ptag },
                        id: wait_id,
                    });
                    wait_evict = Some((evict, CloseCode::Policy, "evicted"));
                }
            }
            parsed_pair = Some(pair);
            Ok(resp)
        };
        let Ok(Ok(mut ws)) = tokio::time::timeout(
            IO_TIMEOUT,
            tokio_tungstenite::accept_hdr_async_with_config(stream, callback, Some(ws_config)),
        )
        .await
        else {
            return;
        };
        let Some(pair) = parsed_pair else {
            return;
        };

        // Sign in: the device proves it holds the endpoint key it claims.
        let mut challenge = [0u8; 32];
        if getrandom::fill(&mut challenge).is_err() {
            return;
        }
        enum SignIn {
            Ok([u8; 32]),
            Mismatch,
            BadHello,
            Failed,
        }
        let sign_in = async {
            if ws
                .send(Message::Binary(wire::challenge(&challenge).into()))
                .await
                .is_err()
            {
                return SignIn::Failed;
            }
            let hello = match ws.next().await {
                Some(Ok(Message::Binary(b))) => match wire::parse_hello(&b) {
                    Some(h) => h,
                    None => return SignIn::BadHello,
                },
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return SignIn::Failed,
                Some(Ok(_)) => return SignIn::BadHello,
            };
            let (key, signature) = hello;
            if key != pair.0 && key != pair.1 {
                return SignIn::Mismatch;
            }
            if preauth_key.is_some_and(|k| k != key) {
                return SignIn::Mismatch;
            }
            if ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
                .verify(&wire::signed_bytes(&challenge), &signature)
                .is_err()
            {
                return SignIn::BadHello;
            }
            SignIn::Ok(key)
        };
        let signed_in = if let Some((evict, code, reason)) = wait_evict.as_ref() {
            tokio::select! {
                () = evict.notified() => {
                    drop(waiting_guard);
                    close_and_wait(&mut ws, *code, reason).await;
                    return;
                }
                res = tokio::time::timeout(IO_TIMEOUT, sign_in) => res,
            }
        } else {
            tokio::time::timeout(IO_TIMEOUT, sign_in).await
        };
        let still_owns_slot = match waiting_guard.as_ref().map(|g| (&g.slot, g.id)) {
            Some((WaitingSlot::Preauth { ptag, ktag }, wait_id)) => lock_waiting(&self.waiting)
                .preauth
                .get(&(*ptag, *ktag))
                .is_some_and(|(wid, _)| *wid == wait_id),
            _ => true,
        };
        drop(waiting_guard);
        if !still_owns_slot {
            close_and_wait(&mut ws, CloseCode::Normal, "replaced").await;
            return;
        }
        let key = match signed_in {
            Ok(SignIn::Ok(key)) => key,
            Ok(SignIn::Mismatch) => {
                close_and_wait(&mut ws, CloseCode::Policy, "not this pair").await;
                return;
            }
            Ok(SignIn::BadHello) => {
                close_and_wait(&mut ws, CloseCode::Policy, "bad hello").await;
                return;
            }
            _ => return,
        };
        let second_side = key != pair.0;
        let other = if second_side { pair.0 } else { pair.1 };

        let (outbox, mut inbox) = mpsc::channel::<Vec<u8>>(self.config.queue);
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let end = Arc::new(Notify::new());
        let ptag = pair_tag(&self.secret, &pair);
        let ktags = (
            key_tag(&self.secret, &pair.0),
            key_tag(&self.secret, &pair.1),
        );
        let ktag = if second_side { ktags.1 } else { ktags.0 };
        if let Some(guard) = socket_guard.as_mut()
            && !guard.promote_auth(ktag)
        {
            close_and_wait(&mut ws, CloseCode::Policy, "limit reached").await;
            return;
        }

        let admitted = {
            let now = Instant::now();
            let mut state = lock_state(&self.state);
            state.sweep(now, self.config.session_time);

            // One pair per key: keys are single-use, so a key on a second
            // pair within its window is refused even after disconnecting
            // (#190). (The Cloudflare relay has one object per pair and
            // cannot see this.)
            if state.clients.get(&key).is_some_and(|old| old.pair != pair) {
                return;
            }
            if let Some(&(bound, _, started)) = state.key_pair.get(&ktag)
                && now.saturating_duration_since(started) < self.config.session_time
                && bound != ptag
            {
                return;
            }

            let (pair_gen, started) = if let Some(rec) = state.pairs.get(&ptag)
                && now.saturating_duration_since(rec.started) < self.config.session_time
            {
                if rec.over {
                    return;
                }
                (rec.generation, rec.started)
            } else {
                // Refuse sign-in when no pair record can be created so live
                // load can never bypass per-pair reconnect limits (#190).
                if self.config.max_pairs == 0 {
                    return;
                }
                state.make_room(self.config.max_pairs);
                if state.pairs.len() >= self.config.max_pairs {
                    return;
                }
                let generation = state.next_gen;
                state.next_gen = state.next_gen.wrapping_add(1);
                state.pairs.insert(
                    ptag,
                    PairRecord {
                        generation,
                        started: now,
                        keys: ktags,
                        sent: (0, 0),
                        over: false,
                        live: 0,
                        inactive_stamp: 0,
                    },
                );
                state.order.push_back((ptag, generation, now, ktags));
                (generation, now)
            };

            let Some(deadline) = started
                .checked_add(self.config.session_time)
                .filter(|&d| now < d)
            else {
                return;
            };
            state.key_pair.insert(ktag, (ptag, pair_gen, started));
            // The holder of the key signed in again on its pair: its old
            // socket died without this relay noticing (a Wi-Fi switch, NAT
            // rebinding). The new one takes over at once, before QUIC gives
            // up (#190). Only the key's holder can sign in.
            let replaced = state.clients.insert(
                key,
                Client {
                    id,
                    pair,
                    pair_tag: ptag,
                    pair_gen,
                    outbox,
                    end: end.clone(),
                },
            );
            if let Some(old) = replaced {
                let became_inactive = state
                    .pairs
                    .get_mut(&old.pair_tag)
                    .filter(|r| r.generation == old.pair_gen)
                    .is_some_and(|old_rec| {
                        old_rec.live = old_rec.live.saturating_sub(1);
                        old_rec.live == 0
                    });
                if became_inactive {
                    state.note_inactive(old.pair_tag);
                }
                old.end.notify_one();
            }
            if let Some(rec) = state
                .pairs
                .get_mut(&ptag)
                .filter(|r| r.generation == pair_gen)
            {
                rec.live = rec.live.saturating_add(1);
                rec.inactive_stamp = 0;
            }
            (pair_gen, deadline)
        };
        let (pair_gen, deadline) = admitted;

        if !matches!(
            tokio::time::timeout(IO_TIMEOUT, ws.send(Message::Binary(wire::ok().into()))).await,
            Ok(Ok(()))
        ) {
            self.leave(&key, id);
            return;
        }

        let (close_tx, close_rx) = oneshot::channel::<CloseFrame>();
        let mut close_rx = Some(close_rx);
        let (mut sink, mut source) = ws.split();
        let mut writer = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    frame = async {
                        match close_rx.as_mut() {
                            Some(rx) => rx.await,
                            None => std::future::pending().await,
                        }
                    } => {
                        close_rx = None;
                        if let Ok(close) = frame {
                            let _ = tokio::time::timeout(
                                Duration::from_secs(1),
                                sink.send(Message::Close(Some(close))),
                            )
                            .await;
                            return;
                        }
                    }
                    msg = inbox.recv() => match msg {
                        Some(frame) => {
                            let sent = tokio::time::timeout(
                                IO_TIMEOUT,
                                sink.send(Message::Binary(frame.into())),
                            )
                            .await;
                            if !matches!(sent, Ok(Ok(()))) {
                                break;
                            }
                        }
                        None => break,
                    },
                }
            }
            let _ = tokio::time::timeout(CLOSE_FLUSH, sink.close()).await;
        });

        // Idle time counts from the last datagram: pings keep TCP alive but
        // do not keep a connection that carries nothing.
        let mut last_data = Instant::now();
        let mut budget = Budget::new(self.config.rate);
        let mut writer_done = false;
        let mut session_over = false;
        loop {
            if writer.is_finished() {
                writer_done = true;
                break;
            }
            let now = Instant::now();
            let Some(until_end) = deadline
                .checked_duration_since(now)
                .filter(|w| !w.is_zero())
            else {
                session_over = true;
                break;
            };
            let Some(until_idle) = self
                .config
                .idle
                .checked_sub(last_data.elapsed())
                .filter(|w| !w.is_zero())
            else {
                break;
            };
            let wait = until_end.min(until_idle);
            let next = tokio::select! {
                () = end.notified() => {
                    session_over = Instant::now() >= deadline;
                    break;
                }
                _ = &mut writer => {
                    writer_done = true;
                    break;
                }
                next = tokio::time::timeout(wait, source.next()) => match next {
                    Ok(Some(Ok(m))) => m,
                    Err(_) => {
                        session_over = Instant::now() >= deadline;
                        break;
                    }
                    _ => break,
                },
            };
            let frame = match next {
                Message::Binary(b) => b,
                Message::Ping(_) | Message::Pong(_) => continue,
                _ => break,
            };
            let Some((to, datagrams)) = wire::parse_frame(&frame) else {
                break;
            };
            // Only the other key of this pair is a destination.
            if to != other {
                break;
            }
            last_data = Instant::now();
            let payload: usize = datagrams.iter().map(|d| d.len()).sum();
            let size = u64::try_from(frame.len()).unwrap_or(u64::MAX);
            // Charge the sender's allowance and look up the peer's outbox
            // under a single state lock (#190).
            let Some(target) =
                self.spend_and_lookup(&key, id, &ptag, pair_gen, second_side, size, &to, &pair)
            else {
                session_over = Instant::now() >= deadline;
                break;
            };
            // Slow the sender down instead of dropping: TCP pushes back, while
            // staying bounded by the pair deadline (#78).
            let Some(until_end) = deadline
                .checked_duration_since(Instant::now())
                .filter(|w| !w.is_zero())
            else {
                session_over = true;
                break;
            };
            if tokio::time::timeout(until_end, budget.spend(size))
                .await
                .is_err()
            {
                session_over = true;
                break;
            }
            if let Some(target) = target {
                // A full queue drops, like a busy network; QUIC recovers.
                // Same message with the source key in place of the target's.
                let mut out = frame.to_vec();
                if let Some(head) = out.get_mut(..32) {
                    head.copy_from_slice(&key);
                }
                if target.try_send(out).is_ok() {
                    let n = u64::try_from(payload).unwrap_or(0);
                    self.forwarded
                        .fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
        if session_over {
            let _ = close_tx.send(CloseFrame {
                code: CloseCode::Policy,
                reason: "session over".into(),
            });
            self.leave(&key, id);
            if !writer_done
                && tokio::time::timeout(Duration::from_secs(1), &mut writer)
                    .await
                    .is_err()
            {
                writer.abort();
            }
        } else {
            // Drop `close_tx` and our `outbox` from `clients` first so `inbox`
            // closes and `writer` sends its RFC 6455 Close frame before exiting (#768).
            drop(close_tx);
            self.leave(&key, id);
            if !writer_done
                && tokio::time::timeout(CLOSE_FLUSH, &mut writer)
                    .await
                    .is_err()
            {
                writer.abort();
            }
        }
    }

    /// Charge `size` bytes to `ptag`/`pair_gen` and resolve `to`'s outbox
    /// under one lock acquisition (#190). Returns `None` once the caller is no
    /// longer the active connection for `key`, the byte limit is exceeded, or
    /// the pair record has expired.
    #[expect(clippy::too_many_arguments)]
    fn spend_and_lookup(
        &self,
        key: &[u8; 32],
        id: u64,
        ptag: &Tag,
        pair_gen: u64,
        second_side: bool,
        size: u64,
        to: &[u8; 32],
        pair: &Pair,
    ) -> Option<Option<Outbox>> {
        let mut state = lock_state(&self.state);
        // A replaced or departed socket must never mutate pair totals or flip
        // `over` on an inactive record that already sits in `state.inactive`
        // (#1044).
        if !state.clients.get(key).is_some_and(|c| c.id == id) {
            return None;
        }
        let mut need_requeue = false;
        let over = {
            let rec = state
                .pairs
                .get_mut(ptag)
                .filter(|r| r.generation == pair_gen)?;
            let was_over = rec.over;
            let slot = if second_side {
                &mut rec.sent.1
            } else {
                &mut rec.sent.0
            };
            *slot = slot.saturating_add(size);
            if *slot > self.config.session_bytes || rec.over {
                rec.over = true;
                if !was_over && rec.live == 0 {
                    need_requeue = true;
                }
                true
            } else {
                false
            }
        };
        if over {
            // Defense-in-depth: keep `inactive`/`inactive_over` consistent if
            // `over` ever flips while `live == 0`.
            if need_requeue {
                state.note_inactive(*ptag);
            }
            return None;
        }
        // The target must have signed in on this same pair: a key that is
        // part of two pairs is reachable only from the one it chose.
        let target = state
            .clients
            .get(to)
            .filter(|c| c.pair == *pair)
            .map(|c| c.outbox.clone());
        Some(target)
    }

    /// Remove the connection `id` of `key`. When it was still the key's
    /// connection (not replaced), the transfer is over, however it ended:
    /// the other signed-in side of its pair is ended too, as on the
    /// Cloudflare relay (protocol notes, item 20).
    fn leave(&self, key: &[u8; 32], id: u64) {
        let mut state = lock_state(&self.state);
        if !state.clients.get(key).is_some_and(|c| c.id == id) {
            return;
        }
        let Some(gone) = state.clients.remove(key) else {
            return;
        };
        let became_inactive = state
            .pairs
            .get_mut(&gone.pair_tag)
            .filter(|r| r.generation == gone.pair_gen)
            .is_some_and(|rec| {
                rec.live = rec.live.saturating_sub(1);
                rec.live == 0
            });
        if became_inactive {
            state.note_inactive(gone.pair_tag);
        }
        let other = if *key == gone.pair.0 {
            gone.pair.1
        } else {
            gone.pair.0
        };
        if let Some(peer) = state.clients.get(&other).filter(|c| c.pair == gone.pair) {
            peer.end.notify_one();
        }
    }
}

/// A token bucket holding at most one second of traffic.
struct Budget {
    rate: u64,
    tokens: u64,
    last: Instant,
}

impl Budget {
    fn new(rate: u64) -> Self {
        Self {
            rate: rate.max(1),
            tokens: rate,
            last: Instant::now(),
        }
    }

    async fn spend(&mut self, n: u64) {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last);
        self.last = now;
        let refill = u64::try_from(
            elapsed
                .as_micros()
                .saturating_mul(u128::from(self.rate))
                .checked_div(1_000_000)
                .unwrap_or(0),
        )
        .unwrap_or(u64::MAX);
        self.tokens = self.tokens.saturating_add(refill).min(self.rate);
        if self.tokens >= n {
            self.tokens = self.tokens.saturating_sub(n);
            return;
        }
        let missing = n.saturating_sub(self.tokens);
        self.tokens = 0;
        let micros = missing
            .saturating_mul(1_000_000)
            .checked_div(self.rate)
            .unwrap_or(0);
        tokio::time::sleep(Duration::from_micros(micros)).await;
        self.last = Instant::now();
    }
}

/// Serve WebSocket forwarding on `ws` and discovery on `udp`. Returns the
/// bound addresses, the relay and its task.
pub async fn spawn(
    ws: SocketAddr,
    udp: SocketAddr,
    config: Config,
) -> std::io::Result<(SocketAddr, SocketAddr, Relay, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind(ws).await?;
    let socket = UdpSocket::bind(udp).await?;
    let (ws, udp) = (listener.local_addr()?, socket.local_addr()?);
    let relay = Relay::new(config)?;
    let serving = relay.clone();
    let task = tokio::spawn(async move {
        tokio::join!(serving.serve(listener), Relay::discovery(socket));
    });
    Ok((ws, udp, relay, task))
}

/// For tests: forwarding on `ws://127.0.0.1:<port>/v0/relay` (clients add
/// `/<key A>-<key B>`) and STUN on UDP `127.0.0.1:<other port>`. Returns
/// both, the relay and its task.
///
/// Each gets its own free port from the system. Taking the TCP port's
/// number for UDP as well kept failing on Windows runners (#320): a port
/// free for one protocol need not be free for the other.
pub async fn spawn_local(
    config: Config,
) -> std::io::Result<(String, String, Relay, tokio::task::JoinHandle<()>)> {
    let any = SocketAddr::from(([127, 0, 0, 1], 0));
    let (ws, udp, relay, task) = spawn(any, any, config).await?;
    Ok((format!("ws://{ws}{PATH}"), udp.to_string(), relay, task))
}

fn http_error(status: StatusCode, body: Option<&str>) -> ErrorResponse {
    let mut resp = ErrorResponse::new(body.map(str::to_owned));
    *resp.status_mut() = status;
    resp
}

/// Verify an `X-TotalDrop-Auth` Upgrade header against `pair_str` and
/// `now_secs`, returning the authenticated endpoint key (#78). Does not bind
/// to `Sec-WebSocket-Key` because reverse proxies regenerate that hop-by-hop
/// header; the embedded timestamp bounds replay and `TDR0` still proves
/// freshness against a server nonce.
fn verify_connect_auth(
    pair_str: &str,
    pair: Pair,
    raw: &tokio_tungstenite::tungstenite::http::HeaderValue,
    now_secs: u64,
) -> Option<[u8; 32]> {
    let header = raw.to_str().ok()?;
    let (key, ts, signature) = wire::parse_auth_header(header)?;
    if key != pair.0 && key != pair.1 {
        return None;
    }
    if now_secs.abs_diff(ts) > wire::CONNECT_AUTH_SKEW_SECS {
        return None;
    }
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(&wire::connect_signed_bytes(pair_str, ts), &signature)
        .ok()?;
    Some(key)
}

/// #450: a WebSocket opened by a web page always carries `Origin`; the
/// apps and the command line never send it. Refusing those keeps a page
/// from opening connections from its visitors' browsers.
#[allow(clippy::result_large_err)] // the type tungstenite asks for
fn refuse_browsers(req: &Request, resp: Response) -> Result<Response, ErrorResponse> {
    if req.headers().contains_key("origin") {
        return Err(http_error(
            StatusCode::FORBIDDEN,
            Some("browsers are not served\n"),
        ));
    }
    Ok(resp)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    #[tokio::test]
    async fn discovery_answers_with_the_seen_address() {
        let (_url, stun, _relay, _task) = spawn_local(Config::default()).await.unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let nonce = [5u8; 12];
        client
            .send_to(&wire::stun_request(&nonce), stun.as_str())
            .await
            .unwrap();
        let mut buf = [0u8; 128];
        let (n, _) = tokio::time::timeout(Duration::from_secs(2), client.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();
        let seen = wire::parse_stun_response(&buf[..n], &nonce).unwrap();
        assert_eq!(seen, client.local_addr().unwrap());
        // Garbage gets no answer.
        client.send_to(b"hello", stun.as_str()).await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(300), client.recv_from(&mut buf))
                .await
                .is_err()
        );
    }

    type Ws = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    fn keypair() -> (ring::signature::Ed25519KeyPair, [u8; 32]) {
        use ring::signature::KeyPair;
        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let public: [u8; 32] = kp.public_key().as_ref().try_into().unwrap();
        (kp, public)
    }

    /// Connect to `url` and sign in with `kp`; `None` when the relay refuses.
    async fn sign_in(
        url: &str,
        kp: &ring::signature::Ed25519KeyPair,
        public: &[u8; 32],
    ) -> Option<Ws> {
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.ok()?;
        let challenge = match tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) => wire::parse_challenge(&b)?,
            _ => return None,
        };
        let sig: [u8; 64] = kp
            .sign(&wire::signed_bytes(&challenge))
            .as_ref()
            .try_into()
            .ok()?;
        ws.send(Message::Binary(wire::hello(public, &sig).into()))
            .await
            .ok()?;
        match tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) if wire::is_ok(&b) => Some(ws),
            _ => None,
        }
    }

    /// The next datagram frame on `ws` within `wait`, skipping pings.
    async fn next_frame(ws: &mut Ws, wait: Duration) -> Option<Vec<u8>> {
        let deadline = tokio::time::Instant::now().checked_add(wait).unwrap();
        loop {
            match tokio::time::timeout_at(deadline, ws.next()).await {
                Ok(Some(Ok(Message::Binary(b)))) => return Some(b.to_vec()),
                Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
                _ => return None,
            }
        }
    }

    /// Whether the relay closed `ws` within `wait`.
    async fn closed(ws: &mut Ws, wait: Duration) -> bool {
        let deadline = tokio::time::Instant::now().checked_add(wait).unwrap();
        loop {
            match tokio::time::timeout_at(deadline, ws.next()).await {
                Err(_) => return false,
                Ok(None | Some(Err(_)) | Some(Ok(Message::Close(_)))) => return true,
                Ok(Some(Ok(_))) => {}
            }
        }
    }

    /// The `CloseFrame` sent by the relay on `ws` within `wait`, if any.
    async fn next_close_frame(ws: &mut Ws, wait: Duration) -> Option<CloseFrame> {
        let deadline = tokio::time::Instant::now().checked_add(wait).unwrap();
        loop {
            match tokio::time::timeout_at(deadline, ws.next()).await {
                Ok(Some(Ok(Message::Close(frame)))) => return frame,
                Ok(Some(Ok(_))) => {}
                _ => return None,
            }
        }
    }

    #[tokio::test]
    async fn plain_path_is_refused() {
        let (url, _stun, _relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (kp, public) = keypair();
        assert!(sign_in(&url, &kp, &public).await.is_none());
    }

    /// A device can reach only the other key of its own pair; trying another
    /// pair's key ends its connection and delivers nothing.
    #[tokio::test]
    async fn forwards_only_within_the_pair() {
        let (url, _stun, relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let (kc, c) = keypair();
        let (kd, d) = keypair();
        let ab = format!("{url}/{}", wire::pair_name(&a, &b));
        let cd = format!("{url}/{}", wire::pair_name(&c, &d));
        let mut wa = sign_in(&ab, &ka, &a).await.unwrap();
        let mut wb = sign_in(&ab, &kb, &b).await.unwrap();
        let mut wc = sign_in(&cd, &kc, &c).await.unwrap();
        let _wd = sign_in(&cd, &kd, &d).await.unwrap();

        // C, signed in on the C–D pair, aims at A.
        wc.send(Message::Binary(wire::frame(&a, b"injected").into()))
            .await
            .unwrap();
        assert!(closed(&mut wc, Duration::from_secs(2)).await);
        assert!(
            next_frame(&mut wa, Duration::from_millis(300))
                .await
                .is_none()
        );
        assert_eq!(relay.forwarded_bytes(), 0);

        // Within the pair it works.
        wb.send(Message::Binary(wire::frame(&a, b"hello").into()))
            .await
            .unwrap();
        let got = next_frame(&mut wa, Duration::from_secs(2)).await.unwrap();
        let (from, datagrams) = wire::parse_frame(&got).unwrap();
        assert_eq!(from, b);
        assert_eq!(datagrams, vec![&b"hello"[..]]);
    }

    /// A key in two pairs is reachable only on the pair it signed in on: C,
    /// on its own pair with A, cannot reach A, who is on the A–B pair.
    #[tokio::test]
    async fn a_shared_key_is_reachable_only_on_its_own_pair() {
        let (url, _stun, relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (ka, a) = keypair();
        let (_kb, b) = keypair();
        let (kc, c) = keypair();
        let mut wa = sign_in(&format!("{url}/{}", wire::pair_name(&a, &b)), &ka, &a)
            .await
            .unwrap();
        let mut wc = sign_in(&format!("{url}/{}", wire::pair_name(&a, &c)), &kc, &c)
            .await
            .unwrap();
        wc.send(Message::Binary(wire::frame(&a, b"flood").into()))
            .await
            .unwrap();
        assert!(
            next_frame(&mut wa, Duration::from_millis(400))
                .await
                .is_none()
        );
        assert_eq!(relay.forwarded_bytes(), 0);
    }

    #[tokio::test]
    async fn a_key_outside_the_pair_cannot_sign_in() {
        let (url, _stun, _relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (_ka, a) = keypair();
        let (_kb, b) = keypair();
        let (kc, c) = keypair();
        let ab = format!("{url}/{}", wire::pair_name(&a, &b));
        assert!(sign_in(&ab, &kc, &c).await.is_none());
    }

    /// Pings do not keep a connection that carries no datagrams.
    #[tokio::test]
    async fn pings_do_not_keep_an_idle_connection() {
        let config = Config {
            idle: Duration::from_millis(400),
            ..Config::default()
        };
        let (url, _stun, _relay, _task) = spawn_local(config).await.unwrap();
        let (ka, a) = keypair();
        let (_kb, b) = keypair();
        let mut wa = sign_in(&format!("{url}/{}", wire::pair_name(&a, &b)), &ka, &a)
            .await
            .unwrap();
        let start = Instant::now();
        let mut was_closed = false;
        while start.elapsed() < Duration::from_secs(3) {
            if wa.send(Message::Ping(Vec::new().into())).await.is_err() {
                was_closed = true;
                break;
            }
            if closed(&mut wa, Duration::from_millis(100)).await {
                was_closed = true;
                break;
            }
        }
        assert!(
            was_closed,
            "a ping-only connection must be closed when idle"
        );
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn budget_limits_the_rate() {
        let mut b = Budget::new(100_000);
        let start = Instant::now();
        for _ in 0..30 {
            b.spend(10_000).await;
        }
        // 300 KB at 100 KB/s with one second of burst: about two seconds.
        assert!(start.elapsed() >= Duration::from_millis(1_800));
    }

    /// #190: reconnecting on the same pair does not reset a key's byte limit,
    /// while the other key of the pair keeps its own allowance.
    #[tokio::test]
    async fn reconnecting_does_not_reset_the_byte_limit() {
        let config = Config {
            session_bytes: 2_000,
            ..Config::default()
        };
        let (url, _stun, _relay, _task) = spawn_local(config).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let ab = format!("{url}/{}", wire::pair_name(&a, &b));

        let mut wa = sign_in(&ab, &ka, &a).await.unwrap();
        let mut wb = sign_in(&ab, &kb, &b).await.unwrap();
        wa.send(Message::Binary(wire::frame(&b, &[1u8; 1_400]).into()))
            .await
            .unwrap();
        assert!(next_frame(&mut wb, Duration::from_secs(2)).await.is_some());
        wa.close(None).await.unwrap();
        assert!(closed(&mut wb, Duration::from_secs(2)).await);

        // Both reconnect on the same pair.
        let mut wa = sign_in(&ab, &ka, &a).await.unwrap();
        let mut wb = sign_in(&ab, &kb, &b).await.unwrap();

        // Key B has sent nothing yet, so its own 2 KB allowance still works.
        wb.send(Message::Binary(wire::frame(&a, &[2u8; 1_400]).into()))
            .await
            .unwrap();
        assert!(next_frame(&mut wa, Duration::from_secs(2)).await.is_some());

        // Key A already spent >1.4 KB; another 1 KB crosses 2 KB and ends the pair.
        let _ = wa
            .send(Message::Binary(wire::frame(&b, &[3u8; 1_000]).into()))
            .await;
        assert!(
            next_frame(&mut wb, Duration::from_millis(300))
                .await
                .is_none(),
            "frame past the pair's per-key byte limit must not be forwarded"
        );
        assert!(closed(&mut wa, Duration::from_secs(2)).await);
        assert!(closed(&mut wb, Duration::from_secs(2)).await);
        assert!(
            sign_in(&ab, &ka, &a).await.is_none(),
            "a pair over its byte limit must refuse further sign-ins until expiry"
        );
    }

    /// #190: reconnecting on the same pair does not reset the pair's session
    /// lifetime, and once expired the pair is forgotten.
    #[tokio::test]
    async fn reconnecting_does_not_reset_the_time_limit() {
        let config = Config {
            session_time: Duration::from_millis(900),
            ..Config::default()
        };
        let (url, _stun, relay, _task) = spawn_local(config).await.unwrap();
        let (ka, a) = keypair();
        let (_kb, b) = keypair();
        let ab = format!("{url}/{}", wire::pair_name(&a, &b));

        let mut wa = sign_in(&ab, &ka, &a).await.unwrap();
        tokio::time::sleep(Duration::from_millis(450)).await;
        wa.close(None).await.unwrap();

        // Reconnect roughly halfway through the 900 ms pair lifetime.
        let mut wa2 = sign_in(&ab, &ka, &a).await.unwrap();
        assert!(
            closed(&mut wa2, Duration::from_millis(700)).await,
            "second connection must end at the pair's original 900 ms deadline"
        );

        // Even with no new connections, the background sweep forgets expired pairs.
        let purge_by = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
        while relay.pair_count().await > 0 && Instant::now() < purge_by {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(relay.pair_count().await, 0, "expired pair was not swept");
    }

    /// #190: `Relay::serve` itself sweeps expired pairs even when idle.
    #[tokio::test]
    async fn serve_sweeps_expired_pairs_while_idle() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let relay = Relay::new(Config {
            session_time: Duration::from_millis(120),
            ..Config::default()
        })
        .unwrap();
        let serving = relay.clone();
        let _task = tokio::spawn(async move { serving.serve(listener).await });

        let (ka, a) = keypair();
        let (_kb, b) = keypair();
        let ab = format!("ws://{addr}/v0/relay/{}", wire::pair_name(&a, &b));
        let mut wa = sign_in(&ab, &ka, &a).await.unwrap();
        wa.close(None).await.unwrap();
        assert_eq!(relay.pair_count().await, 1);

        let purge_by = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
        while relay.pair_count().await > 0 && Instant::now() < purge_by {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        assert_eq!(relay.pair_count().await, 0, "Relay::serve did not sweep");
    }

    /// #190: if a client replaces a lingering entry from an earlier generation
    /// of the same pair, the new generation's `live` count must still be `1`
    /// so `make_room` never evicts the active pair.
    #[tokio::test]
    async fn replacing_across_generation_rollover_keeps_pair_live() {
        let config = Config {
            max_pairs: 1,
            session_bytes: 2_000,
            session_time: Duration::from_millis(500),
            ..Config::default()
        };
        let (url, _stun, relay, _task) = spawn_local(config).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let pair = if a < b { (a, b) } else { (b, a) };
        let ptag = pair_tag(&relay.secret, &pair);

        // Seed a lingering generation-0 client record whose pair record has
        // already expired and been swept before `leave()` ran.
        {
            let (tx, _rx) = mpsc::channel(1);
            let mut state = lock_state(&relay.state);
            state.next_gen = 1;
            state.clients.insert(
                a,
                Client {
                    id: 999,
                    pair,
                    pair_tag: ptag,
                    pair_gen: 0,
                    outbox: tx,
                    end: Arc::new(Notify::new()),
                },
            );
        }

        // Key A signs in now on generation 1, replacing the lingering client:
        // even before Key B connects, `live` on generation 1 must be 1.
        let ab = format!("{url}/{}", wire::pair_name(&a, &b));
        let mut wa = sign_in(&ab, &ka, &a).await.unwrap();
        assert_eq!(
            lock_state(&relay.state).pairs.get(&ptag).map(|r| r.live),
            Some(1),
            "generation 1 must record live == 1 after replacing generation 0"
        );

        // Another pair tries to sign in while only Key A is live on (a, b):
        // because max_pairs is 1 and (a, b) is live, (c, d) is refused and
        // (a, b) is NOT evicted.
        let (kc, c) = keypair();
        let (_kd, d) = keypair();
        let cd = format!("{url}/{}", wire::pair_name(&c, &d));
        assert!(
            sign_in(&cd, &kc, &c).await.is_none(),
            "full live pair table must refuse new pairs instead of admitting untracked"
        );
        assert_eq!(
            lock_state(&relay.state)
                .pairs
                .get(&ptag)
                .map(|r| r.generation),
            Some(1),
            "live pair was evicted across generation rollover"
        );

        let mut wb = sign_in(&ab, &kb, &b).await.unwrap();
        wa.send(Message::Binary(wire::frame(&b, &[1u8; 1_400]).into()))
            .await
            .unwrap();
        assert!(next_frame(&mut wb, Duration::from_secs(2)).await.is_some());
        let _ = wa
            .send(Message::Binary(wire::frame(&b, &[2u8; 1_000]).into()))
            .await;
        assert!(
            next_frame(&mut wb, Duration::from_millis(200))
                .await
                .is_none(),
            "live pair's byte counter was evicted across generation rollover"
        );
    }

    /// #190: a single-use key that signed in on one pair cannot hop to a
    /// second pair after disconnecting while its window is still active.
    #[tokio::test]
    async fn a_key_cannot_switch_to_another_pair_before_expiry() {
        let config = Config {
            session_time: Duration::from_secs(10),
            ..Config::default()
        };
        let (url, _stun, relay, _task) = spawn_local(config).await.unwrap();
        let (ka, a) = keypair();
        let (_kb, b) = keypair();
        let (_kc, c) = keypair();
        let ab = format!("{url}/{}", wire::pair_name(&a, &b));
        let ac = format!("{url}/{}", wire::pair_name(&a, &c));

        let mut wa = sign_in(&ab, &ka, &a).await.unwrap();
        wa.close(None).await.unwrap();
        let deadline = Instant::now().checked_add(Duration::from_secs(1)).unwrap();
        while relay.client_count().await > 0 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            relay.client_count().await,
            0,
            "relay did not observe disconnect before deadline"
        );
        assert!(
            sign_in(&ac, &ka, &a).await.is_none(),
            "key must stay bound to its first pair until the window expires"
        );
    }

    /// #190: the in-memory pair map never grows past `Config::max_pairs`, and
    /// eviction skips live pairs while evicting inactive ones in FIFO order.
    #[tokio::test]
    async fn pair_map_is_bounded_by_max_pairs() {
        let config = Config {
            max_pairs: 2,
            session_bytes: 2_000,
            ..Config::default()
        };
        let (url, _stun, relay, _task) = spawn_local(config).await.unwrap();

        // Pair 1 stays live and spends 1.4 KB.
        let (ka1, a1) = keypair();
        let (kb1, b1) = keypair();
        let ab1 = format!("{url}/{}", wire::pair_name(&a1, &b1));
        let mut wa1 = sign_in(&ab1, &ka1, &a1).await.unwrap();
        let mut wb1 = sign_in(&ab1, &kb1, &b1).await.unwrap();
        wa1.send(Message::Binary(wire::frame(&b1, &[1u8; 1_400]).into()))
            .await
            .unwrap();
        assert!(next_frame(&mut wb1, Duration::from_secs(2)).await.is_some());

        // Pairs 2, 3, 4 each sign in and disconnect; they churn the single
        // remaining inactive slot without touching live Pair 1.
        for _ in 0..3 {
            let (ka, a) = keypair();
            let (_kb, b) = keypair();
            let ab = format!("{url}/{}", wire::pair_name(&a, &b));
            let mut wa = sign_in(&ab, &ka, &a).await.unwrap();
            wa.close(None).await.unwrap();
            let deadline = Instant::now().checked_add(Duration::from_secs(1)).unwrap();
            while relay.client_count().await > 2 && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        assert_eq!(relay.pair_count().await, 2);

        // Live Pair 1 still enforces its 2 KB byte cap.
        let _ = wa1
            .send(Message::Binary(wire::frame(&b1, &[2u8; 1_000]).into()))
            .await;
        assert!(
            next_frame(&mut wb1, Duration::from_millis(200))
                .await
                .is_none()
        );
    }

    /// #190: repeated reconnect churn on a second pair while an earlier
    /// inactive pair sits at the front compacts `State::inactive` in place.
    #[test]
    fn inactive_queue_stays_bounded_under_single_pair_churn() {
        let now = Instant::now();
        let mut state = State::default();
        let p1: Tag = [1u8; 32];
        let p2: Tag = [2u8; 32];
        state.pairs.insert(
            p1,
            PairRecord {
                generation: 0,
                started: now,
                keys: ([10u8; 32], [11u8; 32]),
                sent: (0, 0),
                over: false,
                live: 0,
                inactive_stamp: 0,
            },
        );
        state.note_inactive(p1);
        state.pairs.insert(
            p2,
            PairRecord {
                generation: 1,
                started: now,
                keys: ([20u8; 32], [21u8; 32]),
                sent: (0, 0),
                over: false,
                live: 0,
                inactive_stamp: 0,
            },
        );
        for _ in 0..200 {
            if let Some(rec) = state.pairs.get_mut(&p2) {
                rec.live = 1;
                rec.inactive_stamp = 0;
            }
            if let Some(rec) = state.pairs.get_mut(&p2) {
                rec.live = 0;
            }
            state.note_inactive(p2);
        }
        assert!(
            state.inactive.len() <= 64,
            "inactive queue grew unbounded: {}",
            state.inactive.len()
        );
        assert_eq!(state.inactive.front().map(|e| e.0), Some(p1));
    }

    /// #190: churning many short-lived pairs with `make_room` compacts
    /// `State::order` in place so memory stays bounded by `max_pairs` even
    /// before `session_time` expires.
    #[test]
    fn order_queue_stays_bounded_under_pair_churn() {
        let now = Instant::now();
        let max_pairs = 2;
        let mut state = State::default();
        for i in 0u64..200 {
            state.make_room(max_pairs);
            let mut ptag = [0u8; 32];
            ptag[..8].copy_from_slice(&i.to_le_bytes());
            let ktags = (ptag, [i as u8; 32]);
            state.pairs.insert(
                ptag,
                PairRecord {
                    generation: i,
                    started: now,
                    keys: ktags,
                    sent: (0, 0),
                    over: false,
                    live: 0,
                    inactive_stamp: 0,
                },
            );
            state.order.push_back((ptag, i, now, ktags));
            state.note_inactive(ptag);
        }
        assert!(
            state.pairs.len() <= max_pairs,
            "pairs grew past max_pairs: {}",
            state.pairs.len()
        );
        assert!(
            state.order.len() <= 65,
            "order queue grew unbounded under churn: {}",
            state.order.len()
        );
    }

    /// #190: when `max_pairs == 0` or every pair slot holds a live pair, new
    /// sign-ins are refused rather than admitted untracked.
    #[tokio::test]
    async fn full_live_pair_table_and_zero_max_pairs_refuse_sign_in() {
        let (url0, _stun0, _relay0, _task0) = spawn_local(Config {
            max_pairs: 0,
            ..Config::default()
        })
        .await
        .unwrap();
        let (ka, a) = keypair();
        let (_kb, b) = keypair();
        let ab0 = format!("{url0}/{}", wire::pair_name(&a, &b));
        assert!(
            sign_in(&ab0, &ka, &a).await.is_none(),
            "max_pairs == 0 must refuse sign-in"
        );

        let (url, _stun, relay, _task) = spawn_local(Config {
            max_pairs: 1,
            ..Config::default()
        })
        .await
        .unwrap();
        let ab = format!("{url}/{}", wire::pair_name(&a, &b));
        let mut wa = sign_in(&ab, &ka, &a).await.unwrap();
        let (kc, c) = keypair();
        let (_kd, d) = keypair();
        let cd = format!("{url}/{}", wire::pair_name(&c, &d));
        assert!(
            sign_in(&cd, &kc, &c).await.is_none(),
            "new pair must be refused while all max_pairs slots are live"
        );
        // Once the live pair disconnects, its inactive slot can be evicted for a new pair.
        wa.close(None).await.unwrap();
        let deadline = Instant::now().checked_add(Duration::from_secs(1)).unwrap();
        while relay.client_count().await > 0 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            sign_in(&cd, &kc, &c).await.is_some(),
            "new pair must succeed once an inactive slot can be evicted"
        );
    }

    #[tokio::test]
    async fn invalid_path_returns_http_404_before_upgrade() {
        let (url, _stun, _relay, _task) = spawn_local(Config::default()).await.unwrap();
        let err = tokio_tungstenite::connect_async(&url).await.unwrap_err();
        assert!(
            matches!(err, tokio_tungstenite::tungstenite::Error::Http(ref r) if r.status() == 404),
            "expected HTTP 404 on plain relay path, got {err:?}"
        );
    }

    #[tokio::test]
    async fn peer_departure_sends_clean_websocket_close_frame() {
        let (url, _stun, _relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let ab = format!("{url}/{}", wire::pair_name(&a, &b));
        let wa = sign_in(&ab, &ka, &a).await.unwrap();
        let mut wb = sign_in(&ab, &kb, &b).await.unwrap();

        drop(wa);
        let got = tokio::time::timeout(Duration::from_secs(2), wb.next())
            .await
            .unwrap();
        assert!(
            matches!(got, Some(Ok(Message::Close(_)))),
            "expected RFC 6455 Close frame when peer leaves, got {got:?}"
        );
    }

    #[test]
    fn config_defaults_and_env_overrides() {
        let def = Config::default();
        assert_eq!(def.session_bytes, 32 * 1024 * 1024 * 1024);
        assert_eq!(def.session_time, Duration::from_secs(6 * 60 * 60));

        let custom = Config::from_env_with(|k| match k {
            "SESSION_BYTES" => Some("4294967296".into()),
            "SESSION_TIME_MS" => Some(" 14400000 ".into()),
            _ => None,
        });
        assert_eq!(custom.session_bytes, 4 * 1024 * 1024 * 1024);
        assert_eq!(custom.session_time, Duration::from_secs(4 * 60 * 60));

        for bad in ["", "  ", "0", "-5", "1.5", "2GiB", "999999999999999999999"] {
            let fallback = Config::from_env_with(|_| Some(bad.into()));
            assert_eq!(fallback.session_bytes, def.session_bytes, "bytes: {bad}");
            assert_eq!(fallback.session_time, def.session_time, "time: {bad}");
        }

        // Values above MAX_SESSION_TIME_MS (including u64::MAX) fall back to
        // the default so Instant::checked_add can never overflow and silently
        // reject all sessions.
        for huge_ms in [u64::MAX.to_string(), (MAX_SESSION_TIME_MS + 1).to_string()] {
            let fallback =
                Config::from_env_with(|k| (k == "SESSION_TIME_MS").then(|| huge_ms.clone()));
            assert_eq!(fallback.session_time, def.session_time, "time: {huge_ms}");
        }
        let max_valid = Config::from_env_with(|k| {
            (k == "SESSION_TIME_MS").then(|| MAX_SESSION_TIME_MS.to_string())
        });
        assert_eq!(
            max_valid.session_time,
            Duration::from_millis(MAX_SESSION_TIME_MS)
        );
        assert!(
            tokio::time::Instant::now()
                .checked_add(max_valid.session_time)
                .is_some()
        );
    }

    fn connect_request_with_auth_at(
        url: &str,
        pair_str: &str,
        kp: &ring::signature::Ed25519KeyPair,
        public: &[u8; 32],
        timestamp_secs: u64,
    ) -> tokio_tungstenite::tungstenite::http::Request<()> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
        use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};

        let mut req = url.into_client_request().unwrap();
        let sig: [u8; 64] = kp
            .sign(&wire::connect_signed_bytes(pair_str, timestamp_secs))
            .as_ref()
            .try_into()
            .unwrap();
        req.headers_mut().insert(
            HeaderName::from_bytes(wire::AUTH_HEADER.as_bytes()).unwrap(),
            HeaderValue::from_str(&wire::format_auth_header(public, timestamp_secs, &sig)).unwrap(),
        );
        req
    }

    fn connect_request_with_auth(
        url: &str,
        pair_str: &str,
        kp: &ring::signature::Ed25519KeyPair,
        public: &[u8; 32],
    ) -> tokio_tungstenite::tungstenite::http::Request<()> {
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        connect_request_with_auth_at(url, pair_str, kp, public, now_secs)
    }

    async fn sign_in_preauth(
        url: &str,
        pair_str: &str,
        kp: &ring::signature::Ed25519KeyPair,
        public: &[u8; 32],
    ) -> Option<Ws> {
        let req = connect_request_with_auth(url, pair_str, kp, public);
        let (mut ws, _) = tokio_tungstenite::connect_async(req).await.ok()?;
        let challenge = match tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) => wire::parse_challenge(&b)?,
            _ => return None,
        };
        let sig: [u8; 64] = kp
            .sign(&wire::signed_bytes(&challenge))
            .as_ref()
            .try_into()
            .ok()?;
        ws.send(Message::Binary(wire::hello(public, &sig).into()))
            .await
            .ok()?;
        match tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) if wire::is_ok(&b) => Some(ws),
            _ => None,
        }
    }

    async fn expect_http_status(
        req: tokio_tungstenite::tungstenite::http::Request<()>,
    ) -> StatusCode {
        let err = tokio_tungstenite::connect_async(req)
            .await
            .expect_err("expected HTTP error response");
        let tokio_tungstenite::tungstenite::Error::Http(resp) = err else {
            return StatusCode::IM_A_TEAPOT;
        };
        resp.status()
    }

    /// #78: unsigned squatters hit `MAX_WAITING` (409), invalid `X-TotalDrop-Auth`
    /// gets 403 without evicting anyone, valid pre-auth bypasses `MAX_WAITING` and
    /// evicts the oldest unsigned waiter with `(1008, "evicted")`, and `WaitingGuard`
    /// leaves zero entries behind once waiters exit.
    #[tokio::test]
    async fn preauth_bypasses_max_waiting_and_evicts_oldest_unsigned_waiter() {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
        use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};

        let (url, _stun, relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let (kc, c) = keypair();
        let pair_str = wire::pair_name(&a, &b);
        let other_pair_str = wire::pair_name(&a, &c);
        let ab = format!("{url}/{pair_str}");

        // Invalid path returns HTTP 404 (#768 parity with Cloudflare Worker).
        let bad_path = format!("{url}/not-a-pair").into_client_request().unwrap();
        assert_eq!(expect_http_status(bad_path).await, StatusCode::NOT_FOUND);

        // Two unsigned waiters fill MAX_WAITING = 2.
        let (mut u1, _) = tokio_tungstenite::connect_async(&ab).await.unwrap();
        let (mut u2, _) = tokio_tungstenite::connect_async(&ab).await.unwrap();
        // Read challenges so both waiters are confirmed in the waiting loop.
        assert!(next_frame(&mut u1, Duration::from_secs(2)).await.is_some());
        assert!(next_frame(&mut u2, Duration::from_secs(2)).await.is_some());

        // Third unsigned caller gets 409 Conflict.
        assert_eq!(
            expect_http_status(ab.as_str().into_client_request().unwrap()).await,
            StatusCode::CONFLICT
        );

        // Bad X-TotalDrop-Auth variants all return 403 WITHOUT evicting u1 or u2.
        let header_name = HeaderName::from_bytes(wire::AUTH_HEADER.as_bytes()).unwrap();
        let malformed = {
            let mut req = ab.as_str().into_client_request().unwrap();
            req.headers_mut()
                .insert(header_name.clone(), HeaderValue::from_static("not-hex"));
            req
        };
        assert_eq!(expect_http_status(malformed).await, StatusCode::FORBIDDEN);

        let wrong_key = connect_request_with_auth(&ab, &pair_str, &kc, &c);
        assert_eq!(expect_http_status(wrong_key).await, StatusCode::FORBIDDEN);

        let wrong_pair = connect_request_with_auth(&ab, &other_pair_str, &ka, &a);
        assert_eq!(expect_http_status(wrong_pair).await, StatusCode::FORBIDDEN);

        let dup_auth = {
            let mut req = connect_request_with_auth(&ab, &pair_str, &ka, &a);
            let existing = req.headers().get(&header_name).unwrap().clone();
            req.headers_mut().append(header_name.clone(), existing);
            req
        };
        assert_eq!(expect_http_status(dup_auth).await, StatusCode::FORBIDDEN);

        let upper_auth = {
            let mut req = connect_request_with_auth(&ab, &pair_str, &ka, &a);
            let upper = req
                .headers()
                .get(&header_name)
                .unwrap()
                .to_str()
                .unwrap()
                .to_uppercase();
            req.headers_mut()
                .insert(header_name.clone(), HeaderValue::from_str(&upper).unwrap());
            req
        };
        assert_eq!(expect_http_status(upper_auth).await, StatusCode::FORBIDDEN);

        assert!(!closed(&mut u1, Duration::from_millis(150)).await);
        assert!(!closed(&mut u2, Duration::from_millis(150)).await);

        // Valid pre-auth for A succeeds, evicts oldest waiter u1 with (1008, "evicted"),
        // and leaves u2 open.
        let mut wa = sign_in_preauth(&ab, &pair_str, &ka, &a)
            .await
            .expect("valid pre-auth must succeed while unsigned squatters hold waiting slots");
        let close_frame = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                match u1.next().await {
                    Some(Ok(Message::Close(f))) => break f,
                    Some(Ok(_)) => continue,
                    _ => break None,
                }
            }
        })
        .await
        .expect("oldest unsigned waiter must be evicted");
        let close_frame = close_frame.expect("expected CloseFrame on evicted waiter");
        assert_eq!(close_frame.code, CloseCode::Policy);
        assert_eq!(close_frame.reason.as_str(), "evicted");
        assert!(!closed(&mut u2, Duration::from_millis(150)).await);

        // Peer B with valid pre-auth also signs in and exchanges datagrams with A.
        let mut wb = sign_in_preauth(&ab, &pair_str, &kb, &b).await.unwrap();
        wa.send(Message::Binary(wire::frame(&b, b"through").into()))
            .await
            .unwrap();
        let got = next_frame(&mut wb, Duration::from_secs(2)).await.unwrap();
        let (from, datagrams) = wire::parse_frame(&got).unwrap();
        assert_eq!(from, a);
        assert_eq!(datagrams, vec![&b"through"[..]]);

        // Closing u2 cleans the waiting queues via WaitingGuard while wa/wb stay tracked in sockets.
        let _ = u2.close(None).await;
        drop(u2);
        let _ = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let empty = {
                    let w = lock_waiting(&relay.waiting);
                    w.unsigned.is_empty() && w.preauth.is_empty()
                };
                if empty {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        {
            let w = lock_waiting(&relay.waiting);
            assert!(
                w.unsigned.is_empty() && w.preauth.is_empty(),
                "waiting map leaked entries"
            );
        }
        // Dropping the evicted waiter and both signed-in peers cleans sockets too.
        drop(u1);
        drop(wa);
        drop(wb);
        let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
        while !lock_waiting(&relay.waiting).is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            lock_waiting(&relay.waiting).is_empty(),
            "waiting/sockets map leaked entries"
        );
    }

    /// #78: a socket pre-authenticated as key A cannot complete TDR0 hello as key B.
    #[tokio::test]
    async fn preauth_key_mismatch_on_hello_is_refused() {
        let (url, _stun, _relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let pair_str = wire::pair_name(&a, &b);
        let ab = format!("{url}/{pair_str}");

        let req = connect_request_with_auth(&ab, &pair_str, &ka, &a);
        let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let frame = next_frame(&mut ws, Duration::from_secs(2))
            .await
            .expect("expected challenge");
        let challenge = wire::parse_challenge(&frame).unwrap();
        let sig_b: [u8; 64] = kb
            .sign(&wire::signed_bytes(&challenge))
            .as_ref()
            .try_into()
            .unwrap();
        ws.send(Message::Binary(wire::hello(&b, &sig_b).into()))
            .await
            .unwrap();
        let close_frame = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                match ws.next().await {
                    Some(Ok(Message::Close(f))) => break f,
                    Some(Ok(_)) => continue,
                    _ => break None,
                }
            }
        })
        .await
        .expect("mismatched preauth hello must close");
        let close_frame = close_frame.expect("expected CloseFrame on preauth mismatch");
        assert_eq!(close_frame.code, CloseCode::Policy);
        assert_eq!(close_frame.reason.as_str(), "not this pair");
    }

    /// #78: an over-byte-limit pair refuses valid pre-auth with 403 without evicting waiters.
    #[tokio::test]
    async fn over_limit_pair_rejects_preauth_with_403_without_evicting() {
        let config = Config {
            session_bytes: 500,
            ..Config::default()
        };
        let (url, _stun, _relay, _task) = spawn_local(config).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let pair_str = wire::pair_name(&a, &b);
        let ab = format!("{url}/{pair_str}");

        let mut wa = sign_in_preauth(&ab, &pair_str, &ka, &a).await.unwrap();
        let mut wb = sign_in_preauth(&ab, &pair_str, &kb, &b).await.unwrap();
        let _ = wa
            .send(Message::Binary(wire::frame(&b, &[9u8; 600]).into()))
            .await;
        assert!(closed(&mut wa, Duration::from_secs(2)).await);
        assert!(closed(&mut wb, Duration::from_secs(2)).await);

        let (mut u1, _) = tokio_tungstenite::connect_async(&ab).await.unwrap();
        let (mut u2, _) = tokio_tungstenite::connect_async(&ab).await.unwrap();
        assert!(next_frame(&mut u1, Duration::from_secs(2)).await.is_some());
        assert!(next_frame(&mut u2, Duration::from_secs(2)).await.is_some());

        let req = connect_request_with_auth(&ab, &pair_str, &ka, &a);
        assert_eq!(expect_http_status(req).await, StatusCode::FORBIDDEN);
        assert!(!closed(&mut u1, Duration::from_millis(150)).await);
        assert!(!closed(&mut u2, Duration::from_millis(150)).await);
    }

    /// #78: when the pair's shared session time expires, both signed-in peers
    /// close together even when the second peer joined later.
    #[tokio::test]
    async fn session_over_closes_both_signed_in_peers_simultaneously() {
        let config = Config {
            session_time: Duration::from_millis(600),
            ..Config::default()
        };
        let (url, _stun, _relay, _task) = spawn_local(config).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let pair_str = wire::pair_name(&a, &b);
        let ab = format!("{url}/{pair_str}");

        let mut wa = sign_in_preauth(&ab, &pair_str, &ka, &a).await.unwrap();
        tokio::time::sleep(Duration::from_millis(250)).await;
        let mut wb = sign_in_preauth(&ab, &pair_str, &kb, &b).await.unwrap();

        wa.send(Message::Binary(wire::frame(&b, b"ping").into()))
            .await
            .unwrap();
        assert!(next_frame(&mut wb, Duration::from_secs(2)).await.is_some());

        // Both must close with (1008, "session over") around t = 600 ms
        // (within 550 ms from now), not 250 + 600 ms.
        let (fa, fb) = tokio::join!(
            next_close_frame(&mut wa, Duration::from_millis(550)),
            next_close_frame(&mut wb, Duration::from_millis(550)),
        );
        let fa = fa.expect("first peer did not receive CloseFrame at pair deadline");
        let fb = fb.expect("second peer did not receive CloseFrame together at pair deadline");
        assert_eq!(fa.code, CloseCode::Policy);
        assert_eq!(fa.reason.as_str(), "session over");
        assert_eq!(fb.code, CloseCode::Policy);
        assert_eq!(fb.reason.as_str(), "session over");
    }

    /// #78: over-limit `403` holds unconditionally without evicting waiters even
    /// under heavy concurrent multi-pair forwarding traffic contending `Relay::state`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn over_limit_403_holds_under_concurrent_traffic_without_evicting() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let config = Config {
            session_bytes: 500,
            ..Config::default()
        };
        let (url, _stun, relay, _task) = spawn_local(config).await.unwrap();

        // Exhaust byte limit on target pair (A, B).
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let pair_str = wire::pair_name(&a, &b);
        let ab = format!("{url}/{pair_str}");
        let mut wa = sign_in_preauth(&ab, &pair_str, &ka, &a).await.unwrap();
        let mut wb = sign_in_preauth(&ab, &pair_str, &kb, &b).await.unwrap();
        let _ = wa
            .send(Message::Binary(wire::frame(&b, &[9u8; 600]).into()))
            .await;
        assert!(closed(&mut wa, Duration::from_secs(2)).await);
        assert!(closed(&mut wb, Duration::from_secs(2)).await);

        // Two unsigned waiters on (A, B) must never be evicted by over-limit pre-auth.
        let (mut u1, _) = tokio_tungstenite::connect_async(&ab).await.unwrap();
        let (mut u2, _) = tokio_tungstenite::connect_async(&ab).await.unwrap();
        assert!(next_frame(&mut u1, Duration::from_secs(2)).await.is_some());
        assert!(next_frame(&mut u2, Duration::from_secs(2)).await.is_some());

        // Spawn background pairs exchanging small frames + state readers to contend `state`.
        let stop = Arc::new(AtomicBool::new(false));
        let mut bg = Vec::new();
        for _ in 0..4 {
            let (kx, x) = keypair();
            let (ky, y) = keypair();
            let xy_str = wire::pair_name(&x, &y);
            let xy = format!("{url}/{xy_str}");
            let mut wx = sign_in_preauth(&xy, &xy_str, &kx, &x).await.unwrap();
            let mut wy = sign_in_preauth(&xy, &xy_str, &ky, &y).await.unwrap();
            let stop_c = Arc::clone(&stop);
            bg.push(tokio::spawn(async move {
                while !stop_c.load(Ordering::Relaxed) {
                    if wx
                        .send(Message::Binary(wire::frame(&y, b"hi").into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                    let _ = next_frame(&mut wy, Duration::from_millis(50)).await;
                }
            }));
        }
        for _ in 0..2 {
            let r = relay.clone();
            let stop_c = Arc::clone(&stop);
            bg.push(tokio::spawn(async move {
                while !stop_c.load(Ordering::Relaxed) {
                    let _ = r.pair_count().await;
                    let _ = r.client_count().await;
                    tokio::task::yield_now().await;
                }
            }));
        }

        // Every single over-limit pre-auth attempt must return 403, never 101.
        for _ in 0..40 {
            let req = connect_request_with_auth(&ab, &pair_str, &ka, &a);
            assert_eq!(expect_http_status(req).await, StatusCode::FORBIDDEN);
        }

        stop.store(true, Ordering::Relaxed);
        for h in bg {
            let _ = h.await;
        }
        assert!(!closed(&mut u1, Duration::from_millis(150)).await);
        assert!(!closed(&mut u2, Duration::from_millis(150)).await);
    }

    /// #78: a single-use key bound to active pair (A, B) is rejected at Upgrade
    /// with 403 on (A, C) without evicting (A, C)'s waiters, and is admitted
    /// once (A, B)'s session window expires.
    #[tokio::test]
    async fn single_use_key_bound_to_other_pair_gets_403_without_evicting_until_expiry() {
        let config = Config {
            session_time: Duration::from_millis(300),
            ..Config::default()
        };
        let (url, _stun, relay, _task) = spawn_local(config).await.unwrap();
        let (ka, a) = keypair();
        let (_kb, b) = keypair();
        let (_kc, c) = keypair();
        let ab_str = wire::pair_name(&a, &b);
        let ac_str = wire::pair_name(&a, &c);
        let ab = format!("{url}/{ab_str}");
        let ac = format!("{url}/{ac_str}");

        // Bind key A to (A, B).
        let mut wa = sign_in_preauth(&ab, &ab_str, &ka, &a).await.unwrap();

        // Fill (A, C)'s unsigned waiting queue.
        let (mut cu1, _) = tokio_tungstenite::connect_async(&ac).await.unwrap();
        let (mut cu2, _) = tokio_tungstenite::connect_async(&ac).await.unwrap();
        assert!(next_frame(&mut cu1, Duration::from_secs(2)).await.is_some());
        assert!(next_frame(&mut cu2, Duration::from_secs(2)).await.is_some());

        // While A is live on (A, B): pre-auth on (A, C) returns 403 without evicting cu1/cu2.
        let req = connect_request_with_auth(&ac, &ac_str, &ka, &a);
        assert_eq!(expect_http_status(req).await, StatusCode::FORBIDDEN);

        // After A disconnects from (A, B) within session_time: still 403 without evicting.
        wa.close(None).await.unwrap();
        drop(wa);
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if lock_waiting(&relay.waiting).sockets.len() == 1 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("(A, B) socket guard should drop after close");
        let req = connect_request_with_auth(&ac, &ac_str, &ka, &a);
        assert_eq!(expect_http_status(req).await, StatusCode::FORBIDDEN);
        assert!(!closed(&mut cu1, Duration::from_millis(80)).await);
        assert!(!closed(&mut cu2, Duration::from_millis(80)).await);

        // Once (A, B)'s 300 ms window expires, A may connect to (A, C) and evicts cu1.
        let _wa_ac = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(ws) = sign_in_preauth(&ac, &ac_str, &ka, &a).await {
                    return ws;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("key A must be allowed on (A, C) after (A, B) expires");
        let evict_frame = next_close_frame(&mut cu1, Duration::from_secs(2))
            .await
            .expect("expected CloseFrame on evicted waiter cu1");
        assert_eq!(evict_frame.code, CloseCode::Policy);
        assert_eq!(evict_frame.reason.as_str(), "evicted");
    }

    /// #78: repeated pre-authenticated connections for the same key before
    /// `TDR0` hello deduplicate cleanly, close the prior waiter with
    /// `(1000, "replaced")`, release its global slot, and leave the peer's
    /// pre-authenticated waiter untouched.
    #[tokio::test]
    async fn preauth_waiting_deduplicates_same_key_and_releases_slots() {
        let config = Config {
            max_clients: 4,
            ..Config::default()
        };
        let (url, _stun, relay, _task) = spawn_local(config).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let pair_str = wire::pair_name(&a, &b);
        let ab = format!("{url}/{pair_str}");

        // Peer B opens a pre-authenticated waiting socket and holds it.
        let req_b = connect_request_with_auth(&ab, &pair_str, &kb, &b);
        let (mut wb, _) = tokio_tungstenite::connect_async(req_b).await.unwrap();
        assert!(next_frame(&mut wb, Duration::from_secs(2)).await.is_some());

        // Peer A opens 6 pre-authenticated waiting sockets in sequence — exceeding
        // max_clients = 4 — without ever sending TDR0 hello. Each new socket must
        // replace the previous waiter with (1000, "replaced") and free its slot.
        let mut prev_a: Option<Ws> = None;
        for _ in 0..6 {
            let req_a = connect_request_with_auth(&ab, &pair_str, &ka, &a);
            let (mut wa, _) = tokio_tungstenite::connect_async(req_a).await.unwrap();
            assert!(next_frame(&mut wa, Duration::from_secs(2)).await.is_some());
            if let Some(mut old) = prev_a.take() {
                let frame = next_close_frame(&mut old, Duration::from_secs(2))
                    .await
                    .expect("prior same-key pre-auth waiter must be replaced");
                assert_eq!(frame.code, CloseCode::Normal);
                assert_eq!(frame.reason.as_str(), "replaced");
            }
            assert!(
                lock_waiting(&relay.waiting).preauth.len() <= 2,
                "at most 1 pre-auth waiter per key (2 per pair)"
            );
            prev_a = Some(wa);
        }

        // Peer B's waiter must remain open and unaffected.
        assert!(!closed(&mut wb, Duration::from_millis(120)).await);

        // Dropping both remaining waiters must clean WaitingState completely.
        drop(prev_a);
        drop(wb);
        let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
        while !lock_waiting(&relay.waiting).is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            lock_waiting(&relay.waiting).is_empty(),
            "preauth waiting map leaked entries"
        );
    }

    /// #78: X-TotalDrop-Auth timestamps outside `±CONNECT_AUTH_SKEW_SECS` are
    /// refused with HTTP 403 without evicting unsigned waiters.
    #[tokio::test]
    async fn preauth_rejects_expired_and_future_timestamps() {
        let (url, _stun, _relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (ka, a) = keypair();
        let (_kb, b) = keypair();
        let pair_str = wire::pair_name(&a, &b);
        let ab = format!("{url}/{pair_str}");

        let (mut u1, _) = tokio_tungstenite::connect_async(&ab).await.unwrap();
        let (mut u2, _) = tokio_tungstenite::connect_async(&ab).await.unwrap();
        assert!(next_frame(&mut u1, Duration::from_secs(2)).await.is_some());
        assert!(next_frame(&mut u2, Duration::from_secs(2)).await.is_some());

        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let stale = connect_request_with_auth_at(
            &ab,
            &pair_str,
            &ka,
            &a,
            now_secs.saturating_sub(wire::CONNECT_AUTH_SKEW_SECS + 5),
        );
        assert_eq!(expect_http_status(stale).await, StatusCode::FORBIDDEN);

        let future = connect_request_with_auth_at(
            &ab,
            &pair_str,
            &ka,
            &a,
            now_secs.saturating_add(wire::CONNECT_AUTH_SKEW_SECS + 5),
        );
        assert_eq!(expect_http_status(future).await, StatusCode::FORBIDDEN);

        assert!(!closed(&mut u1, Duration::from_millis(120)).await);
        assert!(!closed(&mut u2, Duration::from_millis(120)).await);

        // Within skew window succeeds.
        let near = connect_request_with_auth_at(
            &ab,
            &pair_str,
            &ka,
            &a,
            now_secs.saturating_sub(wire::CONNECT_AUTH_SKEW_SECS / 2),
        );
        let (mut ws, _) = tokio_tungstenite::connect_async(near)
            .await
            .expect("timestamp inside skew window must be admitted");
        assert!(next_frame(&mut ws, Duration::from_secs(2)).await.is_some());
    }

    /// #78: Rust relay enforces the same `MAX_SOCKETS_PER_KEY` (16),
    /// `MAX_SOCKETS` (32), and `MAX_TOTAL_SOCKETS` (64) HTTP 409 ceilings as
    /// `server/relay-worker` without closing live waiters on 409.
    #[tokio::test]
    async fn per_key_and_total_socket_ceilings_match_worker_and_do_not_evict_on_409() {
        let (url, _stun, relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let pair_str = wire::pair_name(&a, &b);
        let ab = format!("{url}/{pair_str}");

        let mut held: Vec<Ws> = Vec::new();

        // Fill MAX_SOCKETS (32) with unsigned sockets left open in CLOSING
        // (malformed hello without reading Close reply).
        for _ in 0..MAX_SOCKETS {
            let (mut ws, _) = tokio_tungstenite::connect_async(&ab).await.unwrap();
            assert!(next_frame(&mut ws, Duration::from_secs(2)).await.is_some());
            ws.send(Message::Binary(vec![1, 2, 3].into()))
                .await
                .unwrap();
            held.push(ws);
        }

        // Another unsigned upgrade gets 409 Conflict.
        let unsigned_req = connect_request_with_auth_at(&ab, &pair_str, &ka, &a, 0);
        let mut unsigned_only = unsigned_req;
        unsigned_only.headers_mut().remove(wire::AUTH_HEADER);
        assert_eq!(
            expect_http_status(unsigned_only).await,
            StatusCode::CONFLICT
        );

        // Hold 15 lingering pre-auth sockets + 1 live pre-auth waiter for key A (= 16).
        for _ in 0..(MAX_SOCKETS_PER_KEY - 1) {
            let req = connect_request_with_auth(&ab, &pair_str, &ka, &a);
            let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
            assert!(next_frame(&mut ws, Duration::from_secs(2)).await.is_some());
            ws.send(Message::Binary(vec![0].into())).await.unwrap();
            held.push(ws);
        }
        let req_a_wait = connect_request_with_auth(&ab, &pair_str, &ka, &a);
        let (mut wa_wait, _) = tokio_tungstenite::connect_async(req_a_wait).await.unwrap();
        assert!(
            next_frame(&mut wa_wait, Duration::from_secs(2))
                .await
                .is_some()
        );

        // 17th pre-auth socket for key A gets 409 AND must leave wa_wait open.
        assert_eq!(
            expect_http_status(connect_request_with_auth(&ab, &pair_str, &ka, &a)).await,
            StatusCode::CONFLICT
        );
        assert!(!closed(&mut wa_wait, Duration::from_millis(120)).await);
        held.push(wa_wait);

        // Key B still gets its full MAX_SOCKETS_PER_KEY (16) allowance -> 64 total.
        for _ in 0..MAX_SOCKETS_PER_KEY {
            let req = connect_request_with_auth(&ab, &pair_str, &kb, &b);
            let (mut ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
            assert!(next_frame(&mut ws, Duration::from_secs(2)).await.is_some());
            ws.send(Message::Binary(vec![0].into())).await.unwrap();
            held.push(ws);
        }

        // At MAX_TOTAL_SOCKETS (64), key B also gets 409.
        assert_eq!(
            expect_http_status(connect_request_with_auth(&ab, &pair_str, &kb, &b)).await,
            StatusCode::CONFLICT
        );

        drop(held);
        let deadline = Instant::now().checked_add(Duration::from_secs(5)).unwrap();
        while !lock_waiting(&relay.waiting).is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            lock_waiting(&relay.waiting).is_empty(),
            "waiting/sockets state leaked entries after closing all held sockets"
        );
    }

    #[tokio::test]
    async fn preauth_waiters_do_not_block_unsigned_upgrade() {
        let (url, _stun, _relay, _task) = spawn_local(Config::default()).await.unwrap();
        let (ka, a) = keypair();
        let (kb, b) = keypair();
        let pair_str = wire::pair_name(&a, &b);
        let ab = format!("{url}/{pair_str}");

        let (mut wa, _) =
            tokio_tungstenite::connect_async(connect_request_with_auth(&ab, &pair_str, &ka, &a))
                .await
                .unwrap();
        assert!(next_frame(&mut wa, Duration::from_secs(2)).await.is_some());
        let (mut wb, _) =
            tokio_tungstenite::connect_async(connect_request_with_auth(&ab, &pair_str, &kb, &b))
                .await
                .unwrap();
        assert!(next_frame(&mut wb, Duration::from_secs(2)).await.is_some());

        let (mut wu, resp) = tokio_tungstenite::connect_async(&ab).await.unwrap();
        assert_eq!(resp.status(), StatusCode::SWITCHING_PROTOCOLS);
        assert!(next_frame(&mut wu, Duration::from_secs(2)).await.is_some());

        drop((wa, wb, wu));
    }

    #[test]
    fn promote_auth_enforces_all_three_ceilings() {
        let ptag = [1u8; 32];
        let ka = [2u8; 32];

        // 1. MAX_SOCKETS_PER_KEY (16)
        let waiting = Arc::new(std::sync::Mutex::new(WaitingState::default()));
        {
            let mut st = lock_waiting(&waiting);
            let entry = st.sockets.entry(ptag).or_default();
            entry.total = MAX_SOCKETS_PER_KEY + 1;
            entry.auth_total = MAX_SOCKETS_PER_KEY;
            entry.by_key.insert(ka, MAX_SOCKETS_PER_KEY);
        }
        let mut guard = PairSocketGuard {
            waiting: Arc::clone(&waiting),
            ptag,
            auth_key: None,
        };
        assert!(!guard.promote_auth(ka));
        assert!(guard.auth_key.is_none());

        // 2. MAX_SOCKETS (32)
        {
            let mut st = lock_waiting(&waiting);
            let entry = st.sockets.entry(ptag).or_default();
            entry.total = MAX_SOCKETS + 1;
            entry.auth_total = MAX_SOCKETS;
            entry.by_key.insert(ka, 0);
        }
        assert!(!guard.promote_auth(ka));
        assert!(guard.auth_key.is_none());

        // 3. MAX_TOTAL_SOCKETS (64)
        {
            let mut st = lock_waiting(&waiting);
            let entry = st.sockets.entry(ptag).or_default();
            entry.total = MAX_TOTAL_SOCKETS + 1;
            entry.auth_total = 0;
            entry.by_key.insert(ka, 0);
        }
        assert!(!guard.promote_auth(ka));
        assert!(guard.auth_key.is_none());

        // Allowed right at MAX_TOTAL_SOCKETS (64) when auth counters have room.
        {
            let mut st = lock_waiting(&waiting);
            let entry = st.sockets.entry(ptag).or_default();
            entry.total = MAX_TOTAL_SOCKETS;
            entry.auth_total = MAX_SOCKETS - 1;
            entry.by_key.insert(ka, MAX_SOCKETS_PER_KEY - 1);
        }
        assert!(guard.promote_auth(ka));
        assert_eq!(guard.auth_key, Some(ka));
    }

    #[test]
    fn make_room_prefers_evicting_non_over_inactive_pairs_first() {
        let now = Instant::now();
        let mut state = State::default();
        let p_over = [1u8; 32];
        let p_normal = [2u8; 32];
        let k_over = ([11u8; 32], [12u8; 32]);
        let k_normal = ([21u8; 32], [22u8; 32]);

        // Over-limit pair disconnects first, normal pair disconnects second.
        state.pairs.insert(
            p_over,
            PairRecord {
                generation: 1,
                started: now,
                keys: k_over,
                sent: (100, 0),
                over: true,
                live: 0,
                inactive_stamp: 0,
            },
        );
        state.note_inactive(p_over);
        state.pairs.insert(
            p_normal,
            PairRecord {
                generation: 2,
                started: now,
                keys: k_normal,
                sent: (10, 0),
                over: false,
                live: 0,
                inactive_stamp: 0,
            },
        );
        state.note_inactive(p_normal);

        state.make_room(2);
        assert!(
            state.pairs.contains_key(&p_over),
            "over-limit inactive pair should stay while a non-over inactive slot exists"
        );
        assert!(
            !state.pairs.contains_key(&p_normal),
            "non-over inactive pair should be evicted first"
        );
    }

    #[test]
    fn make_room_evicts_over_inactive_pair_when_only_over_inactive_remain() {
        let now = Instant::now();
        let mut state = State::default();
        let p_over = [3u8; 32];
        let k_over = ([31u8; 32], [32u8; 32]);

        state.pairs.insert(
            p_over,
            PairRecord {
                generation: 1,
                started: now,
                keys: k_over,
                sent: (100, 0),
                over: true,
                live: 0,
                inactive_stamp: 0,
            },
        );
        state.note_inactive(p_over);

        // Must evict the over-limit inactive pair rather than refusing new transfers.
        state.make_room(1);
        assert!(state.pairs.is_empty());
    }

    #[test]
    fn spend_and_lookup_ignores_stale_client_without_orphaning_inactive_pair() {
        let relay = Relay::new(Config {
            session_bytes: 100,
            ..Config::default()
        })
        .unwrap();
        let key = [41u8; 32];
        let other = [42u8; 32];
        let pair = (key, other);
        let ptag = [4u8; 32];
        let (tx, _rx) = mpsc::channel(1);

        {
            let mut state = lock_state(&relay.state);
            state.pairs.insert(
                ptag,
                PairRecord {
                    generation: 1,
                    started: Instant::now(),
                    keys: ([43u8; 32], [44u8; 32]),
                    sent: (0, 0),
                    over: false,
                    live: 0,
                    inactive_stamp: 0,
                },
            );
            state.note_inactive(ptag);
            // Case 1: client `id: 1` already left (`key` absent).
        }

        assert!(
            relay
                .spend_and_lookup(&key, 1, &ptag, 1, false, 200, &other, &pair)
                .is_none()
        );

        {
            let mut state = lock_state(&relay.state);
            // Case 2: `key` was replaced by a newer connection (`id: 2`).
            state.clients.insert(
                key,
                Client {
                    id: 2,
                    pair,
                    pair_tag: ptag,
                    pair_gen: 1,
                    outbox: tx,
                    end: Arc::new(Notify::new()),
                },
            );
        }

        assert!(
            relay
                .spend_and_lookup(&key, 1, &ptag, 1, false, 200, &other, &pair)
                .is_none()
        );

        let mut state = lock_state(&relay.state);
        let rec = state.pairs.get(&ptag).unwrap();
        assert!(!rec.over, "stale client must not mark inactive pair over");
        assert_eq!(rec.sent, (0, 0), "stale client must not charge pair bytes");
        state.make_room(1);
        assert!(
            state.pairs.is_empty(),
            "inactive pair must remain evictable in state.inactive"
        );
    }
}
