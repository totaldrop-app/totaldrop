// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! The TotalDrop client engine: everything between "here are some files"
//! and "they arrived intact", for a transfer by code.
//!
//! A code transfer runs in four steps:
//! 1. the sender reserves a nameplate on the rendezvous server and shows a
//!    code such as `7-harbor-rocket`;
//! 2. both sides run CPace on the code in a mailbox, confirm keys by
//!    exchanging device certificates, and swap encrypted connection hints;
//! 3. they open a QUIC connection pinned to single-use endpoint keys, and
//!    run Noise XXpsk3 plus the ML-KEM-768 hybrid step inside it;
//! 4. the sender offers a signed manifest, and the files travel as
//!    STREAM-encrypted chunks, verified by BLAKE3 before they are placed.
//!
//! Device keys are generated per transfer for now. Long-term identities
//! belong in the platform keystore and arrive with saved contacts.

pub mod error;
pub mod framing;
pub mod pairing;
pub mod path;
pub mod portmap;
pub mod proxy;
pub mod relay;
pub mod relay_directory;
pub mod rendezvous;
pub mod sandbox;
pub mod secure;
mod stop;
pub mod transfer;
pub mod transport;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use totaldrop_crypto::cpace::Role;
use totaldrop_crypto::identity::DeviceKeys;
use totaldrop_proto::TransferCode;
use totaldrop_proto::wire::{Certificate, Hints};

pub use error::{Cause, Error, Result};
pub use stop::Stop;
pub use transfer::{
    MAX_TEXT, OfferSummary, PrePublishHook, ReceiveReport, SendReport, TEXT_FILE, check_destination,
};

/// Something worth telling the person while a transfer runs.
#[derive(Debug, Clone)]
pub enum Event {
    /// The code is ready and the sender waits for the receiver.
    Waiting,
    /// The secure session is up. Both sides show the same four words.
    Connected {
        /// The verification words (spec section 6).
        words: Vec<String>,
    },
    /// Bytes moved so far, of the total.
    Progress {
        /// Bytes done.
        done: u64,
        /// Bytes in total.
        total: u64,
    },
}

/// Receives [`Event`]s.
pub type Events = Arc<dyn Fn(Event) + Send + Sync>;

/// No events wanted.
pub fn no_events() -> Events {
    Arc::new(|_| {})
}

fn words(indices: [u16; 4]) -> Vec<String> {
    indices
        .iter()
        .map(|i| totaldrop_proto::english_word(*i).unwrap_or("?").to_owned())
        .collect()
}

fn progress_from(events: &Events) -> transfer::Progress {
    let events = events.clone();
    Arc::new(move |done, total| events(Event::Progress { done, total }))
}

/// How long the sender waits for the receiver's QUIC connection after the
/// mailbox phase. Note: when only the receiver uses a SOCKS5h proxy, a
/// non-proxied sender still uses this 30 s window while the receiver may take
/// up to [`PROXY_CONNECT_TIMEOUT`] (45 s).
const ACCEPT_TIMEOUT: Duration = Duration::from_secs(30);
/// Like [`ACCEPT_TIMEOUT`] when routing through a SOCKS5h proxy (such as Tor).
const PROXY_ACCEPT_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the receiver tries both directions before giving up.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Like [`CONNECT_TIMEOUT`] when routing through a SOCKS5h proxy (such as Tor).
const PROXY_CONNECT_TIMEOUT: Duration = Duration::from_secs(45);

/// How long `own_hints` waits for the router's port mapping once STUN
/// has answered (or when there is no STUN).
const MAPPING_GRACE: Duration = Duration::from_millis(300);

/// How this side can be reached, for its `HINTS`. With `relay_only` (or a
/// SOCKS5h `proxy`), no address at all (spec section 6, privacy mode).
/// Otherwise the local addresses, the public address the STUN server saw, if
/// it answered, and the port the router opened for us, if it did (#406).
async fn own_hints(
    socket: Option<&std::net::UdpSocket>,
    key: &transport::EndpointKey,
    paths: &PathOptions,
) -> Result<(Hints, Option<portmap::Mapping>)> {
    let mut hints = Hints {
        versions: pairing::VERSIONS.to_vec(),
        endpoint_key: key.public(),
        public: Vec::new(),
        local: Vec::new(),
        relay: paths.relay_url().map(str::to_owned),
    };
    if paths.effective_relay_only() {
        return Ok((hints, None));
    }
    let Some(socket) = socket else {
        return Ok((hints, None));
    };
    hints.local = transport::local_addresses(socket)?
        .into_iter()
        .map(totaldrop_proto::wire::Address)
        .collect();
    // The router is asked alongside STUN (#406). Once STUN is done the
    // mapping gets at most `MAPPING_GRACE` more, so a router that never
    // answers costs a fraction of a second, not `portmap::LIMIT`; a UPnP
    // gateway that has answered by then is waited for until the attempt
    // ends. A mapping that comes later is dropped, which releases it.
    let port = socket.local_addr()?.port();
    let asking = portmap::start(paths.gateway.clone(), port);
    let seen = if paths.stun.is_empty() {
        Vec::new()
    } else {
        relay::discover(socket, &paths.stun).await
    };
    let mapping = asking.wait(MAPPING_GRACE).await;
    for seen in seen
        .into_iter()
        .chain(mapping.as_ref().map(portmap::Mapping::external))
    {
        let hidden =
            matches!(seen.ip(), std::net::IpAddr::V6(ip) if !transport::announceable_v6(ip));
        if !hidden
            && !hints
                .local
                .iter()
                .chain(hints.public.iter())
                .any(|a| a.0 == seen)
        {
            hints.public.push(totaldrop_proto::wire::Address(seen));
        }
    }
    Ok((hints, mapping))
}

/// How a transfer may reach the other device.
#[derive(Debug, Clone)]
pub struct PathOptions {
    /// Relay URL; empty for none. When no direct path works, the transfer
    /// runs over the sender's relay, which a receiver uses only if it is
    /// this same relay.
    pub relay: String,
    /// STUN server (`host:port`) that tells this device its public address;
    /// empty for none.
    pub stun: String,
    /// Never connect directly and announce no address: everything goes
    /// through the relay (spec section 6, privacy mode).
    pub relay_only: bool,
    /// Router to ask for a forwarded port (PCP or NAT-PMP) while the
    /// transfer runs; never asked in privacy mode (#406).
    pub gateway: portmap::Gateway,
    /// Optional signal from the operating system (Android `ConnectivityManager`;
    /// Linux not yet, #32) that the active network changed, moving a direct
    /// connection onto the relay without waiting out [`path::FALLBACK_SILENCE`]
    /// (decision 0018, step 3).
    pub network_change: Option<path::NetworkChange>,
    /// Optional SOCKS5h proxy (for example Tor) for rendezvous and relay
    /// connections (spec section 6, #39). Automatically enforces relay-only
    /// mode (no STUN, no port mapping, no direct addresses, zero local DNS).
    pub proxy: Option<proxy::ProxyConfig>,
    /// Pad the `offer` to a multiple of 4 KiB and, when the receiver also
    /// supports it, zero-pad the final chunk of every entry up to the next
    /// power-of-two bucket (`64 KiB..1 MiB`, spec section 6, #39).
    pub pad_sizes: bool,
}

impl Default for PathOptions {
    fn default() -> Self {
        Self {
            relay: relay::DEFAULT_RELAY.into(),
            stun: relay::DEFAULT_STUN.into(),
            relay_only: false,
            gateway: portmap::Gateway::Auto,
            network_change: None,
            proxy: None,
            pad_sizes: false,
        }
    }
}

impl PathOptions {
    /// Whether direct paths are forbidden: either explicitly (`relay_only`) or
    /// automatically whenever a SOCKS5h `proxy` is active (#39).
    #[must_use]
    pub fn effective_relay_only(&self) -> bool {
        self.relay_only || self.proxy.is_some()
    }

    fn relay_url(&self) -> Option<&str> {
        (!self.relay.is_empty()).then_some(self.relay.as_str())
    }
}

/// A relay URL in a form two spellings of the same relay share: scheme and
/// host in lower case, the default port filled in, trailing `/` removed.
fn relay_identity(url: &str) -> Option<(String, String, u16, String)> {
    let uri: tokio_tungstenite::tungstenite::http::Uri = url.parse().ok()?;
    let scheme = uri.scheme_str()?.to_ascii_lowercase();
    // A port that is written but not a valid number (`:65536`, `host:`)
    // matches nothing, rather than falling back to the default.
    let host_port = uri.authority()?.as_str().rsplit('@').next()?;
    let written_port = host_port.rsplit(']').next()?.contains(':');
    if written_port && uri.port_u16().is_none() {
        return None;
    }
    let port = match (uri.port_u16(), scheme.as_str()) {
        (Some(p), _) => p,
        (None, "wss") => 443,
        (None, "ws") => 80,
        _ => return None,
    };
    let host = uri.host()?.to_ascii_lowercase();
    let path = uri
        .path_and_query()
        .map_or("", |p| p.as_str())
        .trim_end_matches('/')
        .to_owned();
    Some((scheme, host, port, path))
}

/// Whether two relay URLs name the same relay.
fn same_relay(a: &str, b: &str) -> bool {
    relay_identity(a).is_some_and(|x| relay_identity(b).is_some_and(|y| x == y))
}

/// The relay the receiver uses: the one the sender's `HINTS` name, but only
/// if it is a relay this side may use (`wss://`, or `ws://` on this
/// machine) and also this side's own relay setting. A receiver never
/// contacts a relay only the sender chose, so a sender cannot learn the
/// receiver's address by naming a relay it runs (#68); an empty setting
/// turns the relay off on this side too. In privacy mode there is no other
/// path, so a different relay is an error rather than a silent fallback.
///
/// The URL returned is this side's own spelling, so what is dialled always
/// comes from the local setting. With no path left at all (the sender
/// announced no address and uses another relay), it fails at once instead
/// of waiting out the connection timeout.
fn receiver_relay<'a>(hints: &Hints, own: &'a PathOptions) -> Result<Option<&'a str>> {
    let proxied = own.proxy.is_some();
    let relay = own.relay_url().filter(|mine| {
        relay::check_url_with_proxy(mine, proxied).is_ok()
            && hints
                .relay
                .as_deref()
                .is_some_and(|theirs| same_relay(theirs, mine))
    });
    if relay.is_none() {
        if own.effective_relay_only() && own.relay_url().is_none() {
            return Err(Error::Connect(
                crate::error::msg::PRIVACY_NEEDS_RELAY.into(),
            ));
        }
        if own.effective_relay_only() || peer_addresses(hints).is_empty() {
            return Err(Error::Connect(crate::error::msg::NO_SHARED_RELAY.into()));
        }
    }
    Ok(relay)
}

/// Whether the sender can already tell that the receiver will find no path:
/// the two relays differ and one side announces no address. The receiver
/// stops at once in that case; the sender says why instead of timing out.
fn sender_check(receiver: &Hints, own: &PathOptions) -> Result<()> {
    let same = shares_relay(receiver, own);
    let no_direct = own.effective_relay_only() || peer_addresses(receiver).is_empty();
    if !same && no_direct {
        return Err(Error::Connect(crate::error::msg::NO_SHARED_RELAY.into()));
    }
    Ok(())
}

/// Whether the receiver will use the sender's relay too, as
/// [`receiver_relay`] decides on its side. The receiver announces its own
/// setting as it is, so its `check_url` runs here on that spelling too.
fn shares_relay(receiver: &Hints, own: &PathOptions) -> bool {
    let proxied = own.proxy.is_some();
    match (own.relay_url(), receiver.relay.as_deref()) {
        (Some(mine), Some(theirs)) => {
            relay::check_url_with_proxy(mine, proxied).is_ok()
                && relay::check_url_with_proxy(theirs, proxied).is_ok()
                && same_relay(mine, theirs)
        }
        _ => false,
    }
}

/// The relay the sender links to: its own, and only when the receiver
/// will use it too ([`shares_relay`]). Otherwise the receiver never
/// arrives there, and a link would only show the relay this side's
/// address for nothing (#301).
fn sender_relay<'a>(receiver: &Hints, own: &'a PathOptions) -> Option<&'a str> {
    own.relay_url().filter(|_| shares_relay(receiver, own))
}

/// Start the relay link at `url`, if any, and say which paths to try.
fn paths_to(
    peer: &Hints,
    url: Option<&str>,
    relay_only: bool,
    own: &Arc<transport::EndpointKey>,
    pipes: path::RelayPipes,
    proxy: Option<proxy::ProxyConfig>,
) -> (transport::Paths, Option<relay::Link>) {
    let gate = relay::Gate::default();
    let link = url.map(|u| {
        relay::spawn_via(
            u.to_owned(),
            own.clone(),
            peer.endpoint_key,
            pipes,
            gate.clone(),
            proxy,
        )
    });
    let direct = if relay_only {
        Vec::new()
    } else {
        peer_addresses(peer)
    };
    (
        transport::Paths {
            direct,
            relay: link.is_some().then_some(gate),
            relay_only,
        },
        link,
    )
}

/// What keeps the relay at hand once a connection was chosen. Held only
/// to be dropped with the connection: a watch never runs without its link.
#[derive(Debug)]
enum Standby {
    /// No relay link is kept.
    Nothing,
    /// The connection goes through the relay on this link.
    Link { _link: relay::Link },
    /// A direct connection with its link parked, and the watch that moves
    /// it onto the link if the direct path goes quiet. The link is dropped
    /// first, as fields are dropped in order.
    Fallback {
        _link: relay::Link,
        _watch: path::Watch,
    },
}

/// What the chosen connection keeps of the relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// The connection goes through the relay: keep the link as it is.
    Link,
    /// A direct connection that can fall back: park the link and watch.
    Fallback,
    /// Nothing: close the link, if any.
    Nothing,
}

/// Decide [`Keep`] for a connection to `remote`. A direct connection can
/// move onto the relay only if this side has a link (`linked`) and both
/// sides use the same relay (`shared`); otherwise the other side never
/// arrives there, and moving would only lose a direct path that may come
/// back.
fn keep(remote: std::net::SocketAddr, linked: bool, shared: bool) -> Keep {
    if path::is_relay(remote) {
        Keep::Link
    } else if linked && shared {
        Keep::Fallback
    } else {
        Keep::Nothing
    }
}

/// Keep what the chosen connection `conn` may still need of the relay
/// (#185). A direct connection that can fall back keeps its link, parked:
/// a connection to the relay opened before the direct path won is closed
/// now, and the link connects again only if the watch moves the connection
/// onto the relay because its direct path went quiet.
fn standby(
    conn: &quinn::Connection,
    paths: &transport::Paths,
    link: Option<relay::Link>,
    fallback: &path::Fallback,
    shared: bool,
    network_change: Option<path::NetworkChange>,
) -> Standby {
    let gate = paths.relay.clone();
    match (
        keep(conn.remote_address(), link.is_some(), shared),
        link,
        gate,
    ) {
        (Keep::Link, Some(link), _) => {
            if let Some(change) = &network_change {
                link.reconnect_on(change);
            }
            Standby::Link { _link: link }
        }
        (Keep::Fallback, Some(link), Some(gate)) => {
            link.park(fallback);
            if let Some(change) = &network_change {
                link.reconnect_on(change);
            }
            let watch = path::Watch::spawn_with(
                fallback,
                conn.clone(),
                gate,
                path::FALLBACK_SILENCE,
                network_change,
            );
            Standby::Fallback {
                _link: link,
                _watch: watch,
            }
        }
        _ => Standby::Nothing,
    }
}

/// Options for sending.
#[derive(Debug, Clone)]
pub struct SendOptions {
    /// Rendezvous server URL.
    pub server: String,
    /// Secret words in the code: 2 (default) or 3.
    pub words: usize,
    /// Relay and privacy settings.
    pub paths: PathOptions,
}

impl Default for SendOptions {
    fn default() -> Self {
        Self {
            server: rendezvous::DEFAULT_SERVER.into(),
            words: 2,
            paths: PathOptions::default(),
        }
    }
}

/// A send that has a code and waits for the receiver.
pub struct PreparedSend {
    mailbox: rendezvous::Mailbox,
    code: TransferCode,
    mailbox_id: [u8; 16],
    keys: DeviceKeys,
    entries: Vec<transfer::SourceEntry>,
    skipped: usize,
    paths: PathOptions,
    text: bool,
}

impl core::fmt::Debug for PreparedSend {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PreparedSend").finish_non_exhaustive()
    }
}

/// Reject transfers that exceed the hosted `relay.totaldrop.app` cap
/// ([`totaldrop_proto::limits::HOSTED_RELAY_MAX_BYTES`]) when the transfer
/// cannot use a direct path (ADR 0027). Direct peer-to-peer transfers and
/// custom self-hosted `--relay` servers are never blocked.
fn check_hosted_relay_limit(entries: &[transfer::SourceEntry], own: &PathOptions) -> Result<()> {
    if !own.relay_url().is_some_and(relay::is_hosted_relay) {
        return Ok(());
    }
    let sizes = entries
        .iter()
        .filter(|e| e.entry.kind == totaldrop_proto::wire::EntryKind::File)
        .map(|e| e.entry.size);
    let bytes = totaldrop_proto::estimated_wire_bytes(sizes).unwrap_or(u64::MAX);
    let limit = totaldrop_proto::limits::HOSTED_RELAY_MAX_BYTES;
    if bytes > limit {
        return Err(Error::RelayLimitExceeded { bytes, limit });
    }
    Ok(())
}

/// Enforce [`check_hosted_relay_limit`] once `sender_connection` completes on
/// the shared relay peer, covering NAT setups where unreachable direct
/// addresses bypassed the upfront `no_direct` check (ADR 0027, #751).
fn check_post_connect_relay_limit(
    remote: std::net::SocketAddr,
    shared_relay: bool,
    entries: &[transfer::SourceEntry],
    own: &PathOptions,
) -> Result<()> {
    if path::is_relay(remote) && shared_relay {
        check_hosted_relay_limit(entries, own)?;
    }
    Ok(())
}

type ScanOutput = Result<(Vec<transfer::SourceEntry>, usize)>;

struct ScanCleanupGuard {
    stop: Stop,
    handle: Option<tokio::task::JoinHandle<ScanOutput>>,
}

impl ScanCleanupGuard {
    async fn finish(&mut self) -> ScanOutput {
        let Some(handle) = self.handle.as_mut() else {
            return Err(Error::Protocol("scan task failed"));
        };
        let result = handle.await;
        self.handle = None;
        result.map_err(|_| Error::Protocol("scan task failed"))?
    }
}

impl Drop for ScanCleanupGuard {
    fn drop(&mut self) {
        if self.handle.take().is_some() {
            self.stop.stop();
        }
    }
}

/// Early-stage hosted relay byte cap (`2 GiB`, `docs/protocol-v0.1-notes.md`
/// item 31, #39) enforced up front before sending a padded transfer over the
/// default hosted relay so a folder of many small files fails fast instead of
/// wasting gigabytes of bandwidth (broader transfer size limits are tracked
/// separately in #753).
const HOSTED_PADDED_RELAY_CAP: u64 = 2 * 1024 * 1024 * 1024;
/// Fixed framing allowance (manifest, handshakes, QUIC/WebSocket headers) added
/// on top of the +10% transport/AEAD overhead factor
/// (`docs/protocol-v0.1-notes.md` item 31).
const PADDED_WIRE_FIXED_OVERHEAD: u64 = 64 * 1024;

/// Conservative upper bound on the ciphertext bytes a padded transfer will
/// emit on the wire (`64 KiB..1 MiB` power-of-two final-chunk buckets plus
/// `+10% + 64 KiB` QUIC/AEAD/WebSocket overhead).
fn estimated_padded_wire_bytes(entries: &[transfer::SourceEntry]) -> u64 {
    let chunk_size = totaldrop_proto::limits::CHUNK_SIZE;
    let mut padded_payload = 0u64;
    for src in entries {
        if src.entry.kind != totaldrop_proto::wire::EntryKind::File {
            continue;
        }
        let size = src.entry.size;
        let full_chunks = size / chunk_size;
        let rem = size % chunk_size;
        let full_bytes = full_chunks.saturating_mul(chunk_size);
        // Empty files still send one final chunk; exact multiples of CHUNK_SIZE
        // have their last chunk already counted in `full_chunks` (1 MiB bucket).
        let last_bytes = if size == 0 || rem > 0 {
            totaldrop_proto::wire::padded_chunk_len(rem) as u64
        } else {
            0
        };
        padded_payload = padded_payload
            .saturating_add(full_bytes)
            .saturating_add(last_bytes);
    }
    padded_payload
        .saturating_add(padded_payload.div_ceil(10))
        .saturating_add(PADDED_WIRE_FIXED_OVERHEAD)
}

fn check_padded_hosted_relay_cap(
    entries: &[transfer::SourceEntry],
    paths: &PathOptions,
    relay_only: bool,
) -> Result<()> {
    if !paths.pad_sizes || !relay_only {
        return Ok(());
    }
    let Some(relay) = paths.relay_url() else {
        return Ok(());
    };
    if !same_relay(relay, relay::DEFAULT_RELAY) {
        return Ok(());
    }
    let estimated = estimated_padded_wire_bytes(entries);
    if estimated > HOSTED_PADDED_RELAY_CAP {
        return Err(Error::Connect(format!(
            "relay limit exceeded: padded transfer ({estimated} bytes) exceeds 2 GiB hosted relay cap"
        )));
    }
    Ok(())
}

fn check_selected_padded_hosted_relay_cap(
    entries: &[transfer::SourceEntry],
    paths: &PathOptions,
    remote_addr: std::net::SocketAddr,
) -> Result<()> {
    check_padded_hosted_relay_cap(entries, paths, path::is_relay(remote_addr))
}

impl PreparedSend {
    /// Scan and hash `paths`, reserve a nameplate and make a code.
    pub async fn new(opts: &SendOptions, paths: Vec<PathBuf>) -> Result<Self> {
        Self::new_with(opts, paths, &Stop::new()).await
    }

    /// Like [`PreparedSend::new`], honoring `stop` while scanning files and
    /// claiming a mailbox.
    ///
    /// Scanning runs on a blocking worker and is awaited until it exits rather
    /// than detached; a cleanup guard is held for [`Stop::wait_cleanup`] for
    /// the lifetime of the scan.
    ///
    /// Dropping or aborting this future during the scan calls [`Stop::stop`] on
    /// `stop`, which is final (that `Stop` handle cannot be reused for a retry).
    /// After a stop, both `new_with` and [`Stop::wait_cleanup`] wait without a
    /// limit if a filesystem read hangs; callers should apply their own timeout
    /// (`wait_cleanup` is cancel-safe and may be called again).
    pub async fn new_with(opts: &SendOptions, paths: Vec<PathBuf>, stop: &Stop) -> Result<Self> {
        Self::prepare_with_scan(opts, stop, move |scan_stop| {
            transfer::scan_with(&paths, &scan_stop)
        })
        .await
    }

    async fn prepare_with_scan<F>(opts: &SendOptions, stop: &Stop, scan_fn: F) -> Result<Self>
    where
        F: FnOnce(Stop) -> ScanOutput + Send + 'static,
    {
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        let cleanup_guard = stop.begin_cleanup();
        let scan_stop = stop.clone();
        let mut guard = ScanCleanupGuard {
            stop: stop.clone(),
            handle: Some(tokio::task::spawn_blocking(move || {
                let _cleanup = cleanup_guard;
                scan_fn(scan_stop)
            })),
        };
        let scanned = guard.finish().await;
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        let (entries, skipped) = scanned?;
        if opts.paths.relay_only {
            check_hosted_relay_limit(&entries, &opts.paths)?;
        }
        let prepared = tokio::select! {
            biased;
            () = stop.stopped() => return Err(Error::Stopped),
            res = Self::ready(opts, entries, skipped, false) => res?,
        };
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        Ok(prepared)
    }

    /// Like [`PreparedSend::new`], for a text (#313): the receiver shows it
    /// instead of saving it. A receiver that does not know texts saves it
    /// as a file called `name`, which should end in `.txt`. At most
    /// [`MAX_TEXT`] bytes.
    pub async fn text(opts: &SendOptions, text: &str, name: &str) -> Result<Self> {
        let entry = transfer::text_entry(text, name)?;
        let entries = vec![entry];
        if opts.paths.relay_only {
            check_hosted_relay_limit(&entries, &opts.paths)?;
        }
        Self::ready(opts, entries, 0, true).await
    }

    async fn ready(
        opts: &SendOptions,
        entries: Vec<transfer::SourceEntry>,
        skipped: usize,
        text: bool,
    ) -> Result<Self> {
        check_padded_hosted_relay_cap(&entries, &opts.paths, opts.paths.effective_relay_only())?;
        let keys = DeviceKeys::generate()?;
        let proxy = opts.paths.proxy.as_ref();
        let allocation = rendezvous::allocate_via(&opts.server, proxy).await?;
        let nameplate = allocation.nameplate;
        let code = TransferCode::generate(nameplate, opts.words).map_err(Error::Code)?;
        let mailbox =
            rendezvous::Mailbox::claim_via(&opts.server, nameplate, Some(&allocation), proxy)
                .await?;
        let mailbox_id = mailbox.id;
        Ok(Self {
            mailbox,
            code,
            mailbox_id,
            keys,
            entries,
            skipped,
            paths: opts.paths.clone(),
            text,
        })
    }

    /// The code to give the receiver.
    pub fn code(&self) -> &TransferCode {
        &self.code
    }

    /// Symbolic links and special files that will not be sent.
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// Number of entries and total bytes that will be offered.
    pub fn totals(&self) -> (usize, u64) {
        (
            self.entries.len(),
            self.entries.iter().map(|e| e.entry.size).sum(),
        )
    }

    /// Update the router gateway used when [`PreparedSend::run`] or
    /// [`PreparedSend::run_with`] starts, in case the active network changed
    /// while files were being scanned (#406). Ignored in privacy mode.
    pub fn set_gateway(&mut self, gateway: portmap::Gateway) {
        if !self.paths.relay_only {
            self.paths.gateway = gateway;
        }
    }

    /// Wait for the receiver and send.
    pub async fn run(self, events: Events) -> Result<SendReport> {
        self.run_with(events, Stop::new()).await
    }

    /// Like [`PreparedSend::run`], until `stop` is stopped. Before the
    /// secure session is up, stopping just leaves; after it, the receiver is
    /// told and the transfer ends with [`Error::Stopped`].
    pub async fn run_with(self, events: Events, stop: Stop) -> Result<SendReport> {
        events(Event::Waiting);
        let setup = async {
            let socket = if self.paths.effective_relay_only() {
                None
            } else {
                Some(transport::bind_socket()?)
            };
            let endpoint_key = Arc::new(transport::EndpointKey::generate()?);
            let (hints, mapping) = own_hints(socket.as_ref(), &endpoint_key, &self.paths).await?;
            let paired = pairing::exchange(
                self.mailbox,
                Role::Initiator,
                &self.code,
                self.mailbox_id,
                &self.keys,
                &hints,
            )
            .await?;
            sender_check(&paired.hints, &self.paths)?;
            // Only enforce the hosted relay cap pre-flight when direct P2P is
            // ruled out on both sides (either effective `--relay-only` or neither
            // side announced any dialable direct address). If the sender itself has
            // dialable addresses, the receiver can still dial directly.
            let no_direct = self.paths.effective_relay_only()
                || (peer_addresses(&paired.hints).is_empty() && peer_addresses(&hints).is_empty());
            if no_direct && shares_relay(&paired.hints, &self.paths) {
                check_hosted_relay_limit(&self.entries, &self.paths)?;
                check_padded_hosted_relay_cap(&self.entries, &self.paths, true)?;
            }

            let (endpoint, pipes, fallback) = match socket {
                Some(socket) => {
                    transport::endpoint(socket, &endpoint_key, &paired.hints.endpoint_key)?
                }
                None => transport::endpoint_relay_only(&endpoint_key, &paired.hints.endpoint_key)?,
            };
            // The sender's own relay carries the transfer when nothing else
            // works, if the receiver uses it too.
            let (paths, link) = paths_to(
                &paired.hints,
                sender_relay(&paired.hints, &self.paths),
                self.paths.effective_relay_only(),
                &endpoint_key,
                pipes,
                self.paths.proxy.clone(),
            );
            let accept_timeout = if self.paths.proxy.is_some() {
                PROXY_ACCEPT_TIMEOUT
            } else {
                ACCEPT_TIMEOUT
            };
            let (conn, send, recv) =
                transport::sender_connection(&endpoint, &paths, accept_timeout).await?;
            if let Err(err) = check_selected_padded_hosted_relay_cap(
                &self.entries,
                &self.paths,
                conn.remote_address(),
            ) {
                conn.close(0u32.into(), b"failed");
                return Err(err);
            }
            fallback.watch_closing(conn.remote_address());
            // The receiver meets us on the relay only if it is also its own.
            let shared = shares_relay(&paired.hints, &self.paths);
            // If direct addresses were announced (e.g. unreachable LAN IPs
            // behind NAT) and the connection still landed on the hosted relay,
            // enforce the 2 GiB cap before sending payload (ADR 0027, #751).
            check_post_connect_relay_limit(
                conn.remote_address(),
                shared,
                &self.entries,
                &self.paths,
            )?;
            let _link = standby(
                &conn,
                &paths,
                link,
                &fallback,
                shared,
                self.paths.network_change.clone(),
            );
            let chan = secure::handshake_on(
                send,
                recv,
                secure::HandshakeInput {
                    keys: &self.keys,
                    peer: &paired.peer,
                    psk: paired.psk,
                    mailbox_id: paired.mailbox_id,
                },
                false,
            )
            .await?;
            Ok::<_, Error>((endpoint, conn, chan, _link, fallback, mapping))
        };
        // A session that is already up wins over a stop at the same moment:
        // send_files then sees the stop and tells the receiver.
        // The router keeps the port open until the transfer ends.
        let (endpoint, conn, chan, link, fallback, _mapping) = tokio::select! {
            biased;
            r = setup => r?,
            () = stop.stopped() => return Err(Error::Stopped),
        };
        events(Event::Connected {
            words: words(chan.verification),
        });
        let report = transfer::send_files_on(
            &conn,
            chan,
            &self.keys,
            self.entries,
            self.text,
            self.paths.pad_sizes,
            progress_from(&events),
            &stop,
            Some(&fallback),
        )
        .await;
        let drained = transfer::peer_closed(&conn);
        if report.is_err() && !drained {
            // Free the connection at once instead of waiting for it to idle.
            conn.close(0u32.into(), b"failed");
        }
        linger_or_wait(
            endpoint,
            link,
            &fallback,
            drained,
            close_wait_limit(&report, Duration::from_secs(5)),
        )
        .await;
        report
    }
}

/// How long an exiting process ([`portmap::released`]) waits for a lingering
/// stop endpoint to answer at least one post-drain packet before dropping its
/// socket and relay link (#512, #555).
const POST_DRAIN_WAIT: Duration = Duration::from_millis(500);

/// How long an endpoint whose stop notice went unacknowledged stays behind in
/// the background so a peer whose probe timeout backed off further still gets
/// `CONNECTION_CLOSE` in long-lived app processes (#512). Returning before
/// this wait keeps Android and Linux stop UI transitions immediate; if the
/// process exits meanwhile ([`portmap::released`], #433), the task wakes early
/// and bounds its remaining wait to [`POST_DRAIN_WAIT`] so a relay link is not
/// held open for the full 3 seconds (#555).
const STOP_LINGER: Duration = Duration::from_secs(3);

/// Wait up to `idle_wait` for `endpoint` to finish closing, unless the peer
/// already closed the connection (`drained`): then the endpoint is only in
/// QUIC's passive `3 * PTO` draining state and needs no outgoing packet,
/// whereas when `drained` is `false` the endpoint and relay link must stay
/// alive to transmit `CONNECTION_CLOSE` (#359, #512, #675). When `fallback`
/// armed post-close replay, hand `(endpoint, link)` to a background linger
/// task instead of delaying the caller.
async fn linger_or_wait(
    endpoint: quinn::Endpoint,
    link: Standby,
    fallback: &path::Fallback,
    drained: bool,
    idle_wait: Duration,
) {
    if !drained {
        let _ = tokio::time::timeout(idle_wait, endpoint.wait_idle()).await;
    }
    if fallback.lingers() {
        spawn_stop_linger((endpoint, link), fallback.clone());
    }
}

/// Where the other side said it can be reached, each address once and in
/// canonical form (#403). Left out: addresses no one can dial (unspecified,
/// or IPv6 link-local, which needs an interface scope `HINTS` do not carry),
/// broadcast and multicast addresses (#450),
/// and IPv6 addresses this device would dial from a source it never
/// announces itself (see [`transport::dialable`]).
fn peer_addresses(hints: &Hints) -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = Vec::new();
    for a in hints.local.iter().chain(hints.public.iter()) {
        let a = path::canonical(a.0);
        if !out.contains(&a) && transport::dialable(a) {
            out.push(a);
        }
    }
    out
}

/// Options for receiving.
#[derive(Debug, Clone)]
pub struct ReceiveOptions {
    /// Rendezvous server URL.
    pub server: String,
    /// Relay and privacy settings. The sender's relay is used only when it
    /// is also the relay set here (the case of scheme and host, a default
    /// port and a trailing `/` aside).
    pub paths: PathOptions,
}

impl Default for ReceiveOptions {
    fn default() -> Self {
        Self {
            server: rendezvous::DEFAULT_SERVER.into(),
            paths: PathOptions::default(),
        }
    }
}

/// An offer that arrived and waits for a decision.
pub struct IncomingOffer {
    endpoint: quinn::Endpoint,
    conn: quinn::Connection,
    chan: secure::SecureChannel,
    offer: transfer::VerifiedOffer,
    words: Vec<String>,
    _peer: Certificate,
    _link: Standby,
    fallback: path::Fallback,
    _mapping: Option<portmap::Mapping>,
}

impl core::fmt::Debug for IncomingOffer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("IncomingOffer")
            .field("summary", &self.offer.summary)
            .finish_non_exhaustive()
    }
}

impl IncomingOffer {
    /// Like [`IncomingOffer::connect`], until `stop` is stopped. A stop while
    /// connecting just leaves; if the offer arrives as the stop lands, the
    /// sender is told.
    pub async fn connect_with(opts: &ReceiveOptions, code: &str, stop: &Stop) -> Result<Self> {
        let offer = tokio::select! {
            biased;
            r = Self::connect(opts, code) => r?,
            () = stop.stopped() => return Err(Error::Stopped),
        };
        if stop.is_stopped() {
            return Err(offer.stop().await);
        }
        Ok(offer)
    }

    /// Tell the sender this side stopped and close; returns
    /// [`Error::Stopped`]. For a person who leaves while the offer is shown.
    pub async fn stop(mut self) -> Error {
        let id = self.offer.transfer_id();
        let e = transfer::tell_stopped(
            &self.conn,
            Some(&self.fallback),
            &mut self.chan.sealer,
            &mut self.chan.send,
            id,
        )
        .await;
        linger_or_wait(
            self.endpoint,
            self._link,
            &self.fallback,
            transfer::peer_closed(&self.conn),
            STOP_CLOSE_WAIT,
        )
        .await;
        e
    }

    /// Use `code` to connect to the sender and receive its offer.
    pub async fn connect(opts: &ReceiveOptions, code: &str) -> Result<Self> {
        let code = TransferCode::parse(code).map_err(Error::Code)?;
        let keys = DeviceKeys::generate()?;
        let mailbox = rendezvous::Mailbox::claim_via(
            &opts.server,
            code.nameplate(),
            None,
            opts.paths.proxy.as_ref(),
        )
        .await?;
        let mailbox_id = mailbox.id;
        let socket = if opts.paths.effective_relay_only() {
            None
        } else {
            Some(transport::bind_socket()?)
        };
        let endpoint_key = Arc::new(transport::EndpointKey::generate()?);
        let (hints, mapping) = own_hints(socket.as_ref(), &endpoint_key, &opts.paths).await?;
        let paired =
            pairing::exchange(mailbox, Role::Responder, &code, mailbox_id, &keys, &hints).await?;
        // Both sides meet on the sender's relay, if it is also ours (spec
        // section 6).
        let relay = receiver_relay(&paired.hints, &opts.paths)?;

        let (endpoint, pipes, fallback) = match socket {
            Some(socket) => transport::endpoint(socket, &endpoint_key, &paired.hints.endpoint_key)?,
            None => transport::endpoint_relay_only(&endpoint_key, &paired.hints.endpoint_key)?,
        };
        let (paths, link) = paths_to(
            &paired.hints,
            relay,
            opts.paths.effective_relay_only(),
            &endpoint_key,
            pipes,
            opts.paths.proxy.clone(),
        );
        let connect_timeout = if opts.paths.proxy.is_some() {
            PROXY_CONNECT_TIMEOUT
        } else {
            CONNECT_TIMEOUT
        };
        let conn = transport::receiver_connection(&endpoint, &paths, connect_timeout).await?;
        fallback.watch_closing(conn.remote_address());
        // `relay` is set only when it is the sender's relay too.
        let link = standby(
            &conn,
            &paths,
            link,
            &fallback,
            relay.is_some(),
            opts.paths.network_change.clone(),
        );
        let mut chan = secure::handshake(
            &conn,
            secure::HandshakeInput {
                keys: &keys,
                peer: &paired.peer,
                psk: paired.psk,
                mailbox_id: paired.mailbox_id,
            },
            true,
        )
        .await?;
        let offer = transfer::receive_offer(&mut chan, &paired.peer).await?;
        let words = words(chan.verification);
        Ok(Self {
            endpoint,
            conn,
            chan,
            offer,
            words,
            _peer: paired.peer.clone(),
            _link: link,
            fallback,
            _mapping: mapping,
        })
    }

    /// What is offered.
    pub fn summary(&self) -> &OfferSummary {
        &self.offer.summary
    }

    /// The four verification words; the sender sees the same.
    pub fn words(&self) -> &[String] {
        &self.words
    }

    /// Waits until the sender closes or loses the QUIC connection while this
    /// offer is awaiting a local accept or decline decision.
    ///
    /// Cancel-safe: dropping this future does not disturb the control stream
    /// or the connection.
    pub async fn closed(&self) -> Error {
        Error::from(self.conn.closed().await)
    }

    /// Accept and write everything beneath `dest`.
    pub async fn accept(self, dest: &Path, events: Events) -> Result<ReceiveReport> {
        self.accept_with(dest, events, &Stop::new()).await
    }

    /// Like [`IncomingOffer::accept`], until `stop` is stopped: then the
    /// sender is told, partial files are removed and the transfer ends with
    /// [`Error::Stopped`]. Files already placed stay.
    pub async fn accept_with(
        self,
        dest: &Path,
        events: Events,
        stop: &Stop,
    ) -> Result<ReceiveReport> {
        self.accept_with_hook(dest, events, stop, None).await
    }

    /// Like [`IncomingOffer::accept_with`], invoking `pre_publish` on each
    /// newly created destination directory and each verified staged `.part`
    /// file before it is published at its final path.
    ///
    /// Returning an error from `pre_publish` fails closed with [`Error::Io`]
    /// without publishing the file and cleans up unplaced partials and empty
    /// created directories. [`ReceiveReport::placed`] contains the actual
    /// placed paths (preserving `dest` spelling) and excludes failed files and
    /// directories whose inner files all failed.
    pub async fn accept_with_hook(
        self,
        dest: &Path,
        events: Events,
        stop: &Stop,
        pre_publish: Option<PrePublishHook>,
    ) -> Result<ReceiveReport> {
        let report = transfer::accept_on_with_hook(
            &self.conn,
            self.chan,
            self.offer,
            dest,
            progress_from(&events),
            stop,
            Some(&self.fallback),
            pre_publish,
        )
        .await;
        let drained = transfer::peer_closed(&self.conn);
        if !drained {
            self.conn.close(0u32.into(), b"done");
        }
        linger_or_wait(
            self.endpoint,
            self._link,
            &self.fallback,
            drained,
            close_wait_limit(&report, Duration::from_secs(2)),
        )
        .await;
        report
    }

    /// Accept a text offer ([`OfferSummary::text`]) and keep it in memory:
    /// nothing is written to disk. The text is in [`ReceiveReport::text`];
    /// a text that fails its hash or is not UTF-8 is counted as failed.
    pub async fn accept_text(self) -> Result<ReceiveReport> {
        self.accept_text_with(&Stop::new()).await
    }

    /// Like [`IncomingOffer::accept_text`], until `stop` is stopped.
    pub async fn accept_text_with(self, stop: &Stop) -> Result<ReceiveReport> {
        let report = transfer::accept_text_on(
            &self.conn,
            self.chan,
            self.offer,
            stop,
            Some(&self.fallback),
        )
        .await;
        let drained = transfer::peer_closed(&self.conn);
        if !drained {
            self.conn.close(0u32.into(), b"done");
        }
        linger_or_wait(
            self.endpoint,
            self._link,
            &self.fallback,
            drained,
            close_wait_limit(&report, Duration::from_secs(2)),
        )
        .await;
        report
    }

    /// Decline the offer.
    pub async fn decline(mut self) -> Result<()> {
        transfer::decline(&mut self.chan, &self.offer).await?;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.conn.closed()).await;
        self.conn.close(0u32.into(), b"declined");
        Ok(())
    }
}

/// How long [`linger_or_wait`] keeps an actively closing endpoint alive after
/// [`Error::Stopped`] when the peer did not already close during
/// `tell_stopped`'s `STOP_NOTICE` wait (#654). Long enough for the locally
/// generated `CONNECTION_CLOSE` datagram to leave the socket or relay link
/// (#512) without stacking another full 2 s–5 s drain timeout on top of
/// `STOP_NOTICE`.
const STOP_CLOSE_WAIT: Duration = Duration::from_millis(350);

/// Drain limit for [`linger_or_wait`]: uses [`STOP_CLOSE_WAIT`] after an
/// explicit [`Error::Stopped`] (where `tell_stopped` already ran its own
/// `STOP_NOTICE` wait and closed the connection), and `normal` otherwise (#654).
fn close_wait_limit<T>(report: &Result<T>, normal: Duration) -> Duration {
    if matches!(report, Err(Error::Stopped)) {
        STOP_CLOSE_WAIT
    } else {
        normal
    }
}

#[derive(Default)]
struct LingerSlot {
    exiting_flag: std::sync::atomic::AtomicBool,
    exiting: tokio::sync::Notify,
    done_flag: std::sync::atomic::AtomicBool,
    done: tokio::sync::Notify,
}

type LingerSlots = std::sync::Mutex<Vec<std::sync::Weak<LingerSlot>>>;

static LINGERING: LingerSlots = std::sync::Mutex::new(Vec::new());

fn spawn_stop_linger<K: Send + 'static>(keep: K, fallback: path::Fallback) {
    spawn_stop_linger_in(&LINGERING, keep, fallback);
}

fn spawn_stop_linger_in<K: Send + 'static>(slots: &LingerSlots, keep: K, fallback: path::Fallback) {
    struct DoneGuard(Arc<LingerSlot>);
    impl Drop for DoneGuard {
        fn drop(&mut self) {
            self.0
                .done_flag
                .store(true, std::sync::atomic::Ordering::Release);
            self.0.done.notify_waiters();
        }
    }

    let start = tokio::time::Instant::now();
    let deadline = start.checked_add(STOP_LINGER).unwrap_or(start);
    let slot = Arc::new(LingerSlot::default());
    if let Ok(mut list) = slots.lock() {
        list.retain(|w| {
            w.upgrade()
                .is_some_and(|s| !s.done_flag.load(std::sync::atomic::Ordering::Acquire))
        });
        list.push(Arc::downgrade(&slot));
    }
    let guard = DoneGuard(slot.clone());
    tokio::spawn(async move {
        let _done = guard;
        let keep = keep;
        let notified = slot.exiting.notified();
        tokio::pin!(notified);
        // Register before checking, so an exit signal in between is not missed.
        notified.as_mut().enable();
        if !slot.exiting_flag.load(std::sync::atomic::Ordering::Acquire) {
            tokio::select! {
                () = tokio::time::sleep_until(deadline) => {
                    drop(keep);
                    return;
                }
                () = notified => {}
            }
        }
        let now = tokio::time::Instant::now();
        let grace = now
            .checked_add(POST_DRAIN_WAIT)
            .unwrap_or(now)
            .min(deadline);
        let _ = tokio::time::timeout_at(grace, fallback.answered()).await;
        drop(keep);
    });
}

/// Wake any detached `STOP_LINGER` tasks on process shutdown
/// ([`portmap::released`], #433, #555) so each bounds its remaining wait to
/// [`POST_DRAIN_WAIT`] (clamped to its original [`STOP_LINGER`] deadline, or
/// returning at once when a post-drain packet has already been answered) and
/// drops `(endpoint, link)` cleanly instead of holding a relay link open for
/// [`STOP_LINGER`].
pub(crate) async fn finish_lingering_stops() {
    finish_lingering_stops_in(&LINGERING).await;
}

async fn finish_lingering_stops_in(slots: &LingerSlots) {
    let active: Vec<Arc<LingerSlot>> = match slots.lock() {
        Ok(mut list) => {
            let mut active = Vec::with_capacity(list.len());
            list.retain(|w| match w.upgrade() {
                Some(s) if !s.done_flag.load(std::sync::atomic::Ordering::Acquire) => {
                    active.push(s);
                    true
                }
                _ => false,
            });
            active
        }
        Err(_) => return,
    };
    for slot in &active {
        slot.exiting_flag
            .store(true, std::sync::atomic::Ordering::Release);
        slot.exiting.notify_waiters();
    }
    for slot in active {
        loop {
            let notified = slot.done.notified();
            tokio::pin!(notified);
            // Register before checking, so a completion in between is not missed.
            notified.as_mut().enable();
            if slot.done_flag.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            notified.await;
        }
    }
    if let Ok(mut list) = slots.lock() {
        list.retain(|w| {
            w.upgrade()
                .is_some_and(|s| !s.done_flag.load(std::sync::atomic::Ordering::Acquire))
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn stop_linger_does_not_delay_caller_and_closes_on_release() {
        struct TrackDrop(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for TrackDrop {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }

        let make_fb = || {
            let peer: SocketAddr = "192.0.2.50:5000".parse().unwrap();
            let tokens = path::ResetTokens::new().unwrap();
            let (tx, _rx) = tokio::sync::mpsc::channel(1);
            let fb = path::Fallback::with_reset_tokens(tx, Some(tokens));
            fb.arm_closing(peer);
            assert!(fb.lingers());
            fb
        };

        let slots = LingerSlots::new(Vec::new());
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let start = tokio::time::Instant::now();
        spawn_stop_linger_in(&slots, TrackDrop(dropped.clone()), make_fb());
        // Spawning the linger task adds zero inline wait for Android/Linux UI.
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert!(!dropped.load(std::sync::atomic::Ordering::SeqCst));

        // Concurrent `finish_lingering_stops_in` callers both observe active
        // slots until `keep` is dropped at `POST_DRAIN_WAIT` (500 ms).
        tokio::join!(
            finish_lingering_stops_in(&slots),
            finish_lingering_stops_in(&slots),
        );
        assert!(dropped.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(start.elapsed(), POST_DRAIN_WAIT);

        // Waking near the end of `STOP_LINGER` (e.g. at 2.9 s) clamps the
        // shutdown grace to the original 3.0 s deadline instead of extending
        // total lifetime to 3.4 s.
        let late_dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let late_start = tokio::time::Instant::now();
        spawn_stop_linger_in(&slots, TrackDrop(late_dropped.clone()), make_fb());
        tokio::time::sleep(Duration::from_millis(2900)).await;
        assert!(!late_dropped.load(std::sync::atomic::Ordering::SeqCst));
        finish_lingering_stops_in(&slots).await;
        assert!(late_dropped.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(late_start.elapsed(), STOP_LINGER);
    }

    #[test]
    fn finish_lingering_stops_does_not_lose_concurrent_wakeup() {
        let rt_main = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let slots = LingerSlots::new(Vec::new());
        for _ in 0..200 {
            let slot = Arc::new(LingerSlot::default());
            slots.lock().unwrap().push(Arc::downgrade(&slot));
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let worker_slot = Arc::clone(&slot);
            let worker_barrier = Arc::clone(&barrier);
            let worker = std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .unwrap();
                rt.block_on(async move {
                    let notified = worker_slot.exiting.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    worker_barrier.wait();
                    if !worker_slot
                        .exiting_flag
                        .load(std::sync::atomic::Ordering::Acquire)
                    {
                        notified.await;
                    }
                    worker_slot
                        .done_flag
                        .store(true, std::sync::atomic::Ordering::Release);
                    worker_slot.done.notify_waiters();
                });
            });
            barrier.wait();
            rt_main.block_on(async {
                tokio::time::timeout(Duration::from_secs(2), finish_lingering_stops_in(&slots))
                    .await
                    .expect("finish_lingering_stops_in lost a done/exiting notify_waiters() wakeup")
            });
            worker.join().unwrap();
        }
    }

    fn hints(relay: Option<&str>) -> Hints {
        Hints {
            versions: pairing::VERSIONS.to_vec(),
            endpoint_key: [7; 32],
            public: Vec::new(),
            local: Vec::new(),
            relay: relay.map(str::to_owned),
        }
    }

    fn options(relay: &str, relay_only: bool) -> PathOptions {
        PathOptions {
            relay: relay.into(),
            relay_only,
            ..PathOptions::default()
        }
    }

    fn with_address(mut h: Hints) -> Hints {
        h.local = vec![totaldrop_proto::wire::Address(SocketAddr::from((
            [192, 168, 1, 2],
            4000,
        )))];
        h
    }

    /// Which connections keep the relay, and how (#185 review). A
    /// connection through the relay keeps its link; a direct one falls back
    /// only with a link and a relay both sides use; otherwise the link
    /// goes.
    #[test]
    fn what_a_chosen_connection_keeps_of_the_relay() {
        let direct = std::net::SocketAddr::from(([192, 0, 2, 1], 4000));
        assert_eq!(keep(path::RELAY_PEER, true, true), Keep::Link);
        assert_eq!(keep(path::RELAY_PEER, true, false), Keep::Link);
        // On a dual-stack socket QUIC reports the stand-in mapped (#403).
        let mapped = path::in_family(path::RELAY_PEER, true);
        assert_eq!(keep(mapped, true, false), Keep::Link);
        assert_eq!(
            keep(path::in_family(direct, true), true, true),
            Keep::Fallback
        );
        assert_eq!(keep(direct, true, true), Keep::Fallback);
        assert_eq!(keep(direct, true, false), Keep::Nothing);
        assert_eq!(keep(direct, false, true), Keep::Nothing);
    }

    /// #403: the other side's addresses are dialled once each, in
    /// canonical form, and never at addresses no one can dial.
    #[test]
    fn peer_addresses_are_deduplicated_and_dialable() {
        use std::net::Ipv6Addr;
        let addr = |a: SocketAddr| totaldrop_proto::wire::Address(a);
        let v4 = SocketAddr::from(([192, 0, 2, 7], 4000));
        let mut h = hints(None);
        h.local = vec![
            addr(v4),
            addr(path::in_family(v4, true)),
            addr(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 4000))),
            addr(SocketAddr::from(([0, 0, 0, 0], 4000))),
            // #450: broadcast and multicast, also IPv4-mapped, which
            // `canonical` turns back into IPv4 before `dialable` sees them.
            addr(SocketAddr::from(([255, 255, 255, 255], 4000))),
            addr("[::ffff:255.255.255.255]:4000".parse().unwrap()),
            addr("[::ffff:224.0.0.251]:4000".parse().unwrap()),
            addr(SocketAddr::from((
                Ipv6Addr::new(0xfe80, 0, 0, 0, 0x1c2d, 0x3e4f, 0x5a6b, 0x7c8d),
                4000,
            ))),
        ];
        h.public = vec![addr(v4)];
        assert_eq!(peer_addresses(&h), vec![v4]);
    }

    /// #403: what one side announces stays within the 8 addresses per
    /// list that `HINTS` accept, here without a STUN server.
    #[tokio::test]
    async fn own_hints_fit_in_hints() {
        let socket = transport::bind_socket().unwrap();
        let key = transport::EndpointKey::generate().unwrap();
        let paths = PathOptions {
            stun: String::new(),
            gateway: portmap::Gateway::Off,
            ..PathOptions::default()
        };
        let (h, _) = own_hints(Some(&socket), &key, &paths).await.unwrap();
        assert!(h.local.len() <= 8 && h.public.len() <= 8, "{h:?}");
        assert!(
            h.local
                .iter()
                .all(|a| transport::dialable(a.0) || a.0.ip().is_loopback())
        );
    }

    /// The sender falls back only when the receiver will use its relay
    /// too, exactly when the receiver's own check gives it a relay path.
    #[test]
    fn sender_and_receiver_agree_on_a_shared_relay() {
        let ours = options("wss://relay.example/v0/relay", false);
        for (theirs, shared) in [
            (Some("wss://RELAY.example:443/v0/relay/"), true),
            (Some("wss://other.example/v0/relay"), false),
            (None, false),
        ] {
            let receiver = with_address(hints(theirs));
            assert_eq!(shares_relay(&receiver, &ours), shared, "{theirs:?}");
            if let Some(url) = theirs {
                let sender = with_address(hints(Some("wss://relay.example/v0/relay")));
                let mine = options(url, false);
                assert_eq!(
                    receiver_relay(&sender, &mine).unwrap().is_some(),
                    shared,
                    "{url}"
                );
            }
        }
    }

    /// Two spellings of one relay that only one side's `check_url`
    /// accepts: the sender links only if the receiver will come (#301
    /// review). The receiver checks its own spelling, which is the one it
    /// announces.
    #[test]
    fn sender_links_only_to_a_relay_the_receiver_accepts() {
        for (mine, theirs) in [
            (
                "wss://relay.example/v0/relay",
                "WSS://relay.example/v0/relay",
            ),
            (
                "wss://relay.example/v0/relay",
                "wss://u@relay.example/v0/relay",
            ),
            (
                "ws://localhost:4000/v0/relay",
                "ws://LOCALHOST:4000/v0/relay",
            ),
        ] {
            let receiver_uses =
                receiver_relay(&with_address(hints(Some(mine))), &options(theirs, false))
                    .unwrap()
                    .is_some();
            let sender_links =
                shares_relay(&with_address(hints(Some(theirs))), &options(mine, false));
            assert_eq!(sender_links, receiver_uses, "{mine} / {theirs}");
        }
    }

    #[test]
    fn receiver_uses_its_own_spelling_of_the_same_relay() {
        let own = options("wss://relay.totaldrop.app/v0/relay", false);
        for theirs in [
            "wss://relay.totaldrop.app/v0/relay/",
            "WSS://Relay.TotalDrop.App:443/v0/relay",
        ] {
            let h = hints(Some(theirs));
            assert_eq!(
                receiver_relay(&h, &own).unwrap(),
                Some("wss://relay.totaldrop.app/v0/relay")
            );
        }
        let own_slash = options("wss://relay.totaldrop.app/v0/relay/", true);
        let h = hints(Some(relay::DEFAULT_RELAY));
        assert_eq!(
            receiver_relay(&h, &own_slash).unwrap(),
            Some("wss://relay.totaldrop.app/v0/relay/")
        );
    }

    /// A sender whose receiver uses another relay, or none, never links to
    /// its own: the receiver would not come (#301).
    #[test]
    fn sender_links_to_its_relay_only_when_the_receiver_uses_it() {
        let own = options("wss://relay.example/v0/relay", false);
        for (theirs, expected) in [
            (Some("wss://RELAY.example:443/v0/relay/"), true),
            (Some("wss://other.example/v0/relay"), false),
            (None, false),
        ] {
            let receiver = with_address(hints(theirs));
            assert_eq!(
                sender_relay(&receiver, &own),
                expected.then_some("wss://relay.example/v0/relay"),
                "{theirs:?}"
            );
        }
        let unsafe_relay = options("ws://relay.example.org/v0/relay", false);
        let receiver = with_address(hints(Some("ws://relay.example.org/v0/relay")));
        assert_eq!(sender_relay(&receiver, &unsafe_relay), None);
        assert_eq!(sender_relay(&receiver, &options("", false)), None);
    }

    /// A sender that names a relay of its own does not get the receiver to
    /// connect there (#68).
    #[test]
    fn receiver_ignores_a_relay_only_the_sender_chose() {
        let own = options(relay::DEFAULT_RELAY, false);
        for theirs in [
            "wss://relay.example.org/v0/relay",
            "wss://relay.totaldrop.app:8443/v0/relay",
            "wss://relay.totaldrop.app/v0/other",
            "wss://relay.totaldrop.app@relay.example.org/v0/relay",
            "wss://relay.totaldrop.app:65536/v0/relay",
            "wss://relay.totaldrop.app:/v0/relay",
        ] {
            let h = with_address(hints(Some(theirs)));
            assert_eq!(receiver_relay(&h, &own).unwrap(), None, "{theirs}");
        }
        let h = with_address(hints(Some("wss://relay.example.org/v0/relay")));
        let err = receiver_relay(&h, &options(relay::DEFAULT_RELAY, true)).unwrap_err();
        assert!(err.to_string().contains("no usable path"));
    }

    #[test]
    fn no_path_at_all_fails_at_once() {
        let h = hints(Some("wss://relay.example.org/v0/relay"));
        let err = receiver_relay(&h, &options(relay::DEFAULT_RELAY, false)).unwrap_err();
        assert!(err.to_string().contains("no usable path"));
    }

    #[test]
    fn an_empty_relay_setting_turns_the_relay_off_when_receiving() {
        let h = with_address(hints(Some(relay::DEFAULT_RELAY)));
        assert_eq!(receiver_relay(&h, &options("", false)).unwrap(), None);
        let err = receiver_relay(&h, &options("", true)).unwrap_err();
        assert!(err.to_string().contains("needs a relay"));
    }

    #[test]
    fn receiver_refuses_an_unsafe_relay_even_if_it_is_its_own() {
        let url = "ws://relay.example.org/v0/relay";
        let h = with_address(hints(Some(url)));
        assert_eq!(receiver_relay(&h, &options(url, false)).unwrap(), None);
    }

    #[test]
    fn no_relay_announced() {
        let own = options(relay::DEFAULT_RELAY, false);
        let h = with_address(hints(None));
        assert_eq!(receiver_relay(&h, &own).unwrap(), None);
    }

    #[test]
    fn sender_explains_a_relay_mismatch_it_can_see() {
        let other = "wss://relay.example.org/v0/relay";
        let private = options(relay::DEFAULT_RELAY, true);
        assert!(sender_check(&with_address(hints(Some(other))), &private).is_err());
        let normal = options(relay::DEFAULT_RELAY, false);
        // The receiver in privacy mode announces no address.
        assert!(sender_check(&hints(Some(other)), &normal).is_err());
        assert!(sender_check(&with_address(hints(Some(other))), &normal).is_ok());
        assert!(sender_check(&hints(Some(relay::DEFAULT_RELAY)), &private).is_ok());
        // A sender with no relay: fine with a normal receiver, not with a
        // receiver in privacy mode.
        let none = options("", false);
        assert!(sender_check(&with_address(hints(Some(relay::DEFAULT_RELAY))), &none).is_ok());
        assert!(sender_check(&hints(Some(relay::DEFAULT_RELAY)), &none).is_err());
        // Both on the same relay, but one this side may not use.
        let unsafe_relay = options("ws://relay.example.org/v0/relay", true);
        assert!(
            sender_check(
                &hints(Some("ws://relay.example.org/v0/relay")),
                &unsafe_relay
            )
            .is_err()
        );
    }

    #[test]
    fn hosted_relay_preflight_limit_respects_hosted_vs_self_hosted() {
        use totaldrop_proto::limits::HOSTED_RELAY_MAX_BYTES;
        use totaldrop_proto::wire::{Entry, EntryKind};

        let make_entry = |kind: EntryKind, size: u64| transfer::SourceEntry {
            entry: Entry {
                path: vec!["file.bin".into()],
                kind,
                size,
                hash: None,
                mtime: None,
            },
            source: None,
        };

        // Hosted relay identity normalizes case, default port, and trailing slash.
        assert!(relay::is_hosted_relay(relay::DEFAULT_RELAY));
        assert!(relay::is_hosted_relay(
            "WSS://RELAY.TOTALDROP.APP:443/v0/relay/"
        ));
        assert!(!relay::is_hosted_relay("wss://relay.example.org/v0/relay"));
        assert!(!relay::is_hosted_relay(
            "wss://relay.totaldrop.app:8443/v0/relay"
        ));

        let hosted = options(relay::DEFAULT_RELAY, true);
        let self_hosted = options("wss://relay.example.org/v0/relay", true);
        let no_relay = options("", false);

        // Under cap on hosted relay passes (and directory entries send zero chunks).
        let small = vec![
            make_entry(EntryKind::Dir, 0),
            make_entry(EntryKind::File, 1024 * 1024),
        ];
        assert!(check_hosted_relay_limit(&small, &hosted).is_ok());

        // Over 2 GiB on hosted relay fails closed with RelayLimitExceeded.
        let huge = vec![make_entry(EntryKind::File, HOSTED_RELAY_MAX_BYTES)];
        assert!(matches!(
            check_hosted_relay_limit(&huge, &hosted),
            Err(Error::RelayLimitExceeded { bytes, limit })
                if bytes > limit && limit == HOSTED_RELAY_MAX_BYTES
        ));

        // Same oversized transfer is NEVER blocked on custom self-hosted relays or no-relay direct P2P.
        assert!(check_hosted_relay_limit(&huge, &self_hosted).is_ok());
        assert!(check_hosted_relay_limit(&huge, &no_relay).is_ok());

        // Post-connect check blocks oversized transfers that fell back to the
        // hosted relay even when unreachable direct addresses skipped pre-flight.
        let direct_addr: std::net::SocketAddr = "192.0.2.10:4433".parse().unwrap();
        assert!(check_post_connect_relay_limit(direct_addr, true, &huge, &hosted).is_ok());
        assert!(check_post_connect_relay_limit(path::RELAY_PEER, false, &huge, &hosted).is_ok());
        assert!(
            check_post_connect_relay_limit(path::RELAY_PEER, true, &huge, &self_hosted).is_ok()
        );
        assert!(matches!(
            check_post_connect_relay_limit(path::RELAY_PEER, true, &huge, &hosted),
            Err(Error::RelayLimitExceeded { bytes, limit })
                if bytes > limit && limit == HOSTED_RELAY_MAX_BYTES
        ));
    }

    struct DelayedEndpoints {
        sender_ep: quinn::Endpoint,
        sender_fb: path::Fallback,
        sconn: quinn::Connection,
        schan: secure::SecureChannel,
        receiver_ep: quinn::Endpoint,
        rconn: quinn::Connection,
        rchan: secure::SecureChannel,
        silent: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    async fn delayed_endpoints(one_way: Duration) -> DelayedEndpoints {
        use std::net::{SocketAddr, UdpSocket};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let (ka, kb) = (
            transport::EndpointKey::generate().unwrap(),
            transport::EndpointKey::generate().unwrap(),
        );
        let sa = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let sb = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let (sender_ep, pa, sender_fb) = transport::endpoint(sa, &ka, &kb.public()).unwrap();
        let (receiver_ep, pb, _) = transport::endpoint(sb, &kb, &ka.public()).unwrap();
        let silent = Arc::new(AtomicBool::new(false));
        let forward = |mut rx: tokio::sync::mpsc::Receiver<Vec<u8>>,
                       tx: tokio::sync::mpsc::Sender<Vec<u8>>,
                       silent: Arc<AtomicBool>| {
            let (q_tx, mut q_rx) =
                tokio::sync::mpsc::unbounded_channel::<(tokio::time::Instant, Vec<u8>)>();
            tokio::spawn(async move {
                while let Some(d) = rx.recv().await {
                    if !silent.load(Ordering::SeqCst) {
                        let due = tokio::time::Instant::now().checked_add(one_way).unwrap();
                        let _ = q_tx.send((due, d));
                    }
                }
            });
            tokio::spawn(async move {
                while let Some((due, d)) = q_rx.recv().await {
                    tokio::time::sleep_until(due).await;
                    let _ = tx.send(d).await;
                }
            });
        };
        forward(pa.outgoing, pb.incoming, Arc::clone(&silent));
        forward(pb.outgoing, pa.incoming, Arc::clone(&silent));

        let gate = relay::Gate::default();
        gate.open();
        let paths = transport::Paths {
            direct: Vec::new(),
            relay: Some(gate),
            relay_only: true,
        };
        let (sk, rk) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let (sc, rc) = (
            pairing::issue_certificate(&sk),
            pairing::issue_certificate(&rk),
        );
        let input = |keys, peer| secure::HandshakeInput {
            keys,
            peer,
            psk: [6; 32],
            mailbox_id: [8; 16],
        };
        let wait = Duration::from_secs(10);
        let recv_side = async {
            let conn = transport::receiver_connection(&receiver_ep, &paths, wait)
                .await
                .unwrap();
            let (send, recv) = conn.open_bi().await.unwrap();
            let chan = secure::handshake_on(send, recv, input(&rk, &sc), true)
                .await
                .unwrap();
            (conn, chan)
        };
        let send_side = async {
            let (conn, send, recv) = transport::sender_connection(&sender_ep, &paths, wait)
                .await
                .unwrap();
            let chan = secure::handshake_on(send, recv, input(&sk, &rc), false)
                .await
                .unwrap();
            (conn, chan)
        };
        let ((rconn, rchan), (sconn, schan)) = tokio::join!(recv_side, send_side);
        DelayedEndpoints {
            sender_ep,
            sender_fb,
            sconn,
            schan,
            receiver_ep,
            rconn,
            rchan,
            silent,
        }
    }

    /// #359: once the peer acknowledges `cancel` and closes the connection,
    /// `linger_or_wait` skips QUIC's passive `3 * PTO` draining wait so
    /// stopping ends well within Linux's 1.5 s window-close budget.
    #[tokio::test]
    async fn acknowledged_stop_skips_passive_draining_wait() {
        let mut d = delayed_endpoints(Duration::from_millis(120)).await;
        let receiver_ep = d.receiver_ep;
        let rconn = d.rconn;
        let mut rchan = d.rchan;
        let peer = tokio::spawn(async move {
            let msg = crate::framing::read_frame(&mut rchan.recv, 64 * 1024)
                .await
                .unwrap()
                .unwrap();
            let plain = rchan.opener.open(&msg).unwrap();
            let ctl = totaldrop_proto::wire::Control::decode(&plain).unwrap();
            assert!(
                matches!(ctl, totaldrop_proto::wire::Control::Cancel { ref reason, .. } if reason == "stopped")
            );
            rconn.close(0u32.into(), b"done");
            let _ = tokio::time::timeout(Duration::from_secs(2), receiver_ep.wait_idle()).await;
        });

        let err = transfer::tell_stopped(
            &d.sconn,
            None,
            &mut d.schan.sealer,
            &mut d.schan.send,
            [1; 16],
        )
        .await;
        assert!(matches!(err, Error::Stopped));
        assert!(
            transfer::peer_closed(&d.sconn),
            "peer's CONNECTION_CLOSE put sender into passive draining"
        );
        let drain_started = tokio::time::Instant::now();
        linger_or_wait(
            d.sender_ep,
            Standby::Nothing,
            &d.sender_fb,
            transfer::peer_closed(&d.sconn),
            Duration::from_secs(5),
        )
        .await;
        let elapsed = drain_started.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "passive draining still waited {elapsed:?}"
        );
        peer.abort();
    }

    /// #359, #512: when the peer is silent and never sends `CONNECTION_CLOSE`,
    /// `peer_closed` is `false` (`LocallyClosed`), so `linger_or_wait` keeps
    /// the endpoint alive for `wait_idle` up to `limit` instead of dropping it
    /// early before `CONNECTION_CLOSE` can leave.
    #[tokio::test]
    async fn silent_peer_keeps_endpoint_waiting_in_closing_state() {
        let mut d = delayed_endpoints(Duration::from_millis(120)).await;
        d.silent.store(true, std::sync::atomic::Ordering::SeqCst);

        let err = transfer::tell_stopped(
            &d.sconn,
            None,
            &mut d.schan.sealer,
            &mut d.schan.send,
            [2; 16],
        )
        .await;
        assert!(matches!(err, Error::Stopped));
        assert!(
            !transfer::peer_closed(&d.sconn),
            "local close after timeout must not look peer-closed"
        );
        let limit = Duration::from_millis(350);
        let wait_started = tokio::time::Instant::now();
        linger_or_wait(
            d.sender_ep,
            Standby::Nothing,
            &d.sender_fb,
            transfer::peer_closed(&d.sconn),
            limit,
        )
        .await;
        let elapsed = wait_started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(300),
            "linger_or_wait skipped wait_idle early ({elapsed:?}) while actively closing"
        );
    }

    /// #654: after `Error::Stopped`, `close_wait_limit` bounds the post-stop
    /// endpoint flush to `STOP_CLOSE_WAIT` rather than stacking another full
    /// 2 s–5 s drain timeout on top of `STOP_NOTICE`, while normal completion
    /// and non-stop errors keep their full drain limits.
    #[tokio::test]
    async fn stopped_close_wait_caps_silent_peer_drain_without_skipping_flush() {
        let sender_normal = Duration::from_secs(5);
        let receiver_normal = Duration::from_secs(2);
        assert_eq!(
            close_wait_limit(&Ok::<(), Error>(()), sender_normal),
            sender_normal
        );
        assert_eq!(
            close_wait_limit(
                &Err::<(), Error>(Error::Cancelled("stopped".into())),
                receiver_normal
            ),
            receiver_normal
        );
        assert_eq!(
            close_wait_limit(&Err::<(), Error>(Error::Stopped), sender_normal),
            STOP_CLOSE_WAIT
        );
        assert_eq!(
            close_wait_limit(&Err::<(), Error>(Error::Stopped), receiver_normal),
            STOP_CLOSE_WAIT
        );

        let mut d = delayed_endpoints(Duration::from_millis(120)).await;
        d.silent.store(true, std::sync::atomic::Ordering::SeqCst);

        let err = transfer::tell_stopped(
            &d.sconn,
            None,
            &mut d.schan.sealer,
            &mut d.schan.send,
            [3; 16],
        )
        .await;
        assert!(matches!(err, Error::Stopped));
        let report: Result<()> = Err(err);
        let wait_started = tokio::time::Instant::now();
        linger_or_wait(
            d.sender_ep,
            Standby::Nothing,
            &d.sender_fb,
            transfer::peer_closed(&d.sconn),
            close_wait_limit(&report, sender_normal),
        )
        .await;
        let elapsed = wait_started.elapsed();
        assert!(
            elapsed >= Duration::from_millis(300) && elapsed < Duration::from_secs(1),
            "post-stop flush wait should stay near STOP_CLOSE_WAIT ({STOP_CLOSE_WAIT:?}), got {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn incoming_offer_closed_is_cancel_safe_and_detects_sender_drop() {
        let DelayedEndpoints {
            sender_ep,
            sconn,
            mut schan,
            receiver_ep,
            rconn,
            rchan,
            ..
        } = delayed_endpoints(Duration::from_millis(5)).await;
        let offer = transfer::VerifiedOffer::empty_for_test();
        let (relay_tx, _relay_rx) = tokio::sync::mpsc::channel(1);
        let fallback = path::Fallback::new(relay_tx);
        let incoming = IncomingOffer {
            endpoint: receiver_ep,
            conn: rconn,
            chan: rchan,
            offer,
            words: Vec::new(),
            _peer: pairing::issue_certificate(&DeviceKeys::generate().unwrap()),
            _link: Standby::Nothing,
            fallback,
            _mapping: None,
        };

        // Cancel a pending closed() poll without affecting the connection.
        let cancelled = tokio::select! {
            _ = incoming.closed() => false,
            () = tokio::time::sleep(Duration::from_millis(20)) => true,
        };
        assert!(cancelled, "closed() should stay pending while peer is open");

        // Close sender and verify incoming.closed() resolves.
        sconn.close(0u32.into(), b"sender left");
        let _ = schan.send.finish();
        let closed_err = tokio::time::timeout(Duration::from_secs(2), incoming.closed())
            .await
            .expect("incoming.closed() must resolve when sender closes");
        assert!(
            matches!(closed_err, Error::Connect(_) | Error::Cancelled(_)),
            "unexpected closed error variant: {closed_err:?}"
        );
        drop(sender_ep);
        drop(incoming);
    }

    #[tokio::test]
    async fn prepared_send_new_with_returns_stopped_immediately_when_already_stopped() {
        let stop = Stop::new();
        stop.stop();
        let opts = SendOptions::default();
        let err = PreparedSend::new_with(&opts, vec![PathBuf::from("/nonexistent")], &stop)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::Stopped),
            "expected Error::Stopped, got {err:?}"
        );
    }

    #[tokio::test]
    async fn prepared_send_new_with_stops_real_file_scan_mid_chunk() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("real-scan.bin");
        std::fs::write(&file, vec![0x5Au8; totaldrop_crypto::CHUNK_SIZE + 1024]).unwrap();

        let stop = Stop::new();
        let hook_stop = stop.clone();
        let chunks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hook_chunks = Arc::clone(&chunks);
        let _hook = transfer::install_scan_chunk_hook(
            file.clone(),
            Arc::new(move || {
                hook_chunks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                hook_stop.stop();
            }),
        );

        let err = PreparedSend::new_with(&SendOptions::default(), vec![file], &stop)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::Stopped),
            "expected Error::Stopped from real PreparedSend::new_with scan, got {err:?}"
        );
        assert_eq!(chunks.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn prepared_send_new_with_stops_and_registers_cleanup_barrier_on_abort() {
        let stop = Stop::new();
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_scan = Arc::clone(&entered);
        let exited = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let exited_scan = Arc::clone(&exited);
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

        let opts = SendOptions::default();
        let prep_task = tokio::spawn({
            let stop = stop.clone();
            async move {
                PreparedSend::prepare_with_scan(&opts, &stop, move |scan_stop| {
                    entered_scan.notify_one();
                    let _ = release_rx.recv();
                    exited_scan.store(true, std::sync::atomic::Ordering::SeqCst);
                    if scan_stop.is_stopped() {
                        Err(Error::Stopped)
                    } else {
                        Ok((Vec::new(), 0))
                    }
                })
                .await
            }
        });

        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .unwrap();
        prep_task.abort();
        let join_err = prep_task.await.unwrap_err();
        assert!(join_err.is_cancelled());
        assert!(stop.is_stopped());

        let mut waiter = tokio::spawn({
            let stop = stop.clone();
            async move { stop.wait_cleanup().await }
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut waiter)
                .await
                .is_err(),
            "wait_cleanup returned while aborted blocking scan task was still active"
        );
        let _ = release_tx.send(());
        tokio::time::timeout(Duration::from_secs(5), waiter)
            .await
            .unwrap()
            .unwrap();
        assert!(exited.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn prepared_send_new_with_stops_and_registers_cleanup_barrier_on_select_drop() {
        let stop = Stop::new();
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_scan = Arc::clone(&entered);
        let exited = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let exited_scan = Arc::clone(&exited);
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

        let opts = SendOptions::default();
        let selected_cancel = tokio::select! {
            _ = PreparedSend::prepare_with_scan(&opts, &stop, move |scan_stop| {
                entered_scan.notify_one();
                let _ = release_rx.recv();
                exited_scan.store(true, std::sync::atomic::Ordering::SeqCst);
                if scan_stop.is_stopped() {
                    Err(Error::Stopped)
                } else {
                    Ok((Vec::new(), 0))
                }
            }) => false,
            () = entered.notified() => true,
        };
        assert!(selected_cancel);
        assert!(stop.is_stopped());

        let mut waiter = tokio::spawn({
            let stop = stop.clone();
            async move { stop.wait_cleanup().await }
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut waiter)
                .await
                .is_err(),
            "wait_cleanup returned while select!-dropped blocking scan task was still active"
        );
        let _ = release_tx.send(());
        tokio::time::timeout(Duration::from_secs(5), waiter)
            .await
            .unwrap()
            .unwrap();
        assert!(exited.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn prepared_send_new_with_cancels_rendezvous_allocation_promptly_on_stop() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let accepted = Arc::new(tokio::sync::Notify::new());
        let accepted_task = Arc::clone(&accepted);
        let accept_task = tokio::spawn(async move {
            let Ok((_stream, _)) = listener.accept().await else {
                return;
            };
            accepted_task.notify_one();
            std::future::pending::<()>().await;
        });

        let stop = Stop::new();
        let opts = SendOptions {
            server: format!("ws://{addr}"),
            ..SendOptions::default()
        };
        let prep_task = tokio::spawn({
            let stop = stop.clone();
            async move { PreparedSend::prepare_with_scan(&opts, &stop, |_| Ok((Vec::new(), 0))).await }
        });

        tokio::time::timeout(Duration::from_secs(5), accepted.notified())
            .await
            .unwrap();
        stop.stop();

        let err = tokio::time::timeout(Duration::from_secs(2), prep_task)
            .await
            .expect("PreparedSend::new_with must cancel rendezvous wait promptly on Stop")
            .unwrap()
            .unwrap_err();
        assert!(matches!(err, Error::Stopped));
        accept_task.abort();
    }

    #[tokio::test]
    async fn prepared_send_new_with_returns_stopped_over_scan_io_error_after_stop() {
        let stop = Stop::new();
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_scan = Arc::clone(&entered);
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

        let opts = SendOptions::default();
        let prep_task = tokio::spawn({
            let stop = stop.clone();
            async move {
                PreparedSend::prepare_with_scan(&opts, &stop, move |_| {
                    entered_scan.notify_one();
                    let _ = release_rx.recv();
                    Err(Error::Io(std::io::Error::other("simulated read failure")))
                })
                .await
            }
        });

        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .unwrap();
        stop.stop();
        let _ = release_tx.send(());

        let err = tokio::time::timeout(Duration::from_secs(5), prep_task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert!(
            matches!(err, Error::Stopped),
            "expected Error::Stopped when Stop fired before scan I/O error returned, got {err:?}"
        );

        let unstopped = Stop::new();
        let io_err = PreparedSend::prepare_with_scan(&SendOptions::default(), &unstopped, |_| {
            Err(Error::Io(std::io::Error::other("simulated read failure")))
        })
        .await
        .unwrap_err();
        assert!(
            matches!(io_err, Error::Io(_)),
            "expected Error::Io without Stop, got {io_err:?}"
        );
    }

    #[tokio::test]
    async fn prepared_send_new_with_wait_cleanup_waits_for_live_scan_before_drop() {
        let stop = Stop::new();
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_scan = Arc::clone(&entered);
        let exited = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let exited_scan = Arc::clone(&exited);
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

        let opts = SendOptions::default();
        let prep_task = tokio::spawn({
            let stop = stop.clone();
            async move {
                PreparedSend::prepare_with_scan(&opts, &stop, move |_| {
                    entered_scan.notify_one();
                    let _ = release_rx.recv();
                    exited_scan.store(true, std::sync::atomic::Ordering::SeqCst);
                    Err(Error::Stopped)
                })
                .await
            }
        });

        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .unwrap();
        stop.stop();
        let mut waiter = tokio::spawn({
            let stop = stop.clone();
            async move { stop.wait_cleanup().await }
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut waiter)
                .await
                .is_err(),
            "wait_cleanup returned while live scan worker was still running"
        );
        let _ = release_tx.send(());
        tokio::time::timeout(Duration::from_secs(5), waiter)
            .await
            .unwrap()
            .unwrap();
        assert!(exited.load(std::sync::atomic::Ordering::SeqCst));
        let err = tokio::time::timeout(Duration::from_secs(5), prep_task)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err();
        assert!(matches!(err, Error::Stopped));
    }

    #[tokio::test]
    async fn proxy_enforces_effective_relay_only_and_onion_relay_policy() {
        let proxy = proxy::ProxyConfig::parse("socks5h://127.0.0.1:9050").unwrap();
        let onion_relay =
            "ws://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaam2dqd.onion/v0/relay";

        // Even with relay_only = false and real local UDP/STUN/gateway targets,
        // proxy: Some(..) enforces effective_relay_only() == true, emits zero
        // local or public hints, and sends zero STUN or gateway packets.
        let stun_sink = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        stun_sink.set_nonblocking(true).unwrap();
        let gateway_sink = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        gateway_sink.set_nonblocking(true).unwrap();
        let client_udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let proxied = PathOptions {
            relay: onion_relay.into(),
            stun: stun_sink.local_addr().unwrap().to_string(),
            relay_only: false,
            gateway: portmap::Gateway::At(gateway_sink.local_addr().unwrap()),
            network_change: None,
            proxy: Some(proxy.clone()),
            pad_sizes: false,
        };
        assert!(proxied.effective_relay_only());

        let key = transport::EndpointKey::generate().unwrap();
        let (h, mapping) = own_hints(Some(&client_udp), &key, &proxied).await.unwrap();
        assert!(h.local.is_empty());
        assert!(h.public.is_empty());
        assert!(mapping.is_none());
        assert_eq!(h.relay.as_deref(), Some(onion_relay));
        let mut buf = [0u8; 64];
        assert_eq!(
            stun_sink.recv_from(&mut buf).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock,
            "own_hints must not send STUN packets when a SOCKS5h proxy is configured"
        );
        assert_eq!(
            gateway_sink.recv_from(&mut buf).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock,
            "own_hints must not send gateway port-mapping packets when a SOCKS5h proxy is configured"
        );

        // Onion relay matches when proxied, fails when unproxied.
        let peer_hints = with_address(hints(Some(onion_relay)));
        assert_eq!(
            receiver_relay(&peer_hints, &proxied).unwrap(),
            Some(onion_relay)
        );
        assert!(shares_relay(&peer_hints, &proxied));
        assert!(sender_check(&peer_hints, &proxied).is_ok());

        let unproxied = PathOptions {
            relay: onion_relay.into(),
            relay_only: true,
            ..PathOptions::default()
        };
        assert!(receiver_relay(&peer_hints, &unproxied).is_err());
        assert!(!shares_relay(&peer_hints, &unproxied));
        assert!(sender_check(&peer_hints, &unproxied).is_err());

        // Proxy with empty relay fails with PRIVACY_NEEDS_RELAY.
        let proxied_no_relay = PathOptions {
            relay: String::new(),
            relay_only: false,
            proxy: Some(proxy),
            ..PathOptions::default()
        };
        let err = receiver_relay(&peer_hints, &proxied_no_relay).unwrap_err();
        assert!(
            matches!(err, Error::Connect(ref m) if m == crate::error::msg::PRIVACY_NEEDS_RELAY),
            "{err:?}"
        );
    }

    #[test]
    fn padded_hosted_relay_cap_blocks_amplified_folders_on_hosted_relay_only() {
        let make_file = |size: u64| transfer::SourceEntry {
            entry: totaldrop_proto::wire::Entry {
                path: vec!["f.bin".into()],
                kind: totaldrop_proto::wire::EntryKind::File,
                size,
                hash: None,
                mtime: None,
            },
            source: Some(transfer::Source::Bytes(Vec::new().into())),
        };
        let make_dir = || transfer::SourceEntry {
            entry: totaldrop_proto::wire::Entry {
                path: vec!["d".into()],
                kind: totaldrop_proto::wire::EntryKind::Dir,
                size: 0,
                hash: None,
                mtime: None,
            },
            source: None,
        };

        let with_overhead = |payload: u64| {
            payload
                .saturating_add(payload.div_ceil(10))
                .saturating_add(PADDED_WIRE_FIXED_OVERHEAD)
        };
        // 0B and 5B files pad to 64 KiB; 100 KiB pads to 128 KiB; exact 1 MiB
        // stays 1 MiB; directories add 0 payload bytes. All include +10% + 64 KiB
        // transport/AEAD/WebSocket framing overhead.
        assert_eq!(
            estimated_padded_wire_bytes(&[make_dir(), make_file(0)]),
            with_overhead(64 * 1024)
        );
        assert_eq!(
            estimated_padded_wire_bytes(&[make_file(100 * 1024)]),
            with_overhead(128 * 1024)
        );
        assert_eq!(
            estimated_padded_wire_bytes(&[make_file(1 << 20)]),
            with_overhead(1 << 20)
        );
        assert_eq!(
            estimated_padded_wire_bytes(&[make_file((1 << 20) + 1)]),
            with_overhead((1 << 20) + 64 * 1024)
        );

        // 33,000 tiny 1-byte files (~33 KiB raw) amplify to ~2.16 GiB at 64 KiB/file ->
        // blocked up front on hosted relay_only, allowed on direct P2P and custom --relay.
        let many_tiny: Vec<_> = (0..33_000).map(|_| make_file(1)).collect();
        let hosted = PathOptions {
            relay: relay::DEFAULT_RELAY.into(),
            relay_only: true,
            pad_sizes: true,
            ..PathOptions::default()
        };
        let err = check_padded_hosted_relay_cap(&many_tiny, &hosted, true).unwrap_err();
        assert!(
            matches!(err, Error::Connect(ref m) if m.contains("relay limit exceeded")),
            "{err:?}"
        );
        // Direct P2P (relay_only = false) is never blocked.
        assert!(check_padded_hosted_relay_cap(&many_tiny, &hosted, false).is_ok());
        // Padding off is not blocked by this padded-specific guard.
        let unpadded = PathOptions {
            pad_sizes: false,
            ..hosted.clone()
        };
        assert!(check_padded_hosted_relay_cap(&many_tiny, &unpadded, true).is_ok());
        // Self-hosted custom --relay is never blocked by hosted cap.
        let custom = PathOptions {
            relay: "wss://relay.example.org/v0/relay".into(),
            ..hosted.clone()
        };
        assert!(check_padded_hosted_relay_cap(&many_tiny, &custom, true).is_ok());

        // Direct-enabled sender paired with a relay-only receiver: blocked once
        // the hosted relay connection is selected, allowed on direct peer or custom relay.
        let direct_sender_hosted = PathOptions {
            relay_only: false,
            ..hosted
        };
        let selected_err = check_selected_padded_hosted_relay_cap(
            &many_tiny,
            &direct_sender_hosted,
            path::RELAY_PEER,
        )
        .unwrap_err();
        assert!(
            matches!(selected_err, Error::Connect(ref m) if m.contains("relay limit exceeded")),
            "{selected_err:?}"
        );
        let direct_peer: std::net::SocketAddr = "192.0.2.10:4433".parse().unwrap();
        assert!(
            check_selected_padded_hosted_relay_cap(&many_tiny, &direct_sender_hosted, direct_peer)
                .is_ok()
        );
        assert!(
            check_selected_padded_hosted_relay_cap(&many_tiny, &custom, path::RELAY_PEER).is_ok()
        );
    }
}
