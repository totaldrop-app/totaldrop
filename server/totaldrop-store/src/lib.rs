// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
//! TotalDrop store server (spec section 9).
//!
//! Stores opaque encrypted containers waiting up to 7 days for offline
//! recipients. Links ONLY `totaldrop-proto` among workspace crates, never sees
//! any `LinkKey`, logs zero client metadata, rejects browser `Origin` requests
//! with HTTP 403 before rate-limit accounting or PoW verification, enforces
//! stateless HMAC-SHA-256 / SHA-256 PoW with single-use nonce replay
//! protection, and hard deletes expired or revoked containers.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use hmac::{Hmac, KeyInit as _, Mac as _};
use http::StatusCode;
use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

const CHALLENGE_MAC_DOMAIN: &[u8; 29] = b"totaldrop TD0 store challenge";
const POW_DOMAIN: &[u8; 23] = b"totaldrop TD0 store pow";
const DELETE_TOKEN_DOMAIN: &[u8; 26] = b"totaldrop TD0 store delete";

fn hmac_sha256(secret: &[u8; 32], input: &[u8]) -> [u8; 32] {
    let Ok(mut mac) = HmacSha256::new_from_slice(secret) else {
        return [0u8; 32];
    };
    mac.update(input);
    mac.finalize().into_bytes().into()
}

fn sha256(input: &[u8]) -> [u8; 32] {
    Sha256::digest(input).into()
}

fn challenge_mac_input(
    nonce: &[u8; NONCE_BYTES],
    difficulty_bits: u8,
    expires_at: u64,
) -> [u8; 29 + NONCE_BYTES + 1 + 8] {
    let mut buf = [0u8; 29 + NONCE_BYTES + 1 + 8];
    let (domain, rest) = buf.split_at_mut(29);
    let (nonce_part, rest) = rest.split_at_mut(NONCE_BYTES);
    let (diff_part, exp_part) = rest.split_at_mut(1);
    domain.copy_from_slice(CHALLENGE_MAC_DOMAIN);
    nonce_part.copy_from_slice(nonce);
    diff_part.copy_from_slice(&[difficulty_bits]);
    exp_part.copy_from_slice(&expires_at.to_be_bytes());
    buf
}

fn pow_input(
    nonce: &[u8; NONCE_BYTES],
    difficulty_bits: u8,
    expires_at: u64,
    mac: &[u8; MAC_BYTES],
    counter: u64,
) -> [u8; 23 + NONCE_BYTES + 1 + 8 + MAC_BYTES + 8] {
    let mut buf = [0u8; 23 + NONCE_BYTES + 1 + 8 + MAC_BYTES + 8];
    let (domain, rest) = buf.split_at_mut(23);
    let (nonce_part, rest) = rest.split_at_mut(NONCE_BYTES);
    let (diff_part, rest) = rest.split_at_mut(1);
    let (exp_part, rest) = rest.split_at_mut(8);
    let (mac_part, cnt_part) = rest.split_at_mut(MAC_BYTES);
    domain.copy_from_slice(POW_DOMAIN);
    nonce_part.copy_from_slice(nonce);
    diff_part.copy_from_slice(&[difficulty_bits]);
    exp_part.copy_from_slice(&expires_at.to_be_bytes());
    mac_part.copy_from_slice(mac);
    cnt_part.copy_from_slice(&counter.to_be_bytes());
    buf
}

fn delete_token_input(token: &[u8; TOKEN_BYTES]) -> [u8; 26 + TOKEN_BYTES] {
    let mut buf = [0u8; 26 + TOKEN_BYTES];
    let (domain, tok_part) = buf.split_at_mut(26);
    domain.copy_from_slice(DELETE_TOKEN_DOMAIN);
    tok_part.copy_from_slice(token);
    buf
}

fn leading_zero_bits(digest: &[u8; 32]) -> u32 {
    let mut total: u32 = 0;
    for &byte in digest {
        let zeros = byte.leading_zeros();
        total = total.saturating_add(zeros);
        if byte != 0 {
            break;
        }
    }
    total
}

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use totaldrop_proto::store::{
    AbuseCategory, AbuseReport, ContainerId, MAC_BYTES, MAX_CONTAINER_BYTES,
    MAX_ENCRYPTED_CHUNK_BYTES, MAX_ENCRYPTED_MANIFEST_BYTES, MAX_POW_DIFFICULTY,
    MAX_STORE_CONTROL_BYTES, MAX_TTL_SECS, MIN_ENCRYPTED_BLOB_BYTES, MIN_ENCRYPTED_MANIFEST_BYTES,
    MIN_TTL_SECS, NONCE_BYTES, PowChallenge, StoreAllocRequest, StoreAllocResponse, StoreErrorBody,
    StoreRoute, TOKEN_BYTES, parse_route, parse_token_b64url,
};
use totaldrop_proto::wire::WireError;

/// Plain-text landing banner returned on `GET /` and `GET /v0`.
pub const BANNER: &str = "TotalDrop store server. https://totaldrop.app\n";

/// Plain-text body returned when a request carries a browser `Origin` header.
pub const ORIGIN_REJECTED: &str = "browsers are not served\n";

/// Error reason returned on HTTP 429 rate-limit refusals.
pub const TOO_MANY: &str = "too many requests";

const MAX_HEADER_BYTES: usize = 8192;
const MAX_HEADERS: usize = 32;
const INITIAL_BODY_CAP: usize = 64 * 1024;
const MAX_REPORTS_PER_CONTAINER: usize = 64;
const CBOR_MIME: &str = "application/cbor";
const OCTET_MIME: &str = "application/octet-stream";
const TEXT_MIME: &str = "text/plain; charset=utf-8";

/// Store server limits and anti-abuse settings.
#[derive(Debug, Clone)]
pub struct Config {
    /// Required PoW leading zero bits for `POST /v0/store/alloc` (`0..=32`).
    pub pow_difficulty: u8,
    /// Validity window for issued PoW challenges.
    pub challenge_ttl: Duration,
    /// Minimum accepted container lifetime.
    pub min_ttl: Duration,
    /// Maximum accepted container lifetime (`<= 7 days`).
    pub max_ttl: Duration,
    /// Maximum time an unfinalized container may hold a reservation before
    /// expiring and releasing its capacity (clamped to the container's TTL).
    pub upload_ttl: Duration,
    /// Maximum declared encrypted chunk bytes per container.
    pub max_container_bytes: u64,
    /// Maximum total bytes held across all active containers (finalized plus
    /// unfinalized reservations).
    pub max_total_bytes: u64,
    /// Separate global cap on bytes reserved by unfinalized containers so
    /// abandoned allocations cannot starve the entire store.
    pub max_unfinalized_bytes: u64,
    /// Maximum unfinalized bytes one client (IPv4 / IPv6 `/64`) may reserve
    /// concurrently.
    pub max_client_unfinalized_bytes: u64,
    /// Maximum number of individual encrypted chunks accepted in one container.
    pub max_chunks_per_container: usize,
    /// Maximum number of active containers held simultaneously.
    pub max_containers: usize,
    /// Maximum concurrent TCP connections accepted.
    pub max_connections: usize,
    /// Interval between background expiry and rate-limiter sweeps.
    pub sweep_interval: Duration,
    /// Maximum burst of requests per IPv4 / IPv6 `/64` client.
    pub rate_burst: u32,
    /// Replenishment interval per request token.
    pub rate_interval: Duration,
    /// Cap on tracked rate-limiter client entries (fail-open beyond cap).
    pub max_clients: usize,
    /// Automatic takedown report threshold (`0` disables auto-takedown).
    pub auto_takedown_reports: usize,
    /// Per-request read/write I/O timeout.
    pub io_timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pow_difficulty: 16,
            challenge_ttl: Duration::from_secs(300),
            min_ttl: Duration::from_secs(MIN_TTL_SECS),
            max_ttl: Duration::from_secs(MAX_TTL_SECS),
            upload_ttl: Duration::from_secs(3_600),
            max_container_bytes: 100 * 1024 * 1024,
            max_total_bytes: MAX_CONTAINER_BYTES,
            max_unfinalized_bytes: 256 * 1024 * 1024,
            // Allows one full 100 MiB container + manifest per client in flight
            // while blocking a single IP from hoarding multiple reservations.
            max_client_unfinalized_bytes: 120 * 1024 * 1024,
            max_chunks_per_container: 4_096,
            max_containers: 10_000,
            max_connections: 2_000,
            sweep_interval: Duration::from_secs(60),
            rate_burst: 60,
            rate_interval: Duration::from_secs(1),
            max_clients: 100_000,
            auto_takedown_reports: 0,
            io_timeout: Duration::from_secs(15),
        }
    }
}

/// Handle to a running store server (exposes deterministic test helpers).
#[derive(Clone)]
pub struct Server {
    shared: Arc<Shared>,
}

impl Server {
    /// Advance the server's logical Unix clock forward by `secs` seconds.
    /// Useful in tests to verify immediate 404 on expiry and background sweeps
    /// without sleeping for hours.
    pub fn advance_clock(&self, secs: u64) {
        self.shared.clock_offset.fetch_add(secs, Ordering::SeqCst);
    }

    /// Run an expiry sweep immediately and return how many containers were
    /// purged.
    pub fn sweep_now(&self) -> usize {
        let now_unix = self.shared.now_unix();
        let now_inst = Instant::now();
        let Ok(mut state) = self.shared.state.lock() else {
            return 0;
        };
        state.sweep(now_unix, now_inst)
    }

    /// Current number of active containers stored in memory.
    pub fn container_count(&self) -> usize {
        self.shared
            .state
            .lock()
            .map(|st| st.containers.len())
            .unwrap_or(0)
    }

    /// Number of unique-client opaque abuse reports recorded for `id`.
    pub fn report_count(&self, id: ContainerId) -> usize {
        self.shared
            .state
            .lock()
            .ok()
            .and_then(|st| st.reports.get(&id).map(HashMap::len))
            .unwrap_or(0)
    }
}

struct Shared {
    config: Config,
    mac_secret: [u8; 32],
    clock_offset: AtomicU64,
    state: Mutex<StoreState>,
}

impl Shared {
    fn now_unix(&self) -> u64 {
        let base = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        base.saturating_add(self.clock_offset.load(Ordering::SeqCst))
    }
}

struct ContainerRecord {
    upload_token: Option<[u8; 32]>,
    delete_token_hash: [u8; 32],
    expires_at: u64,
    upload_expires_at: u64,
    uploader_client: Option<u64>,
    declared_bytes: u64,
    manifest_bytes: u64,
    accounted_bytes: u64,
    uploaded_chunk_bytes: u64,
    manifest: Option<Bytes>,
    chunks: HashMap<(u32, u32), Bytes>,
    entry_max_chunk: HashMap<u32, u32>,
    entry_final_chunk: HashMap<u32, u32>,
    finalized: bool,
}

impl ContainerRecord {
    fn effective_expiry(&self) -> u64 {
        if self.finalized {
            self.expires_at
        } else {
            self.upload_expires_at
        }
    }

    /// Validate write-once, size bounds, container byte/chunk caps, and the
    /// STREAM fixed-chunk-size invariant (`1 MiB + 16` except an entry's single
    /// final chunk).
    fn check_chunk_policy(
        &self,
        entry: u32,
        index: u32,
        len: usize,
        max_chunks: usize,
    ) -> Result<(), (StatusCode, &'static str)> {
        if self.chunks.contains_key(&(entry, index)) {
            return Err((StatusCode::CONFLICT, "chunk already uploaded"));
        }
        if len > MAX_ENCRYPTED_CHUNK_BYTES {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "payload too large"));
        }
        if len < MIN_ENCRYPTED_BLOB_BYTES {
            return Err((StatusCode::BAD_REQUEST, "invalid chunk size"));
        }
        let new_len = u64::try_from(len).unwrap_or(u64::MAX);
        let next_total = self.uploaded_chunk_bytes.saturating_add(new_len);
        if next_total > self.declared_bytes {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "container too large"));
        }
        if self.chunks.len() >= max_chunks {
            return Err((StatusCode::PAYLOAD_TOO_LARGE, "too many chunks"));
        }
        if let Some(&final_idx) = self.entry_final_chunk.get(&entry) {
            if index > final_idx {
                return Err((StatusCode::BAD_REQUEST, "chunk index exceeds final chunk"));
            }
            if len < MAX_ENCRYPTED_CHUNK_BYTES {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "only final chunk may be smaller than 1 MiB",
                ));
            }
        } else if len < MAX_ENCRYPTED_CHUNK_BYTES
            && self
                .entry_max_chunk
                .get(&entry)
                .is_some_and(|&max_idx| max_idx > index)
        {
            return Err((
                StatusCode::BAD_REQUEST,
                "only final chunk may be smaller than 1 MiB",
            ));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Limiter {
    due: HashMap<u64, Instant>,
    key: RandomState,
}

fn client_v4([a, b, c, d]: [u8; 4]) -> [u16; 4] {
    [
        0,
        0xffff,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]
}

fn client_of(ip: IpAddr) -> [u16; 4] {
    match ip {
        IpAddr::V4(v4) => client_v4(v4.octets()),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => client_v4(v4.octets()),
            None => {
                let [a, b, c, d, ..] = v6.segments();
                [a, b, c, d]
            }
        },
    }
}

impl Limiter {
    fn client_hash(&self, ip: IpAddr) -> u64 {
        self.key.hash_one(client_of(ip))
    }

    fn admit(&mut self, ip: IpAddr, now: Instant, cfg: &Config) -> bool {
        let id = self.client_hash(ip);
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

    fn sweep(&mut self, now: Instant) {
        self.due.retain(|_, due| *due > now);
    }
}

#[derive(Default)]
struct StoreState {
    containers: HashMap<ContainerId, ContainerRecord>,
    used_nonces: HashMap<[u8; 32], u64>,
    reports: HashMap<ContainerId, HashMap<u64, AbuseCategory>>,
    limiter: Limiter,
    finalized_bytes: u64,
    unfinalized_bytes: u64,
    client_unfinalized_bytes: HashMap<u64, u64>,
}

impl StoreState {
    fn release_client_reservation(&mut self, client_hash: u64, bytes: u64) {
        if let Some(used) = self.client_unfinalized_bytes.get_mut(&client_hash) {
            *used = used.saturating_sub(bytes);
            if *used == 0 {
                self.client_unfinalized_bytes.remove(&client_hash);
            }
        }
    }

    fn remove_container(&mut self, id: ContainerId) -> bool {
        if let Some(record) = self.containers.remove(&id) {
            if record.finalized {
                self.finalized_bytes = self.finalized_bytes.saturating_sub(record.accounted_bytes);
            } else {
                self.unfinalized_bytes = self
                    .unfinalized_bytes
                    .saturating_sub(record.accounted_bytes);
                if let Some(client_hash) = record.uploader_client {
                    self.release_client_reservation(client_hash, record.accounted_bytes);
                }
            }
            self.reports.remove(&id);
            true
        } else {
            false
        }
    }

    fn sweep_expired(&mut self, now_unix: u64) -> usize {
        let expired: Vec<ContainerId> = self
            .containers
            .iter()
            .filter_map(|(id, rec)| (now_unix >= rec.effective_expiry()).then_some(*id))
            .collect();
        let count = expired.len();
        for id in expired {
            self.remove_container(id);
        }
        self.used_nonces.retain(|_, exp| now_unix < *exp);
        count
    }

    fn sweep(&mut self, now_unix: u64, now_inst: Instant) -> usize {
        let count = self.sweep_expired(now_unix);
        self.limiter.sweep(now_inst);
        count
    }
}

/// Bind and spawn the store HTTP/1.1 server on `addr`.
pub async fn spawn(
    addr: SocketAddr,
    config: Config,
) -> std::io::Result<(SocketAddr, Server, tokio::task::JoinHandle<()>)> {
    let mut mac_secret = [0u8; 32];
    getrandom::fill(&mut mac_secret).map_err(|_| std::io::Error::other("rng failed"))?;
    let listener = TcpListener::bind(addr).await?;
    let local = listener.local_addr()?;

    let shared = Arc::new(Shared {
        config,
        mac_secret,
        clock_offset: AtomicU64::new(0),
        state: Mutex::new(StoreState::default()),
    });
    let server = Server {
        shared: Arc::clone(&shared),
    };

    let sweeper_shared = Arc::clone(&shared);
    let sweep_interval = shared.config.sweep_interval.max(Duration::from_millis(10));
    let sweeper = tokio::spawn(async move {
        let mut tick = match tokio::time::Instant::now().checked_add(sweep_interval) {
            Some(first) => tokio::time::interval_at(first, sweep_interval),
            None => {
                let mut t = tokio::time::interval(sweep_interval);
                t.tick().await;
                t
            }
        };
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let now_unix = sweeper_shared.now_unix();
            let now_inst = Instant::now();
            if let Ok(mut st) = sweeper_shared.state.lock() {
                st.sweep(now_unix, now_inst);
            }
        }
    });

    let sem = Arc::new(Semaphore::new(shared.config.max_connections.max(1)));
    let task = tokio::spawn(async move {
        let _sweeper_guard = AbortOnDrop(sweeper);
        loop {
            let Ok((stream, peer)) = listener.accept().await else {
                break;
            };
            let Ok(permit) = Arc::clone(&sem).try_acquire_owned() else {
                drop(stream);
                continue;
            };
            let shared = Arc::clone(&shared);
            tokio::spawn(async move {
                let _permit = permit;
                handle_connection(stream, peer.ip(), shared).await;
            });
        }
    });

    Ok((local, server, task))
}

/// Bind and spawn a loopback store server on `127.0.0.1:0` and return its
/// `http://127.0.0.1:<port>` base URL.
pub async fn spawn_local(
    config: Config,
) -> std::io::Result<(String, Server, tokio::task::JoinHandle<()>)> {
    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let (local, server, task) = spawn(addr, config).await?;
    Ok((format!("http://{local}"), server, task))
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct HttpResponse {
    status: StatusCode,
    content_type: Option<&'static str>,
    body: Bytes,
}

impl HttpResponse {
    fn empty(status: StatusCode) -> Self {
        Self {
            status,
            content_type: None,
            body: Bytes::new(),
        }
    }

    fn text(status: StatusCode, body: &'static str) -> Self {
        Self {
            status,
            content_type: Some(TEXT_MIME),
            body: Bytes::from_static(body.as_bytes()),
        }
    }

    fn cbor(status: StatusCode, body: Vec<u8>) -> Self {
        Self {
            status,
            content_type: Some(CBOR_MIME),
            body: Bytes::from(body),
        }
    }

    fn octet(status: StatusCode, body: Bytes) -> Self {
        Self {
            status,
            content_type: Some(OCTET_MIME),
            body,
        }
    }

    fn err(status: StatusCode, reason: &str) -> Self {
        Self::cbor(
            status,
            StoreErrorBody {
                reason: reason.to_owned(),
            }
            .encode(),
        )
    }
}

struct ParsedHeaders {
    method: String,
    path: String,
    has_origin: bool,
    has_transfer_encoding: bool,
    duplicate_content_length: bool,
    invalid_content_length: bool,
    content_length: Option<usize>,
    auth_bearer: Option<String>,
}

fn parse_http_headers(buf: &[u8]) -> Result<Option<(ParsedHeaders, usize)>, ()> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut req = httparse::Request::new(&mut headers);
    let status = req.parse(buf).map_err(|_| ())?;
    let httparse::Status::Complete(header_len) = status else {
        return Ok(None);
    };
    let Some(method) = req.method else {
        return Err(());
    };
    let Some(path) = req.path else {
        return Err(());
    };

    let mut has_origin = false;
    let mut has_transfer_encoding = false;
    let mut seen_content_length = false;
    let mut duplicate_content_length = false;
    let mut invalid_content_length = false;
    let mut content_length: Option<usize> = None;
    let mut seen_authorization = false;
    let mut auth_bearer: Option<String> = None;

    for h in req.headers.iter() {
        if h.name.eq_ignore_ascii_case("origin") {
            has_origin = true;
        } else if h.name.eq_ignore_ascii_case("transfer-encoding") {
            has_transfer_encoding = true;
        } else if h.name.eq_ignore_ascii_case("content-length") {
            if seen_content_length {
                duplicate_content_length = true;
            } else {
                seen_content_length = true;
                // RFC 9110 §5.6.3 / §8.6: strip HTTP OWS (SP / HTAB) only; require 1*DIGIT.
                // Defer malformed Content-Length rejection until after the Origin 403 gate.
                match core::str::from_utf8(h.value)
                    .ok()
                    .map(|raw| raw.trim_matches([' ', '\t']))
                    .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    Some(n) => content_length = Some(n),
                    None => invalid_content_length = true,
                }
            }
        } else if h.name.eq_ignore_ascii_case("authorization") {
            // RFC 9110 §5.3 / §11.6.2: Authorization is a singleton header; any duplicate
            // or non-UTF-8 header must clear auth_bearer so it cannot authorize requests.
            if seen_authorization {
                auth_bearer = None;
            } else {
                seen_authorization = true;
                auth_bearer = core::str::from_utf8(h.value)
                    .ok()
                    .and_then(|v| v.trim_matches([' ', '\t']).strip_prefix("Bearer "))
                    .map(str::to_owned);
            }
        }
    }

    Ok(Some((
        ParsedHeaders {
            method: method.to_owned(),
            path: path.to_owned(),
            has_origin,
            has_transfer_encoding,
            duplicate_content_length,
            invalid_content_length,
            content_length,
            auth_bearer,
        },
        header_len,
    )))
}

fn is_method_allowed(method: &str, route: StoreRoute) -> bool {
    matches!(
        (method, route),
        ("GET", StoreRoute::Health | StoreRoute::Challenge)
            | (
                "POST",
                StoreRoute::Alloc | StoreRoute::Finalize(_) | StoreRoute::Report(_)
            )
            | (
                "PUT" | "GET",
                StoreRoute::Manifest(_) | StoreRoute::Chunk { .. }
            )
            | ("DELETE", StoreRoute::Container(_))
    )
}

fn max_body_for(method: &str, route: StoreRoute) -> usize {
    match (method, route) {
        ("POST", StoreRoute::Alloc | StoreRoute::Report(_)) => MAX_STORE_CONTROL_BYTES,
        ("PUT", StoreRoute::Manifest(_)) => MAX_ENCRYPTED_MANIFEST_BYTES,
        ("PUT", StoreRoute::Chunk { .. }) => MAX_ENCRYPTED_CHUNK_BYTES,
        _ => 0,
    }
}

/// Pre-body-read validation for authenticated `PUT /manifest` and `PUT /chunks`
/// uploads so unauthenticated, unknown-container, expired, finalized, or
/// out-of-bounds uploads are rejected immediately without allocating or reading
/// request body bytes.
fn precheck_put(
    shared: &Shared,
    route: StoreRoute,
    bearer: Option<&str>,
    content_length: usize,
) -> Option<HttpResponse> {
    let now_unix = shared.now_unix();
    match route {
        StoreRoute::Manifest(id) => {
            let Ok(mut st) = shared.state.lock() else {
                return Some(HttpResponse::err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal lock",
                ));
            };
            let Some(rec) = st.containers.get(&id) else {
                return Some(HttpResponse::err(StatusCode::NOT_FOUND, "not found"));
            };
            if now_unix >= rec.effective_expiry() {
                st.remove_container(id);
                return Some(HttpResponse::err(StatusCode::NOT_FOUND, "expired"));
            }
            if rec.finalized {
                return Some(HttpResponse::err(StatusCode::CONFLICT, "already finalized"));
            }
            if !check_upload_token(rec, bearer) {
                return Some(HttpResponse::err(
                    StatusCode::FORBIDDEN,
                    "invalid upload token",
                ));
            }
            if rec.manifest.is_some() {
                return Some(HttpResponse::err(
                    StatusCode::CONFLICT,
                    "manifest already uploaded",
                ));
            }
            if content_length > MAX_ENCRYPTED_MANIFEST_BYTES {
                return Some(HttpResponse::err(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "payload too large",
                ));
            }
            let len = u64::try_from(content_length).unwrap_or(u64::MAX);
            if len != rec.manifest_bytes || content_length < MIN_ENCRYPTED_MANIFEST_BYTES {
                return Some(HttpResponse::err(
                    StatusCode::BAD_REQUEST,
                    "manifest length mismatch",
                ));
            }
            None
        }
        StoreRoute::Chunk {
            container_id,
            entry,
            index,
        } => {
            let Ok(mut st) = shared.state.lock() else {
                return Some(HttpResponse::err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal lock",
                ));
            };
            let Some(rec) = st.containers.get(&container_id) else {
                return Some(HttpResponse::err(StatusCode::NOT_FOUND, "not found"));
            };
            if now_unix >= rec.effective_expiry() {
                st.remove_container(container_id);
                return Some(HttpResponse::err(StatusCode::NOT_FOUND, "expired"));
            }
            if rec.finalized {
                return Some(HttpResponse::err(StatusCode::CONFLICT, "already finalized"));
            }
            if !check_upload_token(rec, bearer) {
                return Some(HttpResponse::err(
                    StatusCode::FORBIDDEN,
                    "invalid upload token",
                ));
            }
            if let Err((status, reason)) = rec.check_chunk_policy(
                entry,
                index,
                content_length,
                shared.config.max_chunks_per_container,
            ) {
                return Some(HttpResponse::err(status, reason));
            }
            None
        }
        _ => None,
    }
}

async fn write_response(stream: &mut TcpStream, resp: &HttpResponse) {
    let code = resp.status.as_u16();
    let reason = resp.status.canonical_reason().unwrap_or("");
    let mut head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        resp.body.len()
    );
    if let Some(ct) = resp.content_type {
        head.push_str("Content-Type: ");
        head.push_str(ct);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes()).await;
    if !resp.body.is_empty() {
        let _ = stream.write_all(&resp.body).await;
    }
    let _ = stream.flush().await;
    let _ = stream.shutdown().await;
}

/// Write an early response before reading the request body, then perform a
/// strictly bounded RFC 9112 §9.6 lingering-close drain into a stack buffer
/// when unread body bytes may be in flight. This prevents the OS from sending
/// an immediate TCP RST on close that would discard the 4xx response on
/// Windows and macOS.
async fn write_early_response(
    stream: &mut TcpStream,
    resp: &HttpResponse,
    io_timeout: Duration,
    drain_unread: bool,
) {
    let _ = tokio::time::timeout(io_timeout, write_response(stream, resp)).await;
    if !drain_unread {
        return;
    }
    let linger = io_timeout.min(Duration::from_millis(250));
    let Some(deadline) = tokio::time::Instant::now().checked_add(linger) else {
        return;
    };
    let mut sink = [0u8; 4096];
    let mut drained = 0usize;
    let drain_cap = MAX_ENCRYPTED_CHUNK_BYTES.saturating_add(sink.len());
    while drained < drain_cap {
        match tokio::time::timeout_at(deadline, stream.read(&mut sink)).await {
            Ok(Ok(0)) | Err(_) | Ok(Err(_)) => break,
            Ok(Ok(n)) => drained = drained.saturating_add(n),
        }
    }
}

async fn handle_connection(mut stream: TcpStream, peer_ip: IpAddr, shared: Arc<Shared>) {
    let io_timeout = shared.config.io_timeout;
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 4096];

    // 1. Read HTTP/1.1 headers bounded to MAX_HEADER_BYTES within a single total deadline.
    let Some(header_deadline) = tokio::time::Instant::now().checked_add(io_timeout) else {
        return;
    };
    let (parsed, header_len) = loop {
        match parse_http_headers(&buf) {
            Ok(Some(res)) => break res,
            Ok(None) => {
                if buf.len() >= MAX_HEADER_BYTES {
                    let resp = HttpResponse::err(
                        StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                        "headers too large",
                    );
                    write_early_response(&mut stream, &resp, io_timeout, true).await;
                    return;
                }
                let remaining = MAX_HEADER_BYTES.saturating_sub(buf.len()).min(tmp.len());
                let Some(slice) = tmp.get_mut(..remaining) else {
                    return;
                };
                match tokio::time::timeout_at(header_deadline, stream.read(slice)).await {
                    Ok(Ok(0)) | Err(_) | Ok(Err(_)) => return,
                    Ok(Ok(n)) => {
                        if let Some(got) = slice.get(..n) {
                            buf.extend_from_slice(got);
                        }
                    }
                }
            }
            Err(()) => {
                let resp = HttpResponse::err(StatusCode::BAD_REQUEST, "malformed http request");
                write_early_response(&mut stream, &resp, io_timeout, true).await;
                return;
            }
        }
    };

    let has_unread_body = parsed.content_length.unwrap_or(0) > 0
        || parsed.has_transfer_encoding
        || parsed.invalid_content_length
        || parsed.duplicate_content_length
        || buf.len() > header_len;

    // 2. Reject browser Origin header IMMEDIATELY before Content-Length, body read, rate limit, or PoW!
    if parsed.has_origin {
        let resp = HttpResponse::text(StatusCode::FORBIDDEN, ORIGIN_REJECTED);
        write_early_response(&mut stream, &resp, io_timeout, has_unread_body).await;
        return;
    }

    // 2b. Reject malformed Content-Length after the Origin 403 gate.
    if parsed.invalid_content_length {
        let resp = HttpResponse::err(StatusCode::BAD_REQUEST, "malformed http request");
        write_early_response(&mut stream, &resp, io_timeout, has_unread_body).await;
        return;
    }

    // 3. Reject Transfer-Encoding and duplicate Content-Length (anti-smuggling).
    if parsed.has_transfer_encoding || parsed.duplicate_content_length {
        let resp = HttpResponse::err(StatusCode::BAD_REQUEST, "unsupported framing");
        write_early_response(&mut stream, &resp, io_timeout, has_unread_body).await;
        return;
    }

    let route = parse_route(&parsed.path);

    // 4. Health banner (GET / and GET /v0 with empty query) does not consume rate-limit tokens.
    if parsed.method == "GET" && matches!(route, Some(StoreRoute::Health)) {
        if parsed.content_length.unwrap_or(0) > 0 {
            let resp = HttpResponse::err(StatusCode::PAYLOAD_TOO_LARGE, "payload too large");
            write_early_response(&mut stream, &resp, io_timeout, true).await;
            return;
        }
        let resp = HttpResponse::text(StatusCode::OK, BANNER);
        let _ = tokio::time::timeout(io_timeout, write_response(&mut stream, &resp)).await;
        return;
    }

    // 5. Rate-limit check BEFORE route/method/body checks so disallowed bodies
    //    or unauthenticated floods cannot bypass rate limiting (Origin 403 and
    //    GET health banner remain exempt above).
    let admitted = {
        let now = Instant::now();
        shared
            .state
            .lock()
            .map(|mut st| st.limiter.admit(peer_ip, now, &shared.config))
            .unwrap_or(false)
    };
    if !admitted {
        let resp = HttpResponse::err(StatusCode::TOO_MANY_REQUESTS, TOO_MANY);
        write_early_response(&mut stream, &resp, io_timeout, has_unread_body).await;
        return;
    }

    // 6. Validate route (404 on unknown or query-bearing path) and allowed method (405).
    let Some(route) = route else {
        let resp = HttpResponse::err(StatusCode::NOT_FOUND, "not found");
        write_early_response(&mut stream, &resp, io_timeout, has_unread_body).await;
        return;
    };
    if !is_method_allowed(&parsed.method, route) {
        let resp = HttpResponse::err(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
        write_early_response(&mut stream, &resp, io_timeout, has_unread_body).await;
        return;
    }

    let content_length = parsed.content_length.unwrap_or(0);

    // 7. Reject non-empty POST /finalize BEFORE reading body bytes.
    if parsed.method == "POST" && matches!(route, StoreRoute::Finalize(_)) && content_length > 0 {
        let resp = HttpResponse::err(StatusCode::BAD_REQUEST, "finalize body must be empty");
        write_early_response(&mut stream, &resp, io_timeout, true).await;
        return;
    }

    // 8. Pre-validate PUT /manifest and PUT /chunks (existence, expiry, !finalized,
    //    constant-time upload token, and Content-Length bounds) BEFORE allocating
    //    or reading body bytes.
    if parsed.method == "PUT"
        && let Some(resp) = precheck_put(
            &shared,
            route,
            parsed.auth_bearer.as_deref(),
            content_length,
        )
    {
        write_early_response(&mut stream, &resp, io_timeout, has_unread_body).await;
        return;
    }

    // 9. Enforce per-endpoint body size limit for remaining endpoints BEFORE buffering payload.
    let max_body = max_body_for(&parsed.method, route);
    if content_length > max_body {
        let resp = HttpResponse::err(StatusCode::PAYLOAD_TOO_LARGE, "payload too large");
        write_early_response(&mut stream, &resp, io_timeout, has_unread_body).await;
        return;
    }

    // 10. Read exact Content-Length bytes with capped initial allocation so a
    //     declared header cannot pre-allocate multi-MiB buffers before bytes arrive.
    let mut body = Vec::with_capacity(content_length.min(INITIAL_BODY_CAP));
    if let Some(already) = buf.get(header_len..) {
        let take = already.len().min(content_length);
        if let Some(prefix) = already.get(..take) {
            body.extend_from_slice(prefix);
        }
    }
    if body.len() < content_length {
        let Some(body_deadline) = tokio::time::Instant::now().checked_add(io_timeout) else {
            return;
        };
        while body.len() < content_length {
            let need = content_length.saturating_sub(body.len()).min(tmp.len());
            let Some(slice) = tmp.get_mut(..need) else {
                return;
            };
            match tokio::time::timeout_at(body_deadline, stream.read(slice)).await {
                Ok(Ok(0)) | Err(_) | Ok(Err(_)) => return,
                Ok(Ok(n)) => {
                    if let Some(got) = slice.get(..n) {
                        body.extend_from_slice(got);
                    }
                }
            }
        }
    }

    // 11. Dispatch route.
    let resp = dispatch(
        &shared,
        peer_ip,
        &parsed.method,
        route,
        parsed.auth_bearer.as_deref(),
        Bytes::from(body),
    );
    let _ = tokio::time::timeout(io_timeout, write_response(&mut stream, &resp)).await;
}

fn dispatch(
    shared: &Shared,
    peer_ip: IpAddr,
    method: &str,
    route: StoreRoute,
    bearer: Option<&str>,
    body: Bytes,
) -> HttpResponse {
    let now_unix = shared.now_unix();

    match (method, route) {
        ("GET", StoreRoute::Health) => HttpResponse::text(StatusCode::OK, BANNER),
        ("GET", StoreRoute::Challenge) => handle_challenge(shared, now_unix),
        ("POST", StoreRoute::Alloc) => handle_alloc(shared, peer_ip, now_unix, &body),
        ("PUT", StoreRoute::Manifest(id)) => {
            handle_put_manifest(shared, now_unix, id, bearer, body)
        }
        (
            "PUT",
            StoreRoute::Chunk {
                container_id,
                entry,
                index,
            },
        ) => handle_put_chunk(shared, now_unix, container_id, entry, index, bearer, body),
        ("POST", StoreRoute::Finalize(id)) => handle_finalize(shared, now_unix, id, bearer),
        ("GET", StoreRoute::Manifest(id)) => handle_get_manifest(shared, now_unix, id),
        (
            "GET",
            StoreRoute::Chunk {
                container_id,
                entry,
                index,
            },
        ) => handle_get_chunk(shared, now_unix, container_id, entry, index),
        ("DELETE", StoreRoute::Container(id)) => handle_delete(shared, now_unix, id, bearer),
        ("POST", StoreRoute::Report(id)) => handle_report(shared, peer_ip, now_unix, id, &body),
        _ => HttpResponse::err(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"),
    }
}

fn handle_challenge(shared: &Shared, now_unix: u64) -> HttpResponse {
    let mut nonce = [0u8; 32];
    if getrandom::fill(&mut nonce).is_err() {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "rng failed");
    }
    let difficulty_bits = shared.config.pow_difficulty.min(MAX_POW_DIFFICULTY);
    let expires_at = now_unix.saturating_add(shared.config.challenge_ttl.as_secs());
    let mac_in = challenge_mac_input(&nonce, difficulty_bits, expires_at);
    let mac = hmac_sha256(&shared.mac_secret, &mac_in);
    let challenge = PowChallenge {
        nonce,
        difficulty_bits,
        expires_at,
        mac,
    };
    HttpResponse::cbor(StatusCode::OK, challenge.encode())
}

fn handle_alloc(shared: &Shared, peer_ip: IpAddr, now_unix: u64, body: &[u8]) -> HttpResponse {
    let req = match StoreAllocRequest::decode(body) {
        Ok(r) => r,
        Err(WireError::Limit("container size")) => {
            return HttpResponse::err(StatusCode::PAYLOAD_TOO_LARGE, "container too large");
        }
        Err(WireError::Limit("manifest size")) => {
            return HttpResponse::err(StatusCode::PAYLOAD_TOO_LARGE, "manifest too large");
        }
        Err(_) => return HttpResponse::err(StatusCode::BAD_REQUEST, "invalid alloc request"),
    };
    let min_ttl = shared.config.min_ttl.as_secs().max(MIN_TTL_SECS);
    let max_ttl = shared.config.max_ttl.as_secs().min(MAX_TTL_SECS);
    if req.ttl_secs < min_ttl || req.ttl_secs > max_ttl {
        return HttpResponse::err(StatusCode::BAD_REQUEST, "invalid ttl");
    }
    if req.declared_bytes > shared.config.max_container_bytes {
        return HttpResponse::err(StatusCode::PAYLOAD_TOO_LARGE, "container too large");
    }

    // Verify stateless PoW: difficulty, expiry, constant-time MAC, leading zeros.
    let expected_diff = shared.config.pow_difficulty.min(MAX_POW_DIFFICULTY);
    if req.pow.difficulty_bits < expected_diff || req.pow.difficulty_bits > MAX_POW_DIFFICULTY {
        return HttpResponse::err(StatusCode::FORBIDDEN, "invalid proof of work");
    }
    if now_unix >= req.pow.expires_at {
        return HttpResponse::err(StatusCode::FORBIDDEN, "challenge expired");
    }
    let mac_in = challenge_mac_input(&req.pow.nonce, req.pow.difficulty_bits, req.pow.expires_at);
    let expected_mac = hmac_sha256(&shared.mac_secret, &mac_in);
    if !bool::from(expected_mac.ct_eq(&req.pow.mac)) {
        return HttpResponse::err(StatusCode::FORBIDDEN, "invalid challenge mac");
    }
    let digest_in = pow_input(
        &req.pow.nonce,
        req.pow.difficulty_bits,
        req.pow.expires_at,
        &req.pow.mac,
        req.pow.counter,
    );
    let digest = sha256(&digest_in);
    if leading_zero_bits(&digest) < u32::from(req.pow.difficulty_bits) {
        return HttpResponse::err(StatusCode::FORBIDDEN, "insufficient proof of work");
    }

    let Ok(mut st) = shared.state.lock() else {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "internal lock");
    };
    // Reclaim any expired containers (including abandoned unfinalized uploads
    // past upload_ttl) before checking capacity or per-client reservations.
    st.sweep_expired(now_unix);

    // Single-use nonce replay guard until challenge expires.
    if st.used_nonces.contains_key(&req.pow.nonce) {
        return HttpResponse::err(StatusCode::FORBIDDEN, "challenge already used");
    }
    let reserve = req.declared_bytes.saturating_add(req.manifest_bytes);
    if st.containers.len() >= shared.config.max_containers {
        return HttpResponse::err(StatusCode::SERVICE_UNAVAILABLE, "store capacity full");
    }
    let client_hash = st.limiter.client_hash(peer_ip);
    let client_reserved = st
        .client_unfinalized_bytes
        .get(&client_hash)
        .copied()
        .unwrap_or(0);
    if client_reserved.saturating_add(reserve) > shared.config.max_client_unfinalized_bytes {
        return HttpResponse::err(StatusCode::TOO_MANY_REQUESTS, "too many pending uploads");
    }
    let next_unfinalized = st.unfinalized_bytes.saturating_add(reserve);
    let next_total = st.finalized_bytes.saturating_add(next_unfinalized);
    if next_unfinalized > shared.config.max_unfinalized_bytes
        || next_total > shared.config.max_total_bytes
    {
        return HttpResponse::err(StatusCode::SERVICE_UNAVAILABLE, "store capacity full");
    }

    let Ok(container_id) = ContainerId::generate() else {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "rng failed");
    };
    let mut upload_token = [0u8; 32];
    if getrandom::fill(&mut upload_token).is_err() {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "rng failed");
    }
    let expires_at = now_unix.saturating_add(req.ttl_secs);
    let upload_window = shared.config.upload_ttl.as_secs().max(1).min(req.ttl_secs);
    let upload_expires_at = now_unix.saturating_add(upload_window);

    st.used_nonces.insert(req.pow.nonce, req.pow.expires_at);
    st.unfinalized_bytes = next_unfinalized;
    st.client_unfinalized_bytes
        .insert(client_hash, client_reserved.saturating_add(reserve));
    st.containers.insert(
        container_id,
        ContainerRecord {
            upload_token: Some(upload_token),
            delete_token_hash: req.delete_token_hash,
            expires_at,
            upload_expires_at,
            uploader_client: Some(client_hash),
            declared_bytes: req.declared_bytes,
            manifest_bytes: req.manifest_bytes,
            accounted_bytes: reserve,
            uploaded_chunk_bytes: 0,
            manifest: None,
            chunks: HashMap::new(),
            entry_max_chunk: HashMap::new(),
            entry_final_chunk: HashMap::new(),
            finalized: false,
        },
    );

    let resp = StoreAllocResponse {
        container_id,
        upload_token,
        expires_at,
    };
    HttpResponse::cbor(StatusCode::CREATED, resp.encode())
}

fn check_upload_token(record: &ContainerRecord, bearer: Option<&str>) -> bool {
    let Some(expected) = record.upload_token.as_ref() else {
        return false;
    };
    let Some(raw) = bearer.and_then(|b| parse_token_b64url(b).ok()) else {
        return false;
    };
    bool::from(raw.ct_eq(expected))
}

fn handle_put_manifest(
    shared: &Shared,
    now_unix: u64,
    id: ContainerId,
    bearer: Option<&str>,
    body: Bytes,
) -> HttpResponse {
    let Ok(mut st) = shared.state.lock() else {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "internal lock");
    };
    let Some(rec) = st.containers.get_mut(&id) else {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    };
    if now_unix >= rec.effective_expiry() {
        st.remove_container(id);
        return HttpResponse::err(StatusCode::NOT_FOUND, "expired");
    }
    if rec.finalized {
        return HttpResponse::err(StatusCode::CONFLICT, "already finalized");
    }
    if !check_upload_token(rec, bearer) {
        return HttpResponse::err(StatusCode::FORBIDDEN, "invalid upload token");
    }
    if rec.manifest.is_some() {
        return HttpResponse::err(StatusCode::CONFLICT, "manifest already uploaded");
    }
    let len = u64::try_from(body.len()).unwrap_or(u64::MAX);
    if len != rec.manifest_bytes || body.len() < MIN_ENCRYPTED_MANIFEST_BYTES {
        return HttpResponse::err(StatusCode::BAD_REQUEST, "manifest length mismatch");
    }
    rec.manifest = Some(body);
    HttpResponse::empty(StatusCode::NO_CONTENT)
}

fn handle_put_chunk(
    shared: &Shared,
    now_unix: u64,
    id: ContainerId,
    entry: u32,
    index: u32,
    bearer: Option<&str>,
    body: Bytes,
) -> HttpResponse {
    let Ok(mut st) = shared.state.lock() else {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "internal lock");
    };
    let Some(rec) = st.containers.get_mut(&id) else {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    };
    if now_unix >= rec.effective_expiry() {
        st.remove_container(id);
        return HttpResponse::err(StatusCode::NOT_FOUND, "expired");
    }
    if rec.finalized {
        return HttpResponse::err(StatusCode::CONFLICT, "already finalized");
    }
    if !check_upload_token(rec, bearer) {
        return HttpResponse::err(StatusCode::FORBIDDEN, "invalid upload token");
    }
    if let Err((status, reason)) = rec.check_chunk_policy(
        entry,
        index,
        body.len(),
        shared.config.max_chunks_per_container,
    ) {
        return HttpResponse::err(status, reason);
    }
    let new_len = u64::try_from(body.len()).unwrap_or(u64::MAX);
    rec.uploaded_chunk_bytes = rec.uploaded_chunk_bytes.saturating_add(new_len);
    let max_idx = rec.entry_max_chunk.entry(entry).or_insert(index);
    if index > *max_idx {
        *max_idx = index;
    }
    if body.len() < MAX_ENCRYPTED_CHUNK_BYTES {
        rec.entry_final_chunk.insert(entry, index);
    }
    rec.chunks.insert((entry, index), body);
    HttpResponse::empty(StatusCode::NO_CONTENT)
}

fn handle_finalize(
    shared: &Shared,
    now_unix: u64,
    id: ContainerId,
    bearer: Option<&str>,
) -> HttpResponse {
    let Ok(mut st) = shared.state.lock() else {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "internal lock");
    };
    let Some(rec) = st.containers.get_mut(&id) else {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    };
    if now_unix >= rec.effective_expiry() {
        st.remove_container(id);
        return HttpResponse::err(StatusCode::NOT_FOUND, "expired");
    }
    if rec.finalized {
        return HttpResponse::err(StatusCode::CONFLICT, "already finalized");
    }
    if !check_upload_token(rec, bearer) {
        return HttpResponse::err(StatusCode::FORBIDDEN, "invalid upload token");
    }
    let Some(manifest) = rec.manifest.as_ref() else {
        return HttpResponse::err(StatusCode::CONFLICT, "manifest missing");
    };
    let old_reserved = rec.accounted_bytes;
    let uploader = rec.uploader_client.take();
    let actual_bytes = u64::try_from(manifest.len())
        .unwrap_or(0)
        .saturating_add(rec.uploaded_chunk_bytes);
    rec.accounted_bytes = actual_bytes;
    rec.finalized = true;
    rec.upload_token = None;

    st.unfinalized_bytes = st.unfinalized_bytes.saturating_sub(old_reserved);
    if let Some(client_hash) = uploader {
        st.release_client_reservation(client_hash, old_reserved);
    }
    st.finalized_bytes = st.finalized_bytes.saturating_add(actual_bytes);
    HttpResponse::empty(StatusCode::NO_CONTENT)
}

fn handle_get_manifest(shared: &Shared, now_unix: u64, id: ContainerId) -> HttpResponse {
    let Ok(st) = shared.state.lock() else {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "internal lock");
    };
    let Some(rec) = st.containers.get(&id) else {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    };
    if !rec.finalized || now_unix >= rec.expires_at {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found or expired");
    }
    let Some(manifest) = rec.manifest.clone() else {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    };
    HttpResponse::octet(StatusCode::OK, manifest)
}

fn handle_get_chunk(
    shared: &Shared,
    now_unix: u64,
    id: ContainerId,
    entry: u32,
    index: u32,
) -> HttpResponse {
    let Ok(st) = shared.state.lock() else {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "internal lock");
    };
    let Some(rec) = st.containers.get(&id) else {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    };
    if !rec.finalized || now_unix >= rec.expires_at {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found or expired");
    }
    let Some(chunk) = rec.chunks.get(&(entry, index)).cloned() else {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    };
    HttpResponse::octet(StatusCode::OK, chunk)
}

fn handle_delete(
    shared: &Shared,
    now_unix: u64,
    id: ContainerId,
    bearer: Option<&str>,
) -> HttpResponse {
    let Some(raw_token) = bearer.and_then(|b| parse_token_b64url(b).ok()) else {
        return HttpResponse::err(StatusCode::FORBIDDEN, "invalid delete token");
    };
    let Ok(mut st) = shared.state.lock() else {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "internal lock");
    };
    let Some(rec) = st.containers.get(&id) else {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    };
    if now_unix >= rec.effective_expiry() {
        st.remove_container(id);
        return HttpResponse::err(StatusCode::NOT_FOUND, "expired");
    }
    let hash_in = delete_token_input(&raw_token);
    let computed = sha256(&hash_in);
    if !bool::from(computed.ct_eq(&rec.delete_token_hash)) {
        return HttpResponse::err(StatusCode::FORBIDDEN, "invalid delete token");
    }
    st.remove_container(id);
    HttpResponse::empty(StatusCode::NO_CONTENT)
}

fn handle_report(
    shared: &Shared,
    peer_ip: IpAddr,
    now_unix: u64,
    id: ContainerId,
    body: &[u8],
) -> HttpResponse {
    let report = match AbuseReport::decode(body) {
        Ok(r) => r,
        Err(_) => return HttpResponse::err(StatusCode::BAD_REQUEST, "invalid abuse report"),
    };
    let Ok(mut st) = shared.state.lock() else {
        return HttpResponse::err(StatusCode::INTERNAL_SERVER_ERROR, "internal lock");
    };
    let Some(rec) = st.containers.get(&id) else {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    };
    if now_unix >= rec.effective_expiry() {
        st.remove_container(id);
        return HttpResponse::err(StatusCode::NOT_FOUND, "expired");
    }
    if !rec.finalized {
        return HttpResponse::err(StatusCode::NOT_FOUND, "not found");
    }
    let reporter = st.limiter.client_hash(peer_ip);
    let reporters = st.reports.entry(id).or_default();
    if !reporters.contains_key(&reporter) && reporters.len() < MAX_REPORTS_PER_CONTAINER {
        reporters.insert(reporter, report.category);
    }
    let count = reporters.len();
    if shared.config.auto_takedown_reports > 0 && count >= shared.config.auto_takedown_reports {
        st.remove_container(id);
    }
    HttpResponse::empty(StatusCode::ACCEPTED)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic
)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use totaldrop_proto::store::{
        ALLOC_PATH, CHALLENGE_PATH, PowSolution, chunk_path, container_path, encode_token_b64url,
        finalize_path, manifest_path, report_path,
    };

    fn test_config() -> Config {
        Config {
            pow_difficulty: 4,
            sweep_interval: Duration::from_millis(50),
            rate_burst: 50,
            ..Config::default()
        }
    }

    fn solve_test_pow(chal: &PowChallenge) -> PowSolution {
        for counter in 0..1_000_000u64 {
            let input = pow_input(
                &chal.nonce,
                chal.difficulty_bits,
                chal.expires_at,
                &chal.mac,
                counter,
            );
            let digest = sha256(&input);
            if leading_zero_bits(&digest) >= u32::from(chal.difficulty_bits) {
                return PowSolution {
                    nonce: chal.nonce,
                    difficulty_bits: chal.difficulty_bits,
                    expires_at: chal.expires_at,
                    mac: chal.mac,
                    counter,
                };
            }
        }
        panic!("pow not solved");
    }

    async fn raw_http(addr: SocketAddr, raw_req: &[u8]) -> (u16, String, Vec<u8>) {
        let s = TcpStream::connect(addr).await.unwrap();
        let (mut reader, mut writer) = s.into_split();
        let req_bytes = raw_req.to_vec();
        let writer_task = tokio::spawn(async move {
            let _ = writer.write_all(&req_bytes).await;
            // Keep the write half open until the response arrives so tests
            // sending headers with an unsent body still prove the server
            // replies without waiting for client EOF.
            std::future::pending::<()>().await;
        });
        let mut out = Vec::new();
        match reader.read_to_end(&mut out).await {
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) && out.windows(4).any(|w| w == b"\r\n\r\n") => {}
            Err(e) => panic!("unexpected read error: {e}"),
        }
        writer_task.abort();
        let pos = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&out[..pos]).to_string();
        let status: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        (status, head, out[pos + 4..].to_vec())
    }

    async fn send_req(
        addr: SocketAddr,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> (u16, Vec<u8>) {
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        let mut bytes = req.into_bytes();
        bytes.extend_from_slice(body);
        let (status, _, resp_body) = raw_http(addr, &bytes).await;
        (status, resp_body)
    }

    #[test]
    fn limiter_groups_ipv4_and_ipv6_64_and_respects_burst() {
        let cfg = Config {
            rate_burst: 2,
            rate_interval: Duration::from_secs(1),
            max_clients: 2,
            ..Config::default()
        };
        let mut lim = Limiter::default();
        let t0 = Instant::now();
        let v4 = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        let v4_mapped = IpAddr::V6(Ipv4Addr::new(192, 0, 2, 1).to_ipv6_mapped());
        assert_eq!(client_of(v4), client_of(v4_mapped));

        assert!(lim.admit(v4, t0, &cfg));
        assert!(lim.admit(v4_mapped, t0, &cfg));
        assert!(!lim.admit(v4, t0, &cfg));

        let v6_a = IpAddr::V6("2001:db8:1:2::1".parse::<Ipv6Addr>().unwrap());
        let v6_b = IpAddr::V6("2001:db8:1:2::9999".parse::<Ipv6Addr>().unwrap());
        assert_eq!(client_of(v6_a), client_of(v6_b));
        assert!(lim.admit(v6_a, t0, &cfg));
        assert!(lim.admit(v6_b, t0, &cfg));
        assert!(!lim.admit(v6_a, t0, &cfg));

        // Beyond max_clients, fails open.
        let v4_extra = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 9));
        assert!(lim.admit(v4_extra, t0, &cfg));

        // After window passes, sweep forgets entries.
        lim.sweep(t0 + Duration::from_secs(10));
        assert!(lim.due.is_empty());
    }

    #[tokio::test]
    async fn origin_header_rejected_403_without_consuming_rate_limit() {
        let cfg = Config {
            rate_burst: 2,
            rate_interval: Duration::from_secs(60),
            ..test_config()
        };
        let (addr, _server, task) = spawn(SocketAddr::from(([127, 0, 0, 1], 0)), cfg)
            .await
            .unwrap();

        // 5 Origin requests exceed burst=2, all get 403 and burn ZERO tokens.
        for _ in 0..5 {
            let (st, body) = send_req(
                addr,
                "GET",
                CHALLENGE_PATH,
                &[("Origin", "https://evil.example")],
                b"",
            )
            .await;
            assert_eq!(st, 403);
            assert_eq!(body, ORIGIN_REJECTED.as_bytes());
        }

        // Real client still has its full burst of 2!
        assert_eq!(send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await.0, 200);
        assert_eq!(send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await.0, 200);
        assert_eq!(send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await.0, 429);

        task.abort();
    }

    #[tokio::test]
    async fn full_lifecycle_pow_replay_expiry_delete_report_and_framing() {
        let cfg = Config {
            auto_takedown_reports: 2,
            ..test_config()
        };
        let (addr, server, task) = spawn(SocketAddr::from(([127, 0, 0, 1], 0)), cfg)
            .await
            .unwrap();

        // Health banner on / and /v0.
        let (st, body) = send_req(addr, "GET", "/", &[], b"").await;
        assert_eq!(st, 200);
        assert_eq!(body, BANNER.as_bytes());
        assert_eq!(send_req(addr, "GET", "/v0", &[], b"").await.0, 200);

        // Smuggling / malformed HTTP checks.
        assert_eq!(
            send_req(
                addr,
                "POST",
                ALLOC_PATH,
                &[("Transfer-Encoding", "chunked")],
                b""
            )
            .await
            .0,
            400
        );
        let (st, _, _) = raw_http(
            addr,
            b"POST /v0/store/alloc HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
        )
        .await;
        assert_eq!(st, 400);

        // Fetch challenge & solve PoW.
        let (st, chal_bytes) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        assert_eq!(st, 200);
        let chal = PowChallenge::decode(&chal_bytes).unwrap();
        let sol = solve_test_pow(&chal);

        // Bad MAC -> 403.
        let mut bad_sol = sol.clone();
        bad_sol.mac[0] ^= 0xff;
        let del_tok = [0x99u8; 32];
        let del_hash = sha256(&delete_token_input(&del_tok));
        let bad_req = StoreAllocRequest {
            pow: bad_sol,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 64,
            manifest_bytes: 64,
        };
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &bad_req.encode())
                .await
                .0,
            403
        );

        // Valid alloc -> 201.
        let alloc_req = StoreAllocRequest {
            pow: sol.clone(),
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 64,
            manifest_bytes: 64,
        };
        let (st, resp_bytes) = send_req(addr, "POST", ALLOC_PATH, &[], &alloc_req.encode()).await;
        assert_eq!(st, 201);
        let alloc = StoreAllocResponse::decode(&resp_bytes).unwrap();
        let upload_auth = format!("Bearer {}", encode_token_b64url(&alloc.upload_token));

        // Replaying the same PoW nonce -> 403!
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &alloc_req.encode())
                .await
                .0,
            403
        );

        // Unfinalized GET -> 404.
        assert_eq!(
            send_req(addr, "GET", &manifest_path(alloc.container_id), &[], b"")
                .await
                .0,
            404
        );
        // Finalize before manifest -> 409.
        assert_eq!(
            send_req(
                addr,
                "POST",
                &finalize_path(alloc.container_id),
                &[("Authorization", &upload_auth)],
                b""
            )
            .await
            .0,
            409
        );

        // Wrong upload token -> 403.
        let wrong_auth = format!("Bearer {}", encode_token_b64url(&[0x00; 32]));
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &manifest_path(alloc.container_id),
                &[("Authorization", &wrong_auth)],
                &[0xAA; 64]
            )
            .await
            .0,
            403
        );

        // Upload manifest & chunk & finalize.
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &manifest_path(alloc.container_id),
                &[("Authorization", &upload_auth)],
                &[0xAA; 64]
            )
            .await
            .0,
            204
        );
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &chunk_path(alloc.container_id, 0, 0),
                &[("Authorization", &upload_auth)],
                &[0xBB; 32]
            )
            .await
            .0,
            204
        );
        // Exceeding declared_bytes -> 413.
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &chunk_path(alloc.container_id, 0, 1),
                &[("Authorization", &upload_auth)],
                &[0xCC; 48]
            )
            .await
            .0,
            413
        );
        assert_eq!(
            send_req(
                addr,
                "POST",
                &finalize_path(alloc.container_id),
                &[("Authorization", &upload_auth)],
                b""
            )
            .await
            .0,
            204
        );
        // PUT after finalize -> 409.
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &manifest_path(alloc.container_id),
                &[("Authorization", &upload_auth)],
                &[0xAA; 64]
            )
            .await
            .0,
            409
        );

        // Download manifest & chunk -> 200.
        let (st, m_got) = send_req(addr, "GET", &manifest_path(alloc.container_id), &[], b"").await;
        assert_eq!(st, 200);
        assert_eq!(m_got, vec![0xAA; 64]);
        let (st, c_got) =
            send_req(addr, "GET", &chunk_path(alloc.container_id, 0, 0), &[], b"").await;
        assert_eq!(st, 200);
        assert_eq!(c_got, vec![0xBB; 32]);

        // Report abuse once -> 202 (still alive); duplicate report from the same
        // client is deduplicated idempotently without triggering auto-takedown;
        // a report from a distinct client reaches the threshold -> 404!
        let rep = AbuseReport {
            category: AbuseCategory::Malware,
            note: Some("verified".into()),
        }
        .encode();
        assert_eq!(
            send_req(addr, "POST", &report_path(alloc.container_id), &[], &rep)
                .await
                .0,
            202
        );
        assert_eq!(server.report_count(alloc.container_id), 1);
        assert_eq!(
            send_req(addr, "POST", &report_path(alloc.container_id), &[], &rep)
                .await
                .0,
            202
        );
        assert_eq!(
            server.report_count(alloc.container_id),
            1,
            "duplicate report from same client must not increment report count"
        );
        assert_eq!(server.container_count(), 1);
        let second_ip = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 2));
        let second_resp = handle_report(
            &server.shared,
            second_ip,
            server.shared.now_unix(),
            alloc.container_id,
            &rep,
        );
        assert_eq!(second_resp.status, StatusCode::ACCEPTED);
        assert_eq!(server.container_count(), 0);
        assert_eq!(
            send_req(addr, "GET", &manifest_path(alloc.container_id), &[], b"")
                .await
                .0,
            404
        );

        // Second container to test expiry clock + sweep, unfinalized report 404, AND delete token.
        let (_, chal2_b) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        let sol2 = solve_test_pow(&PowChallenge::decode(&chal2_b).unwrap());
        let alloc2_req = StoreAllocRequest {
            pow: sol2,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 32,
            manifest_bytes: 64,
        };
        let (st, resp2_b) = send_req(addr, "POST", ALLOC_PATH, &[], &alloc2_req.encode()).await;
        assert_eq!(st, 201);
        let alloc2 = StoreAllocResponse::decode(&resp2_b).unwrap();
        // Unfinalized containers cannot be reported (indistinguishable 404).
        assert_eq!(
            send_req(addr, "POST", &report_path(alloc2.container_id), &[], &rep)
                .await
                .0,
            404
        );
        let up2 = format!("Bearer {}", encode_token_b64url(&alloc2.upload_token));
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &manifest_path(alloc2.container_id),
                &[("Authorization", &up2)],
                &[0x11; 64]
            )
            .await
            .0,
            204
        );
        assert_eq!(
            send_req(
                addr,
                "POST",
                &finalize_path(alloc2.container_id),
                &[("Authorization", &up2)],
                b""
            )
            .await
            .0,
            204
        );
        // Wrong delete token -> 403.
        assert_eq!(
            send_req(
                addr,
                "DELETE",
                &container_path(alloc2.container_id),
                &[("Authorization", &wrong_auth)],
                b""
            )
            .await
            .0,
            403
        );
        // Valid delete token -> 204 -> 404.
        let del_auth = format!("Bearer {}", encode_token_b64url(&del_tok));
        assert_eq!(
            send_req(
                addr,
                "DELETE",
                &container_path(alloc2.container_id),
                &[("Authorization", &del_auth)],
                b""
            )
            .await
            .0,
            204
        );
        assert_eq!(
            send_req(addr, "GET", &manifest_path(alloc2.container_id), &[], b"")
                .await
                .0,
            404
        );

        // Third container: advance clock past TTL -> immediate 404 + sweep hard-deletes!
        let (_, chal3_b) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        let sol3 = solve_test_pow(&PowChallenge::decode(&chal3_b).unwrap());
        let alloc3_req = StoreAllocRequest {
            pow: sol3,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 32,
            manifest_bytes: 64,
        };
        let (_, resp3_b) = send_req(addr, "POST", ALLOC_PATH, &[], &alloc3_req.encode()).await;
        let alloc3 = StoreAllocResponse::decode(&resp3_b).unwrap();
        let up3 = format!("Bearer {}", encode_token_b64url(&alloc3.upload_token));
        send_req(
            addr,
            "PUT",
            &manifest_path(alloc3.container_id),
            &[("Authorization", &up3)],
            &[0x22; 64],
        )
        .await;
        send_req(
            addr,
            "POST",
            &finalize_path(alloc3.container_id),
            &[("Authorization", &up3)],
            b"",
        )
        .await;
        assert_eq!(server.container_count(), 1);
        server.advance_clock(MIN_TTL_SECS + 1);
        assert_eq!(
            send_req(addr, "GET", &manifest_path(alloc3.container_id), &[], b"")
                .await
                .0,
            404
        );
        assert_eq!(server.sweep_now(), 1);
        assert_eq!(server.container_count(), 0);

        task.abort();
    }

    #[tokio::test]
    async fn error_branches_headers_limits_expired_pow_and_capacity() {
        let cfg = Config {
            pow_difficulty: 8,
            challenge_ttl: Duration::from_secs(60),
            max_container_bytes: 128,
            max_containers: 1,
            rate_burst: 200,
            ..test_config()
        };
        let (url, server, task) = spawn_local(cfg).await.unwrap();
        let addr: SocketAddr = url.strip_prefix("http://").unwrap().parse().unwrap();

        // Malformed HTTP -> 400.
        assert_eq!(raw_http(addr, b"GARBAGE\r\n\r\n").await.0, 400);

        // Oversized headers -> 431.
        let mut big_hdr = b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Pad: ".to_vec();
        big_hdr.extend(std::iter::repeat_n(b'a', MAX_HEADER_BYTES + 64));
        big_hdr.extend_from_slice(b"\r\n\r\n");
        assert_eq!(raw_http(addr, &big_hdr).await.0, 431);

        // Unknown route with empty and non-empty body -> 404; method not allowed -> 405.
        assert_eq!(send_req(addr, "GET", "/v0/nope", &[], b"").await.0, 404);
        assert_eq!(send_req(addr, "POST", "/v0/nope", &[], b"x").await.0, 404);
        assert_eq!(send_req(addr, "POST", "/", &[], b"").await.0, 405);
        assert_eq!(
            send_req(addr, "DELETE", CHALLENGE_PATH, &[], b"").await.0,
            405
        );

        // Oversized alloc body -> 413; malformed CBOR -> 400.
        let huge_ctrl = vec![0u8; MAX_STORE_CONTROL_BYTES + 1];
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &huge_ctrl).await.0,
            413
        );
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], b"\xff").await.0,
            400
        );

        // Fetch challenge, verify bad TTL (400), oversized declared_bytes (413),
        // insufficient PoW (403), and expired PoW (403).
        let (st, chal_b) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        assert_eq!(st, 200);
        let chal = PowChallenge::decode(&chal_b).unwrap();
        let sol = solve_test_pow(&chal);
        let del_hash = sha256(&delete_token_input(&[0x44; 32]));

        let bad_ttl = StoreAllocRequest {
            pow: sol.clone(),
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 256,
            manifest_bytes: 64,
        };
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &bad_ttl.encode())
                .await
                .0,
            413
        );

        // Undersized manifest (< MIN_ENCRYPTED_MANIFEST_BYTES = 40) -> 400.
        let tiny_manifest = StoreAllocRequest {
            pow: sol.clone(),
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 64,
            manifest_bytes: (MIN_ENCRYPTED_MANIFEST_BYTES as u64) - 1,
        };
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &tiny_manifest.encode())
                .await
                .0,
            400
        );

        // Find a counter that fails 8-bit difficulty.
        let bad_counter = (0..10_000u64)
            .find(|&c| {
                let d = sha256(&pow_input(
                    &chal.nonce,
                    chal.difficulty_bits,
                    chal.expires_at,
                    &chal.mac,
                    c,
                ));
                leading_zero_bits(&d) < u32::from(chal.difficulty_bits)
            })
            .unwrap();
        let mut weak_sol = sol.clone();
        weak_sol.counter = bad_counter;
        let weak_req = StoreAllocRequest {
            pow: weak_sol,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 64,
            manifest_bytes: 64,
        };
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &weak_req.encode())
                .await
                .0,
            403
        );

        // Advance clock past challenge TTL -> 403 expired challenge.
        server.advance_clock(120);
        let expired_req = StoreAllocRequest {
            pow: sol,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 64,
            manifest_bytes: 64,
        };
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &expired_req.encode())
                .await
                .0,
            403
        );

        // Allocate 1 container (fills max_containers=1), second alloc returns 503.
        let (_, c1) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        let s1 = solve_test_pow(&PowChallenge::decode(&c1).unwrap());
        let r1 = StoreAllocRequest {
            pow: s1,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 64,
            manifest_bytes: 64,
        };
        let (st, a1_b) = send_req(addr, "POST", ALLOC_PATH, &[], &r1.encode()).await;
        assert_eq!(st, 201);
        let a1 = StoreAllocResponse::decode(&a1_b).unwrap();
        let up1 = format!("Bearer {}", encode_token_b64url(&a1.upload_token));

        let (_, c2) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        let s2 = solve_test_pow(&PowChallenge::decode(&c2).unwrap());
        let r2 = StoreAllocRequest {
            pow: s2,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 64,
            manifest_bytes: 64,
        };
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &r2.encode())
                .await
                .0,
            503
        );

        // Invalid manifest length (400), short chunk (400), non-empty finalize body (400).
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &manifest_path(a1.container_id),
                &[("Authorization", &up1)],
                &[0xAA; 20]
            )
            .await
            .0,
            400
        );
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &chunk_path(a1.container_id, 0, 0),
                &[("Authorization", &up1)],
                &[0xBB; 8]
            )
            .await
            .0,
            400
        );
        let (st, fin_err) = send_req(
            addr,
            "POST",
            &finalize_path(a1.container_id),
            &[("Authorization", &up1)],
            b"x",
        )
        .await;
        assert_eq!(st, 400);
        assert_eq!(
            StoreErrorBody::decode(&fin_err).unwrap().reason,
            "finalize body must be empty"
        );

        // Finalize cleanly, then test missing chunk 404, invalid report 400, unknown ID 404,
        // and DELETE without bearer 403.
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &manifest_path(a1.container_id),
                &[("Authorization", &up1)],
                &[0xAA; 64]
            )
            .await
            .0,
            204
        );
        assert_eq!(
            send_req(
                addr,
                "POST",
                &finalize_path(a1.container_id),
                &[("Authorization", &up1)],
                b""
            )
            .await
            .0,
            204
        );
        assert_eq!(
            send_req(addr, "GET", &chunk_path(a1.container_id, 9, 9), &[], b"")
                .await
                .0,
            404
        );
        assert_eq!(
            send_req(addr, "POST", &report_path(a1.container_id), &[], b"\xff")
                .await
                .0,
            400
        );
        let missing_id = ContainerId::from_bytes([0xEE; 16]);
        let valid_rep = AbuseReport {
            category: AbuseCategory::Spam,
            note: None,
        }
        .encode();
        assert_eq!(
            send_req(addr, "POST", &report_path(missing_id), &[], &valid_rep)
                .await
                .0,
            404
        );
        assert_eq!(
            send_req(addr, "DELETE", &container_path(a1.container_id), &[], b"")
                .await
                .0,
            403
        );
        let del_auth = format!("Bearer {}", encode_token_b64url(&[0x44; 32]));
        assert_eq!(
            send_req(
                addr,
                "DELETE",
                &container_path(missing_id),
                &[("Authorization", &del_auth)],
                b""
            )
            .await
            .0,
            404
        );

        task.abort();
    }

    #[tokio::test]
    async fn rejects_signed_content_length_and_preauth_huge_put_and_matches_worker_parity() {
        let cfg = Config {
            pow_difficulty: 4,
            rate_burst: 50,
            io_timeout: Duration::from_secs(5),
            ..test_config()
        };
        let (addr, _server, task) = spawn(SocketAddr::from(([127, 0, 0, 1], 0)), cfg)
            .await
            .unwrap();

        // 1. RFC 9110 §5.6.3 / §8.6: signed Content-Length (+0, +1) and non-OWS Unicode
        //    whitespace (U+0085, U+00A0, U+2000, U+3000) rejected as 400 malformed http request.
        for raw in [
            b"GET /v0/store/challenge HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: +0\r\n\r\n"
                .as_slice(),
            b"POST /v0/store/alloc HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: +1\r\n\r\n\xff"
                .as_slice(),
            b"GET /v0/store/challenge HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: \xC2\x850\r\n\r\n"
                .as_slice(),
            b"GET /v0/store/challenge HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: \xC2\xA00\r\n\r\n"
                .as_slice(),
            b"POST /v0/store/alloc HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 1\xC2\xA0\r\n\r\n\xff"
                .as_slice(),
            b"GET /v0/store/challenge HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: \xE2\x80\x800\r\n\r\n"
                .as_slice(),
            b"GET /v0/store/challenge HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: \xE3\x80\x800\r\n\r\n"
                .as_slice(),
        ] {
            let (st, _, body) = raw_http(addr, raw).await;
            assert_eq!(st, 400);
            assert_eq!(
                StoreErrorBody::decode(&body).unwrap().reason,
                "malformed http request"
            );
        }

        // Valid ASCII OWS (SP / HTAB) on Content-Length is still accepted per RFC 9110 §5.6.3.
        for raw in [
            b"GET /v0/store/challenge HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length:  0 \r\n\r\n"
                .as_slice(),
            b"GET /v0/store/challenge HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: \t0\t\r\n\r\n"
                .as_slice(),
        ] {
            let (st, _, _) = raw_http(addr, raw).await;
            assert_eq!(st, 200);
        }

        // Non-OWS Unicode whitespace before "Bearer " in Authorization is rejected as 403.
        let nbsp_auth_req = format!(
            "DELETE {} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: \u{00A0}Bearer {}\r\n\r\n",
            container_path(ContainerId::from_bytes([0x00; 16])),
            encode_token_b64url(&[0x44; 32])
        );
        let (st, _, body) = raw_http(addr, nbsp_auth_req.as_bytes()).await;
        assert_eq!(st, 403);
        assert_eq!(
            StoreErrorBody::decode(&body).unwrap().reason,
            "invalid delete token"
        );

        // 2. Dual-server HTTP contract parity: query strings (404), disallowed methods with body (405).
        assert_eq!(send_req(addr, "GET", "/?foo=bar", &[], b"").await.0, 404);
        assert_eq!(send_req(addr, "GET", "/v0?foo=bar", &[], b"").await.0, 404);
        assert_eq!(send_req(addr, "POST", "/", &[], b"x").await.0, 405);
        assert_eq!(
            send_req(addr, "DELETE", CHALLENGE_PATH, &[], b"x").await.0,
            405
        );

        // 3. Oversized declared_bytes (> 1 GiB) and manifest_bytes (> MAX_ENCRYPTED_MANIFEST_BYTES) -> 413.
        let (_, chal_b) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        let sol = solve_test_pow(&PowChallenge::decode(&chal_b).unwrap());
        let del_hash = sha256(&delete_token_input(&[0x55; 32]));

        let over_1gib = StoreAllocRequest {
            pow: sol.clone(),
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: MAX_CONTAINER_BYTES + 1,
            manifest_bytes: 64,
        };
        let (st, err_b) = send_req(addr, "POST", ALLOC_PATH, &[], &over_1gib.encode()).await;
        assert_eq!(st, 413);
        assert_eq!(
            StoreErrorBody::decode(&err_b).unwrap().reason,
            "container too large"
        );

        let over_man = StoreAllocRequest {
            pow: sol.clone(),
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 32,
            manifest_bytes: (MAX_ENCRYPTED_MANIFEST_BYTES as u64) + 1,
        };
        let (st, err_b) = send_req(addr, "POST", ALLOC_PATH, &[], &over_man.encode()).await;
        assert_eq!(st, 413);
        assert_eq!(
            StoreErrorBody::decode(&err_b).unwrap().reason,
            "manifest too large"
        );

        // 4. Unauthenticated PUT /manifest with huge Content-Length and ZERO body bytes sent
        //    must return 404 (nonexistent) or 403 (existing, bad auth) immediately without reading
        //    body bytes or waiting for io_timeout!
        let missing_id = ContainerId::from_bytes([0xAB; 16]);
        let huge_missing_hdr = format!(
            "PUT {} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {MAX_ENCRYPTED_MANIFEST_BYTES}\r\n\r\n",
            manifest_path(missing_id)
        );
        let (st, _, _) = tokio::time::timeout(
            Duration::from_secs(1),
            raw_http(addr, huge_missing_hdr.as_bytes()),
        )
        .await
        .unwrap();
        assert_eq!(st, 404);

        // Allocate a real container and send unauthenticated huge PUT /manifest with 0 body bytes.
        let ok_req = StoreAllocRequest {
            pow: sol,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 64,
            manifest_bytes: 64,
        };
        let (st, resp_b) = send_req(addr, "POST", ALLOC_PATH, &[], &ok_req.encode()).await;
        assert_eq!(st, 201);
        let alloc = StoreAllocResponse::decode(&resp_b).unwrap();
        let huge_unauth_hdr = format!(
            "PUT {} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {MAX_ENCRYPTED_MANIFEST_BYTES}\r\n\r\n",
            manifest_path(alloc.container_id)
        );
        let (st, _, _) = tokio::time::timeout(
            Duration::from_secs(1),
            raw_http(addr, huge_unauth_hdr.as_bytes()),
        )
        .await
        .unwrap();
        assert_eq!(st, 403);

        // Authenticated PUT /chunks with huge Content-Length and 0 body bytes also rejects 413 immediately.
        let up_auth = format!("Bearer {}", encode_token_b64url(&alloc.upload_token));
        let huge_chunk_hdr = format!(
            "PUT {} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: {up_auth}\r\nContent-Length: {MAX_ENCRYPTED_CHUNK_BYTES}\r\n\r\n",
            chunk_path(alloc.container_id, 0, 0)
        );
        let (st, _, _) = tokio::time::timeout(
            Duration::from_secs(1),
            raw_http(addr, huge_chunk_hdr.as_bytes()),
        )
        .await
        .unwrap();
        assert_eq!(st, 413);

        task.abort();
    }

    #[tokio::test]
    async fn rate_limiter_applies_before_body_limits_and_disallowed_methods() {
        let cfg = Config {
            rate_burst: 2,
            rate_interval: Duration::from_secs(60),
            ..test_config()
        };
        let (addr, _server, task) = spawn(SocketAddr::from(([127, 0, 0, 1], 0)), cfg)
            .await
            .unwrap();

        // Two disallowed requests consume the full burst of 2 (cannot bypass rate limit).
        assert_eq!(send_req(addr, "POST", "/", &[], b"x").await.0, 405);
        assert_eq!(
            send_req(addr, "DELETE", CHALLENGE_PATH, &[], b"x").await.0,
            405
        );
        // Third request is rate-limited (429), while GET / health banner stays exempt (200).
        assert_eq!(send_req(addr, "POST", "/", &[], b"x").await.0, 429);
        assert_eq!(send_req(addr, "GET", "/", &[], b"").await.0, 200);

        task.abort();
    }

    #[tokio::test]
    async fn origin_precedes_malformed_content_length_and_health_rejects_positive_cl() {
        let (addr, _server, task) = spawn(SocketAddr::from(([127, 0, 0, 1], 0)), test_config())
            .await
            .unwrap();

        // Origin 403 MUST take precedence over malformed Content-Length in BOTH header orders.
        let cases: &[&[u8]] = &[
            b"GET /v0/store/challenge HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nContent-Length: +0\r\n\r\n",
            b"GET /v0/store/challenge HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: +0\r\nOrigin: https://evil.example\r\n\r\n",
            b"POST /v0/store/alloc HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nContent-Length: abc\r\n\r\n",
            b"POST /v0/store/alloc HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: abc\r\nOrigin: https://evil.example\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nContent-Length: \xC2\xA00\r\n\r\n",
            b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: \xC2\xA00\r\nOrigin: https://evil.example\r\n\r\n",
            b"POST /v0/store/alloc HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nContent-Length: 99999999999999999999999999\r\n\r\n",
            b"POST /v0/store/alloc HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 99999999999999999999999999\r\nOrigin: https://evil.example\r\n\r\n",
        ];
        for raw in cases {
            let (st, _, body) = raw_http(addr, raw).await;
            assert_eq!(st, 403);
            assert_eq!(body, ORIGIN_REJECTED.as_bytes());
        }

        // Without Origin, the same malformed Content-Length values return 400.
        for raw in [
            b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: +0\r\n\r\n".as_slice(),
            b"POST /v0/store/alloc HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: abc\r\n\r\n"
                .as_slice(),
            b"GET /v0 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: \xC2\xA00\r\n\r\n".as_slice(),
            b"POST /v0/store/alloc HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 99999999999999999999999999\r\n\r\n"
                .as_slice(),
        ] {
            let (st, _, body) = raw_http(addr, raw).await;
            assert_eq!(st, 400);
            assert_eq!(
                StoreErrorBody::decode(&body).unwrap().reason,
                "malformed http request"
            );
        }

        // GET / and GET /v0 reject positive Content-Length with 413 (matching Worker edge/DO).
        for path in ["/", "/v0"] {
            let req =
                format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 10\r\n\r\n");
            let (st, _, body) = raw_http(addr, req.as_bytes()).await;
            assert_eq!(st, 413);
            assert_eq!(
                StoreErrorBody::decode(&body).unwrap().reason,
                "payload too large"
            );
        }

        task.abort();
    }

    #[tokio::test]
    async fn duplicate_or_invalid_utf8_authorization_headers_rejected_403() {
        let (addr, server, task) = spawn(SocketAddr::from(([127, 0, 0, 1], 0)), test_config())
            .await
            .unwrap();

        let (_, chal_b) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        let sol = solve_test_pow(&PowChallenge::decode(&chal_b).unwrap());
        let del_tok = [0x88u8; 32];
        let del_hash = sha256(&delete_token_input(&del_tok));
        let alloc_req = StoreAllocRequest {
            pow: sol,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: del_hash,
            declared_bytes: 64,
            manifest_bytes: 64,
        };
        let (st, resp_b) = send_req(addr, "POST", ALLOC_PATH, &[], &alloc_req.encode()).await;
        assert_eq!(st, 201);
        let alloc = StoreAllocResponse::decode(&resp_b).unwrap();

        let wrong_tok = encode_token_b64url(&[0x00; 32]);
        let valid_up = encode_token_b64url(&alloc.upload_token);
        let valid_del = encode_token_b64url(&del_tok);
        let man_path = manifest_path(alloc.container_id);
        let del_path = container_path(alloc.container_id);

        let build_raw = |method: &str, path: &str, h1: &[u8], h2: &[u8], body: &[u8]| -> Vec<u8> {
            let mut raw = format!(
                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\nAuthorization: ",
                body.len()
            )
            .into_bytes();
            raw.extend_from_slice(h1);
            raw.extend_from_slice(b"\r\nAuthorization: ");
            raw.extend_from_slice(h2);
            raw.extend_from_slice(b"\r\n\r\n");
            raw.extend_from_slice(body);
            raw
        };

        let wrong_hdr = format!("Bearer {wrong_tok}").into_bytes();
        let valid_up_hdr = format!("Bearer {valid_up}").into_bytes();
        let valid_del_hdr = format!("Bearer {valid_del}").into_bytes();
        let invalid_utf8: &[u8] = b"\xFF\xFE";

        // Duplicate / non-UTF-8 Authorization on PUT /manifest -> all 403.
        for (h1, h2) in [
            (wrong_hdr.as_slice(), valid_up_hdr.as_slice()),
            (valid_up_hdr.as_slice(), wrong_hdr.as_slice()),
            (valid_up_hdr.as_slice(), invalid_utf8),
            (invalid_utf8, valid_up_hdr.as_slice()),
            (valid_up_hdr.as_slice(), valid_up_hdr.as_slice()),
        ] {
            let raw = build_raw("PUT", &man_path, h1, h2, &[0xAA; 64]);
            let (st, _, body) = raw_http(addr, &raw).await;
            assert_eq!(st, 403);
            assert_eq!(
                StoreErrorBody::decode(&body).unwrap().reason,
                "invalid upload token"
            );
        }

        // Duplicate / non-UTF-8 Authorization on DELETE /<id> -> all 403 and container preserved.
        for (h1, h2) in [
            (wrong_hdr.as_slice(), valid_del_hdr.as_slice()),
            (valid_del_hdr.as_slice(), wrong_hdr.as_slice()),
            (valid_del_hdr.as_slice(), invalid_utf8),
            (invalid_utf8, valid_del_hdr.as_slice()),
            (valid_del_hdr.as_slice(), valid_del_hdr.as_slice()),
        ] {
            let raw = build_raw("DELETE", &del_path, h1, h2, b"");
            let (st, _, body) = raw_http(addr, &raw).await;
            assert_eq!(st, 403);
            assert_eq!(
                StoreErrorBody::decode(&body).unwrap().reason,
                "invalid delete token"
            );
            assert_eq!(server.container_count(), 1);
        }

        // Single valid Authorization still uploads and deletes cleanly.
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &man_path,
                &[("Authorization", &format!("Bearer {valid_up}"))],
                &[0xAA; 64],
            )
            .await
            .0,
            204
        );
        assert_eq!(
            send_req(
                addr,
                "DELETE",
                &del_path,
                &[("Authorization", &format!("Bearer {valid_del}"))],
                b"",
            )
            .await
            .0,
            204
        );
        assert_eq!(server.container_count(), 0);

        task.abort();
    }

    #[tokio::test]
    async fn slowloris_header_drip_exceeding_io_timeout_closes_connection() {
        let cfg = Config {
            io_timeout: Duration::from_millis(200),
            ..test_config()
        };
        let (addr, _server, task) = spawn(SocketAddr::from(([127, 0, 0, 1], 0)), cfg)
            .await
            .unwrap();

        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Drip: ")
            .await
            .unwrap();

        // Drip 1 byte every 80ms for 6 ticks (480ms > 2x io_timeout).
        for _ in 0..6 {
            tokio::time::sleep(Duration::from_millis(80)).await;
            if stream.write_all(b"a").await.is_err() {
                break;
            }
        }
        let _ = stream.write_all(b"\r\n\r\n").await;

        let mut out = Vec::new();
        let read_res = tokio::time::timeout(Duration::from_secs(1), stream.read_to_end(&mut out))
            .await
            .unwrap();
        match read_res {
            Ok(_) => assert!(
                out.is_empty(),
                "expected empty response on header timeout, got: {:?}",
                String::from_utf8_lossy(&out)
            ),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) =>
            {
                assert!(out.is_empty());
            }
            Err(e) => panic!("unexpected read error: {e}"),
        }

        // Server remains healthy and serves normal requests right away.
        assert_eq!(send_req(addr, "GET", "/", &[], b"").await.0, 200);

        task.abort();
    }

    fn hex(bytes: &[u8]) -> String {
        use core::fmt::Write;
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            let _ = write!(s, "{b:02x}");
        }
        s
    }

    #[test]
    fn golden_pow_and_delete_vectors_match_spec() {
        // Must match totaldrop-crypto::link::golden_cross_implementation_vectors
        // and server/store-worker/test/pow.test.ts verbatim.
        let secret = [0x11u8; 32];
        let nonce = [0x22u8; 32];
        let difficulty: u8 = 8;
        let expires_at: u64 = 1_700_000_000;
        let counter: u64 = 42;
        let delete_token = [0x33u8; 32];

        let mac = hmac_sha256(
            &secret,
            &challenge_mac_input(&nonce, difficulty, expires_at),
        );
        let digest = sha256(&pow_input(&nonce, difficulty, expires_at, &mac, counter));
        let del_hash = sha256(&delete_token_input(&delete_token));

        assert_eq!(
            hex(&mac),
            "3f57564df7c38d37b6df8f14db9b40115a36f283b879bf2ac2ebdb0c06913801"
        );
        assert_eq!(
            hex(&digest),
            "11c19ca80400f0cd0ae41c9dc840b121ffc3bf4811662330a6216606512b9580"
        );
        assert_eq!(
            hex(&del_hash),
            "8eed23f9df90d6a18c2026645c5a7eb254bf2c7d0f79bfd41f8a26b12b46d742"
        );
    }

    #[tokio::test]
    async fn write_once_manifest_and_chunks_and_fixed_chunk_size_enforced() {
        let cfg = Config {
            pow_difficulty: 4,
            max_chunks_per_container: 3,
            rate_burst: 200,
            ..test_config()
        };
        let (url, _server, task) = spawn_local(cfg).await.unwrap();
        let addr: SocketAddr = url.strip_prefix("http://").unwrap().parse().unwrap();

        let (_, c_bytes) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        let sol = solve_test_pow(&PowChallenge::decode(&c_bytes).unwrap());
        let alloc_req = StoreAllocRequest {
            pow: sol,
            ttl_secs: MIN_TTL_SECS,
            delete_token_hash: sha256(&delete_token_input(&[0x77; 32])),
            declared_bytes: (MAX_ENCRYPTED_CHUNK_BYTES as u64) * 4,
            manifest_bytes: 64,
        };
        let (st, a_bytes) = send_req(addr, "POST", ALLOC_PATH, &[], &alloc_req.encode()).await;
        assert_eq!(st, 201);
        let alloc = StoreAllocResponse::decode(&a_bytes).unwrap();
        let auth = format!("Bearer {}", encode_token_b64url(&alloc.upload_token));

        // 1. First manifest PUT succeeds; second manifest PUT returns 409 Conflict
        //    and preserves the original manifest bytes.
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &manifest_path(alloc.container_id),
                &[("Authorization", &auth)],
                &[0x11; 64]
            )
            .await
            .0,
            204
        );
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &manifest_path(alloc.container_id),
                &[("Authorization", &auth)],
                &[0x22; 64]
            )
            .await
            .0,
            409
        );

        // 2. Entry 0: full 1 MiB + 16 chunk at index 0, then final short chunk at index 1.
        let full_chunk = vec![0x33u8; MAX_ENCRYPTED_CHUNK_BYTES];
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &chunk_path(alloc.container_id, 0, 0),
                &[("Authorization", &auth)],
                &full_chunk
            )
            .await
            .0,
            204
        );
        // Duplicate chunk overwrite -> 409 Conflict!
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &chunk_path(alloc.container_id, 0, 0),
                &[("Authorization", &auth)],
                &vec![0x44u8; MAX_ENCRYPTED_CHUNK_BYTES]
            )
            .await
            .0,
            409
        );
        // Final short chunk at index 1 succeeds.
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &chunk_path(alloc.container_id, 0, 1),
                &[("Authorization", &auth)],
                &[0x55; 64]
            )
            .await
            .0,
            204
        );
        // Any chunk past the entry's final short chunk -> 400 Bad Request!
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &chunk_path(alloc.container_id, 0, 2),
                &[("Authorization", &auth)],
                &[0x66; 64]
            )
            .await
            .0,
            400
        );

        // 3. Entry 1: uploading full chunk at index 1 then short chunk at index 0 -> 400!
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &chunk_path(alloc.container_id, 1, 1),
                &[("Authorization", &auth)],
                &full_chunk
            )
            .await
            .0,
            204
        );
        assert_eq!(
            send_req(
                addr,
                "PUT",
                &chunk_path(alloc.container_id, 1, 0),
                &[("Authorization", &auth)],
                &[0x77; 32]
            )
            .await
            .0,
            413 // Container reached max_chunks_per_container (3).
        );

        // Finalize and confirm original manifest & chunk ciphertexts are intact.
        assert_eq!(
            send_req(
                addr,
                "POST",
                &finalize_path(alloc.container_id),
                &[("Authorization", &auth)],
                b""
            )
            .await
            .0,
            204
        );
        let (st, m_got) = send_req(addr, "GET", &manifest_path(alloc.container_id), &[], b"").await;
        assert_eq!(st, 200);
        assert_eq!(m_got, vec![0x11; 64]);
        let (st, c0_got) =
            send_req(addr, "GET", &chunk_path(alloc.container_id, 0, 0), &[], b"").await;
        assert_eq!(st, 200);
        assert_eq!(c0_got, full_chunk);

        task.abort();
    }

    #[tokio::test]
    async fn abandoned_allocs_expire_at_upload_deadline_and_per_client_cap_blocks_hoarding() {
        // Part A: single client cannot hoard multiple unfinalized reservations.
        let cfg_client = Config {
            pow_difficulty: 4,
            max_container_bytes: 100 * 1024 * 1024,
            max_total_bytes: MAX_CONTAINER_BYTES,
            max_unfinalized_bytes: MAX_CONTAINER_BYTES,
            max_client_unfinalized_bytes: 120 * 1024 * 1024,
            upload_ttl: Duration::from_secs(3_600),
            rate_burst: 200,
            ..test_config()
        };
        let (url, server, task) = spawn_local(cfg_client).await.unwrap();
        let addr: SocketAddr = url.strip_prefix("http://").unwrap().parse().unwrap();
        let del_hash = sha256(&delete_token_input(&[0xAA; 32]));

        let alloc_100m = |chal_bytes: &[u8]| {
            let sol = solve_test_pow(&PowChallenge::decode(chal_bytes).unwrap());
            StoreAllocRequest {
                pow: sol,
                ttl_secs: MAX_TTL_SECS,
                delete_token_hash: del_hash,
                declared_bytes: 100 * 1024 * 1024,
                manifest_bytes: 64,
            }
            .encode()
        };

        let (_, c1) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &alloc_100m(&c1))
                .await
                .0,
            201
        );
        // Second unfinalized 100 MiB alloc from same IP hits per-client cap -> 429!
        let (_, c2) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &alloc_100m(&c2))
                .await
                .0,
            429
        );

        // Advance clock past upload_ttl (1 h << 7-day container TTL): reservation frees immediately!
        server.advance_clock(3_601);
        let (_, c3) = send_req(addr, "GET", CHALLENGE_PATH, &[], b"").await;
        assert_eq!(
            send_req(addr, "POST", ALLOC_PATH, &[], &alloc_100m(&c3))
                .await
                .0,
            201
        );
        task.abort();

        // Part B: 10 x 100 MiB abandoned 7-day allocs fill 1 GiB global budget;
        // 11th gets 503 until upload_ttl (1 h) passes, then immediately gets 201.
        let cfg_global = Config {
            pow_difficulty: 4,
            max_container_bytes: 100 * 1024 * 1024,
            max_total_bytes: MAX_CONTAINER_BYTES,
            max_unfinalized_bytes: MAX_CONTAINER_BYTES,
            max_client_unfinalized_bytes: u64::MAX,
            upload_ttl: Duration::from_secs(3_600),
            sweep_interval: Duration::from_secs(3_600),
            rate_burst: 500,
            ..test_config()
        };
        let (url2, server2, task2) = spawn_local(cfg_global).await.unwrap();
        let addr2: SocketAddr = url2.strip_prefix("http://").unwrap().parse().unwrap();

        for _ in 0..10 {
            let (_, c) = send_req(addr2, "GET", CHALLENGE_PATH, &[], b"").await;
            let req = alloc_100m(&c);
            assert_eq!(send_req(addr2, "POST", ALLOC_PATH, &[], &req).await.0, 201);
        }
        assert_eq!(server2.container_count(), 10);

        // 11th alloc fails with 503 while reservations are active.
        let (_, c11) = send_req(addr2, "GET", CHALLENGE_PATH, &[], b"").await;
        assert_eq!(
            send_req(addr2, "POST", ALLOC_PATH, &[], &alloc_100m(&c11))
                .await
                .0,
            503
        );

        // Advance past upload_ttl (1 hour, far before 7-day TTL): inline sweep on
        // alloc frees all 10 abandoned reservations so the 11th client succeeds!
        server2.advance_clock(3_601);
        let (_, c12) = send_req(addr2, "GET", CHALLENGE_PATH, &[], b"").await;
        assert_eq!(
            send_req(addr2, "POST", ALLOC_PATH, &[], &alloc_100m(&c12))
                .await
                .0,
            201
        );
        assert_eq!(server2.container_count(), 1);
        task2.abort();
    }

    #[tokio::test]
    async fn sweeper_waits_for_first_interval_before_purging() {
        let sweep_interval = Duration::from_millis(50);
        let cfg = Config {
            sweep_interval,
            ..test_config()
        };
        let started = Instant::now();
        let (_url, server, task) = spawn_local(cfg).await.unwrap();

        let id = ContainerId::from_bytes([0x42; 16]);
        let expired_at = server.shared.now_unix().saturating_sub(1);
        server.shared.state.lock().unwrap().containers.insert(
            id,
            ContainerRecord {
                upload_token: None,
                delete_token_hash: [0u8; 32],
                expires_at: expired_at,
                upload_expires_at: expired_at,
                uploader_client: None,
                declared_bytes: 0,
                manifest_bytes: 0,
                accounted_bytes: 0,
                uploaded_chunk_bytes: 0,
                manifest: None,
                chunks: HashMap::new(),
                entry_max_chunk: HashMap::new(),
                entry_final_chunk: HashMap::new(),
                finalized: true,
            },
        );

        let swept = tokio::time::timeout(Duration::from_secs(2), async {
            while server.container_count() > 0 {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(
            swept.is_ok(),
            "background sweeper should purge expired container after sweep_interval"
        );

        let elapsed = started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(40),
            "background sweeper fired prematurely at {elapsed:?} before sweep_interval ({sweep_interval:?})"
        );
        assert_eq!(server.container_count(), 0);
        task.abort();
    }
}
