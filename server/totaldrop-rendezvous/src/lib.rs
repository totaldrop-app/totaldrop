// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
//! TotalDrop rendezvous server (spec section 5).
//!
//! Helps two devices that share a transfer code meet in a mailbox and pass
//! each other opaque messages. It never sees keys, file names or content:
//! after the two CPace messages everything it carries is encrypted end to end.
//!
//! Rules enforced here:
//! - a nameplate accepts exactly two claims; a third is refused, which is
//!   what limits an attacker to one guess per code;
//! - after a `scary` close by one of two sides that exchanged messages, the
//!   nameplate is retired for 24 hours;
//! - every request is checked against the mailbox a connection joined, so a
//!   connection whose nameplate expired cannot touch the number's next owner;
//! - unclaimed nameplates expire after 15 minutes, and every mailbox is
//!   deleted when both sides have left, or after one hour at the latest;
//! - each client (an IPv4 address or an IPv6 /64) may open 60 connections
//!   at once and one more every second; past that it is told
//!   `too many requests`. The counters are in memory only, under a keyed
//!   hash of the client, and are forgotten once the client is back at a
//!   full burst (threat model T9);
//! - nothing is logged about clients: no addresses, no nameplates, no sizes.
//!
//! By default, the rate limit sees the address of the TCP peer. Behind a TLS
//! terminator or reverse proxy on another address, every client shares that
//! address unless the proxy's peer IP is explicitly configured via
//! [`Config::trusted_proxies`] (`--trusted-proxy` /
//! `TOTALDROP_TRUSTED_PROXIES`). When a trusted proxy connects, the server
//! extracts the rightmost untrusted `X-Forwarded-For` address (intentionally
//! ignoring `X-Real-IP` and RFC 7239 `Forwarded`, failing closed to the TCP
//! peer on missing or malformed chains). Trusting loopback (`127.0.0.1` /
//! `::1`) lets any local process on the same host pick its rate-limit bucket
//! and is suitable only for dedicated single-tenant hosts; operators must
//! ensure the reverse proxy strips or overwrites client-supplied
//! `X-Forwarded-For` headers (or appends the real client IP on the right).
//!
//! Serve it behind a TLS 1.3 terminator on port 443 (spec section 5).

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::hash::{BuildHasher, RandomState};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore, mpsc};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use totaldrop_proto::limits::RENDEZVOUS_IO_TIMEOUT;
use totaldrop_proto::wire::{ClientMessage, MAX_MAILBOX_BODY, Mood, ServerMessage};

/// Limits and timings. The defaults are the protocol's; tests shorten them.
#[derive(Debug, Clone)]
pub struct Config {
    /// How long an allocated nameplate waits for its second claim.
    pub unclaimed_ttl: Duration,
    /// Hard cap on the life of any mailbox.
    pub mailbox_ttl: Duration,
    /// How long a nameplate stays retired after a `scary` close.
    pub retire_for: Duration,
    /// How long an idle connection is kept.
    pub idle_timeout: Duration,
    /// How long a connection may wait before it allocates or claims. Pings
    /// do not extend it.
    pub claim_timeout: Duration,
    /// Most simultaneous connections.
    pub max_connections: usize,
    /// Most simultaneous nameplates.
    pub max_nameplates: usize,
    /// Most messages one side may post to a mailbox.
    pub max_messages_per_side: usize,
    /// Scary closes within [`Config::scary_window`] that count as an attack wave.
    pub scary_threshold: usize,
    /// Window for counting scary closes.
    pub scary_window: Duration,
    /// Delay added to every allocation during an attack wave.
    pub wave_delay: Duration,
    /// How often expired mailboxes are swept.
    pub sweep_interval: Duration,
    /// Connections one client may open at once.
    pub rate_burst: u32,
    /// After a burst, one more connection is allowed every `rate_interval`.
    pub rate_interval: Duration,
    /// Most clients counted at once. A client beyond this is let through
    /// uncounted: the global limits still hold, and refusing everyone new
    /// would let one attacker with many addresses shut the service.
    pub max_clients: usize,
    /// Reverse-proxy peer IP addresses trusted to supply `X-Forwarded-For`
    /// headers for per-client rate limiting (#814).
    ///
    /// Empty by default so untrusted peers cannot spoof forwarding headers.
    /// `X-Real-IP` and RFC 7239 `Forwarded` are intentionally ignored (failing
    /// closed to the TCP peer) to avoid dual-header rate-limit bypasses and
    /// quoted/port header parser complexity. IPv4-mapped IPv6 addresses
    /// (`::ffff:a.b.c.d`) are normalized to IPv4 before comparison.
    ///
    /// **Trust boundary:** trusting loopback (`127.0.0.1` / `::1`) lets any
    /// local process on the same host pick its rate-limit bucket via
    /// `X-Forwarded-For`; use loopback trust only on dedicated single-tenant
    /// hosts, and ensure the trusted reverse proxy overwrites client-supplied
    /// `X-Forwarded-For` or appends the real client IP on the right. By
    /// contrast, the Cloudflare Worker
    /// (`server/rendezvous-worker/src/index.ts`) uses the platform-injected
    /// `CF-Connecting-IP` header, which external clients cannot forge.
    pub trusted_proxies: Vec<IpAddr>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            unclaimed_ttl: Duration::from_secs(15 * 60),
            mailbox_ttl: Duration::from_secs(60 * 60),
            retire_for: Duration::from_secs(24 * 60 * 60),
            idle_timeout: Duration::from_secs(10 * 60),
            claim_timeout: Duration::from_secs(10),
            max_connections: 10_000,
            max_nameplates: 100_000,
            max_messages_per_side: 32,
            scary_threshold: 100,
            scary_window: Duration::from_secs(10 * 60),
            wave_delay: Duration::from_secs(2),
            sweep_interval: Duration::from_secs(5),
            rate_burst: 60,
            rate_interval: Duration::from_secs(1),
            max_clients: 100_000,
            trusted_proxies: Vec::new(),
        }
    }
}

type ConnId = u64;
type Outbox = mpsc::Sender<ServerMessage>;

/// Most messages buffered for a side that has not arrived yet.
const MAX_PENDING_MESSAGES: usize = 8;
/// Most bytes buffered for a side that has not arrived yet. A real exchange
/// buffers at most one CPace message, one certificate and one set of hints.
const MAX_PENDING_BYTES: usize = 32 * 1024;
/// How long a freed nameplate rests before it is handed out again, so a
/// late receiver with an old code does not walk into a stranger's mailbox.
const COOLDOWN: Duration = Duration::from_secs(10 * 60);
/// How long a server-closed connection stays open for the client to close it.
/// Closing the socket while client frames sit unread resets TCP, and Windows
/// then drops the error frame before the client reads it (#442, #447). Both
/// rate refusals and later server closes drain up to this bound.
const CLOSE_LINGER: Duration = Duration::from_secs(2);
/// Pause after a transient `accept()` error (such as EMFILE) to avoid a busy loop.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(50);
/// What a client over its rate is told.
pub const TOO_MANY: &str = "too many requests";

/// Whether a claim carries the nameplate's allocation token, compared in
/// constant time, as the Cloudflare Worker does (`sameBytes`; #428).
fn token_matches(given: Option<[u8; 16]>, ours: &[u8; 16]) -> bool {
    use subtle::ConstantTimeEq as _;
    given.is_some_and(|t| bool::from(t.ct_eq(ours)))
}

/// Rate-limit bucket key: either a canonical IPv4 address or an IPv6 `/64`
/// prefix. Distinct variants guarantee an IPv4 client can never collide with
/// any IPv6 `/64` (including IANA-reserved prefixes such as `0:ffff::/32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ClientKey {
    V4([u8; 4]),
    V6([u16; 4]),
}

/// The part of an address that names one client: an IPv4 address (also
/// when it arrives as an IPv4-mapped IPv6 address) or the first 64 bits of
/// an IPv6 address, the block one subscriber usually gets.
fn client_of(ip: IpAddr) -> ClientKey {
    match normalize_ip(ip) {
        IpAddr::V4(v4) => ClientKey::V4(v4.octets()),
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            ClientKey::V6([a, b, c, d])
        }
    }
}

/// Maximum `X-Forwarded-For` entries scanned from right to left before
/// failing closed to the direct peer IP.
pub const MAX_FORWARDED_HOPS: usize = 32;

/// Normalize IPv4-mapped IPv6 addresses (`::ffff:a.b.c.d`) to plain IPv4 so
/// dual-stack sockets compare consistently with configured trusted proxies.
#[must_use]
pub fn normalize_ip(ip: IpAddr) -> IpAddr {
    ip.to_canonical()
}

fn is_trusted_proxy(ip: IpAddr, trusted_proxies: &[IpAddr]) -> bool {
    let norm = normalize_ip(ip);
    trusted_proxies.iter().any(|&p| normalize_ip(p) == norm)
}

/// Resolve the client IP used for per-client rate limiting (#814).
///
/// Forwarding headers are ignored unless `peer` matches `trusted_proxies`
/// (empty by default). When `peer` is trusted:
/// 1. Only `X-Forwarded-For` is inspected. Raw header bytes are split on ASCII
///    `,` and walked from right to left across all `X-Forwarded-For` header
///    lines, skipping trusted proxies and returning the rightmost untrusted IP.
///    Any non-ASCII or malformed entry encountered before an untrusted IP (only
///    HTTP OWS `' '` and `'\t'` are trimmed), an empty or all-trusted chain,
///    or a chain exceeding [`MAX_FORWARDED_HOPS`] fails closed to
///    `normalize_ip(peer)`.
/// 2. `X-Real-IP` and RFC 7239 `Forwarded` are intentionally ignored (failing
///    closed to `normalize_ip(peer)` when `X-Forwarded-For` is absent) to avoid
///    dual-header rate-limit bypasses and RFC 7239 parser complexity.
///
/// Trust boundary: trusting loopback (`127.0.0.1` / `::1`) allows any local
/// process on the same host to choose its rate-limit bucket via
/// `X-Forwarded-For`; use loopback trust only on dedicated single-tenant hosts,
/// and ensure the trusted reverse proxy overwrites client-supplied
/// `X-Forwarded-For` or appends the real client IP on the right. By contrast,
/// the Cloudflare Worker (`server/rendezvous-worker/src/index.ts`) reads the
/// platform-injected `CF-Connecting-IP` header, which clients cannot forge.
#[must_use]
pub fn resolve_client_ip(peer: IpAddr, req: &Request, trusted_proxies: &[IpAddr]) -> IpAddr {
    let peer = normalize_ip(peer);
    if trusted_proxies.is_empty() || !is_trusted_proxy(peer, trusted_proxies) {
        return peer;
    }

    let mut hops: usize = 0;
    for value in req.headers().get_all("x-forwarded-for").iter().rev() {
        for raw in value.as_bytes().rsplit(|&b| b == b',') {
            hops = hops.saturating_add(1);
            if hops > MAX_FORWARDED_HOPS {
                return peer;
            }
            if !raw.is_ascii() {
                return peer;
            }
            let Ok(token) = std::str::from_utf8(raw) else {
                return peer;
            };
            let Ok(parsed) = token.trim_matches([' ', '\t']).parse::<IpAddr>() else {
                return peer;
            };
            let ip = normalize_ip(parsed);
            if !is_trusted_proxy(ip, trusted_proxies) {
                return ip;
            }
        }
    }

    peer
}

/// Per-client counters (threat model T9), the same rule as the Worker's
/// (`server/rendezvous-worker/src/limit.ts`): the generic cell rate
/// algorithm, one time per client at which its allowance is next fully
/// spent. Clients are kept under a hash keyed at random when the server
/// starts, never under their address, and only in memory.
#[derive(Debug, Default)]
struct Limiter {
    due: HashMap<u64, Instant>,
    key: RandomState,
}

impl Limiter {
    /// Whether `ip` may open one more connection now. An allowed
    /// connection is counted; a refused one is not.
    fn admit(&mut self, ip: IpAddr, now: Instant, cfg: &Config) -> bool {
        let id = self.key.hash_one(client_of(ip));
        let known = self.due.get(&id).copied();
        if known.is_none() && self.due.len() >= cfg.max_clients {
            return true;
        }
        let start = known.map_or(now, |due| due.max(now));
        let Some(next) = start.checked_add(cfg.rate_interval) else {
            return false;
        };
        let window = cfg.rate_interval.saturating_mul(cfg.rate_burst);
        if next.saturating_duration_since(now) > window {
            return false;
        }
        self.due.insert(id, next);
        true
    }

    /// Forget clients that are back at a full burst.
    fn sweep(&mut self, now: Instant) {
        self.due.retain(|_, due| *due > now);
    }
}

/// Which endpoint a connection opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    /// `/v0/allocate`: one `allocate`, one reply.
    Allocate,
    /// `/v0/mailbox/<nameplate>`.
    Mailbox(u32),
}

/// Parse an HTTP upgrade path strictly, matching the Worker's
/// `^/v0/mailbox/([1-9][0-9]{0,9})$` (rejecting `+1`, `01`, and leading zeros; #768).
fn parse_route(path: &str) -> Option<Route> {
    if path == "/v0/allocate" {
        return Some(Route::Allocate);
    }
    let rest = path.strip_prefix("/v0/mailbox/")?;
    let first = rest.bytes().next()?;
    if rest.len() > 10 || !matches!(first, b'1'..=b'9') || !rest.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let n = rest.parse::<u32>().ok()?;
    (n > 0).then_some(Route::Mailbox(n))
}

/// What a connection holds: a nameplate number and the mailbox it pointed to
/// when this connection got it. A number can be reused after expiry; the
/// mailbox ID cannot, so every request is checked against both.
type Held = Option<(u32, [u8; 16])>;

#[derive(Debug)]
struct Side {
    conn: ConnId,
    outbox: Outbox,
    posted: usize,
    closed: bool,
}

#[derive(Debug)]
struct Nameplate {
    created: Instant,
    /// Secret given to the allocator; the first claim must present it.
    token: [u8; 16],
    mailbox: [u8; 16],
    sides: Vec<Side>,
    /// Messages posted before the other side arrived, by poster.
    pending: Vec<(ConnId, String, Vec<u8>)>,
    pending_bytes: usize,
    /// Set by the first counted scary close: the other side's close counts
    /// for nothing more.
    scared: bool,
}

#[derive(Debug, Default)]
struct State {
    nameplates: HashMap<u32, Nameplate>,
    retired: HashMap<u32, Instant>,
    cooling: HashMap<u32, Instant>,
    /// Freed numbers ready for immediate reuse, lowest first (`O(log N)`; #768).
    pool: BTreeSet<u32>,
    /// Highest number ever handed out so far (`1..=high`).
    high: u32,
    /// Currently cooling (non-retired) numbers, lowest first for fallback reuse.
    cooling_order: BTreeSet<u32>,
    /// Monotonic insertion queues so `free_rested()` pops only expired entries.
    cooling_queue: VecDeque<(Instant, u32)>,
    retired_queue: VecDeque<(Instant, u32)>,
    scary: VecDeque<Instant>,
    next_conn: ConnId,
    limiter: Limiter,
}

impl State {
    fn is_retired(&self, n: u32, now: Instant, cfg: &Config) -> bool {
        self.retired
            .get(&n)
            .is_some_and(|t| now.saturating_duration_since(*t) < cfg.retire_for)
    }

    fn is_cooling(&self, n: u32, now: Instant) -> bool {
        self.cooling
            .get(&n)
            .is_some_and(|t| now.saturating_duration_since(*t) < COOLDOWN)
    }

    /// Move retired and cooling numbers whose wait has ended back into `pool`
    /// in amortized `O(1)` per expired entry (#768).
    fn free_rested(&mut self, now: Instant, cfg: &Config) {
        while let Some(&(t, n)) = self.retired_queue.front() {
            if now.saturating_duration_since(t) < cfg.retire_for {
                break;
            }
            self.retired_queue.pop_front();
            if self.retired.get(&n) == Some(&t) {
                self.retired.remove(&n);
                if !self.nameplates.contains_key(&n) && !self.cooling.contains_key(&n) {
                    self.pool.insert(n);
                }
            }
        }
        while let Some(&(t, n)) = self.cooling_queue.front() {
            if now.saturating_duration_since(t) < COOLDOWN {
                break;
            }
            self.cooling_queue.pop_front();
            if self.cooling.get(&n) == Some(&t) {
                self.cooling.remove(&n);
                self.cooling_order.remove(&n);
                if !self.nameplates.contains_key(&n) && !self.retired.contains_key(&n) {
                    self.pool.insert(n);
                }
            }
        }
    }

    fn free_nameplate(&mut self, now: Instant, cfg: &Config) -> Option<u32> {
        self.free_rested(now, cfg);
        while let Some(n) = self.pool.pop_first() {
            if !self.nameplates.contains_key(&n)
                && !self.is_retired(n, now, cfg)
                && !self.is_cooling(n, now)
            {
                return Some(n);
            }
        }
        let max_range = u32::try_from(cfg.max_nameplates.saturating_mul(4)).unwrap_or(u32::MAX);
        if self.high < max_range {
            self.high = self.high.saturating_add(1);
            return Some(self.high);
        }
        while let Some(n) = self.cooling_order.pop_first() {
            if !self.nameplates.contains_key(&n) && !self.is_retired(n, now, cfg) {
                self.cooling.remove(&n);
                return Some(n);
            }
        }
        None
    }

    fn retire(&mut self, n: u32, now: Instant) {
        self.pool.remove(&n);
        self.cooling.remove(&n);
        self.cooling_order.remove(&n);
        self.retired.insert(n, now);
        self.retired_queue.push_back((now, n));
        if self.retired_queue.len() > self.retired.len().saturating_mul(2).max(64) {
            let retired = &self.retired;
            self.retired_queue
                .retain(|&(t, num)| retired.get(&num) == Some(&t));
        }
    }

    fn remove(&mut self, n: u32, now: Instant) {
        if self.nameplates.remove(&n).is_some() && !self.retired.contains_key(&n) {
            self.cooling.insert(n, now);
            self.cooling_order.insert(n);
            self.cooling_queue.push_back((now, n));
            if self.cooling_queue.len() > self.cooling.len().saturating_mul(2).max(64) {
                let cooling = &self.cooling;
                self.cooling_queue
                    .retain(|&(t, num)| cooling.get(&num) == Some(&t));
            }
        }
    }

    fn prune_scary(&mut self, now: Instant, cfg: &Config) {
        while self
            .scary
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > cfg.scary_window)
        {
            self.scary.pop_front();
        }
    }

    fn attack_wave(&mut self, now: Instant, cfg: &Config) -> bool {
        self.prune_scary(now, cfg);
        self.scary.len() >= cfg.scary_threshold
    }

    /// Remove expired nameplates, retirements and cooldowns. Returns the
    /// outboxes of every client that still held an expired nameplate, so
    /// they can be told and disconnected.
    fn sweep(&mut self, now: Instant, cfg: &Config) -> Vec<Outbox> {
        let mut told = Vec::new();
        let mut expired_numbers = Vec::new();
        for (n, np) in &self.nameplates {
            let age = now.saturating_duration_since(np.created);
            if (np.sides.len() < 2 && age > cfg.unclaimed_ttl) || age > cfg.mailbox_ttl {
                expired_numbers.push(*n);
                told.extend(
                    np.sides
                        .iter()
                        .filter(|s| !s.closed)
                        .map(|s| s.outbox.clone()),
                );
            }
        }
        for n in expired_numbers {
            self.remove(n, now);
        }
        self.free_rested(now, cfg);
        self.prune_scary(now, cfg);
        self.limiter.sweep(now);
        told
    }

    /// The nameplate `held` points to, if it is still the same mailbox.
    fn current(&mut self, held: Held) -> Option<(u32, &mut Nameplate)> {
        let (n, id) = held?;
        self.nameplates
            .get_mut(&n)
            .filter(|np| np.mailbox == id)
            .map(|np| (n, np))
    }
}

/// Aborts the background sweeper task when `Server::serve` is dropped (#768).
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A running rendezvous server.
#[derive(Debug, Clone)]
pub struct Server {
    state: Arc<Mutex<State>>,
    config: Arc<Config>,
    slots: Arc<Semaphore>,
}

impl Server {
    /// A server with the given configuration.
    pub fn new(config: Config) -> Self {
        let slots = Arc::new(Semaphore::new(config.max_connections));
        Self {
            state: Arc::new(Mutex::new(State::default())),
            config: Arc::new(config),
            slots,
        }
    }

    /// Accept connections on `listener` until the task is dropped.
    pub async fn serve(self, listener: TcpListener) {
        let sweeper = self.clone();
        let _sweeper_guard = AbortOnDrop(tokio::spawn(async move {
            let mut tick = tokio::time::interval(sweeper.config.sweep_interval);
            loop {
                tick.tick().await;
                let told = sweeper
                    .state
                    .lock()
                    .await
                    .sweep(Instant::now(), &sweeper.config);
                for outbox in told {
                    let _ = outbox.try_send(ServerMessage::Error {
                        reason: "mailbox expired".into(),
                    });
                }
            }
        }));
        loop {
            let Ok((stream, addr)) = listener.accept().await else {
                tokio::time::sleep(ACCEPT_BACKOFF).await;
                continue;
            };
            let Ok(permit) = self.slots.clone().try_acquire_owned() else {
                // Over capacity: drop the connection without reading it.
                drop(stream);
                continue;
            };
            let server = self.clone();
            tokio::spawn(async move {
                server.handle(stream, addr.ip()).await;
                drop(permit);
            });
        }
    }

    // The handshake callback's error type is fixed by tungstenite.
    #[allow(clippy::result_large_err)]
    async fn handle(&self, stream: TcpStream, ip: IpAddr) {
        let _ = stream.set_nodelay(true);
        let mut ws_config = WebSocketConfig::default();
        ws_config.max_message_size = Some(MAX_MAILBOX_BODY.saturating_add(1024));
        ws_config.max_frame_size = Some(MAX_MAILBOX_BODY.saturating_add(1024));
        let mut route: Option<Route> = None;
        let mut client_ip = normalize_ip(ip);
        let trusted_proxies = &self.config.trusted_proxies;
        let callback = |req: &Request, resp: Response| {
            let resp = refuse_browsers(req, resp)?;
            match parse_route(req.uri().path()) {
                Some(r) => {
                    route = Some(r);
                    client_ip = resolve_client_ip(ip, req, trusted_proxies);
                    Ok(resp)
                }
                None => {
                    let mut not_found = ErrorResponse::new(Some("not found\n".to_owned()));
                    *not_found.status_mut() =
                        tokio_tungstenite::tungstenite::http::StatusCode::NOT_FOUND;
                    Err(not_found)
                }
            }
        };
        let accepted = tokio::time::timeout(
            RENDEZVOUS_IO_TIMEOUT,
            tokio_tungstenite::accept_hdr_async_with_config(stream, callback, Some(ws_config)),
        )
        .await;
        let Ok(Ok(mut ws)) = accepted else {
            return;
        };
        let Some(route) = route else {
            return;
        };
        // Every allocation and every mailbox opening counts, as in the
        // Worker; a client over its rate gets a reason, not a dropped socket.
        let admitted =
            self.state
                .lock()
                .await
                .limiter
                .admit(client_ip, Instant::now(), &self.config);
        if !admitted {
            let refusal = ServerMessage::Error {
                reason: TOO_MANY.into(),
            };
            close_and_drain(ws, Some(refusal)).await;
            return;
        }
        let (outbox, mut inbox) = mpsc::channel::<ServerMessage>(64);

        let conn = {
            let mut st = self.state.lock().await;
            st.next_conn = st.next_conn.wrapping_add(1);
            st.next_conn
        };

        let mut held: Held = None;
        let mut final_msg: Option<ServerMessage> = None;
        let mut exit = Exit::ServerClose;
        // Until it allocates or claims, a connection has a fixed deadline
        // that pings do not move, so idle sockets cannot use up the slots.
        let claim_deadline = tokio::time::Instant::now().checked_add(self.config.claim_timeout);
        'conn: loop {
            while let Ok(msg) = inbox.try_recv() {
                let fatal = matches!(msg, ServerMessage::Error { .. });
                if !send_server_msg(&mut ws, msg).await {
                    exit = Exit::Aborted;
                    break 'conn;
                }
                if fatal {
                    exit = Exit::FatalSent;
                    break 'conn;
                }
            }
            let wait = match (held, claim_deadline) {
                (None, Some(d)) => {
                    let left = d.saturating_duration_since(tokio::time::Instant::now());
                    // A ping flood must not keep a message ready forever.
                    if left.is_zero() {
                        break;
                    }
                    left
                }
                (None, None) => break,
                (Some(_), _) => self.config.idle_timeout,
            };
            let next = tokio::select! {
                Some(msg) = inbox.recv() => {
                    let fatal = matches!(msg, ServerMessage::Error { .. });
                    if !send_server_msg(&mut ws, msg).await {
                        exit = Exit::Aborted;
                        break 'conn;
                    }
                    if fatal {
                        exit = Exit::FatalSent;
                        break 'conn;
                    }
                    continue;
                }
                n = tokio::time::timeout(wait, ws.next()) => n,
            };
            let frame = match next {
                Ok(Some(Ok(frame))) => frame,
                Ok(None | Some(Err(_))) => {
                    exit = Exit::Aborted;
                    break;
                }
                Err(_) => break,
            };
            let data = match frame {
                Message::Binary(b) => b,
                // After a claim, pings keep a connection open, but never a
                // mailbox: expiry runs on the mailbox's own clock and
                // disconnects its holders. Before a claim they change nothing.
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Close(_) => {
                    exit = Exit::ClientClosedWs;
                    break;
                }
                Message::Text(_) => {
                    final_msg = Some(ServerMessage::Error {
                        reason: "malformed message".into(),
                    });
                    break;
                }
                _ => break,
            };
            let reply = match ClientMessage::decode(&data) {
                Ok(msg) => self.on_message(conn, route, &outbox, &mut held, msg).await,
                Err(_) => Err("malformed message"),
            };
            if let Err(reason) = reply {
                if reason != "done" {
                    final_msg = Some(ServerMessage::Error {
                        reason: reason.into(),
                    });
                }
                break;
            }
        }
        // A client that disappears without CLOSE counts as a lonely close.
        if held.is_some() {
            self.close(conn, held, Mood::Lonely).await;
        }
        drop(outbox);
        match exit {
            Exit::ServerClose => {
                while let Ok(msg) = inbox.try_recv() {
                    let fatal = matches!(msg, ServerMessage::Error { .. });
                    if !send_server_msg(&mut ws, msg).await {
                        return;
                    }
                    if fatal {
                        final_msg = None;
                        break;
                    }
                }
                close_and_drain(ws, final_msg).await;
            }
            Exit::FatalSent => {
                close_and_drain(ws, None).await;
            }
            Exit::ClientClosedWs => {
                let _ = tokio::time::timeout(RENDEZVOUS_IO_TIMEOUT, ws.flush()).await;
            }
            Exit::Aborted => {}
        }
    }

    async fn on_message(
        &self,
        conn: ConnId,
        route: Route,
        outbox: &Outbox,
        held: &mut Held,
        msg: ClientMessage,
    ) -> Result<(), &'static str> {
        if route == Route::Allocate && !matches!(msg, ClientMessage::Allocate) {
            return Err("only allocate here");
        }
        match msg {
            ClientMessage::Allocate => {
                if route != Route::Allocate {
                    return Err("allocate on /v0/allocate");
                }
                let wave = self
                    .state
                    .lock()
                    .await
                    .attack_wave(Instant::now(), &self.config);
                if wave {
                    tokio::time::sleep(self.config.wave_delay).await;
                }
                let mut mailbox = [0u8; 16];
                getrandom::fill(&mut mailbox).map_err(|_| "server error")?;
                let mut token = [0u8; 16];
                getrandom::fill(&mut token).map_err(|_| "server error")?;
                let mut st = self.state.lock().await;
                let now = Instant::now();
                if st.nameplates.len() >= self.config.max_nameplates {
                    return Err("server busy");
                }
                let n = st.free_nameplate(now, &self.config).ok_or("server busy")?;
                if outbox
                    .try_send(ServerMessage::Allocated {
                        nameplate: n,
                        token,
                    })
                    .is_err()
                {
                    st.pool.insert(n);
                    return Err("closed");
                }
                st.nameplates.insert(
                    n,
                    Nameplate {
                        created: now,
                        token,
                        mailbox,
                        sides: Vec::new(),
                        pending: Vec::new(),
                        pending_bytes: 0,
                        scared: false,
                    },
                );
                st.cooling.remove(&n);
                st.cooling_order.remove(&n);
                // An allocation connection does nothing else.
                Err("done")
            }
            ClientMessage::Claim { nameplate, token } => {
                if route != Route::Mailbox(nameplate) || held.is_some() {
                    return Err("claim the mailbox of this address once");
                }
                let mut st = self.state.lock().await;
                let np = st
                    .nameplates
                    .get_mut(&nameplate)
                    .ok_or("unknown nameplate")?;
                if np.sides.len() >= 2 {
                    // The rule that limits an attacker to one guess.
                    return Err("nameplate full");
                }
                if np.sides.is_empty() && !token_matches(token, &np.token) {
                    // The allocator always claims first, with its token;
                    // anyone else claiming an empty nameplate is guessing.
                    return Err("unknown nameplate");
                }
                let mailbox = np.mailbox;
                // Queue `Claimed` and any messages the other side posted
                // before `outbox` joins `np.sides`, so no live message can
                // overtake them and we never await our own `inbox`.
                outbox
                    .try_send(ServerMessage::Claimed { mailbox })
                    .map_err(|_| "closed")?;
                for (from, phase, body) in np.pending.drain(..) {
                    if from != conn {
                        outbox
                            .try_send(ServerMessage::Message { phase, body })
                            .map_err(|_| "closed")?;
                    }
                }
                np.pending_bytes = 0;
                np.sides.push(Side {
                    conn,
                    outbox: outbox.clone(),
                    posted: 0,
                    closed: false,
                });
                *held = Some((nameplate, mailbox));
                Ok(())
            }
            ClientMessage::Add { phase, body } => {
                let mut st = self.state.lock().await;
                let (_, np) = st.current(*held).ok_or("claim first")?;
                let me = np
                    .sides
                    .iter_mut()
                    .find(|s| s.conn == conn)
                    .ok_or("claim first")?;
                if me.closed {
                    return Err("mailbox closed");
                }
                me.posted = me.posted.saturating_add(1);
                if me.posted > self.config.max_messages_per_side {
                    return Err("too many messages");
                }
                let peer = np
                    .sides
                    .iter()
                    .find(|s| s.conn != conn && !s.closed)
                    .map(|s| s.outbox.clone());
                match peer {
                    Some(peer) => {
                        drop(st);
                        // A slow or vanished peer must not stall us.
                        let _ = peer.try_send(ServerMessage::Message { phase, body });
                    }
                    None => {
                        let bytes = np.pending_bytes.saturating_add(body.len());
                        if np.pending.len() >= MAX_PENDING_MESSAGES || bytes > MAX_PENDING_BYTES {
                            return Err("mailbox full");
                        }
                        np.pending_bytes = bytes;
                        np.pending.push((conn, phase, body));
                    }
                }
                Ok(())
            }
            ClientMessage::Close { mood } => {
                if held.is_none() {
                    return Err("claim first");
                }
                self.close(conn, *held, mood).await;
                *held = None;
                Err("done")
            }
        }
    }

    async fn close(&self, conn: ConnId, held: Held, mood: Mood) {
        let mut st = self.state.lock().await;
        let now = Instant::now();
        let Some((n, np)) = st.current(held) else {
            return;
        };
        let is_side = np.sides.iter().any(|s| s.conn == conn);
        if !is_side {
            // Only the two people in a mailbox can close it.
            return;
        }
        let mut notify = Vec::new();
        for side in &mut np.sides {
            if side.conn == conn {
                side.closed = true;
            } else if !side.closed {
                notify.push(side.outbox.clone());
            }
        }
        let all_closed = np.sides.iter().all(|s| s.closed);
        // A scary close only counts when two sides really exchanged
        // messages; otherwise anyone could retire nameplates at will.
        let exchanged = np.sides.len() == 2 && np.sides.iter().all(|s| s.posted > 0);
        let scary = mood == Mood::Scary && is_side && exchanged && !np.scared;
        if scary {
            np.scared = true;
        }
        if all_closed || scary {
            // Contents are forgotten as soon as nobody needs them.
            np.pending.clear();
            np.pending_bytes = 0;
        }
        if scary {
            st.retire(n, now);
            st.scary.push_back(now);
        }
        if all_closed {
            st.remove(n, now);
        }
        drop(st);
        for peer in notify {
            let _ = peer.try_send(ServerMessage::PeerClosed { mood });
        }
    }

    /// Scary closes in the current attack-wave window, for tests and health
    /// checks.
    pub async fn scary_count(&self) -> usize {
        let mut st = self.state.lock().await;
        st.prune_scary(Instant::now(), &self.config);
        st.scary.len()
    }

    /// Number of live nameplates, for tests and health checks.
    pub async fn nameplate_count(&self) -> usize {
        self.state.lock().await.nameplates.len()
    }
}

/// Bind `addr` and serve with `config`. Returns the bound address and the
/// server task.
pub async fn spawn(
    addr: SocketAddr,
    config: Config,
) -> std::io::Result<(SocketAddr, Server, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind(addr).await?;
    let local = listener.local_addr()?;
    let server = Server::new(config);
    let task = tokio::spawn(server.clone().serve(listener));
    Ok((local, server, task))
}

/// #450: a WebSocket opened by a web page always carries `Origin`; the
/// apps and the command line never send it. Refusing those keeps a page
/// from opening connections from its visitors' browsers.
#[allow(clippy::result_large_err)] // the type tungstenite asks for
fn refuse_browsers(req: &Request, resp: Response) -> Result<Response, ErrorResponse> {
    if req.headers().contains_key("origin") {
        let mut refused = ErrorResponse::new(Some("browsers are not served\n".to_owned()));
        *refused.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
        return Err(refused);
    }
    Ok(resp)
}

#[derive(Clone, Copy)]
enum Exit {
    /// The server is ending the connection and should drain unread frames.
    ServerClose,
    /// A fatal `ServerMessage::Error` was already sent; close and drain only.
    FatalSent,
    /// The client sent a WebSocket `Close` frame; flush our reply `Close`.
    ClientClosedWs,
    /// The transport failed or reached EOF; drop the socket without waiting.
    Aborted,
}

async fn send_server_msg(
    ws: &mut tokio_tungstenite::WebSocketStream<TcpStream>,
    msg: ServerMessage,
) -> bool {
    matches!(
        tokio::time::timeout(
            RENDEZVOUS_IO_TIMEOUT,
            ws.send(Message::Binary(msg.encode().into()))
        )
        .await,
        Ok(Ok(()))
    )
}

/// Send an optional final message and WebSocket `Close`, then drain incoming
/// frames until the client closes too (RFC 6455, section 7.1.1: the server
/// closes the TCP connection after the closing handshake), bounded by
/// [`CLOSE_LINGER`], so unread frames do not turn the TCP close into a reset
/// that discards our reason on Windows (#442, #447).
async fn close_and_drain(
    mut ws: tokio_tungstenite::WebSocketStream<TcpStream>,
    final_msg: Option<ServerMessage>,
) {
    let sent = tokio::time::timeout(RENDEZVOUS_IO_TIMEOUT, async {
        match final_msg {
            Some(msg) => {
                if ws.send(Message::Binary(msg.encode().into())).await.is_err() {
                    return false;
                }
            }
            None => {
                // Flush any queued control reply (such as a `Pong` buffered by
                // tungstenite on a prior `Ping`) so `Close` is always last.
                if ws.flush().await.is_err() {
                    return false;
                }
            }
        }
        ws.close(None).await.is_ok()
    })
    .await;
    if matches!(sent, Ok(true)) {
        let _ = tokio::time::timeout(CLOSE_LINGER, async {
            while let Some(Ok(_)) = ws.next().await {}
        })
        .await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::arithmetic_side_effects, clippy::panic)]
mod tests {
    // The same cases as the Worker's `test/limit.test.ts`.
    use super::*;

    fn config() -> Config {
        Config {
            rate_burst: 4,
            rate_interval: Duration::from_secs(2),
            max_clients: 3,
            ..Config::default()
        }
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn a_burst_is_allowed_then_one_more_each_interval() {
        let cfg = config();
        let mut l = Limiter::default();
        let t0 = Instant::now();
        let a = ip("203.0.113.7");
        for i in 0..4 {
            assert!(l.admit(a, t0, &cfg), "request {i}");
        }
        assert!(!l.admit(a, t0, &cfg));
        assert!(!l.admit(a, t0 + Duration::from_millis(1_999), &cfg));
        assert!(l.admit(a, t0 + Duration::from_secs(2), &cfg));
        assert!(!l.admit(a, t0 + Duration::from_secs(2), &cfg));
    }

    #[test]
    fn refused_requests_are_not_counted() {
        let cfg = config();
        let mut l = Limiter::default();
        let t0 = Instant::now();
        let a = ip("203.0.113.7");
        for _ in 0..4 {
            l.admit(a, t0, &cfg);
        }
        for _ in 0..100 {
            assert!(!l.admit(a, t0, &cfg));
        }
        assert!(l.admit(a, t0 + Duration::from_secs(2), &cfg));
    }

    #[test]
    fn clients_are_counted_apart() {
        let cfg = config();
        let mut l = Limiter::default();
        let t0 = Instant::now();
        for _ in 0..4 {
            l.admit(ip("203.0.113.7"), t0, &cfg);
        }
        assert!(!l.admit(ip("203.0.113.7"), t0, &cfg));
        assert!(l.admit(ip("203.0.113.8"), t0, &cfg));
    }

    #[test]
    fn a_quiet_client_is_forgotten_once_its_burst_is_full_again() {
        let cfg = config();
        let mut l = Limiter::default();
        let t0 = Instant::now();
        for _ in 0..4 {
            l.admit(ip("203.0.113.7"), t0, &cfg);
        }
        l.admit(ip("203.0.113.8"), t0, &cfg);
        l.sweep(t0 + Duration::from_secs(2));
        assert_eq!(l.due.len(), 1);
        l.sweep(t0 + Duration::from_secs(8));
        assert!(l.due.is_empty());
    }

    #[test]
    fn beyond_the_most_clients_a_new_client_is_let_through_uncounted() {
        let cfg = config();
        let mut l = Limiter::default();
        let t0 = Instant::now();
        for c in ["192.0.2.1", "192.0.2.2", "192.0.2.3"] {
            l.admit(ip(c), t0, &cfg);
        }
        for _ in 0..10 {
            assert!(l.admit(ip("192.0.2.4"), t0, &cfg));
        }
        assert_eq!(l.due.len(), 3);
    }

    /// #428: only the very token lets a claim in, now compared in
    /// constant time; one bit off, or none at all, does not.
    #[test]
    fn only_the_allocation_token_matches() {
        let ours = [0x5a; 16];
        assert!(token_matches(Some(ours), &ours));
        assert!(!token_matches(None, &ours));
        for byte in 0..ours.len() {
            let mut near = ours;
            if let Some(b) = near.get_mut(byte) {
                *b ^= 1;
            }
            assert!(!token_matches(Some(near), &ours), "byte {byte}");
        }
    }

    #[test]
    fn a_client_is_an_ipv4_address_or_an_ipv6_64() {
        assert_eq!(
            client_of(ip("203.0.113.7")),
            client_of(ip("::ffff:203.0.113.7"))
        );
        assert_ne!(client_of(ip("203.0.113.7")), client_of(ip("203.0.113.8")));
        assert_eq!(
            client_of(ip("2001:db8:1:2:3:4:5:6")),
            client_of(ip("2001:db8:1:2::9"))
        );
        assert_ne!(
            client_of(ip("2001:db8:1:2::9")),
            client_of(ip("2001:db8:1:3::9"))
        );
        // An IPv4 client never shares a counter with any IPv6 /64, including
        // IANA-reserved 0:ffff::/32 prefixes.
        assert_ne!(client_of(ip("0.0.0.1")), client_of(ip("::1")));
        assert_ne!(
            client_of(ip("203.0.113.10")),
            client_of(ip("0:ffff:cb00:710a::1"))
        );
        // Deprecated IPv4-compatible IPv6 addresses are not rewritten to IPv4.
        assert_eq!(normalize_ip(ip("::203.0.113.10")), ip("::203.0.113.10"));
        assert_eq!(normalize_ip(ip("::ffff:203.0.113.10")), ip("203.0.113.10"));
    }

    fn req_with_raw_headers(headers: &[(&str, &[u8])]) -> Request {
        use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};

        let mut builder = Request::builder().uri("/v0/allocate");
        for &(name, value) in headers {
            builder = builder.header(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_bytes(value).unwrap(),
            );
        }
        builder.body(()).unwrap()
    }

    fn req_with_headers(headers: &[(&str, &str)]) -> Request {
        let raw: Vec<(&str, &[u8])> = headers.iter().map(|&(k, v)| (k, v.as_bytes())).collect();
        req_with_raw_headers(&raw)
    }

    #[test]
    fn forwarding_headers_are_ignored_when_disabled_or_untrusted() {
        let req = req_with_headers(&[
            ("X-Real-IP", "203.0.113.10"),
            ("X-Forwarded-For", "203.0.113.20"),
            ("Forwarded", "for=203.0.113.30"),
        ]);
        // Disabled by default (empty trusted_proxies).
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &req, &[]),
            ip("127.0.0.1")
        );
        assert_eq!(
            resolve_client_ip(ip("::ffff:127.0.0.1"), &req, &[]),
            ip("127.0.0.1")
        );
        // Non-matching peer IP cannot spoof headers even when another proxy is trusted.
        assert_eq!(
            resolve_client_ip(ip("198.51.100.7"), &req, &[ip("127.0.0.1")]),
            ip("198.51.100.7")
        );
    }

    #[test]
    fn trusted_proxy_ignores_x_real_ip_and_rfc7239_forwarded() {
        let trusted = [ip("127.0.0.1")];

        // X-Real-IP alone fails closed to peer to eliminate dual-header rate-limit bypasses.
        let real_ip_only = req_with_headers(&[("X-Real-IP", "203.0.113.10")]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &real_ip_only, &trusted),
            ip("127.0.0.1")
        );
        assert_eq!(
            resolve_client_ip(ip("::ffff:127.0.0.1"), &real_ip_only, &trusted),
            ip("127.0.0.1")
        );

        // RFC 7239 Forwarded is intentionally ignored (fails closed to peer).
        let forwarded_only = req_with_headers(&[("Forwarded", "for=203.0.113.10")]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &forwarded_only, &trusted),
            ip("127.0.0.1")
        );

        // Empty X-Forwarded-For fails closed to peer even when X-Real-IP is present.
        let empty_xff = req_with_headers(&[("X-Forwarded-For", ""), ("X-Real-IP", "203.0.113.10")]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &empty_xff, &trusted),
            ip("127.0.0.1")
        );
    }

    #[test]
    fn trusted_proxy_extracts_rightmost_untrusted_x_forwarded_for() {
        let trusted = [ip("127.0.0.1"), ip("10.0.0.2")];

        // IPv4-mapped IPv6 peer matches plain IPv4 trusted proxy and vice versa,
        // and HTTP OWS (SP / HTAB) around an IPv4-mapped hop is trimmed and normalized.
        let mapped = req_with_raw_headers(&[("X-Forwarded-For", b"\t ::ffff:203.0.113.10 \t")]);
        assert_eq!(
            resolve_client_ip(ip("::ffff:127.0.0.1"), &mapped, &[ip("127.0.0.1")]),
            ip("203.0.113.10")
        );
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &mapped, &[ip("::ffff:127.0.0.1")]),
            ip("203.0.113.10")
        );

        // Attacker prepends a spoofed IP on the left; proxy appends real client on the right.
        let spoofed_left = req_with_headers(&[
            ("X-Real-IP", "198.51.100.99"),
            ("X-Forwarded-For", "198.51.100.88, 203.0.113.10"),
        ]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &spoofed_left, &trusted),
            ip("203.0.113.10")
        );

        // Chained trusted proxies are skipped from right to left (including IPv4-mapped IPv6).
        let chained = req_with_headers(&[
            ("X-Forwarded-For", "198.51.100.1, 2001:db8:1:2::9"),
            ("X-Forwarded-For", "::ffff:10.0.0.2, 127.0.0.1"),
        ]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &chained, &trusted),
            ip("2001:db8:1:2::9")
        );

        // Malformed entry before any untrusted IP fails closed to peer instead of walking left.
        let malformed = req_with_headers(&[("X-Forwarded-For", "203.0.113.10, garbage, 10.0.0.2")]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &malformed, &trusted),
            ip("127.0.0.1")
        );

        // Non-ASCII / obs-text bytes on the left of a comma-appended client IP do
        // not poison the rightmost untrusted hop.
        let obs_left = req_with_raw_headers(&[("X-Forwarded-For", b"\x80, 203.0.113.50")]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &obs_left, &trusted),
            ip("203.0.113.50")
        );
        let utf8_left = req_with_raw_headers(&[("X-Forwarded-For", b"caf\xc3\xa9, 203.0.113.50")]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &utf8_left, &trusted),
            ip("203.0.113.50")
        );

        // Non-ASCII / obs-text bytes encountered before an untrusted IP fail closed to peer.
        let obs_right =
            req_with_raw_headers(&[("X-Forwarded-For", b"203.0.113.50, \x80, 10.0.0.2")]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &obs_right, &trusted),
            ip("127.0.0.1")
        );

        // Non-OWS Unicode whitespace (U+00A0, valid obs-text bytes) is rejected
        // rather than stripped as str::trim() would do.
        let non_ows = req_with_raw_headers(&[("X-Forwarded-For", b"\xc2\xa0203.0.113.50")]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &non_ows, &trusted),
            ip("127.0.0.1")
        );

        // All-trusted chain fails closed to peer.
        let all_trusted = req_with_headers(&[("X-Forwarded-For", "10.0.0.2, 127.0.0.1")]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &all_trusted, &trusted),
            ip("127.0.0.1")
        );

        // Exact MAX_FORWARDED_HOPS (32 = 31 trusted + 1 untrusted) is accepted.
        let mut exact = vec!["10.0.0.2"; MAX_FORWARDED_HOPS - 1];
        exact.insert(0, "203.0.113.10");
        let exact_header = exact.join(", ");
        let at_limit = req_with_headers(&[("X-Forwarded-For", &exact_header)]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &at_limit, &trusted),
            ip("203.0.113.10")
        );

        // Chain exceeding MAX_FORWARDED_HOPS (33 = 32 trusted + 1 untrusted) fails closed.
        let mut long = vec!["10.0.0.2"; MAX_FORWARDED_HOPS];
        long.insert(0, "203.0.113.10");
        let long_header = long.join(", ");
        let too_long = req_with_headers(&[("X-Forwarded-For", &long_header)]);
        assert_eq!(
            resolve_client_ip(ip("127.0.0.1"), &too_long, &trusted),
            ip("127.0.0.1")
        );
    }

    async fn try_allocate_raw(
        addr: SocketAddr,
        headers: &[(&str, &[u8])],
    ) -> Result<(u32, [u8; 16]), String> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
        use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};

        let mut req = format!("ws://{addr}/v0/allocate")
            .into_client_request()
            .unwrap();
        for &(name, value) in headers {
            req.headers_mut().append(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_bytes(value).unwrap(),
            );
        }
        let stream = TcpStream::connect(addr).await.unwrap();
        let (mut ws, _) = tokio_tungstenite::client_async(req, stream).await.unwrap();
        ws.send(Message::Binary(ClientMessage::Allocate.encode().into()))
            .await
            .unwrap();
        match ws.next().await {
            Some(Ok(Message::Binary(b))) => match ServerMessage::decode(&b).unwrap() {
                ServerMessage::Allocated { nameplate, token } => Ok((nameplate, token)),
                ServerMessage::Error { reason } => Err(reason),
                other => Err(format!("unexpected server message: {other:?}")),
            },
            other => Err(format!("unexpected websocket outcome: {other:?}")),
        }
    }

    async fn try_allocate(
        addr: SocketAddr,
        headers: &[(&str, &str)],
    ) -> Result<(u32, [u8; 16]), String> {
        let raw: Vec<(&str, &[u8])> = headers.iter().map(|&(k, v)| (k, v.as_bytes())).collect();
        try_allocate_raw(addr, &raw).await
    }

    async fn try_claim_mailbox(
        addr: SocketAddr,
        nameplate: u32,
        token: Option<[u8; 16]>,
        headers: &[(&str, &str)],
    ) -> Result<[u8; 16], String> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
        use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};

        let mut req = format!("ws://{addr}/v0/mailbox/{nameplate}")
            .into_client_request()
            .unwrap();
        for &(name, value) in headers {
            req.headers_mut().append(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        let stream = TcpStream::connect(addr).await.unwrap();
        let (mut ws, _) = tokio_tungstenite::client_async(req, stream).await.unwrap();
        ws.send(Message::Binary(
            ClientMessage::Claim { nameplate, token }.encode().into(),
        ))
        .await
        .unwrap();
        match ws.next().await {
            Some(Ok(Message::Binary(b))) => match ServerMessage::decode(&b).unwrap() {
                ServerMessage::Claimed { mailbox } => Ok(mailbox),
                ServerMessage::Error { reason } => Err(reason),
                other => Err(format!("unexpected server message: {other:?}")),
            },
            other => Err(format!("unexpected websocket outcome: {other:?}")),
        }
    }

    #[tokio::test]
    async fn integration_untrusted_peer_cannot_spoof_rate_limit_headers() {
        let cfg = Config {
            rate_burst: 2,
            rate_interval: Duration::from_secs(60),
            ..Config::default()
        };
        assert!(cfg.trusted_proxies.is_empty());
        let (addr, _server, task) = spawn("127.0.0.1:0".parse().unwrap(), cfg).await.unwrap();

        assert!(
            try_allocate(addr, &[("X-Real-IP", "203.0.113.1")])
                .await
                .is_ok()
        );
        assert!(
            try_allocate(addr, &[("X-Forwarded-For", "203.0.113.2")])
                .await
                .is_ok()
        );
        // Third request with yet another spoofed header still shares 127.0.0.1's bucket.
        let err = try_allocate(addr, &[("X-Forwarded-For", "203.0.113.3")])
            .await
            .unwrap_err();
        assert_eq!(err, TOO_MANY);

        task.abort();
    }

    #[tokio::test]
    async fn integration_trusted_proxy_isolates_forwarded_client_buckets() {
        let cfg = Config {
            rate_burst: 2,
            rate_interval: Duration::from_secs(60),
            trusted_proxies: vec![ip("::ffff:127.0.0.1")],
            ..Config::default()
        };
        let (addr, _server, task) = spawn("127.0.0.1:0".parse().unwrap(), cfg).await.unwrap();

        // Client A exhausts its burst via X-Forwarded-For (IPv4-mapped IPv6 normalized to IPv4).
        let (nameplate, token) = try_allocate(addr, &[("X-Forwarded-For", "203.0.113.10")])
            .await
            .unwrap();
        assert!(
            try_claim_mailbox(
                addr,
                nameplate,
                Some(token),
                &[("X-Forwarded-For", "::ffff:203.0.113.10")],
            )
            .await
            .is_ok()
        );
        // Client A cannot bypass its bucket by prepending a fake IP or obs-text bytes.
        assert_eq!(
            try_allocate(addr, &[("X-Forwarded-For", "198.51.100.99, 203.0.113.10")])
                .await
                .unwrap_err(),
            TOO_MANY
        );
        assert_eq!(
            try_allocate_raw(addr, &[("X-Forwarded-For", b"\x80, 203.0.113.10")])
                .await
                .unwrap_err(),
            TOO_MANY
        );
        assert_eq!(
            try_claim_mailbox(
                addr,
                nameplate,
                None,
                &[("X-Forwarded-For", "203.0.113.10")],
            )
            .await
            .unwrap_err(),
            TOO_MANY
        );

        // X-Real-IP alone is ignored even from a trusted proxy: rotating it hits
        // the proxy's own 127.0.0.1 bucket instead of creating unbounded buckets.
        assert!(
            try_allocate(addr, &[("X-Real-IP", "198.51.100.1")])
                .await
                .is_ok()
        );
        assert!(
            try_allocate(addr, &[("X-Real-IP", "198.51.100.2")])
                .await
                .is_ok()
        );
        assert_eq!(
            try_allocate(addr, &[("X-Real-IP", "198.51.100.3")])
                .await
                .unwrap_err(),
            TOO_MANY
        );

        // Client B behind the same trusted loopback proxy keeps its own bucket.
        assert!(
            try_allocate(addr, &[("X-Forwarded-For", "198.51.100.99, 203.0.113.11")])
                .await
                .is_ok()
        );

        task.abort();
    }

    #[tokio::test]
    async fn integration_trusted_proxy_works_over_ipv6_loopback_and_mailbox_route() {
        let cfg = Config {
            rate_burst: 2,
            rate_interval: Duration::from_secs(60),
            trusted_proxies: vec![ip("::1")],
            ..Config::default()
        };
        let (addr, _server, task) = match spawn("[::1]:0".parse().unwrap(), cfg).await {
            Ok(started) => started,
            Err(e) => {
                assert!(
                    std::env::var_os("TOTALDROP_REQUIRE_IPV6").is_none(),
                    "TOTALDROP_REQUIRE_IPV6 is set but binding [::1]:0 failed: {e}"
                );
                return;
            }
        };

        // Allocate and claim from two addresses in the same IPv6 /64 share one bucket.
        let (nameplate, token) = try_allocate(addr, &[("X-Forwarded-For", "2001:db8:1:2::1")])
            .await
            .unwrap();
        assert!(
            try_claim_mailbox(
                addr,
                nameplate,
                Some(token),
                &[("X-Forwarded-For", "2001:db8:1:2::9")],
            )
            .await
            .is_ok()
        );
        assert_eq!(
            try_claim_mailbox(
                addr,
                nameplate,
                None,
                &[("X-Forwarded-For", "2001:db8:1:2::ff")],
            )
            .await
            .unwrap_err(),
            TOO_MANY
        );
        // A different IPv6 /64 has its own bucket.
        assert!(
            try_allocate(addr, &[("X-Forwarded-For", "2001:db8:1:3::1")])
                .await
                .is_ok()
        );

        task.abort();
    }

    #[test]
    fn route_parsing_matches_worker_strict_ascii_rules() {
        assert_eq!(parse_route("/v0/allocate"), Some(Route::Allocate));
        assert_eq!(parse_route("/v0/mailbox/1"), Some(Route::Mailbox(1)));
        assert_eq!(
            parse_route("/v0/mailbox/4294967295"),
            Some(Route::Mailbox(u32::MAX))
        );
        for bad in [
            "/",
            "/v0/allocate/",
            "/v0/mailbox/",
            "/v0/mailbox/0",
            "/v0/mailbox/01",
            "/v0/mailbox/+1",
            "/v0/mailbox/-1",
            "/v0/mailbox/4294967296",
            "/v0/mailbox/1/extra",
        ] {
            assert_eq!(parse_route(bad), None, "{bad}");
        }
    }

    fn dummy_nameplate(now: Instant) -> Nameplate {
        Nameplate {
            created: now,
            token: [0; 16],
            mailbox: [0; 16],
            sides: Vec::new(),
            pending: Vec::new(),
            pending_bytes: 0,
            scared: false,
        }
    }

    #[test]
    fn nameplate_cooldown_avoids_reuse_while_range_available_then_returns_lowest_first() {
        let cfg = Config {
            max_nameplates: 4, // range = 16
            retire_for: Duration::from_secs(60 * 60),
            ..Config::default()
        };
        let mut st = State::default();
        let t0 = Instant::now();

        // Allocate 1, 2, 3 and free 3 then 1.
        for expected in [1, 2, 3] {
            let n = st.free_nameplate(t0, &cfg).unwrap();
            assert_eq!(n, expected);
            st.nameplates.insert(n, dummy_nameplate(t0));
        }
        st.remove(3, t0);
        st.remove(1, t0);

        // Case 1: during COOLDOWN while high < 4 * max_nameplates, neither 1 nor 3 is reused.
        let t_mid = t0 + COOLDOWN - Duration::from_secs(1);
        let n4 = st.free_nameplate(t_mid, &cfg).unwrap();
        assert_eq!(n4, 4);
        st.nameplates.insert(n4, dummy_nameplate(t_mid));

        // Case 2: once COOLDOWN ends, freed numbers return lowest-first from `pool` (1 before 3).
        let t_after = t0 + COOLDOWN;
        assert_eq!(st.free_nameplate(t_after, &cfg), Some(1));
        assert_eq!(st.free_nameplate(t_after, &cfg), Some(3));
        assert_eq!(st.free_nameplate(t_after, &cfg), Some(5));
    }

    #[test]
    fn nameplate_retired_stays_out_even_under_cooling_fallback() {
        let cfg = Config {
            max_nameplates: 1, // range = 4
            retire_for: Duration::from_secs(60 * 60),
            ..Config::default()
        };
        let mut st = State::default();
        let t0 = Instant::now();
        for expected in [1, 2, 3, 4] {
            let n = st.free_nameplate(t0, &cfg).unwrap();
            assert_eq!(n, expected);
            st.nameplates.insert(n, dummy_nameplate(t0));
        }
        assert_eq!(st.free_nameplate(t0, &cfg), None);

        // Case 3: retire 1, cool 3 then 2; range is exhausted so fallback uses `cooling_order`.
        st.retire(1, t0);
        st.remove(1, t0);
        st.remove(3, t0);
        st.remove(2, t0);
        // Fallback hands out lowest cooling numbers (2 then 3), never retired 1.
        assert_eq!(
            st.free_nameplate(t0 + Duration::from_secs(1), &cfg),
            Some(2)
        );
        st.nameplates.insert(2, dummy_nameplate(t0));
        assert_eq!(
            st.free_nameplate(t0 + Duration::from_secs(1), &cfg),
            Some(3)
        );
        st.nameplates.insert(3, dummy_nameplate(t0));
        // Even with 1 free and range exhausted, 1 stays out for `retire_for`.
        assert_eq!(st.free_nameplate(t0 + COOLDOWN, &cfg), None);
        assert_eq!(
            st.free_nameplate(t0 + cfg.retire_for - Duration::from_secs(1), &cfg),
            None
        );
        // After `retire_for`, 1 returns via `pool`.
        assert_eq!(st.free_nameplate(t0 + cfg.retire_for, &cfg), Some(1));
    }

    #[test]
    fn nameplate_stale_retired_and_cooling_queue_entries_do_not_prematurely_release() {
        let cfg = Config {
            max_nameplates: 1, // range = 4
            retire_for: Duration::from_secs(60 * 60),
            ..Config::default()
        };
        let mut st = State::default();
        let t0 = Instant::now();
        for expected in [1, 2, 3, 4] {
            let n = st.free_nameplate(t0, &cfg).unwrap();
            assert_eq!(n, expected);
            st.nameplates.insert(n, dummy_nameplate(t0));
        }

        // Case 4a (retired -> freed -> re-allocated -> re-retired, with a stale first queue entry):
        // Retire 1 at t0, then simulate a second retirement after reuse while an older queue entry
        // `(t0, 1)` still sits ahead of the newer `(t1, 1)` in `retired_queue`.
        st.retire(1, t0);
        st.remove(1, t0);
        let t_first_end = t0 + cfg.retire_for;
        assert_eq!(st.free_nameplate(t_first_end, &cfg), Some(1));
        st.nameplates.insert(1, dummy_nameplate(t_first_end));
        let t_second_retire = t_first_end + Duration::from_secs(10);
        st.retire(1, t_second_retire);
        st.remove(1, t_second_retire);
        // Also place a stale earlier entry ahead in `retired_queue` (as happens when a number is
        // re-retired before its previous queue slot was popped) and confirm `free_rested` skips it.
        st.retired_queue.push_front((t0, 1));
        let t_before_second_end = t_second_retire + cfg.retire_for - Duration::from_secs(1);
        st.free_rested(t_before_second_end, &cfg);
        assert!(
            !st.pool.contains(&1),
            "stale retired_queue entry must not put re-retired number into pool"
        );
        assert!(st.retired.contains_key(&1));
        assert_eq!(st.free_nameplate(t_before_second_end, &cfg), None);
        assert_eq!(
            st.free_nameplate(t_second_retire + cfg.retire_for, &cfg),
            Some(1)
        );

        // Case 4b (cooling_order fallback leaves a stale `(t0, 2)` in `cooling_queue`):
        st.remove(2, t0);
        let t_fallback = t0 + Duration::from_secs(1);
        assert_eq!(st.free_nameplate(t_fallback, &cfg), Some(2));
        st.nameplates.insert(2, dummy_nameplate(t_fallback));
        let t_recooled = t0 + Duration::from_secs(30);
        st.remove(2, t_recooled);
        // At `t0 + COOLDOWN`, the stale `(t0, 2)` entry is popped and ignored because `cooling[2] == t_recooled`.
        st.free_rested(t0 + COOLDOWN, &cfg);
        assert!(
            !st.pool.contains(&2),
            "stale cooling_queue entry must not move re-cooled number into pool early"
        );
        assert!(st.cooling.contains_key(&2));
        assert_eq!(st.free_nameplate(t_recooled + COOLDOWN, &cfg), Some(2));
    }

    #[tokio::test]
    async fn allocate_returns_nameplate_to_pool_when_outbox_try_send_fails() {
        // Case 5: when `outbox.try_send` fails during Allocate, the nameplate returns to `pool`.
        let server = Server::new(Config::default());
        let (closed_outbox, rx) = mpsc::channel::<ServerMessage>(1);
        drop(rx);
        let mut held: Held = None;
        let err = server
            .on_message(
                1,
                Route::Allocate,
                &closed_outbox,
                &mut held,
                ClientMessage::Allocate,
            )
            .await
            .unwrap_err();
        assert_eq!(err, "closed");
        {
            let st = server.state.lock().await;
            assert!(st.nameplates.is_empty());
            assert!(
                st.pool.contains(&1),
                "failed try_send must return nameplate 1 to pool"
            );
        }
        // The next successful Allocate receives nameplate 1 back rather than losing it.
        let (ok_outbox, mut ok_rx) = mpsc::channel::<ServerMessage>(4);
        let res = server
            .on_message(
                2,
                Route::Allocate,
                &ok_outbox,
                &mut held,
                ClientMessage::Allocate,
            )
            .await;
        assert_eq!(res, Err("done"));
        match ok_rx.recv().await.unwrap() {
            ServerMessage::Allocated { nameplate, .. } => assert_eq!(nameplate, 1),
            other => panic!("expected Allocated(1), got {other:?}"),
        }
    }

    #[tokio::test]
    async fn clean_close_text_frame_allocate_route_and_scary_pruning_match_worker() {
        let cfg = Config {
            scary_window: Duration::from_millis(50),
            ..Config::default()
        };
        let (addr, server, task) = spawn(SocketAddr::from(([127, 0, 0, 1], 0)), cfg)
            .await
            .unwrap();

        // Invalid mailbox paths are rejected at HTTP upgrade with 404 (not 101), matching Worker regex.
        for bad_path in [
            "/v0/mailbox/01",
            "/v0/mailbox/+1",
            "/v0/mailbox/0",
            "/v0/mailbox/4294967296",
        ] {
            let stream = TcpStream::connect(addr).await.unwrap();
            let err = tokio_tungstenite::client_async(format!("ws://{addr}{bad_path}"), stream)
                .await
                .unwrap_err();
            assert!(
                matches!(err, tokio_tungstenite::tungstenite::Error::Http(ref r) if r.status() == 404),
                "expected HTTP 404 for {bad_path}, got {err:?}"
            );
        }

        // Non-allocate message on /v0/allocate returns "only allocate here".
        let stream = TcpStream::connect(addr).await.unwrap();
        let (mut ws, _) =
            tokio_tungstenite::client_async(format!("ws://{addr}/v0/allocate"), stream)
                .await
                .unwrap();
        ws.send(Message::Binary(
            ClientMessage::Close { mood: Mood::Happy }.encode().into(),
        ))
        .await
        .unwrap();
        let reply = match ws.next().await.unwrap().unwrap() {
            Message::Binary(b) => ServerMessage::decode(&b).unwrap(),
            other => panic!("expected binary error, got {other:?}"),
        };
        assert_eq!(
            reply,
            ServerMessage::Error {
                reason: "only allocate here".into()
            }
        );

        // Allocate a real nameplate.
        let stream = TcpStream::connect(addr).await.unwrap();
        let (mut ws, _) =
            tokio_tungstenite::client_async(format!("ws://{addr}/v0/allocate"), stream)
                .await
                .unwrap();
        ws.send(Message::Binary(ClientMessage::Allocate.encode().into()))
            .await
            .unwrap();
        let (nameplate, token) = match ws.next().await.unwrap().unwrap() {
            Message::Binary(b) => match ServerMessage::decode(&b).unwrap() {
                ServerMessage::Allocated { nameplate, token } => (nameplate, token),
                other => panic!("expected Allocated, got {other:?}"),
            },
            other => panic!("expected binary Allocated, got {other:?}"),
        };

        // Unclaimed Close returns "claim first".
        let stream = TcpStream::connect(addr).await.unwrap();
        let (mut ws_unclaimed, _) =
            tokio_tungstenite::client_async(format!("ws://{addr}/v0/mailbox/{nameplate}"), stream)
                .await
                .unwrap();
        ws_unclaimed
            .send(Message::Binary(
                ClientMessage::Close { mood: Mood::Happy }.encode().into(),
            ))
            .await
            .unwrap();
        let reply = match ws_unclaimed.next().await.unwrap().unwrap() {
            Message::Binary(b) => ServerMessage::decode(&b).unwrap(),
            other => panic!("expected binary error, got {other:?}"),
        };
        assert_eq!(
            reply,
            ServerMessage::Error {
                reason: "claim first".into()
            }
        );

        // Text frame returns "malformed message".
        let stream = TcpStream::connect(addr).await.unwrap();
        let (mut ws_text, _) =
            tokio_tungstenite::client_async(format!("ws://{addr}/v0/mailbox/{nameplate}"), stream)
                .await
                .unwrap();
        ws_text.send(Message::Text("hi".into())).await.unwrap();
        let reply = match ws_text.next().await.unwrap().unwrap() {
            Message::Binary(b) => ServerMessage::decode(&b).unwrap(),
            other => panic!("expected binary error, got {other:?}"),
        };
        assert_eq!(
            reply,
            ServerMessage::Error {
                reason: "malformed message".into()
            }
        );

        // Clean Close after claiming must NOT emit ServerMessage::Error { reason: "closed" }.
        let stream = TcpStream::connect(addr).await.unwrap();
        let (mut ws_clean, _) =
            tokio_tungstenite::client_async(format!("ws://{addr}/v0/mailbox/{nameplate}"), stream)
                .await
                .unwrap();
        ws_clean
            .send(Message::Binary(
                ClientMessage::Claim {
                    nameplate,
                    token: Some(token),
                }
                .encode()
                .into(),
            ))
            .await
            .unwrap();
        let _claimed = ws_clean.next().await.unwrap().unwrap();
        ws_clean
            .send(Message::Binary(
                ClientMessage::Close { mood: Mood::Happy }.encode().into(),
            ))
            .await
            .unwrap();
        let next = tokio::time::timeout(Duration::from_secs(2), ws_clean.next())
            .await
            .unwrap();
        assert!(
            matches!(next, None | Some(Ok(Message::Close(_)))),
            "clean close must not send ServerMessage::Error, got {next:?}"
        );

        // scary_count() prunes expired entries on read.
        {
            let mut st = server.state.lock().await;
            st.scary.push_back(Instant::now());
        }
        assert_eq!(server.scary_count().await, 1);
        let deadline = Instant::now().checked_add(Duration::from_secs(2)).unwrap();
        while server.scary_count().await > 0 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(server.scary_count().await, 0);

        task.abort();
    }

    #[test]
    fn cooling_and_retired_queues_compact_stale_entries() {
        let cfg = Config {
            max_nameplates: 1,
            ..Config::default()
        };
        let mut st = State::default();
        let base = Instant::now();
        // Repeatedly allocate and remove within COOLDOWN so range exhaustion
        // reuses cooling numbers before their old queue entries expire (#768).
        for i in 0u64..200 {
            let now = base + Duration::from_millis(i);
            let n = st.free_nameplate(now, &cfg).unwrap();
            st.nameplates.insert(
                n,
                Nameplate {
                    mailbox: [0u8; 16],
                    created: now,
                    token: [0u8; 16],
                    sides: Vec::new(),
                    pending: Vec::new(),
                    pending_bytes: 0,
                    scared: false,
                },
            );
            st.remove(n, now);
        }
        assert!(
            st.cooling_queue.len() <= st.cooling.len().saturating_mul(2).max(64),
            "cooling_queue grew unboundedly: {}",
            st.cooling_queue.len()
        );

        for i in 0u64..200 {
            let now = base + Duration::from_millis(i);
            st.retire(1, now);
        }
        assert!(
            st.retired_queue.len() <= st.retired.len().saturating_mul(2).max(64),
            "retired_queue grew unboundedly: {}",
            st.retired_queue.len()
        );
    }
}
