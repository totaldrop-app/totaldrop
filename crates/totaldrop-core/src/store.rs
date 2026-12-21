// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Async client for the TotalDrop store server (spec section 9: links and
//! offline delivery).
//!
//! Files and short texts are encrypted end-to-end on the sender using a fresh
//! random [`LinkKey`] derived into `K_manifest` and `K_content`. The store
//! server receives only opaque ciphertexts and a random [`ContainerId`]; the
//! `LinkKey` lives strictly inside the URL `#` fragment and never leaves the
//! sender or receiver devices.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use http::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, HOST};
use http::{Method, Request, StatusCode, Uri};
use http_body_util::{BodyExt, Full, Limited};
use hyper_util::rt::TokioIo;
use rustls::RootCertStore;
use rustls_pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
pub use totaldrop_crypto::link::{DeleteToken, leading_zero_bits, pow_hash};
use totaldrop_crypto::link::{
    LinkKey, MANIFEST_OVERHEAD, PowError, derive_link_keys, open_link_manifest, seal_link_manifest,
    solve_pow_cancellable,
};
use totaldrop_crypto::{CHUNK_SIZE, ContentKey, EntryCipher, TAG_SIZE};
use totaldrop_proto::store::{
    ALLOC_PATH, AbuseCategory, AbuseReport, CHALLENGE_PATH, ContainerId, DEFAULT_TTL_SECS,
    LinkManifest, MAX_CONTAINER_BYTES, MAX_ENCRYPTED_CHUNK_BYTES, MAX_ENCRYPTED_MANIFEST_BYTES,
    MAX_STORE_CONTROL_BYTES, MAX_TTL_SECS, MIN_TTL_SECS, OfflineLink, PowChallenge, PowSolution,
    StoreAllocRequest, StoreAllocResponse, StoreErrorBody, chunk_path, container_path,
    encode_token_b64url, finalize_path, manifest_path, parse_token_b64url, report_path,
    sanitize_abuse_note,
};
use totaldrop_proto::wire::{Entry, EntryKind};
use totaldrop_proto::{SafePath, chunk_count, limits};

use crate::error::{Error, Result};
use crate::transfer::{
    self, OfferSummary, PlacementGate, ReceiveReport, Source, SourceEntry, check_entries,
    create_part_file, drop_created_blocking, prepare_destination_tree, summarize_entries,
};
use crate::{Events, Stop, progress_from};

/// Default store server address.
pub const DEFAULT_STORE: &str = "https://store.totaldrop.app";

const NOT_FOUND: &str = "not found or expired";
const BAD_SCHEME: &str = "store server must use https:// (http:// is allowed only for localhost)";
const BAD_CREDENTIALS: &str = "store server URL must not carry credentials";
const BAD_QUERY_OR_FRAGMENT: &str = "store server URL must not carry a query string or fragment";
const BAD_URL: &str = "store server URL is not valid";

/// Reasons mapped to [`Error::is_store_not_found`].
pub(crate) const NOT_FOUND_REASONS: &[&str] = &[NOT_FOUND, "not found", "expired"];

/// Reasons mapped to [`Error::is_bad_store_address`].
pub(crate) const BAD_ADDRESS: &[&str] =
    &[BAD_SCHEME, BAD_CREDENTIALS, BAD_QUERY_OR_FRAGMENT, BAD_URL];

/// Reason mapped to [`Error::is_store_rate_limited`].
pub(crate) const RATE_LIMITED: &str = "too many requests";

/// Reason mapped to [`Error::is_store_too_large`].
pub(crate) const TOO_LARGE: &str = "container too large";

const CONTROL_TIMEOUT: Duration = Duration::from_secs(30);
const CHUNK_TIMEOUT: Duration = Duration::from_secs(60);
/// Maximum PoW difficulty this client will spend CPU solving so a misconfigured
/// or hostile server cannot force unbounded client hashing.
const MAX_CLIENT_POW_DIFFICULTY: u8 = 24;
const MAX_POW_ATTEMPTS: u64 = 1u64 << 28;
const CBOR_MIME: &str = "application/cbor";
const OCTET_MIME: &str = "application/octet-stream";

/// Validated store server base endpoint (`https://...` or loopback `http://...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreEndpoint {
    tls: bool,
    host: String,
    port: u16,
    host_header: String,
    base_path: String,
}

impl StoreEndpoint {
    /// Validate a store server URL before opening any socket.
    ///
    /// Allows `https://` for any host, and `http://` strictly for loopback
    /// (`localhost`, `127.0.0.1`, `[::1]`, `::1`). Rejects `@` credentials,
    /// `?` queries, and `#` fragments.
    pub fn parse(url: &str) -> Result<Self> {
        let uri: Uri = url.parse().map_err(|_| Error::Store(BAD_URL.into()))?;
        if uri.query().is_some() || url.contains('#') {
            return Err(Error::Store(BAD_QUERY_OR_FRAGMENT.into()));
        }
        let authority = uri
            .authority()
            .ok_or_else(|| Error::Store(BAD_URL.into()))?;
        if authority.as_str().contains('@') {
            return Err(Error::Store(BAD_CREDENTIALS.into()));
        }
        let host = authority.host();
        if host.is_empty() {
            return Err(Error::Store(BAD_URL.into()));
        }
        let tls = match uri.scheme_str() {
            Some("https") => true,
            Some("http") if is_loopback_host(host) => false,
            Some("http") => return Err(Error::Store(BAD_SCHEME.into())),
            _ => return Err(Error::Store(BAD_SCHEME.into())),
        };
        let default_port = if tls { 443 } else { 80 };
        let port = authority.port_u16().unwrap_or(default_port);
        let host_header = if port == default_port {
            host.to_owned()
        } else {
            format!("{host}:{port}")
        };
        let raw_path = uri.path();
        let base_path = if raw_path == "/" {
            String::new()
        } else {
            raw_path.trim_end_matches('/').to_owned()
        };
        Ok(Self {
            tls,
            host: host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_owned(),
            port,
            host_header,
            base_path,
        })
    }

    fn full_path(&self, suffix: &str) -> String {
        if self.base_path.is_empty() {
            suffix.to_owned()
        } else {
            format!("{}{suffix}", self.base_path)
        }
    }

    fn connect_addr(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1")
}

/// Options for uploading an offline encrypted link container.
#[derive(Debug, Clone)]
pub struct StoreSendOptions {
    /// Base URL of the store server (default [`DEFAULT_STORE`]).
    pub store_url: String,
    /// Requested container lifetime in seconds (`MIN_TTL_SECS..=MAX_TTL_SECS`).
    pub ttl_secs: u64,
}

impl StoreSendOptions {
    /// Build default options targeting `store_url` with a 7-day lifetime.
    pub fn new(store_url: impl Into<String>) -> Self {
        Self {
            store_url: store_url.into(),
            ttl_secs: DEFAULT_TTL_SECS,
        }
    }
}

/// Options for downloading, deleting, or reporting an offline link container.
#[derive(Debug, Clone)]
pub struct StoreReceiveOptions {
    /// Base URL of the store server (default [`DEFAULT_STORE`]).
    pub store_url: String,
}

impl StoreReceiveOptions {
    /// Build options targeting `store_url`.
    pub fn new(store_url: impl Into<String>) -> Self {
        Self {
            store_url: store_url.into(),
        }
    }
}

/// Result returned after uploading and finalizing an offline link container.
pub struct LinkReceipt {
    /// Shareable HTTPS link carrying the decryption key strictly after `#`.
    pub link: String,
    /// Equivalent `totaldrop://l/...` app-scheme link.
    pub scheme_link: String,
    /// Opaque 16-byte container identifier assigned by the store server.
    pub container_id: ContainerId,
    /// Secret delete token authorizing early revocation before `expires_at`.
    pub delete_token: DeleteToken,
    /// Unix timestamp (seconds) when the container hard-expires.
    pub expires_at: u64,
    /// Number of regular files uploaded.
    pub files: usize,
    /// Plaintext bytes uploaded.
    pub bytes: u64,
    /// Special entries (symlinks, sockets, etc.) skipped during scan.
    pub skipped: usize,
}

impl LinkReceipt {
    /// Encode the secret delete token as a 43-character canonical base64url
    /// string suitable for `totaldrop revoke --token`.
    pub fn delete_token_b64url(&self) -> String {
        encode_token_b64url(self.delete_token.as_bytes())
    }
}

impl core::fmt::Debug for LinkReceipt {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LinkReceipt")
            .field("link", &"..")
            .field("scheme_link", &"..")
            .field("container_id", &self.container_id)
            .field("delete_token", &self.delete_token)
            .field("expires_at", &self.expires_at)
            .field("files", &self.files)
            .field("bytes", &self.bytes)
            .field("skipped", &self.skipped)
            .finish()
    }
}

/// A fetched and cryptographically verified offline link container ready to be
/// inspected and downloaded to disk or memory.
pub struct IncomingLink {
    endpoint: StoreEndpoint,
    container_id: ContainerId,
    content_key: ContentKey,
    manifest: LinkManifest,
    paths: Vec<SafePath>,
    summary: OfferSummary,
}

impl core::fmt::Debug for IncomingLink {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("IncomingLink")
            .field("container_id", &self.container_id)
            .field("summary", &self.summary)
            .finish()
    }
}

impl IncomingLink {
    /// Summary of the decrypted and validated manifest (files, directories,
    /// total bytes, top-level names, and whether it is a displayable text).
    pub fn summary(&self) -> &OfferSummary {
        &self.summary
    }

    /// Opaque container identifier of this offline link.
    pub const fn container_id(&self) -> ContainerId {
        self.container_id
    }

    /// Fetch, decrypt, and verify an offline link's manifest without writing
    /// anything to disk.
    pub async fn fetch(opts: &StoreReceiveOptions, link: &str, stop: &Stop) -> Result<Self> {
        fetch_link(opts, link, stop).await
    }

    /// Download, decrypt, verify BLAKE3, and safely place every file in this
    /// offline container under `dest` (never overwriting existing files).
    pub async fn download_to(
        self,
        dest: &Path,
        events: Events,
        stop: &Stop,
    ) -> Result<ReceiveReport> {
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        let dest_owned = dest.to_path_buf();
        let entries_clone = self.manifest.entries.clone();
        let paths_clone = self.paths.clone();
        let top_clone = self.summary.top_level.clone();
        let total_size = self.manifest.total_size;
        let stop_prep = stop.clone();

        let mut prep_task = tokio::task::spawn_blocking(move || {
            prepare_destination_tree(
                &dest_owned,
                &entries_clone,
                &paths_clone,
                &top_clone,
                total_size,
                &stop_prep,
            )
        });
        let prep_res = tokio::select! {
            biased;
            () = stop.stopped() => {
                if let Ok(Ok(Some(prepared))) = prep_task.await {
                    drop_created_blocking(prepared.created).await;
                }
                return Err(Error::Stopped);
            }
            res = &mut prep_task => res.map_err(|_| Error::Protocol("destination preparation task failed"))??,
        };
        let Some(prepared) = prep_res else {
            return Err(Error::Stopped);
        };

        let gate = Arc::new(PlacementGate::new(None));
        let progress = progress_from(&events);
        let done = Arc::new(AtomicU64::new(0));
        let state = prepared.state;
        let mut created = prepared.created;
        created.attach_gate(Arc::clone(&gate));
        let mut top_placed: Vec<Option<PathBuf>> = prepared
            .renames
            .iter()
            .map(|(_, to)| Some(prepared.canonical_dir.join(to)))
            .collect();
        let mut report = ReceiveReport::default();

        let outcome: Result<()> = async {
            for (i, target_opt) in prepared.targets.into_iter().enumerate() {
                if stop.is_stopped() {
                    return Err(Error::Stopped);
                }
                let Some(target) = target_opt else {
                    continue;
                };
                let entry_idx = u32::try_from(i).map_err(|_| Error::Protocol("entry index"))?;
                let placed = download_entry(
                    &self.endpoint,
                    self.container_id,
                    &self.content_key,
                    entry_idx,
                    target,
                    &done,
                    total_size,
                    &progress,
                    stop,
                    Arc::clone(&state),
                    Arc::clone(&gate),
                )
                .await?;
                match placed {
                    Some(final_path) => {
                        report.files_ok = report.files_ok.saturating_add(1);
                        if let Some(&slot) = prepared.top_file_slots.get(&u64::from(entry_idx))
                            && let Some(cell) = top_placed.get_mut(slot)
                        {
                            *cell = Some(final_path);
                        }
                    }
                    None => {
                        report.files_failed = report.files_failed.saturating_add(1);
                        if let Some(&slot) = prepared.top_file_slots.get(&u64::from(entry_idx))
                            && let Some(cell) = top_placed.get_mut(slot)
                        {
                            *cell = None;
                        }
                    }
                }
            }
            Ok(())
        }
        .await;

        if let Err(e) = outcome {
            gate.signal_halt();
            gate.shutdown().await;
            drop_created_blocking(created).await;
            return Err(e);
        }
        gate.shutdown().await;
        created.keep = true;
        report.placed = top_placed.into_iter().flatten().collect();
        report.bytes = done.load(Ordering::Relaxed);
        Ok(report)
    }

    /// Download and verify a text offline link strictly in memory (writes
    /// nothing to disk).
    pub async fn download_text(self, stop: &Stop) -> Result<ReceiveReport> {
        if !self.summary.text {
            return Err(Error::InvalidOffer("not a text link".into()));
        }
        let entry = self
            .manifest
            .entries
            .first()
            .ok_or_else(|| Error::InvalidOffer("empty text manifest".into()))?;
        let expected_hash = entry.hash.ok_or(Error::Protocol("file without hash"))?;
        let size = entry.size;
        let cap = usize::try_from(size).map_err(|_| Error::Protocol("text size"))?;
        let chunks = chunk_count(size).ok_or(Error::Protocol("file too large"))?;
        let cipher = EntryCipher::new(&self.content_key, self.container_id.as_bytes(), 0);

        let mut buf = Vec::with_capacity(cap);
        let mut hasher = blake3::Hasher::new();
        let mut remaining = size;
        for i in 0..chunks {
            if stop.is_stopped() {
                return Err(Error::Stopped);
            }
            let idx = u32::try_from(i).map_err(|_| Error::Protocol("chunk index"))?;
            let path = chunk_path(self.container_id, 0, idx);
            let ct = http_request(
                &self.endpoint,
                Method::GET,
                &path,
                None,
                None,
                Bytes::new(),
                MAX_ENCRYPTED_CHUNK_BYTES,
                CHUNK_TIMEOUT,
                stop,
            )
            .await?;
            let last = i.saturating_add(1) == chunks;
            let plain = cipher.open(idx, last, &ct)?;
            let want = remaining.min(limits::CHUNK_SIZE);
            if plain.len() as u64 != want {
                return Err(Error::Protocol("chunk has the wrong length"));
            }
            hasher.update(&plain);
            buf.extend_from_slice(&plain);
            remaining = remaining.saturating_sub(want);
        }

        let mut report = ReceiveReport {
            bytes: size,
            ..ReceiveReport::default()
        };
        if hasher.finalize().as_bytes() == &expected_hash
            && let Ok(text) = String::from_utf8(buf)
        {
            report.files_ok = 1;
            report.text = Some(text);
        } else {
            report.files_failed = 1;
        }
        Ok(report)
    }
}

/// Upload one or more local files or directories as an encrypted offline link
/// container on the configured store server.
pub async fn send_link(
    opts: &StoreSendOptions,
    paths: Vec<PathBuf>,
    events: Events,
    stop: &Stop,
) -> Result<LinkReceipt> {
    if stop.is_stopped() {
        return Err(Error::Stopped);
    }
    let endpoint = StoreEndpoint::parse(&opts.store_url)?;
    validate_ttl(opts.ttl_secs)?;
    let (sources, skipped) = tokio::task::spawn_blocking(move || transfer::scan(&paths))
        .await
        .map_err(|_| Error::Protocol("scan task failed"))??;
    upload_sources(
        &endpoint,
        opts.ttl_secs,
        sources,
        skipped,
        false,
        events,
        stop,
    )
    .await
}

/// Upload a short UTF-8 text as an encrypted offline link container.
pub async fn send_text_link(
    opts: &StoreSendOptions,
    text: &str,
    name: &str,
    events: Events,
    stop: &Stop,
) -> Result<LinkReceipt> {
    if stop.is_stopped() {
        return Err(Error::Stopped);
    }
    let endpoint = StoreEndpoint::parse(&opts.store_url)?;
    validate_ttl(opts.ttl_secs)?;
    let source = transfer::text_entry(text, name)?;
    upload_sources(
        &endpoint,
        opts.ttl_secs,
        vec![source],
        0,
        true,
        events,
        stop,
    )
    .await
}

/// Fetch and verify the encrypted manifest of an offline link without writing
/// any files to disk.
pub async fn fetch_link(
    opts: &StoreReceiveOptions,
    link: &str,
    stop: &Stop,
) -> Result<IncomingLink> {
    if stop.is_stopped() {
        return Err(Error::Stopped);
    }
    let endpoint = StoreEndpoint::parse(&opts.store_url)?;
    let parsed = OfflineLink::parse(link)?;
    let container_id = parsed.container_id();
    let link_key = LinkKey::from_bytes(*parsed.key());
    let keys = derive_link_keys(&link_key, container_id.as_bytes());

    let path = manifest_path(container_id);
    let ct = http_request(
        &endpoint,
        Method::GET,
        &path,
        None,
        None,
        Bytes::new(),
        MAX_ENCRYPTED_MANIFEST_BYTES,
        CONTROL_TIMEOUT,
        stop,
    )
    .await?;
    let pt = open_link_manifest(&keys.manifest, container_id.as_bytes(), &ct)?;
    let manifest = LinkManifest::decode(&pt)?;
    if manifest.container_id != container_id {
        return Err(Error::InvalidOffer(
            "manifest container identifier does not match link".into(),
        ));
    }
    let paths = check_entries(manifest.entries.iter())?;
    let summary = summarize_entries(
        &manifest.entries,
        &paths,
        manifest.total_size,
        manifest.text,
    );
    Ok(IncomingLink {
        endpoint,
        container_id,
        content_key: keys.content,
        manifest,
        paths,
        summary,
    })
}

/// Convenience wrapper: fetch an offline link and download all its files under
/// `dest` (using the same safe-placement guarantees as live transfers).
pub async fn receive_link(
    opts: &StoreReceiveOptions,
    link: &str,
    dest: &Path,
    events: Events,
    stop: &Stop,
) -> Result<ReceiveReport> {
    let incoming = fetch_link(opts, link, stop).await?;
    incoming.download_to(dest, events, stop).await
}

/// Delete an offline container before it expires using its secret
/// [`DeleteToken`].
pub async fn delete_link(
    opts: &StoreReceiveOptions,
    container_id: ContainerId,
    delete_token: &DeleteToken,
    stop: &Stop,
) -> Result<()> {
    if stop.is_stopped() {
        return Err(Error::Stopped);
    }
    let endpoint = StoreEndpoint::parse(&opts.store_url)?;
    let path = container_path(container_id);
    let bearer = encode_token_b64url(delete_token.as_bytes());
    let _ = http_request(
        &endpoint,
        Method::DELETE,
        &path,
        Some(&bearer),
        None,
        Bytes::new(),
        MAX_STORE_CONTROL_BYTES,
        CONTROL_TIMEOUT,
        stop,
    )
    .await?;
    Ok(())
}

/// Delete an offline container before it expires using a base64url-encoded
/// delete token string (as printed by `totaldrop send --link`).
pub async fn delete_link_with_token(
    opts: &StoreReceiveOptions,
    container_id: ContainerId,
    token_b64url: &str,
    stop: &Stop,
) -> Result<()> {
    let raw = parse_token_b64url(token_b64url.trim())?;
    let token = DeleteToken::from_bytes(raw);
    delete_link(opts, container_id, &token, stop).await
}

/// Report an abusive offline container by its opaque [`ContainerId`] only.
///
/// Takes [`ContainerId`] — never [`OfflineLink`] or [`LinkKey`] — so the
/// decryption secret cannot be sent to the store server by construction.
pub async fn report_abuse(
    opts: &StoreReceiveOptions,
    container_id: ContainerId,
    category: AbuseCategory,
    note: Option<String>,
    stop: &Stop,
) -> Result<()> {
    if stop.is_stopped() {
        return Err(Error::Stopped);
    }
    let endpoint = StoreEndpoint::parse(&opts.store_url)?;
    let sanitized = note
        .map(|n| sanitize_abuse_note(&n))
        .filter(|n| !n.is_empty());
    let body = AbuseReport {
        category,
        note: sanitized,
    }
    .encode();
    let path = report_path(container_id);
    let _ = http_request(
        &endpoint,
        Method::POST,
        &path,
        None,
        Some(CBOR_MIME),
        Bytes::from(body),
        MAX_STORE_CONTROL_BYTES,
        CONTROL_TIMEOUT,
        stop,
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Internal upload & download pipelines

fn validate_ttl(ttl_secs: u64) -> Result<()> {
    if !(MIN_TTL_SECS..=MAX_TTL_SECS).contains(&ttl_secs) {
        return Err(Error::Store(format!(
            "lifetime must be between {MIN_TTL_SECS} and {MAX_TTL_SECS} seconds"
        )));
    }
    Ok(())
}

fn encrypted_budget(entries: &[Entry]) -> Result<(u64, u64, usize)> {
    let mut plaintext_total: u64 = 0;
    let mut encrypted_total: u64 = 0;
    let mut files: usize = 0;
    let tag = u64::try_from(TAG_SIZE).unwrap_or(16);
    for entry in entries {
        if entry.kind == EntryKind::File {
            files = files.saturating_add(1);
            plaintext_total = plaintext_total
                .checked_add(entry.size)
                .ok_or_else(|| Error::Store(TOO_LARGE.into()))?;
            let chunks = chunk_count(entry.size).ok_or(Error::Protocol("file too large"))?;
            let overhead = chunks
                .checked_mul(tag)
                .ok_or_else(|| Error::Store(TOO_LARGE.into()))?;
            let entry_ct = entry
                .size
                .checked_add(overhead)
                .ok_or_else(|| Error::Store(TOO_LARGE.into()))?;
            encrypted_total = encrypted_total
                .checked_add(entry_ct)
                .ok_or_else(|| Error::Store(TOO_LARGE.into()))?;
        }
    }
    if encrypted_total > MAX_CONTAINER_BYTES {
        return Err(Error::Store(TOO_LARGE.into()));
    }
    Ok((plaintext_total, encrypted_total, files))
}

async fn upload_sources(
    endpoint: &StoreEndpoint,
    ttl_secs: u64,
    sources: Vec<SourceEntry>,
    skipped: usize,
    text: bool,
    events: Events,
    stop: &Stop,
) -> Result<LinkReceipt> {
    let entries: Vec<Entry> = sources.iter().map(|s| s.entry.clone()).collect();
    let (total_size, declared_bytes, files) = encrypted_budget(&entries)?;

    // ContainerId is always 16 bytes in deterministic CBOR, so measuring the
    // encoded manifest with a placeholder ID gives the exact sealed length.
    let probe_manifest = LinkManifest {
        container_id: ContainerId::from_bytes([0u8; 16]),
        entries: entries.clone(),
        total_size,
        chunk_size: limits::CHUNK_SIZE,
        text,
    };
    let manifest_bytes = u64::try_from(
        probe_manifest
            .encode()
            .len()
            .saturating_add(MANIFEST_OVERHEAD),
    )
    .map_err(|_| Error::Store(TOO_LARGE.into()))?;
    if manifest_bytes > u64::try_from(MAX_ENCRYPTED_MANIFEST_BYTES).unwrap_or(u64::MAX) {
        return Err(Error::InvalidOffer("manifest exceeds limit".into()));
    }

    // Step 1: Fetch stateless PoW challenge.
    let chal_bytes = http_request(
        endpoint,
        Method::GET,
        CHALLENGE_PATH,
        None,
        None,
        Bytes::new(),
        MAX_STORE_CONTROL_BYTES,
        CONTROL_TIMEOUT,
        stop,
    )
    .await?;
    let challenge = PowChallenge::decode(&chal_bytes)?;
    if challenge.difficulty_bits > MAX_CLIENT_POW_DIFFICULTY {
        return Err(Error::Store(
            "server requested unsupported proof-of-work difficulty".into(),
        ));
    }

    // Step 2: Solve PoW off the async worker pool, respecting Stop.
    let c_clone = challenge.clone();
    let cancel_pow = Arc::new(AtomicBool::new(stop.is_stopped()));
    let cancel_worker = Arc::clone(&cancel_pow);
    let solve_task = tokio::task::spawn_blocking(move || {
        solve_pow_cancellable(
            &c_clone.nonce,
            c_clone.difficulty_bits,
            c_clone.expires_at,
            &c_clone.mac,
            MAX_POW_ATTEMPTS,
            &cancel_worker,
        )
    });
    let counter = tokio::select! {
        biased;
        () = stop.stopped() => {
            cancel_pow.store(true, Ordering::Relaxed);
            return Err(Error::Stopped);
        }
        res = solve_task => match res {
            Ok(Ok(counter)) => counter,
            Ok(Err(PowError::Exhausted)) => {
                return Err(Error::Store("proof of work attempt budget exhausted; please try again".into()));
            }
            Ok(Err(PowError::InvalidDifficulty)) => {
                return Err(Error::Protocol("invalid proof-of-work difficulty"));
            }
            Ok(Err(PowError::Cancelled)) => return Err(Error::Stopped),
            Err(_) => return Err(Error::Protocol("pow task failed")),
        },
    };

    // Step 3: Allocate container slot on the store server.
    let delete_token = DeleteToken::generate()?;
    let alloc_req = StoreAllocRequest {
        pow: PowSolution {
            nonce: challenge.nonce,
            difficulty_bits: challenge.difficulty_bits,
            expires_at: challenge.expires_at,
            mac: challenge.mac,
            counter,
        },
        ttl_secs,
        delete_token_hash: delete_token.hash(),
        declared_bytes,
        manifest_bytes,
    };
    let alloc_resp_bytes = http_request(
        endpoint,
        Method::POST,
        ALLOC_PATH,
        None,
        Some(CBOR_MIME),
        Bytes::from(alloc_req.encode()),
        MAX_STORE_CONTROL_BYTES,
        CONTROL_TIMEOUT,
        stop,
    )
    .await?;
    let alloc = StoreAllocResponse::decode(&alloc_resp_bytes)?;
    let container_id = alloc.container_id;
    let upload_bearer = encode_token_b64url(&alloc.upload_token);

    // Step 4: Derive keys and seal the real manifest carrying `container_id`.
    let link_key = LinkKey::generate()?;
    let keys = derive_link_keys(&link_key, container_id.as_bytes());
    let real_manifest = LinkManifest {
        container_id,
        entries,
        total_size,
        chunk_size: limits::CHUNK_SIZE,
        text,
    };
    let sealed_manifest = seal_link_manifest(
        &keys.manifest,
        container_id.as_bytes(),
        &real_manifest.encode(),
    )?;

    // Step 5: Upload encrypted manifest.
    let m_path = manifest_path(container_id);
    let _ = http_request(
        endpoint,
        Method::PUT,
        &m_path,
        Some(&upload_bearer),
        Some(OCTET_MIME),
        Bytes::from(sealed_manifest),
        MAX_STORE_CONTROL_BYTES,
        CONTROL_TIMEOUT,
        stop,
    )
    .await?;

    // Step 6: Upload encrypted 1 MiB STREAM chunks for every file entry.
    let progress = progress_from(&events);
    let mut uploaded_plain: u64 = 0;
    for (idx, source_entry) in sources.into_iter().enumerate() {
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        if source_entry.entry.kind != EntryKind::File {
            continue;
        }
        let entry_idx = u32::try_from(idx).map_err(|_| Error::Protocol("entry index"))?;
        upload_file_chunks(
            endpoint,
            container_id,
            &upload_bearer,
            &keys.content,
            entry_idx,
            source_entry,
            &mut uploaded_plain,
            total_size,
            &progress,
            stop,
        )
        .await?;
    }

    // Step 7: Finalize container (locks immutable, enables GET).
    let f_path = finalize_path(container_id);
    let _ = http_request(
        endpoint,
        Method::POST,
        &f_path,
        Some(&upload_bearer),
        None,
        Bytes::new(),
        MAX_STORE_CONTROL_BYTES,
        CONTROL_TIMEOUT,
        stop,
    )
    .await?;

    let offline = OfflineLink::new(container_id, *link_key.as_bytes());
    Ok(LinkReceipt {
        link: offline.to_https_url(),
        scheme_link: offline.to_scheme_url(),
        container_id,
        delete_token,
        expires_at: alloc.expires_at,
        files,
        bytes: total_size,
        skipped,
    })
}

#[allow(clippy::too_many_arguments)]
async fn upload_file_chunks(
    endpoint: &StoreEndpoint,
    container_id: ContainerId,
    upload_bearer: &str,
    content_key: &ContentKey,
    entry_idx: u32,
    source_entry: SourceEntry,
    uploaded_plain: &mut u64,
    total_size: u64,
    progress: &transfer::Progress,
    stop: &Stop,
) -> Result<()> {
    let entry = source_entry.entry;
    let size = entry.size;
    let expected_hash = entry.hash.ok_or(Error::Protocol("file without hash"))?;
    let chunks = chunk_count(size).ok_or(Error::Protocol("file too large"))?;
    let mut reader: Box<dyn AsyncRead + Send + Unpin> = match source_entry.source {
        Some(Source::Path(path)) => {
            let file = tokio::fs::File::open(&path).await?;
            if file.metadata().await?.len() != size {
                return Err(Error::Io(std::io::Error::other(format!(
                    "{} {}",
                    path.display(),
                    crate::error::CHANGED_AFTER_SCAN
                ))));
            }
            Box::new(file)
        }
        Some(Source::Bytes(data)) => {
            if data.len() as u64 != size {
                return Err(Error::Protocol("text size"));
            }
            Box::new(std::io::Cursor::new(data))
        }
        None => return Ok(()),
    };

    let cipher = EntryCipher::new(content_key, container_id.as_bytes(), u64::from(entry_idx));
    let mut hasher = blake3::Hasher::new();
    let mut remaining = size;
    let mut buf = vec![0u8; CHUNK_SIZE];
    for c in 0..chunks {
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        let want = usize::try_from(remaining.min(limits::CHUNK_SIZE))
            .map_err(|_| Error::Protocol("chunk size"))?;
        let slice = buf.get_mut(..want).ok_or(Error::Protocol("chunk size"))?;
        reader.read_exact(slice).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                Error::Io(std::io::Error::other(format!(
                    "file {}",
                    crate::error::CHANGED_AFTER_SCAN
                )))
            } else {
                Error::Io(e)
            }
        })?;
        hasher.update(slice);
        let last = c.saturating_add(1) == chunks;
        let chunk_idx = u32::try_from(c).map_err(|_| Error::Protocol("chunk index"))?;
        let ct = cipher.seal(chunk_idx, last, slice)?;
        let path = chunk_path(container_id, entry_idx, chunk_idx);
        let _ = http_request(
            endpoint,
            Method::PUT,
            &path,
            Some(upload_bearer),
            Some(OCTET_MIME),
            Bytes::from(ct),
            MAX_STORE_CONTROL_BYTES,
            CHUNK_TIMEOUT,
            stop,
        )
        .await?;
        remaining = remaining.saturating_sub(want as u64);
        *uploaded_plain = uploaded_plain.saturating_add(want as u64);
        progress(*uploaded_plain, total_size);
    }
    if hasher.finalize().as_bytes() != &expected_hash {
        return Err(Error::Io(std::io::Error::other(format!(
            "file {}",
            crate::error::CHANGED_AFTER_SCAN
        ))));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn download_entry(
    endpoint: &StoreEndpoint,
    container_id: ContainerId,
    content_key: &ContentKey,
    entry_idx: u32,
    target: transfer::Target,
    done: &Arc<AtomicU64>,
    total: u64,
    progress: &transfer::Progress,
    stop: &Stop,
    state: Arc<transfer::ReceiveShared>,
    gate: Arc<PlacementGate>,
) -> Result<Option<PathBuf>> {
    let size = target.entry.size;
    let expected_hash = target
        .entry
        .hash
        .ok_or(Error::Protocol("file without hash"))?;
    let chunks = chunk_count(size).ok_or(Error::Protocol("file too large"))?;
    let cipher = EntryCipher::new(content_key, container_id.as_bytes(), u64::from(entry_idx));
    let parent = target
        .final_path
        .parent()
        .ok_or(Error::Protocol("no parent directory"))?
        .to_path_buf();

    let (mut file, part) = create_part_file(&parent, state, Arc::clone(&gate))?;

    let result: Result<bool> = async {
        let mut hasher = blake3::Hasher::new();
        let mut remaining = size;
        for c in 0..chunks {
            if stop.is_stopped() || gate.is_halted() {
                return Err(Error::Stopped);
            }
            let chunk_idx = u32::try_from(c).map_err(|_| Error::Protocol("chunk index"))?;
            let path = chunk_path(container_id, entry_idx, chunk_idx);
            let ct = http_request(
                endpoint,
                Method::GET,
                &path,
                None,
                None,
                Bytes::new(),
                MAX_ENCRYPTED_CHUNK_BYTES,
                CHUNK_TIMEOUT,
                stop,
            )
            .await?;
            let last = c.saturating_add(1) == chunks;
            let plain = cipher.open(chunk_idx, last, &ct)?;
            let want = remaining.min(limits::CHUNK_SIZE);
            if plain.len() as u64 != want {
                return Err(Error::Protocol("chunk has the wrong length"));
            }
            hasher.update(&plain);
            file.write_all(&plain).await?;
            remaining = remaining.saturating_sub(want);
            let now = done.fetch_add(want, Ordering::Relaxed).saturating_add(want);
            progress(now, total);
        }
        file.flush().await?;
        file.sync_all().await?;
        Ok(hasher.finalize().as_bytes() == &expected_hash)
    }
    .await;

    match result {
        Ok(true) => {
            if stop.is_stopped() {
                drop(file);
                gate.cleanup_part(part).await;
                return Err(Error::Stopped);
            }
            if let Some(m) = target.entry.mtime {
                let std_file = file.into_std().await;
                if let Some(t) = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(m)) {
                    let _ = std_file.set_modified(t);
                }
                drop(std_file);
            } else {
                drop(file);
            }
            let name = target
                .final_path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or(Error::Protocol("bad file name"))?
                .to_owned();
            let placed = gate.place_part(stop, part, parent, name).await?;
            Ok(Some(placed))
        }
        Ok(false) => {
            drop(file);
            gate.cleanup_part(part).await;
            Ok(None)
        }
        Err(e) => {
            drop(file);
            gate.cleanup_part(part).await;
            Err(e)
        }
    }
}

// ---------------------------------------------------------------------------
// Zero-new-dep HTTP/1.1 + TLS 1.3 transport (never sends Origin header)

fn tls_client_config() -> Result<Arc<rustls::ClientConfig>> {
    static CONFIG: OnceLock<std::result::Result<Arc<rustls::ClientConfig>, &'static str>> =
        OnceLock::new();
    let cached = CONFIG.get_or_init(|| {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let mut cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| "tls configuration failed")?
        .with_root_certificates(roots)
        .with_no_client_auth();
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Arc::new(cfg))
    });
    match cached {
        Ok(cfg) => Ok(Arc::clone(cfg)),
        Err(msg) => Err(Error::Store((*msg).into())),
    }
}

#[allow(clippy::too_many_arguments)]
async fn http_request(
    endpoint: &StoreEndpoint,
    method: Method,
    path: &str,
    bearer: Option<&str>,
    content_type: Option<&str>,
    body: Bytes,
    max_response_bytes: usize,
    timeout: Duration,
    stop: &Stop,
) -> Result<Bytes> {
    let work = async {
        let addr = endpoint.connect_addr();
        let tcp = TcpStream::connect(&addr)
            .await
            .map_err(|e| Error::Store(format!("connect failed: {e}")))?;
        let full_path = endpoint.full_path(path);
        let mut builder = Request::builder()
            .method(method)
            .uri(&full_path)
            .header(HOST, &endpoint.host_header)
            .header(CONTENT_LENGTH, body.len().to_string());
        if let Some(ct) = content_type {
            builder = builder.header(CONTENT_TYPE, ct);
        }
        if let Some(tok) = bearer {
            builder = builder.header(AUTHORIZATION, format!("Bearer {tok}"));
        }
        let req = builder
            .body(Full::new(body))
            .map_err(|_| Error::Store("failed to build request".into()))?;

        if endpoint.tls {
            let connector = TlsConnector::from(tls_client_config()?);
            let server_name = ServerName::try_from(endpoint.host.clone())
                .map_err(|_| Error::Store(BAD_URL.into()))?;
            let tls_stream = connector
                .connect(server_name, tcp)
                .await
                .map_err(|e| Error::Store(format!("tls handshake failed: {e}")))?;
            send_http1(tls_stream, req, max_response_bytes).await
        } else {
            send_http1(tcp, req, max_response_bytes).await
        }
    };

    tokio::select! {
        biased;
        () = stop.stopped() => Err(Error::Stopped),
        res = tokio::time::timeout(timeout, work) => match res {
            Ok(inner) => inner,
            Err(_) => Err(Error::Store("request timed out".into())),
        },
    }
}

async fn send_http1<S>(
    stream: S,
    req: Request<Full<Bytes>>,
    max_response_bytes: usize,
) -> Result<Bytes>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let io = TokioIo::new(stream);
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| Error::Store(format!("http handshake failed: {e}")))?;
    let driver = tokio::spawn(async move {
        let _ = conn.await;
    });
    let resp = sender.send_request(req).await.map_err(|e| {
        driver.abort();
        Error::Store(format!("http request failed: {e}"))
    })?;
    let status = resp.status();
    let collected = Limited::new(resp.into_body(), max_response_bytes)
        .collect()
        .await
        .map_err(|_| {
            driver.abort();
            Error::Store("response body exceeded limit or connection broke".into())
        })?;
    driver.abort();
    let bytes = collected.to_bytes();

    if status.is_success() {
        return Ok(bytes);
    }
    Err(map_http_error(status, &bytes))
}

fn map_http_error(status: StatusCode, body: &[u8]) -> Error {
    let parsed_reason = StoreErrorBody::decode(body).ok().map(|b| b.reason);
    match status {
        StatusCode::NOT_FOUND => Error::Store(NOT_FOUND.into()),
        StatusCode::TOO_MANY_REQUESTS => Error::Store(RATE_LIMITED.into()),
        StatusCode::PAYLOAD_TOO_LARGE => Error::Store(TOO_LARGE.into()),
        StatusCode::FORBIDDEN => {
            Error::Store(parsed_reason.unwrap_or_else(|| "rejected by store server".to_owned()))
        }
        _ => Error::Store(parsed_reason.unwrap_or_else(|| format!("HTTP {}", status.as_u16()))),
    }
}

/// Helper for tests and callers parsing a CLI container argument (either a full
/// offline link or a bare 22-character base64url container ID) without exposing
/// any link key.
pub fn container_id_from_arg(arg: &str) -> Result<ContainerId> {
    if OfflineLink::looks_like_link(arg) {
        return Ok(OfflineLink::parse(arg)?.container_id());
    }
    Ok(ContainerId::parse_b64url(arg.trim())?)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use tokio::net::TcpListener;
    use totaldrop_crypto::link::{compute_pow_mac, verify_delete_token, verify_pow};
    use totaldrop_proto::store::{StoreRoute, parse_route, parse_token_b64url};

    #[test]
    fn endpoint_url_policy_matches_rendezvous() {
        assert!(StoreEndpoint::parse("https://store.totaldrop.app").is_ok());
        assert!(StoreEndpoint::parse("https://store.totaldrop.app:8443/prefix").is_ok());
        assert!(StoreEndpoint::parse("http://127.0.0.1:4200").is_ok());
        assert!(StoreEndpoint::parse("http://localhost:4200").is_ok());
        assert!(StoreEndpoint::parse("http://[::1]:4200").is_ok());

        let remote_http = StoreEndpoint::parse("http://store.totaldrop.app").unwrap_err();
        assert!(remote_http.is_bad_store_address());
        let with_creds = StoreEndpoint::parse("https://user:pass@store.totaldrop.app").unwrap_err();
        assert!(with_creds.is_bad_store_address());
        let with_query = StoreEndpoint::parse("https://store.totaldrop.app?a=1").unwrap_err();
        assert!(with_query.is_bad_store_address());
        let with_frag = StoreEndpoint::parse("https://store.totaldrop.app#sec").unwrap_err();
        assert!(with_frag.is_bad_store_address());
        let bad_scheme = StoreEndpoint::parse("ftp://store.totaldrop.app").unwrap_err();
        assert!(bad_scheme.is_bad_store_address());
    }

    #[test]
    fn error_predicates_and_container_id_from_arg() {
        assert!(Error::Store(NOT_FOUND_REASONS[0].into()).is_store_not_found());
        assert!(Error::Store(RATE_LIMITED.into()).is_store_rate_limited());
        assert!(Error::Store(TOO_LARGE.into()).is_store_too_large());
        assert!(Error::Store(BAD_ADDRESS[0].into()).is_bad_store_address());
        assert_eq!(
            Error::Store(RATE_LIMITED.into()).cause(),
            crate::Cause::Unknown
        );

        let id = ContainerId::from_bytes([0x42; 16]);
        let link = OfflineLink::new(id, [0x99; 32]);
        assert_eq!(container_id_from_arg(&link.to_https_url()).unwrap(), id);
        assert_eq!(container_id_from_arg(&link.to_scheme_url()).unwrap(), id);
        assert_eq!(container_id_from_arg(&id.to_b64url()).unwrap(), id);
        assert!(container_id_from_arg("not-an-id").is_err());
    }

    // Minimal loopback HTTP/1.1 mock store server for core unit tests.
    struct MockContainer {
        upload_token: [u8; 32],
        delete_token_hash: [u8; 32],
        manifest: Option<Vec<u8>>,
        chunks: HashMap<(u32, u32), Vec<u8>>,
        finalized: bool,
    }

    struct MockStore {
        secret: [u8; 32],
        containers: HashMap<ContainerId, MockContainer>,
        saw_origin_header: bool,
        reports: Vec<(ContainerId, Vec<u8>)>,
        tamper_chunk: bool,
        tamper_manifest: bool,
        force_status: Option<u16>,
        oversize_response: bool,
        pow_difficulty: u8,
    }

    async fn spawn_mock_store() -> (String, Arc<Mutex<MockStore>>) {
        let state = Arc::new(Mutex::new(MockStore {
            secret: [0x77; 32],
            containers: HashMap::new(),
            saw_origin_header: false,
            reports: Vec::new(),
            tamper_chunk: false,
            tamper_manifest: false,
            force_status: None,
            oversize_response: false,
            pow_difficulty: 4,
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let shared = Arc::clone(&state);
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let shared = Arc::clone(&shared);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let header_end;
                    loop {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let header_str = String::from_utf8_lossy(&buf[..header_end]).into_owned();
                    let mut lines = header_str.split("\r\n");
                    let req_line = lines.next().unwrap_or("");
                    let mut parts = req_line.split_whitespace();
                    let method = parts.next().unwrap_or("").to_owned();
                    let path = parts.next().unwrap_or("").to_owned();
                    let mut content_len: usize = 0;
                    let mut auth_bearer: Option<String> = None;
                    let mut has_origin = false;
                    for line in lines {
                        if let Some((k, v)) = line.split_once(':') {
                            let kl = k.trim().to_ascii_lowercase();
                            let vt = v.trim();
                            if kl == "content-length" {
                                content_len = vt.parse().unwrap_or(0);
                            } else if kl == "authorization" {
                                auth_bearer = vt.strip_prefix("Bearer ").map(str::to_owned);
                            } else if kl == "origin" {
                                has_origin = true;
                            }
                        }
                    }
                    while buf.len() < header_end + content_len {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = &buf[header_end..header_end + content_len];

                    let (status, resp_body) = {
                        let mut st = shared.lock().unwrap();
                        if has_origin {
                            st.saw_origin_header = true;
                        }
                        if st.oversize_response {
                            (200, vec![b'x'; MAX_STORE_CONTROL_BYTES + 128])
                        } else if let Some(code) = st.force_status {
                            (
                                code,
                                StoreErrorBody {
                                    reason: "forced".into(),
                                }
                                .encode(),
                            )
                        } else {
                            handle_mock(&mut st, &method, &path, auth_bearer.as_deref(), body)
                        }
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.write_all(&resp_body).await;
                });
            }
        });
        (format!("http://{addr}"), state)
    }

    fn handle_mock(
        st: &mut MockStore,
        method: &str,
        path: &str,
        bearer: Option<&str>,
        body: &[u8],
    ) -> (u16, Vec<u8>) {
        match (method, parse_route(path)) {
            ("GET", Some(StoreRoute::Challenge)) => {
                let nonce = [0x12; 32];
                let diff = st.pow_difficulty;
                let exp = 2_000_000_000;
                let mac = compute_pow_mac(&st.secret, &nonce, diff, exp);
                (
                    200,
                    PowChallenge {
                        nonce,
                        difficulty_bits: diff,
                        expires_at: exp,
                        mac,
                    }
                    .encode(),
                )
            }
            ("POST", Some(StoreRoute::Alloc)) => {
                let req = StoreAllocRequest::decode(body).unwrap();
                assert!(verify_pow(
                    &req.pow.nonce,
                    req.pow.difficulty_bits,
                    req.pow.expires_at,
                    &req.pow.mac,
                    req.pow.counter
                ));
                let id = ContainerId::generate().unwrap();
                let upload_token = [0xAA; 32];
                st.containers.insert(
                    id,
                    MockContainer {
                        upload_token,
                        delete_token_hash: req.delete_token_hash,
                        manifest: None,
                        chunks: HashMap::new(),
                        finalized: false,
                    },
                );
                (
                    201,
                    StoreAllocResponse {
                        container_id: id,
                        upload_token,
                        expires_at: 2_000_000_000,
                    }
                    .encode(),
                )
            }
            ("PUT", Some(StoreRoute::Manifest(id))) => {
                let Some(tok) = bearer.and_then(|b| parse_token_b64url(b).ok()) else {
                    return (403, Vec::new());
                };
                let Some(c) = st.containers.get_mut(&id) else {
                    return (404, Vec::new());
                };
                if c.upload_token != tok || c.finalized {
                    return (403, Vec::new());
                }
                c.manifest = Some(body.to_vec());
                (204, Vec::new())
            }
            (
                "PUT",
                Some(StoreRoute::Chunk {
                    container_id,
                    entry,
                    index,
                }),
            ) => {
                let Some(tok) = bearer.and_then(|b| parse_token_b64url(b).ok()) else {
                    return (403, Vec::new());
                };
                let Some(c) = st.containers.get_mut(&container_id) else {
                    return (404, Vec::new());
                };
                if c.upload_token != tok || c.finalized {
                    return (403, Vec::new());
                }
                c.chunks.insert((entry, index), body.to_vec());
                (204, Vec::new())
            }
            ("POST", Some(StoreRoute::Finalize(id))) => {
                let Some(c) = st.containers.get_mut(&id) else {
                    return (404, Vec::new());
                };
                c.finalized = true;
                (204, Vec::new())
            }
            ("GET", Some(StoreRoute::Manifest(id))) => {
                let Some(c) = st.containers.get(&id) else {
                    return (404, Vec::new());
                };
                if !c.finalized {
                    return (404, Vec::new());
                }
                let mut data = c.manifest.clone().unwrap();
                if st.tamper_manifest {
                    data[0] ^= 0x01;
                }
                (200, data)
            }
            (
                "GET",
                Some(StoreRoute::Chunk {
                    container_id,
                    entry,
                    index,
                }),
            ) => {
                let Some(c) = st.containers.get(&container_id) else {
                    return (404, Vec::new());
                };
                if !c.finalized {
                    return (404, Vec::new());
                }
                let Some(mut data) = c.chunks.get(&(entry, index)).cloned() else {
                    return (404, Vec::new());
                };
                if st.tamper_chunk {
                    data[0] ^= 0x01;
                }
                (200, data)
            }
            ("DELETE", Some(StoreRoute::Container(id))) => {
                let Some(tok) = bearer.and_then(|b| parse_token_b64url(b).ok()) else {
                    return (403, Vec::new());
                };
                let Some(c) = st.containers.get(&id) else {
                    return (404, Vec::new());
                };
                if !verify_delete_token(&tok, &c.delete_token_hash) {
                    return (403, Vec::new());
                }
                st.containers.remove(&id);
                (204, Vec::new())
            }
            ("POST", Some(StoreRoute::Report(id))) => {
                st.reports.push((id, body.to_vec()));
                (202, Vec::new())
            }
            _ => (404, Vec::new()),
        }
    }

    #[tokio::test]
    async fn full_file_dir_text_no_clobber_delete_report_and_tamper_flows() {
        let (url, mock) = spawn_mock_store().await;
        let src = tempfile::tempdir().unwrap();
        let nested = src.path().join("album");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("photo.bin"), b"hello offline world").unwrap();
        std::fs::write(nested.join("empty.txt"), b"").unwrap();

        let send_opts = StoreSendOptions::new(&url);
        let recv_opts = StoreReceiveOptions::new(&url);
        let stop = Stop::new();

        // 1. Multi-file directory upload & download.
        let receipt = send_link(&send_opts, vec![nested.clone()], crate::no_events(), &stop)
            .await
            .unwrap();
        assert_eq!(receipt.files, 2);
        assert_eq!(receipt.bytes, 19);
        assert!(!format!("{receipt:?}").contains(&receipt.link));

        // Pre-populate conflicting top-level directory to verify no-clobber!
        let dest = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dest.path().join("album")).unwrap();
        std::fs::write(dest.path().join("album").join("keep.txt"), b"original").unwrap();

        let report = receive_link(
            &recv_opts,
            &receipt.link,
            dest.path(),
            crate::no_events(),
            &stop,
        )
        .await
        .unwrap();
        assert_eq!(report.files_ok, 2);
        assert_eq!(report.files_failed, 0);
        // Existing directory preserved untouched, new copy placed as "album (2)".
        assert_eq!(
            std::fs::read(dest.path().join("album").join("keep.txt")).unwrap(),
            b"original"
        );
        assert_eq!(
            std::fs::read(dest.path().join("album (2)").join("photo.bin")).unwrap(),
            b"hello offline world"
        );
        assert_eq!(
            std::fs::read(dest.path().join("album (2)").join("empty.txt")).unwrap(),
            b""
        );

        // 2. Tampered chunk fails authentication and leaves ZERO .part or empty dirs.
        mock.lock().unwrap().tamper_chunk = true;
        let dest_tamper = tempfile::tempdir().unwrap();
        let err = receive_link(
            &recv_opts,
            &receipt.link,
            dest_tamper.path(),
            crate::no_events(),
            &stop,
        )
        .await
        .unwrap_err();
        assert!(matches!(
            err,
            Error::Protocol("message failed authentication")
        ));
        assert_eq!(std::fs::read_dir(dest_tamper.path()).unwrap().count(), 0);
        mock.lock().unwrap().tamper_chunk = false;

        // 3. Tampered manifest fails closed.
        mock.lock().unwrap().tamper_manifest = true;
        let err = fetch_link(&recv_opts, &receipt.link, &stop)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            Error::Protocol("message failed authentication")
        ));
        mock.lock().unwrap().tamper_manifest = false;

        // 4. Abuse report transmits ONLY opaque ContainerId and NEVER LinkKey.
        let parsed = OfflineLink::parse(&receipt.link).unwrap();
        report_abuse(
            &recv_opts,
            receipt.container_id,
            AbuseCategory::Spam,
            Some("abusive\u{202E}link".into()),
            &stop,
        )
        .await
        .unwrap();
        {
            let st = mock.lock().unwrap();
            assert!(!st.saw_origin_header);
            assert_eq!(st.reports.len(), 1);
            assert_eq!(st.reports[0].0, receipt.container_id);
            let rep = AbuseReport::decode(&st.reports[0].1).unwrap();
            assert_eq!(rep.category, AbuseCategory::Spam);
            assert_eq!(rep.note.as_deref(), Some("abusivelink"));
            // Raw LinkKey bytes must not appear in report payload.
            assert!(!st.reports[0].1.windows(32).any(|w| w == parsed.key()));
        }

        // 5. Wrong delete token rejected (403), valid delete token removes container (204 -> 404).
        let wrong_tok = DeleteToken::from_bytes([0x00; 32]);
        assert!(
            delete_link(&recv_opts, receipt.container_id, &wrong_tok, &stop)
                .await
                .is_err()
        );
        delete_link(
            &recv_opts,
            receipt.container_id,
            &receipt.delete_token,
            &stop,
        )
        .await
        .unwrap();
        let gone = fetch_link(&recv_opts, &receipt.link, &stop)
            .await
            .unwrap_err();
        assert!(gone.is_store_not_found());

        // 6. Text link round trip in memory.
        let text_receipt = send_text_link(
            &send_opts,
            "secret offline note",
            crate::TEXT_FILE,
            crate::no_events(),
            &stop,
        )
        .await
        .unwrap();
        let incoming = fetch_link(&recv_opts, &text_receipt.link, &stop)
            .await
            .unwrap();
        assert!(incoming.summary().text);
        let text_report = incoming.download_text(&stop).await.unwrap();
        assert_eq!(text_report.files_ok, 1);
        assert_eq!(text_report.text.as_deref(), Some("secret offline note"));

        // 7. HTTP 429 / 413 / oversized response mapping.
        mock.lock().unwrap().force_status = Some(429);
        assert!(
            fetch_link(&recv_opts, &text_receipt.link, &stop)
                .await
                .unwrap_err()
                .is_store_rate_limited()
        );
        mock.lock().unwrap().force_status = Some(413);
        assert!(
            fetch_link(&recv_opts, &text_receipt.link, &stop)
                .await
                .unwrap_err()
                .is_store_too_large()
        );
        mock.lock().unwrap().force_status = None;
        mock.lock().unwrap().oversize_response = true;
        assert!(
            fetch_link(&recv_opts, &text_receipt.link, &stop)
                .await
                .is_err()
        );
        mock.lock().unwrap().oversize_response = false;

        // 8. Stop cancels immediately.
        let stopped = Stop::new();
        stopped.stop();
        assert!(matches!(
            fetch_link(&recv_opts, &text_receipt.link, &stopped).await,
            Err(Error::Stopped)
        ));
    }

    #[test]
    fn proto_and_crypto_max_pow_difficulty_match() {
        assert_eq!(
            totaldrop_proto::store::MAX_POW_DIFFICULTY,
            totaldrop_crypto::link::MAX_POW_DIFFICULTY
        );
    }

    #[tokio::test]
    async fn client_rejects_excessive_pow_difficulty_and_caches_tls_config() {
        let cfg1 = tls_client_config().unwrap();
        let cfg2 = tls_client_config().unwrap();
        assert!(
            Arc::ptr_eq(&cfg1, &cfg2),
            "tls_client_config must reuse a cached ClientConfig across requests"
        );

        let (base_url, mock) = spawn_mock_store().await;
        mock.lock().unwrap().pow_difficulty = MAX_CLIENT_POW_DIFFICULTY + 1;
        let opts = StoreSendOptions {
            store_url: base_url,
            ttl_secs: DEFAULT_TTL_SECS,
        };
        let err = send_text_link(
            &opts,
            "hello",
            crate::TEXT_FILE,
            crate::no_events(),
            &Stop::new(),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, Error::Store(ref msg) if msg.contains("proof-of-work difficulty")),
            "expected excessive PoW difficulty error, got {err:?}"
        );
    }

    #[tokio::test]
    async fn two_send_link_calls_use_distinct_link_keys_and_container_ids() {
        let (url, _mock) = spawn_mock_store().await;
        let src = tempfile::tempdir().unwrap();
        let payload = b"single-use offline container payload";
        let file_path = src.path().join("sample.bin");
        std::fs::write(&file_path, payload).unwrap();

        let send_opts = StoreSendOptions::new(&url);
        let recv_opts = StoreReceiveOptions::new(&url);
        let stop = Stop::new();

        let r1 = send_link(
            &send_opts,
            vec![file_path.clone()],
            crate::no_events(),
            &stop,
        )
        .await
        .unwrap();
        let r2 = send_link(&send_opts, vec![file_path], crate::no_events(), &stop)
            .await
            .unwrap();

        let l1 = OfflineLink::parse(&r1.link).unwrap();
        let l2 = OfflineLink::parse(&r2.link).unwrap();
        assert_ne!(r1.container_id, r2.container_id);
        assert_ne!(l1.key(), l2.key());
        assert_ne!(r1.delete_token, r2.delete_token);

        let dest1 = tempfile::tempdir().unwrap();
        let dest2 = tempfile::tempdir().unwrap();
        receive_link(
            &recv_opts,
            &r1.link,
            dest1.path(),
            crate::no_events(),
            &stop,
        )
        .await
        .unwrap();
        receive_link(
            &recv_opts,
            &r2.link,
            dest2.path(),
            crate::no_events(),
            &stop,
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read(dest1.path().join("sample.bin")).unwrap(),
            payload
        );
        assert_eq!(
            std::fs::read(dest2.path().join("sample.bin")).unwrap(),
            payload
        );
    }
}
