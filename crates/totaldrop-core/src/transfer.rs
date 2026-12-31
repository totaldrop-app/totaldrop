// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! The transfer protocol (spec section 8): offer, accept, encrypted chunks
//! on data streams, verification and atomic placement.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::io::AsyncReadExt;
use tokio::sync::{Semaphore, mpsc};
use totaldrop_crypto::identity::{DeviceKeys, verify_signature};
use totaldrop_crypto::{CHUNK_SIZE, ContentKey, EntryCipher, TAG_SIZE};
use totaldrop_proto::wire::{
    Certificate, Control, DataHeader, Entry, EntryKind, MAX_FRAME, Manifest, RejectReason,
};
use totaldrop_proto::{SafePath, chunk_count, limits, validate_path};

use crate::error::{Error, Result, STREAM_FAILED, STREAM_STOPPED};
use crate::framing::{expect_frame, read_frame, write_frame};
use crate::secure::{SecureChannel, recv_control, send_control};
use crate::stop::Stop;
use totaldrop_crypto::channel::Sealer;

/// How long a sender or receiver waits with no progress or control activity.
const INACTIVITY_TIMEOUT: Duration = Duration::from_secs(60);

/// How long the receiver waits for the sender's initial offer after handshake (#767).
const OFFER_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the sender waits for in-flight stream tasks to close after all
/// entries have been confirmed (#767).
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the sender waits for the receiver to accept or decline.
const DECISION_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// How long telling the other side about a stop may take.
const STOP_NOTICE: Duration = Duration::from_secs(2);

/// How often a receiver reports its progress, and how often a sender whose
/// receiver does not report updates its estimate (#211).
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// More than a sender's count of bytes handed to QUIC can be ahead of what
/// the receiver has counted in `done`. QUIC charges flow control when the
/// application writes, so what it has taken is at most what the receiver
/// has read plus the connection window (16 MiB, see `transport`); each of
/// `PARALLEL_STREAMS` reads at most `STREAM_PIPELINE + 1` chunks (16 MiB
/// in all) ahead of `done` (which counts receipt into each stream's 4 MiB
/// `BufWriter` ahead of disk flush), giving twice the window (32 MiB).
const MAX_IN_FLIGHT: u64 = 2 * crate::transport::CONNECTION_WINDOW as u64;

/// Check a receiver's progress report against the last one: it must grow,
/// and stay within the bytes the receiver asked for. A report that does not
/// grow is refused too, since an honest receiver never sends one, so a peer
/// cannot keep the sender busy with them.
fn check_report(bytes: u64, last: Option<u64>, wanted: u64) -> Result<u64> {
    if bytes > wanted || last.is_some_and(|l| bytes <= l) {
        return Err(Error::Protocol("bad progress report"));
    }
    Ok(bytes)
}

/// What a sender can honestly show when its receiver does not report
/// progress: the files the receiver confirmed, or what QUIC has taken less
/// what may still be on the way, whichever is larger.
fn lower_bound(confirmed: u64, handed_over: u64) -> u64 {
    confirmed.max(handed_over.saturating_sub(MAX_IN_FLIGHT))
}

/// Whether the other side already closed `conn`, leaving our endpoint in
/// QUIC's passive draining state rather than actively closing.
pub(crate) fn peer_closed(conn: &quinn::Connection) -> bool {
    matches!(
        conn.close_reason(),
        Some(
            quinn::ConnectionError::ApplicationClosed(_)
                | quinn::ConnectionError::ConnectionClosed(_)
        )
    )
}

/// Write `notice` and wait until the peer acknowledges our FIN (`Ok(None)`) or
/// ends the stream with `STOP_SENDING` (`Ok(Some(_))` or `WriteError::Stopped`),
/// returning `true` when the peer already heard or ended the stream (#555).
async fn send_stop_notice(
    sealer: &mut Sealer,
    send: &mut quinn::SendStream,
    notice: &Control,
) -> bool {
    let Ok(ct) = sealer.seal(&notice.encode()) else {
        return false;
    };
    let mut buf = totaldrop_proto::wire::encode_length(ct.len());
    buf.extend_from_slice(&ct);
    match send.write_all(&buf).await {
        Ok(()) => {
            let _ = send.finish();
            send.stopped().await.is_ok()
        }
        Err(quinn::WriteError::Stopped(_)) => true,
        Err(_) => false,
    }
}

/// Tell the other side this one stopped, best effort and briefly, and close
/// the connection unless the peer already closed it. Returns the error the
/// stopped side reports.
pub(crate) async fn tell_stopped(
    conn: &quinn::Connection,
    fallback: Option<&crate::path::Fallback>,
    sealer: &mut Sealer,
    send: &mut quinn::SendStream,
    transfer_id: [u8; 16],
) -> Error {
    if let Some(fallback) = fallback {
        fallback.watch_closing(conn.remote_address());
    }
    let notice = Control::Cancel {
        transfer_id,
        reason: "stopped".into(),
    };
    let heard = matches!(
        tokio::time::timeout(STOP_NOTICE, async {
            let heard = send_stop_notice(sealer, send, &notice).await;
            if heard {
                // Let the peer's close arrive so passive draining can be skipped.
                let _ = tokio::time::timeout(Duration::from_millis(500), conn.closed()).await;
            }
            heard
        })
        .await,
        Ok(true)
    );
    if !peer_closed(conn) {
        crate::transport::close_stopped(conn, fallback, !heard);
    }
    Error::Stopped
}

/// Stop an active `send_files` loop by racing send-task cleanup in parallel
/// with `tell_stopped` so a flow-control-blocked send stream cannot delay
/// `Control::Cancel` by up to `STOP_NOTICE` (2 s), then aborting any straggler
/// once the connection is closed (#651, #673).
async fn stop_sending(
    conn: &quinn::Connection,
    fallback: Option<&crate::path::Fallback>,
    sealer: &mut Sealer,
    send: &mut quinn::SendStream,
    transfer_id: [u8; 16],
    tasks: &mut tokio::task::JoinSet<Result<()>>,
) -> Error {
    let e = tokio::select! {
        e = tell_stopped(conn, fallback, sealer, send, transfer_id) => e,
        // Drain finished tasks in parallel without winning the select so
        // `tell_stopped` always finishes and supplies the return error.
        () = async {
            while tasks.join_next().await.is_some() {}
            std::future::pending::<()>().await;
        } => Error::Stopped,
    };
    tasks.abort_all();
    e
}

/// Read control messages on their own task, because reading a frame cannot
/// be interrupted safely: a `select!` that drops a half-read frame would put
/// the stream out of step. Read errors are passed on; the channel closes
/// when the stream ends.
fn control_reader(
    mut opener: totaldrop_crypto::channel::Opener,
    mut recv: quinn::RecvStream,
) -> (AbortOnDrop, mpsc::Receiver<Result<Control>>) {
    let (tx, rx) = mpsc::channel::<Result<Control>>(8);
    let task = tokio::spawn(async move {
        loop {
            let limit = totaldrop_crypto::channel::MAX_SESSION_MESSAGE.saturating_add(64);
            let msg = match read_frame(&mut recv, limit).await {
                Ok(Some(ct)) => opener
                    .open(&ct)
                    .map_err(Error::from)
                    .and_then(|p| Control::decode(&p).map_err(Error::from)),
                Ok(None) => break,
                Err(e) => Err(e),
            };
            let failed = msg.is_err();
            if tx.send(msg).await.is_err() || failed {
                break;
            }
        }
    });
    (AbortOnDrop(task), rx)
}

/// Why the control stream ended: the connection's close reason if it has
/// one (a "stopped" close reads as the other side stopping).
fn control_ended(conn: &quinn::Connection) -> Error {
    conn.close_reason()
        .map_or(Error::Protocol("control stream ended"), Error::from)
}

/// After a data stream failed, give the other side's cancel a moment to
/// arrive on the control stream: it may explain the failure. If a
/// `"stopped"` connection close overtook the cancel frame, `ctl` or `conn`
/// carries that too.
async fn cancel_or(
    err: Error,
    ctl: &mut mpsc::Receiver<Result<Control>>,
    conn: &quinn::Connection,
) -> Error {
    if matches!(err, Error::Cancelled(_)) {
        return err;
    }
    let wait = async {
        // Messages already on the way (an entry_done) may come first.
        while let Some(msg) = ctl.recv().await {
            match msg {
                Ok(Control::Cancel { reason, .. }) | Err(Error::Cancelled(reason)) => {
                    return Some(reason);
                }
                _ => {}
            }
        }
        if let Error::Cancelled(reason) = control_ended(conn) {
            return Some(reason);
        }
        None
    };
    match tokio::time::timeout(Duration::from_millis(500), wait).await {
        Ok(Some(reason)) => Error::Cancelled(reason),
        _ => err,
    }
}

/// Aborts a task when dropped, so an early return never leaves it running.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Shared cleanup state for an active `accept` call (#528).
///
/// Locking `ReceiveState` serializes `.part` creation, final placement, and
/// abort-time cleanup so an aborted `accept` task synchronously removes every
/// active `.part` file and empty created folder before its stack frame
/// finishes dropping, and no running stream or blocking placement task can
/// create or place a file afterwards.
#[derive(Default)]
struct ReceiveState {
    abandoned: bool,
    cleaned: bool,
    parts: HashSet<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl ReceiveState {
    fn clean_now(&mut self) {
        self.abandoned = true;
        self.cleaned = true;
        let parts: Vec<PathBuf> = self.parts.drain().collect();
        for part in parts {
            if std::fs::remove_file(&part).is_err() && std::fs::symlink_metadata(&part).is_ok() {
                self.parts.insert(part);
            }
        }
        let dirs = std::mem::take(&mut self.dirs);
        // Retry briefly on transient Windows delete-pending / AV locks
        // so empty created folders are not left behind (#92).
        remove_created_dirs(&dirs);
        self.dirs = dirs
            .into_iter()
            .filter(|d| std::fs::symlink_metadata(d).is_ok())
            .collect();
    }
}

/// Coordinates lock-free abandon checks in chunk loops (#651) with
/// mutex-serialized `.part` creation, placement, and abort cleanup (#528).
#[derive(Default)]
struct ReceiveShared {
    abandoned: std::sync::atomic::AtomicBool,
    inner: std::sync::Mutex<ReceiveState>,
}

impl ReceiveShared {
    fn lock(&self) -> std::sync::MutexGuard<'_, ReceiveState> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn is_abandoned(&self) -> bool {
        self.abandoned.load(Ordering::SeqCst)
    }

    fn abandon(&self) {
        self.abandoned.store(true, Ordering::SeqCst);
        self.lock().abandoned = true;
    }

    fn clean_now(&self) {
        self.abandoned.store(true, Ordering::SeqCst);
        self.lock().clean_now();
    }

    fn has_pending_cleanup(&self) -> bool {
        let st = self.lock();
        !st.parts.is_empty() || !st.dirs.is_empty()
    }
}

/// A partial file that is removed unless it was placed. Dropping it (an
/// error, a stop, an aborted task) schedules removal through `gate` on a
/// tracked blocking task when available so the async executor never blocks on
/// `remove_file` and `PlacementGate::shutdown` awaits every unlink before
/// created directories are removed, while keeping `path` registered in
/// `state.parts` until unlinked so `ReceiveCleanup::drop` still removes it
/// synchronously if `accept` itself is aborted (#528).
struct PartFile {
    path: PathBuf,
    state: Arc<ReceiveShared>,
    keep: bool,
    gate: Option<Arc<PlacementGate>>,
}

impl Drop for PartFile {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.path);
        if path.as_os_str().is_empty() {
            return;
        }
        if !self.keep {
            if let Some(gate) = self.gate.take() {
                gate.spawn_unlink(path, Arc::clone(&self.state));
            } else {
                let mut st = self.state.lock();
                if std::fs::remove_file(&path).is_ok() || std::fs::symlink_metadata(&path).is_err()
                {
                    st.parts.remove(&path);
                }
            }
        } else {
            self.state.lock().parts.remove(&path);
        }
    }
}

/// Gates `Progress` callbacks from blocking writer threads so `accept` can
/// detach and drop the caller's callback (and any stream sink it owns) as soon
/// as a transfer ends, fails, stops, or is aborted, preventing new callbacks
/// even if a blocking write outlives the wait (in-flight ones may finish) (#341).
///
/// Uses an atomic `closed` flag so `abandon()` never blocks on a slow callback
/// (such as a stalled stderr pipe) before `tell_stopped` sends `Control::Cancel`.
struct ProgressGate {
    closed: std::sync::atomic::AtomicBool,
    inner: std::sync::Mutex<Option<Progress>>,
}

impl ProgressGate {
    fn new(progress: Progress) -> Self {
        Self {
            closed: std::sync::atomic::AtomicBool::new(false),
            inner: std::sync::Mutex::new(Some(progress)),
        }
    }

    /// Takes and drops the callback outside the mutex if the lock is currently
    /// uncontended, recovering cleanly from a poisoned lock.
    fn try_drop_cb(&self) {
        let cb = match self.inner.try_lock() {
            Ok(mut guard) => {
                let cb = guard.take();
                drop(guard);
                cb
            }
            Err(std::sync::TryLockError::Poisoned(p)) => {
                let mut guard = p.into_inner();
                let cb = guard.take();
                drop(guard);
                cb
            }
            Err(std::sync::TryLockError::WouldBlock) => None,
        };
        drop(cb);
    }

    /// Increments `done` and invokes the progress callback while holding the
    /// gate lock so parallel streams always report strictly monotonic totals.
    fn add_and_emit(&self, done: &AtomicU64, delta: u64, total: u64) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.closed.load(Ordering::Acquire) {
            let cb = guard.take();
            drop(guard);
            drop(cb);
            return;
        }
        let now = done
            .fetch_add(delta, Ordering::Relaxed)
            .saturating_add(delta);
        if let Some(cb) = guard.as_ref() {
            cb(now, total);
        }
        drop(guard);
        // Pair with `close_nonblocking`'s SeqCst fence (Dekker handshake) so at
        // least one side observes the other's release and drops the callback
        // even on weakly ordered architectures such as ARM64.
        std::sync::atomic::fence(Ordering::SeqCst);
        if self.closed.load(Ordering::Acquire) {
            self.try_drop_cb();
        }
    }

    /// Marks the gate closed without blocking on a running callback, and drops
    /// the callback immediately if the lock is uncontended. If a callback is
    /// currently running, it drops itself after releasing the lock.
    fn close_nonblocking(&self) {
        self.closed.store(true, Ordering::Release);
        std::sync::atomic::fence(Ordering::SeqCst);
        self.try_drop_cb();
    }
}

/// Directories and active `.part` files belonging to one `accept` call (#528).
/// Unless the transfer finishes, dropping it halts placement, marks the
/// receive abandoned, aborts in-flight stream tasks, removes every unplaced
/// `.part` file first, removes empty created folders deepest first, and
/// registers any remaining async prep/stream/writer/gate shutdown on `stop` so
/// [`Stop::wait_cleanup`] waits until teardown completes (#891, #341).
struct ReceiveCleanup {
    state: Arc<ReceiveShared>,
    gate: Option<Arc<PlacementGate>>,
    streams: Option<tokio::task::JoinSet<()>>,
    permits: Option<Arc<Semaphore>>,
    prep_done: Option<tokio::sync::oneshot::Receiver<()>>,
    stop: Option<Stop>,
    progress: Option<Arc<ProgressGate>>,
    keep: bool,
}

impl ReceiveCleanup {
    fn new(state: Arc<ReceiveShared>) -> Self {
        Self {
            state,
            gate: None,
            streams: None,
            permits: None,
            prep_done: None,
            stop: None,
            progress: None,
            keep: false,
        }
    }

    fn with_gate_and_stop(
        state: Arc<ReceiveShared>,
        gate: Arc<PlacementGate>,
        stop: Stop,
        progress: Arc<ProgressGate>,
    ) -> Self {
        Self {
            state,
            gate: Some(gate),
            streams: None,
            permits: None,
            prep_done: None,
            stop: Some(stop),
            progress: Some(progress),
            keep: false,
        }
    }

    fn abandon(&self) {
        if let Some(gate) = &self.gate {
            gate.signal_halt();
        }
        self.state.abandon();
        if let Some(progress) = &self.progress {
            progress.close_nonblocking();
        }
    }

    /// Run failure/stop cleanup on a blocking thread so removing many created
    /// directories does not stall an async worker (#455). Keeps `self.keep`
    /// false until the blocking pass finishes so aborting `accept` mid-await
    /// still cleans synchronously in `Drop` (#528).
    async fn clean_blocking(&mut self) {
        if let Some(gate) = &self.gate {
            gate.signal_halt();
        }
        if let Some(progress) = &self.progress {
            progress.close_nonblocking();
        }
        if let Some(streams) = self.streams.as_mut() {
            streams.shutdown().await;
        }
        let _ = self.streams.take();
        if let Some(gate) = &self.gate {
            gate.shutdown().await;
        }
        let needs_work = {
            self.state.abandoned.store(true, Ordering::SeqCst);
            let mut st = self.state.lock();
            st.abandoned = true;
            !st.parts.is_empty() || !st.dirs.is_empty()
        };
        if needs_work {
            let state = Arc::clone(&self.state);
            let _ = tokio::task::spawn_blocking(move || {
                state.clean_now();
            })
            .await;
        }
        let prep_done = self.prep_done.take();
        let pending_permits = self.permits.take();
        let pending_gate = if pending_permits.is_some() {
            self.gate.take()
        } else {
            None
        };
        if (prep_done.is_some() || pending_permits.is_some())
            && let Some(stop) = self.stop.take()
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            let state = Arc::clone(&self.state);
            let handle = rt.spawn(async move {
                if let Some(rx) = prep_done {
                    let _ = rx.await;
                }
                if let Some(permits) = pending_permits {
                    let _ = permits
                        .acquire_many(u32::try_from(PARALLEL_STREAMS).unwrap_or(4))
                        .await;
                }
                if let Some(gate) = pending_gate {
                    gate.shutdown().await;
                }
                if state.has_pending_cleanup() {
                    let _ = tokio::task::spawn_blocking(move || {
                        state.clean_now();
                    })
                    .await;
                }
            });
            stop.register_cleanup(handle);
        }
        self.keep = true;
    }
}

impl Drop for ReceiveCleanup {
    fn drop(&mut self) {
        if let Some(progress) = &self.progress {
            progress.close_nonblocking();
        }
        if !self.keep {
            if let Some(gate) = &self.gate {
                gate.signal_halt();
            }
            if let Some(ref mut streams) = self.streams {
                streams.abort_all();
            }
            // Synchronous pass preserves immediate-on-drop cleanup (#528).
            self.state.clean_now();
            let prep_done = self.prep_done.take();
            let streams = self.streams.take();
            let permits = self.permits.take();
            let gate = self.gate.take();
            if let Some(stop) = self.stop.take()
                && (prep_done.is_some() || streams.is_some() || permits.is_some() || gate.is_some())
                && let Ok(rt) = tokio::runtime::Handle::try_current()
            {
                let state = Arc::clone(&self.state);
                let handle = rt.spawn(async move {
                    if let Some(rx) = prep_done {
                        let _ = rx.await;
                    }
                    if let Some(mut s) = streams {
                        s.shutdown().await;
                    }
                    if let Some(p) = permits {
                        let _ = p
                            .acquire_many(u32::try_from(PARALLEL_STREAMS).unwrap_or(4))
                            .await;
                    }
                    if let Some(g) = gate {
                        g.shutdown().await;
                    }
                    if state.has_pending_cleanup() {
                        let _ = tokio::task::spawn_blocking(move || {
                            state.clean_now();
                        })
                        .await;
                    }
                });
                stop.register_cleanup(handle);
            }
        }
    }
}

type PlacementHook = Arc<dyn Fn() -> Result<()> + Send + Sync>;

/// Coordinates blocking file placements and `.part` unlinks with stopping or
/// aborting a receive:
/// - normal placements check `halted` via an atomic load before running hooks
///   and take `gate_lock` / `state.lock()` only briefly, so all
///   `PARALLEL_STREAMS` streams run `pre_publish` and place files concurrently;
/// - once `stop` fires or `signal_halt` runs, no new placement starts after
///   stop; any placement(s) whose in-task `halted`/`stop` check already passed
///   just before `signal_halt` (at most one per active stream in
///   `PARALLEL_STREAMS`) run to completion and are awaited before `accept`
///   returns `Err(Error::Stopped)` (leaving those verified files in `dest`,
///   documented in T7);
/// - `pre_publish` runs synchronously before `state.lock()` and
///   `place_no_clobber`; returning an error skips placement and unlinks `.part`
///   when dropped;
/// - every placement and `.part` unlink task holds a `CleanupGuard` until it
///   finishes, and `shutdown` is cancel-safe so aborting an awaiting caller
///   never drops tracking of in-flight blocking work.
#[derive(Default)]
struct CleanupCounter {
    count: std::sync::atomic::AtomicUsize,
    notify: tokio::sync::Notify,
}

impl CleanupCounter {
    fn enter(self: &Arc<Self>) -> CleanupGuard {
        self.count.fetch_add(1, Ordering::SeqCst);
        CleanupGuard(Arc::clone(self))
    }

    async fn wait_zero(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.count.load(Ordering::SeqCst) == 0 {
                break;
            }
            notified.await;
        }
    }
}

struct CleanupGuard(Arc<CleanupCounter>);

impl Drop for CleanupGuard {
    fn drop(&mut self) {
        if self.0.count.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.notify.notify_waiters();
        }
    }
}

struct PlacementGate {
    halted: std::sync::atomic::AtomicBool,
    gate_lock: std::sync::Mutex<()>,
    active: Arc<CleanupCounter>,
    hook: Option<PlacementHook>,
    pre_publish: Option<PrePublishHook>,
}

impl PlacementGate {
    fn with_hooks(hook: Option<PlacementHook>, pre_publish: Option<PrePublishHook>) -> Self {
        Self {
            halted: std::sync::atomic::AtomicBool::new(false),
            gate_lock: std::sync::Mutex::new(()),
            active: Arc::new(CleanupCounter::default()),
            hook,
            pre_publish,
        }
    }

    fn signal_halt(&self) {
        self.halted.store(true, Ordering::SeqCst);
        // Acquire and release the gate lock after setting `halted` so any
        // in-flight `try_spawn_part` critical section finishes incrementing
        // `active` before `shutdown` observes the count, and every later
        // `try_spawn_part` observes `halted == true` under the lock (#673).
        drop(self.gate_lock.lock());
    }

    fn is_halted(&self) -> bool {
        self.halted.load(Ordering::SeqCst)
    }

    fn spawn_unlink(&self, path: PathBuf, state: Arc<ReceiveShared>) {
        if let Ok(rt) = tokio::runtime::Handle::try_current()
            && let Ok(_lock) = self.gate_lock.lock()
        {
            let guard = self.active.enter();
            rt.spawn_blocking(move || {
                let _guard = guard;
                let mut st = state.lock();
                if std::fs::remove_file(&path).is_ok() || std::fs::symlink_metadata(&path).is_err()
                {
                    st.parts.remove(&path);
                }
            });
            return;
        }
        let mut st = state.lock();
        if std::fs::remove_file(&path).is_ok() || std::fs::symlink_metadata(&path).is_err() {
            st.parts.remove(&path);
        }
    }

    async fn cleanup_part(&self, mut part: PartFile) {
        if part.keep {
            return;
        }
        part.keep = true;
        part.gate = None;
        let path = std::mem::take(&mut part.path);
        let state = Arc::clone(&part.state);
        if path.as_os_str().is_empty() {
            return;
        }
        let rx_opt = match self.gate_lock.lock() {
            Ok(_lock) => {
                let guard = self.active.enter();
                let (tx, rx) = tokio::sync::oneshot::channel();
                tokio::task::spawn_blocking(move || {
                    let _guard = guard;
                    let mut st = state.lock();
                    if std::fs::remove_file(&path).is_ok()
                        || std::fs::symlink_metadata(&path).is_err()
                    {
                        st.parts.remove(&path);
                    }
                    let _ = tx.send(());
                });
                Some(rx)
            }
            Err(_) => {
                let mut st = state.lock();
                if std::fs::remove_file(&path).is_ok() || std::fs::symlink_metadata(&path).is_err()
                {
                    st.parts.remove(&path);
                }
                None
            }
        };
        if let Some(rx) = rx_opt {
            let _ = rx.await;
        }
    }

    async fn place_part(
        self: &Arc<Self>,
        stop: &Stop,
        part: PartFile,
        dir: PathBuf,
        name: String,
    ) -> Result<PathBuf> {
        match self.try_spawn_part(stop, part, dir, name)? {
            Ok(rx) => rx
                .await
                .map_err(|_| Error::Protocol("placement task failed"))?,
            Err(unplaced) => {
                self.cleanup_part(unplaced).await;
                Err(Error::Stopped)
            }
        }
    }

    fn try_spawn_part(
        self: &Arc<Self>,
        stop: &Stop,
        mut part: PartFile,
        dir: PathBuf,
        name: String,
    ) -> Result<core::result::Result<tokio::sync::oneshot::Receiver<Result<PathBuf>>, PartFile>>
    {
        if self.halted.load(Ordering::SeqCst) || stop.is_stopped() || part.state.is_abandoned() {
            return Ok(Err(part));
        }
        let _lock = self
            .gate_lock
            .lock()
            .map_err(|_| Error::Protocol("internal lock"))?;
        if self.halted.load(Ordering::SeqCst) || stop.is_stopped() || part.state.is_abandoned() {
            return Ok(Err(part));
        }
        let guard = self.active.enter();
        part.gate = None;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let gate = Arc::clone(self);
        let stop_check = stop.clone();
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            // Shadow `part` and `tx` after `_guard` so reverse drop order on
            // unwind guarantees `PartFile::drop` unlinks `.part` before
            // `gate.shutdown()` / `Stop::wait_cleanup()` can return.
            let mut part = part;
            let tx = tx;
            // Run any test hook and `pre_publish` before taking `state.lock()`
            // so concurrent placements never deadlock against abort cleanup
            // (#528, #613, #891).
            let pre = if gate.halted.load(Ordering::SeqCst)
                || stop_check.is_stopped()
                || part.state.is_abandoned()
            {
                Err(Error::Stopped)
            } else if let Some(hook) = &gate.hook {
                hook()
            } else {
                Ok(())
            };
            let pre = pre.and_then(|()| {
                if let Some(pre_publish) = &gate.pre_publish {
                    if gate.halted.load(Ordering::SeqCst)
                        || stop_check.is_stopped()
                        || part.state.is_abandoned()
                    {
                        return Err(Error::Stopped);
                    }
                    pre_publish(&part.path).map_err(Error::Io)?;
                    if gate.halted.load(Ordering::SeqCst)
                        || stop_check.is_stopped()
                        || part.state.is_abandoned()
                    {
                        return Err(Error::Stopped);
                    }
                }
                Ok(())
            });
            let res = pre.and_then(|()| {
                let mut st = part.state.lock();
                // Close the TOCTOU window after `cleanup.abandon()` sets `st.abandoned`
                // (before `clean_blocking()` later sets `st.cleaned`) for all production
                // calls (`gate.hook.is_none()`) and whenever `pre_publish` is active.
                // When `gate.hook` is `Some` without `pre_publish`, it is the #92 test
                // hook simulating an already-in-flight `place_no_clobber`.
                if st.cleaned
                    || ((gate.pre_publish.is_some() || gate.hook.is_none())
                        && (st.abandoned
                            || gate.halted.load(Ordering::SeqCst)
                            || stop_check.is_stopped()))
                {
                    return Err(Error::Stopped);
                }
                let r = place_no_clobber(&part.path, &dir, &name);
                if r.is_ok() && !part.path.exists() {
                    st.parts.remove(&part.path);
                    part.keep = true;
                }
                r
            });
            drop(part);
            let _ = tx.send(res);
        });
        Ok(Ok(rx))
    }

    async fn shutdown(&self) {
        // Cancel-safe: active tasks hold a `CleanupGuard` until completion, so
        // aborting an awaiting caller never loses track of in-flight blocking work.
        self.active.wait_zero().await;
    }
}

/// Data streams in flight at once (spec section 8).
const PARALLEL_STREAMS: usize = 4;

/// Called with `(bytes done, bytes total)` as a transfer moves.
pub type Progress = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// Optional hook invoked on every newly created destination directory and on
/// every verified staged `.part` file *before* atomic placement at its final
/// path. Returning an error aborts publishing without exposing an untagged file.
pub type PrePublishHook = Arc<dyn Fn(&Path) -> std::io::Result<()> + Send + Sync>;

// ---------------------------------------------------------------------------
// Sender side

/// Cryptographic and filesystem binding captured when a regular file is scanned.
///
/// `send_entry` re-verifies that the path still resolves to the same regular
/// file (never a symlink) and checks every chunk's BLAKE3 digest against
/// `chunk_hashes` *before* sealing and transmitting that chunk so bytes
/// modified after `scan` are never disclosed to the peer.
#[derive(Debug, Clone)]
pub struct ScannedFile {
    /// Path to the regular file on disk.
    pub path: PathBuf,
    /// Per-chunk BLAKE3 digests (`CHUNK_SIZE` slices) computed during `scan`.
    pub chunk_hashes: Arc<[[u8; 32]]>,
    /// Unix `(st_dev, st_ino)` captured from `fstat` during `scan`.
    #[cfg(unix)]
    pub identity: Option<(u64, u64)>,
}

/// Where a file's bytes come from.
#[derive(Debug, Clone)]
pub enum Source {
    /// A file on disk verified during `scan`, bound by identity and per-chunk digests.
    Scanned(ScannedFile),
    /// A file on disk, read when it is sent.
    Path(PathBuf),
    /// Bytes held in memory: a text (#313).
    Bytes(Arc<[u8]>),
}

/// A file or directory ready to be offered.
#[derive(Debug, Clone)]
pub struct SourceEntry {
    /// The manifest entry.
    pub entry: Entry,
    /// Where the bytes come from; `None` for directories.
    pub source: Option<Source>,
}

/// The largest text sent and shown as a text (#313): one chunk. A longer
/// one is better read as a file.
pub const MAX_TEXT: u64 = limits::CHUNK_SIZE;

/// The name a receiver that does not know texts (before #313) saves a
/// text under; every sender gives it this name.
pub const TEXT_FILE: &str = "text.txt";

/// A text to send (#313), as the one file of an offer: a receiver that
/// does not know texts saves it as `name`, which should end in `.txt`.
pub fn text_entry(text: &str, name: &str) -> Result<SourceEntry> {
    let bytes: Arc<[u8]> = Arc::from(text.as_bytes());
    let size = bytes.len() as u64;
    if size == 0 {
        return Err(Error::InvalidOffer("nothing to send".into()));
    }
    if size > MAX_TEXT {
        return Err(Error::InvalidOffer(format!(
            "the text is longer than {MAX_TEXT} bytes; send it as a file"
        )));
    }
    let entry = Entry {
        path: vec![name.to_owned()],
        kind: EntryKind::File,
        size,
        hash: Some(*blake3::hash(&bytes).as_bytes()),
        mtime: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs()),
    };
    check_entries(std::iter::once(&entry))?;
    Ok(SourceEntry {
        entry,
        source: Some(Source::Bytes(bytes)),
    })
}

fn utf8_name(path: &Path) -> Result<String> {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            Error::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{} has no usable UTF-8 name", path.display()),
            ))
        })
}

fn mtime(meta: &std::fs::Metadata) -> Option<u64> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
}

fn changed_after_scan(path: &Path) -> Error {
    Error::Io(std::io::Error::other(format!(
        "{} {}",
        path.display(),
        crate::error::CHANGED_AFTER_SCAN
    )))
}

#[cfg(test)]
type ScanChunkHook = Arc<dyn Fn() + Send + Sync>;

#[cfg(test)]
static SCAN_CHUNK_HOOKS: std::sync::Mutex<Vec<(PathBuf, ScanChunkHook)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub(crate) struct ScanChunkHookGuard(PathBuf);

#[cfg(test)]
impl Drop for ScanChunkHookGuard {
    fn drop(&mut self) {
        if let Ok(mut hooks) = SCAN_CHUNK_HOOKS.lock() {
            hooks.retain(|(p, _)| p != &self.0);
        }
    }
}

#[cfg(test)]
pub(crate) fn install_scan_chunk_hook(path: PathBuf, hook: ScanChunkHook) -> ScanChunkHookGuard {
    if let Ok(mut hooks) = SCAN_CHUNK_HOOKS.lock() {
        hooks.push((path.clone(), hook));
    }
    ScanChunkHookGuard(path)
}

#[cfg(test)]
fn fire_scan_chunk_hook(path: &Path) {
    let hook = SCAN_CHUNK_HOOKS.lock().ok().and_then(|hooks| {
        hooks
            .iter()
            .find(|(p, _)| p.as_path() == path)
            .map(|(_, h)| Arc::clone(h))
    });
    if let Some(h) = hook {
        h();
    }
}

fn read_chunk<R: Read>(file: &mut R, buf: &mut [u8], stop: &Stop) -> Result<usize> {
    let mut filled = 0usize;
    while filled < buf.len() {
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        let Some(rest) = buf.get_mut(filled..) else {
            break;
        };
        match file.read(rest) {
            Ok(0) => break,
            Ok(n) => filled = filled.saturating_add(n),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(Error::Io(e)),
        }
    }
    Ok(filled)
}

fn scan_file(
    path: &Path,
    lmeta: &std::fs::Metadata,
    stop: &Stop,
) -> Result<(u64, [u8; 32], Option<u64>, ScannedFile)> {
    if stop.is_stopped() {
        return Err(Error::Stopped);
    }
    if !lmeta.file_type().is_file() {
        return Err(changed_after_scan(path));
    }
    let mut file = std::fs::File::open(path)?;
    let fmeta = file.metadata()?;
    if !fmeta.file_type().is_file() {
        return Err(changed_after_scan(path));
    }
    #[cfg(unix)]
    let identity = {
        let l_id = (lmeta.dev(), lmeta.ino());
        let f_id = (fmeta.dev(), fmeta.ino());
        if f_id != l_id {
            return Err(changed_after_scan(path));
        }
        Some(f_id)
    };

    let mut whole_hasher = blake3::Hasher::new();
    let mut chunk_hashes = Vec::new();
    let mut buf = vec![0u8; CHUNK_SIZE];
    let mut total_bytes: u64 = 0;
    loop {
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        let n = read_chunk(&mut file, &mut buf, stop)?;
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n).ok_or(Error::Protocol("chunk size"))?;
        whole_hasher.update(chunk);
        chunk_hashes.push(*blake3::hash(chunk).as_bytes());
        total_bytes = total_bytes
            .checked_add(n as u64)
            .ok_or(Error::Protocol("file too large"))?;
        #[cfg(test)]
        fire_scan_chunk_hook(path);
    }
    if stop.is_stopped() {
        return Err(Error::Stopped);
    }
    if chunk_hashes.is_empty() {
        // Empty files are transmitted as one empty chunk (`chunk_count(0) == Some(1)`).
        chunk_hashes.push(*blake3::hash(&[]).as_bytes());
    }
    let expected_chunks = chunk_count(total_bytes).ok_or(Error::Protocol("file too large"))?;
    if chunk_hashes.len() as u64 != expected_chunks {
        return Err(Error::Protocol("chunk count"));
    }
    let end_meta = file.metadata()?;
    if !end_meta.file_type().is_file()
        || total_bytes != fmeta.len()
        || end_meta.len() != total_bytes
    {
        return Err(changed_after_scan(path));
    }
    #[cfg(unix)]
    if Some((end_meta.dev(), end_meta.ino())) != identity {
        return Err(changed_after_scan(path));
    }

    Ok((
        total_bytes,
        *whole_hasher.finalize().as_bytes(),
        mtime(&fmeta),
        ScannedFile {
            path: path.to_path_buf(),
            chunk_hashes: Arc::from(chunk_hashes),
            #[cfg(unix)]
            identity,
        },
    ))
}

fn walk(
    path: &Path,
    prefix: &[String],
    out: &mut Vec<SourceEntry>,
    skipped: &mut usize,
    stop: &Stop,
) -> Result<()> {
    if stop.is_stopped() {
        return Err(Error::Stopped);
    }
    let meta = std::fs::symlink_metadata(path)?;
    let mut segs = prefix.to_vec();
    segs.push(utf8_name(path)?);
    if segs.len() > limits::MAX_PATH_DEPTH {
        return Err(Error::InvalidOffer(format!(
            "{} is nested too deeply",
            path.display()
        )));
    }
    if out.len() >= limits::MAX_ENTRIES {
        return Err(Error::InvalidOffer("too many files in one transfer".into()));
    }
    let ft = meta.file_type();
    if ft.is_file() {
        let (size, hash, modified, scanned) = scan_file(path, &meta, stop)?;
        out.push(SourceEntry {
            entry: Entry {
                path: segs,
                kind: EntryKind::File,
                size,
                hash: Some(hash),
                mtime: modified,
            },
            source: Some(Source::Scanned(scanned)),
        });
    } else if ft.is_dir() {
        out.push(SourceEntry {
            entry: Entry {
                path: segs.clone(),
                kind: EntryKind::Dir,
                size: 0,
                hash: None,
                mtime: mtime(&meta),
            },
            source: None,
        });
        let mut children = Vec::new();
        for entry in std::fs::read_dir(path)? {
            if stop.is_stopped() {
                return Err(Error::Stopped);
            }
            children.push(entry?.path());
        }
        children.sort();
        for child in children {
            walk(&child, &segs, out, skipped, stop)?;
        }
    } else {
        // Symbolic links, sockets, devices: never sent, never followed.
        *skipped = skipped.saturating_add(1);
    }
    Ok(())
}

/// Scan and hash what will be sent. Symbolic links and special files are
/// skipped; the count is returned so the person can be told.
pub fn scan(paths: &[PathBuf]) -> Result<(Vec<SourceEntry>, usize)> {
    scan_with(paths, &Stop::new())
}

/// Like [`scan`], checking `stop` between entries, directory listings, and file
/// chunks so a cancelled send exits promptly with [`Error::Stopped`].
pub fn scan_with(paths: &[PathBuf], stop: &Stop) -> Result<(Vec<SourceEntry>, usize)> {
    let mut out = Vec::new();
    let mut skipped = 0usize;
    for p in paths {
        if stop.is_stopped() {
            return Err(Error::Stopped);
        }
        let meta = std::fs::symlink_metadata(p)?;
        if meta.file_type().is_symlink() {
            return Err(Error::InvalidOffer(format!(
                "{} is a symbolic link; send what it points to instead",
                p.display()
            )));
        }
        walk(p, &[], &mut out, &mut skipped, stop)?;
    }
    if stop.is_stopped() {
        return Err(Error::Stopped);
    }
    // Check our own manifest by the same rules the receiver will apply.
    check_entries(out.iter().map(|s| &s.entry))?;
    if out.is_empty() {
        return Err(Error::InvalidOffer("nothing to send".into()));
    }
    Ok((out, skipped))
}

/// Path safety, case-insensitive conflicts, and file-versus-directory
/// conflicts (spec section 11). Returns the normalized paths.
fn check_entries<'a>(entries: impl Iterator<Item = &'a Entry>) -> Result<Vec<SafePath>> {
    let mut safe = Vec::new();
    let mut keys = HashSet::new();
    let mut file_keys = HashSet::new();
    let mut dir_spellings: HashMap<String, String> = HashMap::new();
    for e in entries {
        let p = validate_path(&e.path)
            .map_err(|err| Error::InvalidOffer(format!("unsafe path {:?}: {err:?}", e.path)))?;
        let key = p.collision_key();
        if !keys.insert(key.clone()) {
            return Err(Error::InvalidOffer(format!(
                "two entries differ only in case: {:?}",
                e.path
            )));
        }
        if e.kind == EntryKind::File {
            file_keys.insert(key);
        } else {
            let spelling = p.segments().join("/");
            if let Some(prev) = dir_spellings.insert(key, spelling.clone())
                && prev != spelling
            {
                return Err(Error::InvalidOffer(format!(
                    "two directories differ only in case: {:?}",
                    e.path
                )));
            }
        }
        safe.push(p);
    }
    // No entry may sit beneath a file, and no two entries may disagree on
    // the casing of an intermediate directory prefix (#767).
    for p in &safe {
        let segs = p.segments();
        for n in 1..segs.len() {
            let prefix = segs.get(..n).unwrap_or_default();
            let parent = prefix
                .iter()
                .map(|s| s.to_lowercase())
                .collect::<Vec<_>>()
                .join("/");
            if file_keys.contains(&parent) {
                return Err(Error::InvalidOffer("an entry is inside a file".into()));
            }
            let spelling = prefix.join("/");
            if let Some(prev) = dir_spellings.get(&parent) {
                if prev != &spelling {
                    return Err(Error::InvalidOffer(format!(
                        "two directories differ only in case: {:?}",
                        p.segments()
                    )));
                }
            } else {
                dir_spellings.insert(parent, spelling);
            }
        }
    }
    Ok(safe)
}

async fn open_verified_regular_file(
    path: &Path,
    expected_size: u64,
    #[cfg(unix)] expected_identity: Option<(u64, u64)>,
) -> Result<tokio::fs::File> {
    let lmeta = tokio::fs::symlink_metadata(path).await?;
    if !lmeta.file_type().is_file() {
        return Err(changed_after_scan(path));
    }
    let file = tokio::fs::File::open(path).await?;
    let fmeta = file.metadata().await?;
    if !fmeta.file_type().is_file() || fmeta.len() != expected_size {
        return Err(changed_after_scan(path));
    }
    #[cfg(unix)]
    {
        let l_id = (lmeta.dev(), lmeta.ino());
        let f_id = (fmeta.dev(), fmeta.ino());
        if f_id != l_id || expected_identity.is_some_and(|id| f_id != id) {
            return Err(changed_after_scan(path));
        }
    }
    Ok(file)
}

/// Validate a decrypted chunk's length and, when final-chunk padding was
/// negotiated (#39), verify the plaintext matches the deterministic
/// power-of-two bucket (`64 KiB..1 MiB`) with all trailing bytes zero and
/// return the exact `want`-byte payload slice.
fn unpad_chunk(plain: &[u8], want: u64, last: bool, pad_chunks: bool) -> Result<&[u8]> {
    if want > limits::CHUNK_SIZE {
        return Err(Error::Protocol("chunk has the wrong length"));
    }
    let want_len =
        usize::try_from(want).map_err(|_| Error::Protocol("chunk has the wrong length"))?;
    if pad_chunks && last {
        let expected = totaldrop_proto::wire::padded_chunk_len(want);
        if plain.len() != expected {
            return Err(Error::Protocol("chunk has the wrong length"));
        }
        let (data, pad) = plain
            .split_at_checked(want_len)
            .ok_or(Error::Protocol("chunk has the wrong length"))?;
        if !pad.iter().all(|&b| b == 0) {
            return Err(Error::Protocol("invalid chunk padding"));
        }
        Ok(data)
    } else {
        if plain.len() != want_len {
            return Err(Error::Protocol("chunk has the wrong length"));
        }
        Ok(plain)
    }
}

#[allow(clippy::too_many_arguments)]
async fn send_entry(
    stream: &mut quinn::SendStream,
    source: Source,
    entry: Entry,
    index: u64,
    ck: ContentKey,
    transfer_id: [u8; 16],
    pad_chunks: bool,
    done: Arc<AtomicU64>,
) -> Result<()> {
    let chunks = chunk_count(entry.size).ok_or(Error::Protocol("file too large"))?;
    let mut chunk_hashes: Option<Arc<[[u8; 32]]>> = None;
    let mut source_path: Option<PathBuf> = None;
    let mut file: Box<dyn tokio::io::AsyncRead + Send + Unpin> = match source {
        Source::Scanned(scanned) => {
            if scanned.chunk_hashes.len() as u64 != chunks {
                return Err(Error::Protocol("chunk count"));
            }
            let f = open_verified_regular_file(
                &scanned.path,
                entry.size,
                #[cfg(unix)]
                scanned.identity,
            )
            .await?;
            chunk_hashes = Some(scanned.chunk_hashes);
            source_path = Some(scanned.path);
            Box::new(f)
        }
        Source::Path(path) => {
            let f = open_verified_regular_file(
                &path,
                entry.size,
                #[cfg(unix)]
                None,
            )
            .await?;
            source_path = Some(path);
            Box::new(f)
        }
        Source::Bytes(bytes) => {
            if bytes.len() as u64 != entry.size {
                return Err(Error::Protocol("text size"));
            }
            Box::new(std::io::Cursor::new(bytes))
        }
    };
    let cipher = EntryCipher::new(&ck, &transfer_id, index);
    let header = DataHeader {
        transfer_id,
        entry: index,
        first_chunk: 0,
    };
    let mut header_written = false;
    let mut whole_hasher = blake3::Hasher::new();
    let mut remaining = entry.size;
    let mut buf = vec![0u8; CHUNK_SIZE];
    for i in 0..chunks {
        let len = usize::try_from(remaining.min(limits::CHUNK_SIZE)).unwrap_or(CHUNK_SIZE);
        let slot = buf.get_mut(..len).ok_or(Error::Protocol("chunk size"))?;
        if let Err(e) = file.read_exact(slot).await {
            if e.kind() == std::io::ErrorKind::UnexpectedEof
                && let Some(p) = source_path.as_deref()
            {
                return Err(changed_after_scan(p));
            }
            return Err(Error::Io(e));
        }
        if let Some(expected_chunks) = chunk_hashes.as_deref() {
            let chunk_idx = usize::try_from(i).map_err(|_| Error::Protocol("chunk index"))?;
            let expected = expected_chunks
                .get(chunk_idx)
                .ok_or(Error::Protocol("chunk count"))?;
            if *blake3::hash(slot).as_bytes() != *expected {
                return Err(match source_path.as_deref() {
                    Some(p) => changed_after_scan(p),
                    None => Error::Protocol("chunk hash mismatch"),
                });
            }
        }
        if chunk_hashes.is_some() {
            whole_hasher.update(slot);
        }
        let last = i.saturating_add(1) == chunks;
        if last && let Some(p) = source_path.as_deref() {
            let mut trailing = [0u8; 1];
            if file.read(&mut trailing).await? != 0 {
                return Err(changed_after_scan(p));
            }
            if chunk_hashes.is_some()
                && let Some(expected_whole) = entry.hash
                && *whole_hasher.finalize().as_bytes() != expected_whole
            {
                return Err(changed_after_scan(p));
            }
        }
        if !header_written {
            write_frame(stream, &header.encode()).await?;
            header_written = true;
        }
        let idx = u32::try_from(i).map_err(|_| Error::Protocol("chunk index"))?;
        let plain: &[u8] = if pad_chunks && last {
            let target = totaldrop_proto::wire::padded_chunk_len(len as u64);
            // Explicitly wipe the reused buffer tail so bytes from previous
            // chunks can never leak into final-chunk zero padding (#39).
            if let Some(tail) = buf.get_mut(len..target) {
                tail.fill(0);
            }
            buf.get(..target).ok_or(Error::Protocol("chunk size"))?
        } else {
            buf.get(..len).ok_or(Error::Protocol("chunk size"))?
        };
        let ct = cipher.seal(idx, last, plain)?;
        write_frame(stream, &ct).await?;
        remaining = remaining.saturating_sub(len as u64);
        // Taken by QUIC, not arrived: progress comes from the receiver.
        done.fetch_add(len as u64, Ordering::Relaxed);
    }
    stream
        .finish()
        .map_err(|_| Error::Protocol("stream closed"))?;
    Ok(())
}

/// Send one file on its own stream, waiting for a permit first. A stop cuts
/// the file at once: the stream is reset, so the receiver drops what it
/// buffered instead of completing the file from data sent before or after
/// the stop. This also holds after the last chunk, until the receiver has
/// all of it; a file that has fully arrived stays (#193).
#[allow(clippy::too_many_arguments)]
async fn send_entry_until_stopped(
    conn: quinn::Connection,
    stop: Stop,
    permits: Arc<Semaphore>,
    source: Source,
    entry: Entry,
    index: u64,
    ck: ContentKey,
    transfer_id: [u8; 16],
    pad_chunks: bool,
    done: Arc<AtomicU64>,
) -> Result<()> {
    let permit = tokio::select! {
        biased;
        () = stop.stopped() => return Err(Error::Stopped),
        p = permits.acquire_owned() => p.map_err(|_| Error::Protocol("semaphore closed"))?,
    };
    let mut stream = tokio::select! {
        biased;
        () = stop.stopped() => return Err(Error::Stopped),
        s = conn.open_uni() => s?,
    };
    let sent = tokio::select! {
        biased;
        () = stop.stopped() => Err(Error::Stopped),
        r = send_entry(&mut stream, source, entry, index, ck, transfer_id, pad_chunks, done) => r,
    };
    if let Err(e) = sent {
        // A dropped stream would end cleanly and read as a short file.
        let code = if matches!(e, Error::Stopped) {
            STREAM_STOPPED
        } else {
            STREAM_FAILED
        };
        let _ = stream.reset(code);
        return Err(e);
    }
    drop(permit);
    tokio::select! {
        biased;
        () = stop.stopped() => {
            let _ = stream.reset(STREAM_STOPPED);
            Err(Error::Stopped)
        }
        // All of it acknowledged, or the peer or connection ended it.
        _ = stream.stopped() => Ok(()),
    }
}

/// Result of a finished send.
#[derive(Debug, Clone, Default)]
pub struct SendReport {
    /// Files the receiver verified.
    pub files_ok: usize,
    /// Files whose hash did not match on arrival.
    pub files_failed: usize,
    /// Bytes sent.
    pub bytes: u64,
}

/// Offer `entries` and send them over an established session.
pub async fn send_files(
    conn: &quinn::Connection,
    chan: SecureChannel,
    keys: &DeviceKeys,
    entries: Vec<SourceEntry>,
    text: bool,
    progress: Progress,
    stop: &Stop,
) -> Result<SendReport> {
    send_files_on(conn, chan, keys, entries, text, false, progress, stop, None).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn send_files_on(
    conn: &quinn::Connection,
    mut chan: SecureChannel,
    keys: &DeviceKeys,
    entries: Vec<SourceEntry>,
    text: bool,
    pad_sizes: bool,
    progress: Progress,
    stop: &Stop,
    fallback: Option<&crate::path::Fallback>,
) -> Result<SendReport> {
    let transfer_id = totaldrop_crypto::new_transfer_id()?;
    if stop.is_stopped() {
        return Err(tell_stopped(
            conn,
            fallback,
            &mut chan.sealer,
            &mut chan.send,
            transfer_id,
        )
        .await);
    }
    let ck = ContentKey::generate()?;
    let total: u64 = entries.iter().map(|e| e.entry.size).sum();
    let manifest = Manifest {
        transfer_id,
        entries: entries.iter().map(|e| e.entry.clone()).collect(),
        total_size: total,
        chunk_size: limits::CHUNK_SIZE,
    };
    let signature = keys.sign(&manifest.signed_bytes());
    let mut offer = Control::Offer {
        manifest,
        content_key: (*ck.as_bytes()).into(),
        signature,
        // Suppress periodic `Control::Received` reports when size padding is
        // active: the variable-width CBOR integer (`bytes`) would otherwise
        // leak cumulative sub-64 KiB size bands; sender progress falls back to
        // local estimates instead (#39).
        progress: !pad_sizes,
        text,
        padding: Vec::new(),
        padded_chunks: pad_sizes,
    };
    if pad_sizes {
        offer
            .pad_offer()
            .map_err(|_| Error::InvalidOffer("manifest exceeds maximum size".into()))?;
    }
    send_control(&mut chan.sealer, &mut chan.send, &offer).await?;

    let SecureChannel {
        mut sealer,
        opener,
        mut send,
        recv,
        ..
    } = chan;
    let (_reader, mut ctl_rx) = control_reader(opener, recv);

    let decision = tokio::select! {
        biased;
        () = stop.stopped() => {
            return Err(tell_stopped(conn, fallback, &mut sealer, &mut send, transfer_id).await);
        }
        msg = ctl_rx.recv() => match msg {
            Some(m) => m?,
            None => return Err(control_ended(conn)),
        },
        () = tokio::time::sleep(DECISION_TIMEOUT) => {
            conn.close(0u32.into(), b"no answer");
            return Err(Error::Connect(crate::error::msg::RECEIVER_DID_NOT_ANSWER.into()));
        }
    };
    let (wanted, reports, accept_padded) = match decision {
        Control::Accept {
            transfer_id: t,
            wanted,
            progress,
            padded_chunks,
        } if t == transfer_id => (wanted, progress, padded_chunks),
        Control::Reject { reason, .. } => return Err(Error::Rejected(reason)),
        Control::Cancel { reason, .. } => return Err(Error::Cancelled(reason)),
        _ => return Err(Error::Protocol("expected accept")),
    };
    let pad_chunks = pad_sizes && accept_padded;

    // Only files carry data; the receiver may not ask for anything else.
    let mut queue = VecDeque::new();
    let mut entry_sizes = HashMap::new();
    let mut wanted_bytes = 0u64;
    for (index, _bitmap) in wanted {
        let i = usize::try_from(index).map_err(|_| Error::Protocol("bad entry index"))?;
        let src = entries.get(i).ok_or(Error::Protocol("bad entry index"))?;
        if src.entry.kind != EntryKind::File || entry_sizes.contains_key(&index) {
            return Err(Error::Protocol("bad entry index"));
        }
        entry_sizes.insert(index, src.entry.size);
        wanted_bytes = wanted_bytes.saturating_add(src.entry.size);
        queue.push_back((index, src.clone()));
    }

    // Spawn at most PARALLEL_STREAMS tasks at a time and refill from `queue`
    // as each finishes, avoiding eager allocation of 100k Tokio tasks (#767).
    let done = Arc::new(AtomicU64::new(0));
    let permits = Arc::new(Semaphore::new(PARALLEL_STREAMS));
    let mut tasks = tokio::task::JoinSet::new();
    let spawn_next = |tasks: &mut tokio::task::JoinSet<Result<()>>,
                      queue: &mut VecDeque<(u64, SourceEntry)>| {
        while tasks.len() < PARALLEL_STREAMS {
            let Some((index, src)) = queue.pop_front() else {
                break;
            };
            let Some(path) = src.source else { continue };
            tasks.spawn(send_entry_until_stopped(
                conn.clone(),
                stop.clone(),
                permits.clone(),
                path,
                src.entry,
                index,
                ck.clone(),
                transfer_id,
                pad_chunks,
                done.clone(),
            ));
        }
    };
    spawn_next(&mut tasks, &mut queue);

    let mut report = SendReport::default();
    let mut pending = entry_sizes.len();
    let mut finished = HashSet::new();
    // What the bar shows: the receiver's reports, or a lower bound for a
    // receiver that does not send them. It never goes back.
    let mut shown = 0u64;
    let mut confirmed = 0u64;
    let mut reported: Option<u64> = None;
    let mut estimate = tokio::time::interval(PROGRESS_EVERY);
    estimate.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_activity = tokio::time::Instant::now();
    let mut seen_progress = (0u64, conn.stats().frame_tx.stream);
    // The total is known now, even before anything has arrived.
    progress(0, wanted_bytes);
    while pending > 0 {
        let now_progress = (done.load(Ordering::Relaxed), conn.stats().frame_tx.stream);
        if now_progress != seen_progress {
            seen_progress = now_progress;
            last_activity = tokio::time::Instant::now();
        }
        let idle_deadline = last_activity
            .checked_add(INACTIVITY_TIMEOUT)
            .unwrap_or(last_activity);
        tokio::select! {
            biased;
            () = stop.stopped() => {
                return Err(stop_sending(conn, fallback, &mut sealer, &mut send, transfer_id, &mut tasks).await);
            }
            msg = ctl_rx.recv() => match msg {
                Some(Ok(Control::EntryDone { transfer_id: t, index, ok })) if t == transfer_id => {
                    let Some(&size) = entry_sizes.get(&index) else {
                        return Err(Error::Protocol("unexpected entry_done"));
                    };
                    if !finished.insert(index) {
                        return Err(Error::Protocol("unexpected entry_done"));
                    }
                    last_activity = tokio::time::Instant::now();
                    confirmed = confirmed.saturating_add(size);
                    if ok { report.files_ok = report.files_ok.saturating_add(1); }
                    else { report.files_failed = report.files_failed.saturating_add(1); }
                    pending = pending.saturating_sub(1);
                }
                Some(Ok(Control::Received { transfer_id: t, bytes })) if reports && t == transfer_id => {
                    reported = Some(check_report(bytes, reported, wanted_bytes)?);
                    last_activity = tokio::time::Instant::now();
                    if bytes > shown {
                        shown = bytes;
                        progress(shown, wanted_bytes);
                    }
                }
                Some(Ok(Control::Cancel { reason, .. })) => {
                    // Close before dropping tasks so CONNECTION_CLOSE leaves
                    // immediately and the peer enters passive draining (#651).
                    conn.close(0u32.into(), b"done");
                    return Err(Error::Cancelled(reason));
                }
                Some(Ok(_)) => return Err(Error::Protocol("unexpected control message")),
                Some(Err(e)) => return Err(e),
                None => return Err(control_ended(conn)),
            },
            _ = estimate.tick(), if !reports => {
                let now = lower_bound(confirmed, done.load(Ordering::Relaxed)).min(wanted_bytes);
                if now > shown {
                    shown = now;
                    progress(shown, wanted_bytes);
                }
            }
            joined = tasks.join_next(), if !tasks.is_empty() => {
                match joined {
                    Some(Ok(Ok(()))) => {
                        last_activity = tokio::time::Instant::now();
                        spawn_next(&mut tasks, &mut queue);
                    }
                    None => {}
                    Some(Ok(Err(e))) if matches!(e, Error::Stopped) || stop.is_stopped() => {
                        return Err(stop_sending(conn, fallback, &mut sealer, &mut send, transfer_id, &mut tasks).await);
                    }
                    // A stream can fail because the receiver stopped; its
                    // cancel may still be on the way.
                    Some(Ok(Err(e))) => {
                        let e = cancel_or(e, &mut ctl_rx, conn).await;
                        // Close before the other streams are dropped: a
                        // dropped stream ends cleanly and would look like a
                        // short file to the receiver.
                        conn.close(0u32.into(), b"failed");
                        return Err(e);
                    }
                    Some(Err(_)) => {
                        conn.close(0u32.into(), b"failed");
                        return Err(Error::Protocol("send task failed"));
                    }
                }
            }
            () = tokio::time::sleep_until(idle_deadline) => {
                let cur = (done.load(Ordering::Relaxed), conn.stats().frame_tx.stream);
                if cur == seen_progress {
                    tasks.abort_all();
                    conn.close(0u32.into(), b"timeout");
                    return Err(Error::Connect("timed out".into()));
                }
                seen_progress = cur;
                last_activity = tokio::time::Instant::now();
            }
        }
    }
    // Every entry has been confirmed; bound remaining stream drain so a peer
    // that sent premature `EntryDone` without reading cannot stall forever,
    // and never disguise a user Stop during drain as success (#767).
    queue.clear();
    if !tasks.is_empty() {
        let drain_deadline = tokio::time::Instant::now()
            .checked_add(DRAIN_TIMEOUT)
            .unwrap_or_else(tokio::time::Instant::now);
        while !tasks.is_empty() {
            tokio::select! {
                biased;
                () = stop.stopped() => {
                    return Err(stop_sending(
                        conn,
                        fallback,
                        &mut sealer,
                        &mut send,
                        transfer_id,
                        &mut tasks,
                    )
                    .await);
                }
                joined = tasks.join_next() => {
                    if let Some(joined) = joined {
                        match joined.map_err(|_| Error::Protocol("send task failed"))? {
                            Ok(()) => {}
                            Err(Error::Stopped) => {
                                return Err(stop_sending(
                                    conn,
                                    fallback,
                                    &mut sealer,
                                    &mut send,
                                    transfer_id,
                                    &mut tasks,
                                )
                                .await);
                            }
                            Err(e) => {
                                tasks.abort_all();
                                return Err(e);
                            }
                        }
                    }
                }
                () = tokio::time::sleep_until(drain_deadline) => {
                    tasks.abort_all();
                    conn.close(0u32.into(), b"timeout");
                    return Err(Error::Connect("timed out".into()));
                }
            }
        }
    }
    if shown < wanted_bytes {
        progress(wanted_bytes, wanted_bytes);
    }
    report.bytes = done.load(Ordering::Relaxed);
    let _ = send.finish();
    conn.close(0u32.into(), b"done");
    Ok(report)
}

// ---------------------------------------------------------------------------
// Receiver side

/// What the receiver is asked to accept.
#[derive(Debug, Clone)]
pub struct OfferSummary {
    /// Number of files.
    pub files: usize,
    /// Number of directories.
    pub dirs: usize,
    /// Total size in bytes.
    pub total_size: u64,
    /// Top-level names, normalized.
    pub top_level: Vec<String>,
    /// A text (#313): one file, small enough to show instead of saving
    /// it; its length in bytes is `total_size`. A caller that shows texts
    /// accepts it as a text; any other accept saves it as a file.
    pub text: bool,
}

/// A verified offer waiting for a decision.
pub struct VerifiedOffer {
    manifest: Manifest,
    content_key: ContentKey,
    paths: Vec<SafePath>,
    /// The sender wants `received` reports (offer field 7).
    reports: bool,
    /// The sender offered power-of-two bucket (`64 KiB..1 MiB`) final-chunk
    /// zero padding (offer field 10, #39).
    padded_chunks: bool,
    /// What to show the person.
    pub summary: OfferSummary,
}

impl VerifiedOffer {
    #[cfg(test)]
    pub(crate) fn empty_for_test() -> Self {
        Self {
            manifest: Manifest {
                transfer_id: [9; 16],
                entries: Vec::new(),
                total_size: 0,
                chunk_size: limits::CHUNK_SIZE,
            },
            content_key: ContentKey::from_bytes([4; 32]),
            paths: Vec::new(),
            reports: false,
            padded_chunks: false,
            summary: OfferSummary {
                top_level: Vec::new(),
                files: 0,
                dirs: 0,
                total_size: 0,
                text: false,
            },
        }
    }
    /// The transfer this offer starts.
    pub(crate) fn transfer_id(&self) -> [u8; 16] {
        self.manifest.transfer_id
    }
}

impl core::fmt::Debug for VerifiedOffer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("VerifiedOffer")
            .field("summary", &self.summary)
            .finish_non_exhaustive()
    }
}

/// Tell the sender its offer broke a rule, and pass the error on.
async fn reject_invalid(chan: &mut SecureChannel, transfer_id: [u8; 16], err: Error) -> Error {
    let _ = send_control(
        &mut chan.sealer,
        &mut chan.send,
        &Control::Reject {
            transfer_id,
            reason: RejectReason::Invalid,
        },
    )
    .await;
    let _ = chan.send.finish();
    err
}

/// Receive and check the sender's offer: signature by the device that
/// confirmed the code, path safety and limits.
pub async fn receive_offer(chan: &mut SecureChannel, peer: &Certificate) -> Result<VerifiedOffer> {
    receive_offer_with_timeout(chan, peer, OFFER_TIMEOUT).await
}

async fn receive_offer_with_timeout(
    chan: &mut SecureChannel,
    peer: &Certificate,
    limit: Duration,
) -> Result<VerifiedOffer> {
    let msg = tokio::time::timeout(limit, recv_control(&mut chan.opener, &mut chan.recv))
        .await
        .map_err(|_| Error::Connect("timed out".into()))??;
    let (manifest, content_key, signature, reports, text, padded_chunks) = match msg {
        Control::Offer {
            manifest,
            content_key,
            signature,
            progress,
            text,
            padding: _,
            padded_chunks,
        } => (
            manifest,
            content_key,
            signature,
            progress,
            text,
            padded_chunks,
        ),
        Control::Cancel { reason, .. } => return Err(Error::Cancelled(reason)),
        _ => return Err(Error::Protocol("expected offer")),
    };
    let tid = manifest.transfer_id;
    if verify_signature(&peer.signing_key, &manifest.signed_bytes(), &signature).is_err() {
        return Err(reject_invalid(chan, tid, Error::InvalidOffer("bad signature".into())).await);
    }
    let paths = match check_entries(manifest.entries.iter()) {
        Ok(p) => p,
        Err(e) => return Err(reject_invalid(chan, tid, e).await),
    };
    let mut top_level: Vec<String> = Vec::new();
    let mut seen_top = HashSet::new();
    for p in &paths {
        if let Some(first) = p.segments().first()
            && seen_top.insert(first.clone())
        {
            top_level.push(first.clone());
        }
    }
    let files = manifest
        .entries
        .iter()
        .filter(|e| e.kind == EntryKind::File)
        .count();
    // Shown as a text only when it can be: one file, small enough to
    // show. Anything else marked as a text is received as files.
    // A text is one small, non-empty file at the top level, nothing else
    // (#313).
    let text = text
        && files == 1
        && (1..=MAX_TEXT).contains(&manifest.total_size)
        && matches!(manifest.entries.as_slice(), [e] if e.kind == EntryKind::File && e.path.len() == 1);
    let summary = OfferSummary {
        files,
        dirs: manifest.entries.len().saturating_sub(files),
        total_size: manifest.total_size,
        top_level,
        text,
    };
    Ok(VerifiedOffer {
        manifest,
        content_key: ContentKey::from_bytes(*content_key),
        paths,
        reports,
        padded_chunks,
        summary,
    })
}

/// Decline an offer.
pub async fn decline(chan: &mut SecureChannel, offer: &VerifiedOffer) -> Result<()> {
    send_control(
        &mut chan.sealer,
        &mut chan.send,
        &Control::Reject {
            transfer_id: offer.manifest.transfer_id,
            reason: RejectReason::Declined,
        },
    )
    .await?;
    let _ = chan.send.finish();
    Ok(())
}

/// Truncate `s` to at most `max_bytes` UTF-8 bytes without splitting a scalar value.
fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    s.get(..end).unwrap_or("")
}

/// A name under `dir` based on `name` that does not exist yet:
/// `name`, then `name (2)`, `name (3)`, … keeping the extension and staying
/// within `MAX_SEGMENT_BYTES` (255 UTF-8 bytes) (#767).
fn free_name(dir: &Path, name: &str, taken: &HashSet<String>) -> Result<String> {
    let exists = |n: &str| {
        taken.contains(&n.to_lowercase()) || std::fs::symlink_metadata(dir.join(n)).is_ok()
    };
    if !exists(name) {
        return Ok(name.to_owned());
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (name.get(..i).unwrap_or(name), name.get(i..).unwrap_or("")),
        _ => (name, ""),
    };
    for n in 2u32..10_000 {
        let suffix = format!(" ({n})");
        let candidate = if stem
            .len()
            .saturating_add(suffix.len())
            .saturating_add(ext.len())
            <= limits::MAX_SEGMENT_BYTES
        {
            format!("{stem}{suffix}{ext}")
        } else {
            let room_with_ext = limits::MAX_SEGMENT_BYTES
                .saturating_sub(suffix.len())
                .saturating_sub(ext.len());
            let truncated_stem = truncate_utf8(stem, room_with_ext).trim_end_matches([' ', '.']);
            if !truncated_stem.is_empty() {
                format!("{truncated_stem}{suffix}{ext}")
            } else {
                let room = limits::MAX_SEGMENT_BYTES.saturating_sub(suffix.len());
                let base = truncate_utf8(name, room).trim_end_matches([' ', '.']);
                if base.is_empty() {
                    format!("file{suffix}")
                } else {
                    format!("{base}{suffix}")
                }
            }
        };
        if validate_path(&[candidate.as_str()]).is_ok() && !exists(&candidate) {
            return Ok(candidate);
        }
    }
    Err(Error::Io(std::io::Error::other("no free name")))
}

/// Move a verified temporary file to `name` in `dir` without ever replacing
/// an existing file. A hard link fails atomically if the name exists, so a
/// file that appears at the last moment is never overwritten; then the
/// temporary name is removed. Filesystems without hard links fall back to a
/// checked rename.
fn place_no_clobber(tmp: &Path, dir: &Path, name: &str) -> Result<PathBuf> {
    let mut taken = HashSet::new();
    for _ in 0..10_000 {
        let candidate = dir.join(free_name(dir, name, &taken)?);
        match std::fs::hard_link(tmp, &candidate) {
            Ok(()) => {
                unlink_probe_with_retry(tmp, |p| std::fs::remove_file(p), std::thread::sleep)?;
                return Ok(candidate);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if let Some(n) = candidate.file_name().and_then(|n| n.to_str()) {
                    taken.insert(n.to_lowercase());
                }
            }
            Err(_) => {
                if std::fs::symlink_metadata(&candidate).is_ok() {
                    if let Some(n) = candidate.file_name().and_then(|n| n.to_str()) {
                        taken.insert(n.to_lowercase());
                    }
                    continue;
                }
                std::fs::rename(tmp, &candidate)?;
                return Ok(candidate);
            }
        }
    }
    Err(Error::Io(std::io::Error::other("no free name")))
}

/// Refuse any path that is not `dest` followed by plain names. This is a
/// second line of defence behind `validate_path`: on Windows, a segment
/// with a drive prefix would otherwise replace the whole path.
fn check_beneath(dest: &Path, path: &Path) -> Result<()> {
    let rest = path
        .strip_prefix(dest)
        .map_err(|_| Error::InvalidOffer("path escapes the destination".into()))?;
    if rest
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        Ok(())
    } else {
        Err(Error::InvalidOffer("path escapes the destination".into()))
    }
}

/// Create a directory, refusing to go through anything that is not a plain
/// directory we can see (never follows symbolic links).
/// Returns whether it created the directory.
fn make_dir(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_dir() => Ok(false),
        Ok(_) => Err(Error::Io(std::io::Error::other(format!(
            "{} exists and is not a directory",
            path.display()
        )))),
        Err(_) => {
            std::fs::create_dir(path)?;
            Ok(true)
        }
    }
}

/// Result of a finished receive.
#[derive(Debug, Clone, Default)]
pub struct ReceiveReport {
    /// Files written and verified.
    pub files_ok: usize,
    /// Files discarded because the hash did not match.
    pub files_failed: usize,
    /// Bytes received.
    pub bytes: u64,
    /// Top-level items as they were named on disk (after renaming any that
    /// already existed).
    pub placed: Vec<PathBuf>,
    /// The text, when a text was accepted as one (#313). Nothing is then
    /// written to disk, and `placed` is empty.
    pub text: Option<String>,
}

struct Target {
    entry: Entry,
    final_path: PathBuf,
}

/// Ciphertext chunks queued between the QUIC reader and the blocking
/// decrypt/hash/write worker of one stream (#341): 3 queued plus 1 in the
/// worker keeps at most 4 MiB of ciphertext per stream ahead of `done`
/// (`PARALLEL_STREAMS × 4 MiB = 16 MiB` across all streams, within
/// `MAX_IN_FLIGHT`). Including the 1 MiB decrypted chunk buffer and up to
/// `WRITE_BUFFER` (4 MiB), peak heap is ~9 MiB per active large-file stream
/// (~36 MiB across 4 concurrent streams).
const STREAM_PIPELINE: usize = 3;

/// Coalesces decrypted 1 MiB chunks into 4 MiB `write()` calls (#341), cutting
/// per-syscall round-trips through Android Scoped Storage's FUSE mount by 4×.
const WRITE_BUFFER: usize = 4 * 1024 * 1024;

struct GuardedPart {
    part: PartFile,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

struct PartSink {
    file: Option<std::fs::File>,
    #[cfg(test)]
    slow_write: Option<(Duration, Arc<std::sync::atomic::AtomicUsize>)>,
}

impl std::io::Write for PartSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let Some(f) = self.file.as_mut() else {
            return Ok(buf.len());
        };
        #[cfg(test)]
        if let Some((d, ref calls)) = self.slow_write {
            calls.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(d);
        }
        f.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.file.as_mut() {
            Some(f) => f.flush(),
            None => Ok(()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn receive_stream(
    mut stream: quinn::RecvStream,
    permit: tokio::sync::OwnedSemaphorePermit,
    targets: Arc<Vec<Option<Target>>>,
    claimed: Arc<std::sync::Mutex<HashSet<u64>>>,
    ck: ContentKey,
    transfer_id: [u8; 16],
    pad_chunks: bool,
    done: Arc<AtomicU64>,
    total: u64,
    progress: Arc<ProgressGate>,
    stop: Stop,
    gate: Arc<PlacementGate>,
    state: Arc<ReceiveShared>,
) -> Result<(u64, Option<PathBuf>)> {
    let header = DataHeader::decode(&expect_frame(&mut stream, 1024).await?)?;
    if header.transfer_id != transfer_id || header.first_chunk != 0 {
        return Err(Error::Protocol("bad data stream header"));
    }
    let index = header.entry;
    let target = usize::try_from(index)
        .ok()
        .and_then(|i| targets.get(i))
        .and_then(Option::as_ref)
        .ok_or(Error::Protocol("data for an entry that was not accepted"))?;
    {
        let mut c = claimed
            .lock()
            .map_err(|_| Error::Protocol("internal lock"))?;
        if !c.insert(index) {
            return Err(Error::Protocol("entry sent twice"));
        }
    }
    let size = target.entry.size;
    let entry_mtime = target.entry.mtime;
    let expected_hash = target
        .entry
        .hash
        .ok_or(Error::Protocol("file without hash"))?;
    let chunks = chunk_count(size).ok_or(Error::Protocol("file too large"))?;
    let cipher = EntryCipher::new(&ck, &transfer_id, index);

    let parent = target
        .final_path
        .parent()
        .ok_or(Error::Protocol("no parent directory"))?
        .to_path_buf();
    let mut tmp_name = [0u8; 8];
    getrandom::fill(&mut tmp_name).map_err(|_| Error::Random)?;
    let tmp_path = parent.join(format!(
        ".totaldrop-{}.part",
        tmp_name
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ));
    // Opened and registered under `state` right here, not on a blocking
    // thread: an abort either sees `tmp_path` in `parts` and removes it, or
    // runs first so `abandoned` refuses to create it (#528).
    let std_file = {
        let mut st = state.lock();
        if st.abandoned || gate.is_halted() {
            return Err(Error::Stopped);
        }
        let f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        st.parts.insert(tmp_path.clone());
        f
    };
    // From here on the partial file goes away unless it is placed, also
    // when this task or `accept` itself is aborted. `part` is declared before
    // `_permit` so the file is closed and removed before `accept`'s error
    // cleanup returns.
    let guard = GuardedPart {
        part: PartFile {
            path: tmp_path.clone(),
            state: Arc::clone(&state),
            keep: false,
            gate: Some(Arc::clone(&gate)),
        },
        _permit: permit,
    };

    let (chunk_tx, mut chunk_rx) = mpsc::channel::<(u32, bool, Vec<u8>)>(STREAM_PIPELINE);
    let abort_write = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer_task = {
        let abort_write = Arc::clone(&abort_write);
        let gate_write = Arc::clone(&gate);
        let state_write = Arc::clone(&state);
        #[cfg(test)]
        let slow_write = tests::slow_write(&parent);
        #[cfg(test)]
        let writer_done = tests::take_writer_done(&parent);
        let buf_cap =
            usize::try_from(size.clamp(4096, WRITE_BUFFER as u64)).unwrap_or(WRITE_BUFFER);
        tokio::task::spawn_blocking(move || -> Result<(GuardedPart, bool)> {
            #[cfg(test)]
            let _writer_done = writer_done;
            let guard = guard;
            let mut writer = std::io::BufWriter::with_capacity(
                buf_cap,
                PartSink {
                    file: Some(std_file),
                    #[cfg(test)]
                    slow_write,
                },
            );
            let mut hasher = blake3::Hasher::new();
            let mut remaining = size;
            while let Some((idx, last, ct)) = chunk_rx.blocking_recv() {
                if gate_write.is_halted()
                    || state_write.is_abandoned()
                    || abort_write.load(Ordering::Acquire)
                {
                    writer.get_mut().file = None;
                    return Err(Error::Stopped);
                }
                let plain = match cipher.open(idx, last, &ct) {
                    Ok(p) => p,
                    Err(e) => {
                        writer.get_mut().file = None;
                        return Err(e.into());
                    }
                };
                let want = remaining.min(limits::CHUNK_SIZE);
                let data = match unpad_chunk(&plain, want, last, pad_chunks) {
                    Ok(d) => d,
                    Err(e) => {
                        writer.get_mut().file = None;
                        return Err(e);
                    }
                };
                hasher.update(data);
                if let Err(e) = std::io::Write::write_all(&mut writer, data) {
                    writer.get_mut().file = None;
                    return Err(Error::Io(e));
                }
                if gate_write.is_halted()
                    || state_write.is_abandoned()
                    || abort_write.load(Ordering::Acquire)
                {
                    writer.get_mut().file = None;
                    return Err(Error::Stopped);
                }
                remaining = remaining.saturating_sub(want);
                progress.add_and_emit(&done, want, total);
            }
            if gate_write.is_halted()
                || state_write.is_abandoned()
                || abort_write.load(Ordering::Acquire)
            {
                writer.get_mut().file = None;
                return Err(Error::Stopped);
            }
            if remaining != 0 {
                writer.get_mut().file = None;
                return Err(Error::Protocol("incomplete file"));
            }
            let hash_ok = hasher.finalize().as_bytes() == &expected_hash;
            if !hash_ok {
                writer.get_mut().file = None;
                return Ok((guard, false));
            }
            if let Err(e) = std::io::Write::flush(&mut writer) {
                writer.get_mut().file = None;
                return Err(Error::Io(e));
            }
            let Some(std_file) = writer.get_mut().file.take() else {
                return Err(Error::Protocol("missing partial file"));
            };
            std_file.sync_all()?;
            if let Some(m) = entry_mtime
                && let Some(t) = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(m))
            {
                let _ = std_file.set_modified(t);
            }
            drop(std_file);
            Ok((guard, true))
        })
    };

    let mut writer_failed_early = false;
    let read_res: Result<()> = async {
        for i in 0..chunks {
            if gate.is_halted() || state.is_abandoned() {
                // Keep `stream` open until `accept` aborts us after
                // `tell_stopped`, so no `STOP_SENDING` races ahead of
                // `Control::Cancel`, while halting reads now (#651).
                std::future::pending::<()>().await;
            }
            // Reserve a pipeline slot before reading from QUIC so at most
            // `STREAM_PIPELINE + 1` chunks per stream are read ahead of
            // `done` (`MAX_IN_FLIGHT`), and stop at once if the writer fails.
            let Ok(slot) = chunk_tx.reserve().await else {
                writer_failed_early = true;
                return Ok(());
            };
            let ct = tokio::select! {
                biased;
                () = chunk_tx.closed() => {
                    writer_failed_early = true;
                    return Ok(());
                }
                r = expect_frame(&mut stream, MAX_FRAME) => r?,
            };
            if ct.len() > CHUNK_SIZE.saturating_add(TAG_SIZE) {
                return Err(Error::Protocol("chunk too large"));
            }
            let last = i.saturating_add(1) == chunks;
            let idx = u32::try_from(i).map_err(|_| Error::Protocol("chunk index"))?;
            slot.send((idx, last, ct));
        }
        Ok(())
    }
    .await;
    if read_res.is_err() {
        abort_write.store(true, Ordering::SeqCst);
    }
    // Closing the queue lets the blocking writer flush and fsync in parallel
    // while we check that no extra frame follows on the stream.
    drop(chunk_tx);
    let mut writer_task = writer_task;
    let (trailing_res, write_join) = if read_res.is_ok() && !writer_failed_early {
        let trailing_read = read_frame(&mut stream, MAX_FRAME);
        tokio::pin!(trailing_read);
        tokio::select! {
            biased;
            joined = &mut writer_task => {
                // Only skip the trailing-frame check when the writer failed;
                // any successful write (including a hash mismatch) still needs
                // EOF verification on the same pinned read future so already-read
                // bytes are never lost and extra trailing data surfaces as a
                // protocol error.
                let tr = if matches!(joined, Ok(Ok(_))) {
                    match trailing_read.await {
                        Ok(Some(_)) => Err(Error::Protocol("data after the final chunk")),
                        Ok(None) => Ok(()),
                        Err(e) => Err(e),
                    }
                } else {
                    Ok(())
                };
                (tr, joined)
            }
            extra = &mut trailing_read => {
                let tr = match extra {
                    Ok(Some(_)) => {
                        abort_write.store(true, Ordering::SeqCst);
                        Err(Error::Protocol("data after the final chunk"))
                    }
                    Ok(None) => Ok(()),
                    Err(e) => {
                        abort_write.store(true, Ordering::SeqCst);
                        Err(e)
                    }
                };
                (tr, writer_task.await)
            }
        }
    } else {
        (Ok(()), writer_task.await)
    };
    if gate.is_halted() || state.is_abandoned() {
        // Keep `stream` open until `accept` aborts us after `tell_stopped`,
        // so no `STOP_SENDING` races ahead of `Control::Cancel` (#651).
        std::future::pending::<()>().await;
    }
    let write_res = write_join
        .map_err(|e| Error::Io(std::io::Error::other(format!("write task failed: {e}"))))?;
    if writer_failed_early {
        let (_, _) = write_res?;
        return Err(Error::Io(std::io::Error::other("write task stopped early")));
    }
    read_res?;
    trailing_res?;
    let (guard, hash_ok) = write_res?;
    let GuardedPart { part, _permit } = guard;

    if hash_ok {
        if stop.is_stopped() {
            gate.cleanup_part(part).await;
            return Err(Error::Stopped);
        }
        // Never overwrite: if something appeared at the final path in
        // the meantime, pick a fresh name next to it.
        let name = target
            .final_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(Error::Protocol("bad file name"))?
            .to_owned();
        let placed = gate.place_part(&stop, part, parent, name).await?;
        Ok((index, Some(placed)))
    } else {
        gate.cleanup_part(part).await;
        Ok((index, None))
    }
}

fn resolve_destination_dir(dest: &Path) -> Result<PathBuf> {
    let dir = std::fs::canonicalize(dest)?;
    if !std::fs::metadata(&dir)?.is_dir() {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::NotADirectory,
            format!("{} is not a directory", dest.display()),
        )));
    }
    Ok(dir)
}

/// Verify `dir` can create and unlink a temporary file. Checking metadata
/// permissions alone misses mount options (`ro`), POSIX/NFSv4 ACLs, quotas and
/// sandboxes, and `unsafe_code = "forbid"` rules out Linux-only `O_TMPFILE`,
/// so one named probe is created and immediately unlinked. Closing the handle
/// before unlinking and propagating any unlink error other than `NotFound`
/// ensures mounts that allow creation without unlink fail up front instead of
/// leaving `.totaldrop-*.part` files behind. Transient sharing/access errors
/// (such as Windows antivirus or search indexing briefly holding the fresh
/// probe file) are retried briefly (~50 ms total) before failing (#92).
fn probe_destination_with_retry<U, S>(dir: &Path, unlink: U, sleep: S) -> Result<()>
where
    U: FnMut(&Path) -> std::io::Result<()>,
    S: FnMut(Duration),
{
    let mut tag = [0u8; 8];
    getrandom::fill(&mut tag).map_err(|_| Error::Random)?;
    let probe = dir.join(format!(
        ".totaldrop-check-{}",
        tag.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    drop(file);
    unlink_probe_with_retry(&probe, unlink, sleep)
}

/// Probe `dir` with the real filesystem unlink and bounded retry sleep.
fn probe_destination_writable(dir: &Path) -> Result<()> {
    probe_destination_with_retry(dir, |p| std::fs::remove_file(p), std::thread::sleep)
}

/// Check the folder a receive will write into, before anything is shared:
/// it must exist, be a folder and be writable. A symbolic link given as the
/// folder itself is followed; nothing beneath it ever is. Returns the folder
/// as given, so paths shown to the person keep their spelling (no `/private`
/// on macOS, no `\\?\` on Windows). Errors are [`Error::Io`] with kind
/// `NotFound`, `NotADirectory` or the reason writing failed.
pub fn check_destination(dest: &Path) -> Result<PathBuf> {
    let dir = resolve_destination_dir(dest)?;
    probe_destination_writable(&dir)?;
    Ok(dest.to_path_buf())
}

/// Accept a text (#313) and receive it in memory: nothing is written to
/// disk. Only for an offer whose summary says it is a text; the caller
/// shows it. A text whose hash does not match, or that is not UTF-8, is
/// dropped: the report then counts a failed file and holds no text.
pub async fn accept_text(
    conn: &quinn::Connection,
    chan: SecureChannel,
    offer: VerifiedOffer,
    stop: &Stop,
) -> Result<ReceiveReport> {
    accept_text_on(conn, chan, offer, stop, None).await
}

pub(crate) async fn accept_text_on(
    conn: &quinn::Connection,
    mut chan: SecureChannel,
    offer: VerifiedOffer,
    stop: &Stop,
    fallback: Option<&crate::path::Fallback>,
) -> Result<ReceiveReport> {
    let transfer_id = offer.manifest.transfer_id;
    let entry = match offer.manifest.entries.first() {
        Some(e) if offer.summary.text => e.clone(),
        _ => return Err(Error::Protocol("not a text")),
    };
    if stop.is_stopped() {
        return Err(tell_stopped(
            conn,
            fallback,
            &mut chan.sealer,
            &mut chan.send,
            transfer_id,
        )
        .await);
    }
    let pad_chunks = offer.padded_chunks;
    // One chunk at most: no progress reports are needed.
    send_control(
        &mut chan.sealer,
        &mut chan.send,
        &Control::Accept {
            transfer_id,
            wanted: vec![(0, Vec::new())],
            progress: false,
            padded_chunks: pad_chunks,
        },
    )
    .await?;
    let SecureChannel {
        mut sealer,
        opener,
        mut send,
        recv,
        ..
    } = chan;
    let (_reader, mut ctl_rx) = control_reader(opener, recv);
    let ck = offer.content_key.clone();
    let read = async {
        let mut stream = conn.accept_uni().await?;
        read_text(&mut stream, &entry, &ck, transfer_id, pad_chunks).await
    };
    let got = tokio::select! {
        biased;
        () = stop.stopped() => {
            return Err(tell_stopped(conn, fallback, &mut sealer, &mut send, transfer_id).await);
        }
        msg = ctl_rx.recv() => match msg {
            Some(Ok(Control::Cancel { reason, .. })) => return Err(Error::Cancelled(reason)),
            Some(Ok(_)) => return Err(Error::Protocol("unexpected control message")),
            Some(Err(e)) => return Err(e),
            None => return Err(control_ended(conn)),
        },
        r = tokio::time::timeout(INACTIVITY_TIMEOUT, read) => match r {
            Err(_) => {
                return Err(Error::Connect(crate::error::msg::SENDER_STOPPED_SENDING.into()));
            }
            Ok(Err(e)) => return Err(cancel_or(e, &mut ctl_rx, conn).await),
            Ok(Ok(bytes)) => bytes,
        },
    };
    let text = got.and_then(|b| String::from_utf8(b).ok());
    send_control(
        &mut sealer,
        &mut send,
        &Control::EntryDone {
            transfer_id,
            index: 0,
            ok: text.is_some(),
        },
    )
    .await?;
    let mut report = ReceiveReport {
        bytes: entry.size,
        ..ReceiveReport::default()
    };
    if text.is_some() {
        report.files_ok = 1;
    } else {
        report.files_failed = 1;
    }
    report.text = text;
    let _ = send.finish();
    let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
    Ok(report)
}

/// The one data stream of a text: its plaintext, or `None` when the hash
/// does not match.
async fn read_text(
    stream: &mut quinn::RecvStream,
    entry: &Entry,
    ck: &ContentKey,
    transfer_id: [u8; 16],
    pad_chunks: bool,
) -> Result<Option<Vec<u8>>> {
    let header = DataHeader::decode(&expect_frame(stream, 1024).await?)?;
    if header.transfer_id != transfer_id || header.entry != 0 || header.first_chunk != 0 {
        return Err(Error::Protocol("bad data stream header"));
    }
    let size = entry.size;
    if size > MAX_TEXT {
        return Err(Error::Protocol("text too large"));
    }
    let expected = entry.hash.ok_or(Error::Protocol("file without hash"))?;
    let chunks = chunk_count(size).ok_or(Error::Protocol("file too large"))?;
    let cipher = EntryCipher::new(ck, &transfer_id, 0);
    let mut out = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    let mut remaining = size;
    for i in 0..chunks {
        let ct = expect_frame(stream, MAX_FRAME).await?;
        if ct.len() > CHUNK_SIZE.saturating_add(TAG_SIZE) {
            return Err(Error::Protocol("chunk too large"));
        }
        let last = i.saturating_add(1) == chunks;
        let idx = u32::try_from(i).map_err(|_| Error::Protocol("chunk index"))?;
        let plain = cipher.open(idx, last, &ct)?;
        let want = remaining.min(limits::CHUNK_SIZE);
        let data = unpad_chunk(&plain, want, last, pad_chunks)?;
        out.extend_from_slice(data);
        remaining = remaining.saturating_sub(want);
    }
    if read_frame(stream, MAX_FRAME).await?.is_some() {
        return Err(Error::Protocol("data after the final chunk"));
    }
    Ok((blake3::hash(&out).as_bytes() == &expected).then_some(out))
}

/// Accept an offer and write everything beneath `dest`. A text (#313)
/// offered this way is saved as the file it also is.
pub async fn accept(
    conn: &quinn::Connection,
    chan: SecureChannel,
    offer: VerifiedOffer,
    dest: &Path,
    progress: Progress,
    stop: &Stop,
) -> Result<ReceiveReport> {
    accept_on(conn, chan, offer, dest, progress, stop, None).await
}

/// Like [`accept`], invoking `pre_publish` on every newly created destination
/// directory and every verified staged `.part` file *before* atomic placement.
///
/// [`ReceiveReport::placed`] is populated strictly from successful placements
/// using the actual paths returned by no-clobber placement (never planned names
/// or failed entries).
pub async fn accept_with_hook(
    conn: &quinn::Connection,
    chan: SecureChannel,
    offer: VerifiedOffer,
    dest: &Path,
    progress: Progress,
    stop: &Stop,
    pre_publish: Option<PrePublishHook>,
) -> Result<ReceiveReport> {
    accept_on_with_hook(conn, chan, offer, dest, progress, stop, None, pre_publish).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn accept_on(
    conn: &quinn::Connection,
    chan: SecureChannel,
    offer: VerifiedOffer,
    dest: &Path,
    progress: Progress,
    stop: &Stop,
    fallback: Option<&crate::path::Fallback>,
) -> Result<ReceiveReport> {
    accept_on_with_hook(conn, chan, offer, dest, progress, stop, fallback, None).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn accept_on_with_hook(
    conn: &quinn::Connection,
    chan: SecureChannel,
    offer: VerifiedOffer,
    dest: &Path,
    progress: Progress,
    stop: &Stop,
    fallback: Option<&crate::path::Fallback>,
    pre_publish: Option<PrePublishHook>,
) -> Result<ReceiveReport> {
    accept_with_all_and_pre_publish_hooks(
        conn,
        chan,
        offer,
        dest,
        progress,
        stop,
        fallback,
        |p| fs4::available_space(p),
        probe_destination_writable,
        |_| {},
        None,
        pre_publish,
    )
    .await
}

/// Tell the sender there is not enough free space on `dest` and wait briefly
/// for the message to be acknowledged and the sender to close before the
/// caller closes the connection (#455).
async fn reject_no_space(
    conn: &quinn::Connection,
    chan: &mut SecureChannel,
    transfer_id: [u8; 16],
    io_err: std::io::Error,
) -> Error {
    let _ = tokio::time::timeout(STOP_NOTICE, async {
        send_control(
            &mut chan.sealer,
            &mut chan.send,
            &Control::Reject {
                transfer_id,
                reason: RejectReason::NoSpace,
            },
        )
        .await?;
        let _ = chan.send.finish();
        let _ = chan.send.stopped().await;
        let _ = tokio::time::timeout(Duration::from_millis(500), conn.closed()).await;
        Ok::<_, Error>(())
    })
    .await;
    Error::Io(io_err)
}

struct PreparedReceive {
    offer: VerifiedOffer,
    canonical_dir: PathBuf,
    renames: Vec<(String, String)>,
    top_file_slots: std::collections::HashMap<u64, usize>,
    top_dir_file_slots: std::collections::HashMap<u64, usize>,
    top_dirs_with_files: HashSet<usize>,
    top_dirs_present: HashSet<usize>,
    targets: Vec<Option<Target>>,
    wanted: Vec<(u64, Vec<u8>)>,
}

enum PrepareOutcome {
    Ready(Box<PreparedReceive>),
    NoSpace(std::io::Error),
    Stopped,
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
async fn accept_with_hooks<S, P, D>(
    conn: &quinn::Connection,
    chan: SecureChannel,
    offer: VerifiedOffer,
    dest: &Path,
    progress: Progress,
    stop: &Stop,
    fallback: Option<&crate::path::Fallback>,
    space_fn: S,
    probe_fn: P,
    on_dir: D,
) -> Result<ReceiveReport>
where
    S: FnOnce(&Path) -> std::io::Result<u64> + Send + 'static,
    P: FnOnce(&Path) -> Result<()> + Send + 'static,
    D: FnMut(&Path) + Send + 'static,
{
    accept_with_all_and_pre_publish_hooks(
        conn, chan, offer, dest, progress, stop, fallback, space_fn, probe_fn, on_dir, None, None,
    )
    .await
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
async fn accept_with_all_hooks<S, P, D>(
    conn: &quinn::Connection,
    chan: SecureChannel,
    offer: VerifiedOffer,
    dest: &Path,
    progress: Progress,
    stop: &Stop,
    fallback: Option<&crate::path::Fallback>,
    space_fn: S,
    probe_fn: P,
    on_dir: D,
    place_hook: Option<PlacementHook>,
) -> Result<ReceiveReport>
where
    S: FnOnce(&Path) -> std::io::Result<u64> + Send + 'static,
    P: FnOnce(&Path) -> Result<()> + Send + 'static,
    D: FnMut(&Path) + Send + 'static,
{
    accept_with_all_and_pre_publish_hooks(
        conn, chan, offer, dest, progress, stop, fallback, space_fn, probe_fn, on_dir, place_hook,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn accept_with_all_and_pre_publish_hooks<S, P, D>(
    conn: &quinn::Connection,
    mut chan: SecureChannel,
    offer: VerifiedOffer,
    dest: &Path,
    progress: Progress,
    stop: &Stop,
    fallback: Option<&crate::path::Fallback>,
    space_fn: S,
    probe_fn: P,
    mut on_dir: D,
    place_hook: Option<PlacementHook>,
    pre_publish: Option<PrePublishHook>,
) -> Result<ReceiveReport>
where
    S: FnOnce(&Path) -> std::io::Result<u64> + Send + 'static,
    P: FnOnce(&Path) -> Result<()> + Send + 'static,
    D: FnMut(&Path) + Send + 'static,
{
    let transfer_id = offer.manifest.transfer_id;
    if stop.is_stopped() {
        return Err(tell_stopped(
            conn,
            fallback,
            &mut chan.sealer,
            &mut chan.send,
            transfer_id,
        )
        .await);
    }

    let state = Arc::new(ReceiveShared::default());
    let gate = Arc::new(PlacementGate::with_hooks(place_hook, pre_publish.clone()));
    let progress = Arc::new(ProgressGate::new(progress));
    let mut cleanup = ReceiveCleanup::with_gate_and_stop(
        Arc::clone(&state),
        Arc::clone(&gate),
        stop.clone(),
        Arc::clone(&progress),
    );

    struct PrepSignal(Option<tokio::sync::oneshot::Sender<()>>);
    impl Drop for PrepSignal {
        fn drop(&mut self) {
            if let Some(tx) = self.0.take() {
                let _ = tx.send(());
            }
        }
    }
    let (prep_done_tx, prep_done_rx) = tokio::sync::oneshot::channel::<()>();
    cleanup.prep_done = Some(prep_done_rx);

    let dest_owned = dest.to_path_buf();
    let dest_buf = dest_owned.clone();
    let stop_prep = stop.clone();
    let state_prep = Arc::clone(&state);
    let mut prep = tokio::task::spawn_blocking(move || -> Result<PrepareOutcome> {
        let _prep_done = PrepSignal(Some(prep_done_tx));
        let mut prep_cleanup = ReceiveCleanup::new(Arc::clone(&state_prep));
        let dest = dest_buf.as_path();
        if stop_prep.is_stopped() {
            return Ok(PrepareOutcome::Stopped);
        }
        let canonical_dir = resolve_destination_dir(dest)?;
        if stop_prep.is_stopped() {
            return Ok(PrepareOutcome::Stopped);
        }
        if let Ok(free) = space_fn(&canonical_dir)
            && free < offer.manifest.total_size
        {
            return Ok(PrepareOutcome::NoSpace(std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "not enough free disk space",
            )));
        }
        if stop_prep.is_stopped() {
            return Ok(PrepareOutcome::Stopped);
        }
        match probe_fn(&canonical_dir) {
            Ok(()) => {}
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
                ) =>
            {
                return Ok(PrepareOutcome::NoSpace(e));
            }
            Err(e) => return Err(e),
        }
        if stop_prep.is_stopped() {
            return Ok(PrepareOutcome::Stopped);
        }

        // Every top-level item gets a name beneath `canonical_dir` that does
        // not exist yet, so nothing already on disk is ever merged into or
        // overwritten, and retargeting a destination symlink mid-transfer
        // cannot split files across folders.
        let mut taken: HashSet<String> = offer
            .summary
            .top_level
            .iter()
            .map(|t| t.to_lowercase())
            .collect();
        let mut renames: Vec<(String, String)> = Vec::new();
        for top in &offer.summary.top_level {
            if stop_prep.is_stopped() {
                return Ok(PrepareOutcome::Stopped);
            }
            let own = top.to_lowercase();
            taken.remove(&own);
            let free = if std::fs::symlink_metadata(canonical_dir.join(top)).is_ok() {
                free_name(&canonical_dir, top, &taken)?
            } else {
                top.clone()
            };
            taken.insert(free.to_lowercase());
            if free.to_lowercase() != own {
                // The original name stays reserved for nobody else to take.
                taken.insert(own);
            }
            renames.push((top.clone(), free));
        }
        let top_slot_by_name: std::collections::HashMap<&str, usize> = renames
            .iter()
            .enumerate()
            .map(|(idx, (from, _))| (from.as_str(), idx))
            .collect();
        let rename_map: std::collections::HashMap<&str, &str> = renames
            .iter()
            .map(|(from, to)| (from.as_str(), to.as_str()))
            .collect();
        let rename_top = |seg: &str| {
            rename_map
                .get(seg)
                .map_or_else(|| seg.to_owned(), |t| (*t).to_owned())
        };

        let mut top_file_slots = std::collections::HashMap::new();
        let mut top_dir_file_slots = std::collections::HashMap::new();
        let mut top_dirs_with_files = HashSet::new();
        let mut top_dirs_present = HashSet::new();
        let mut targets: Vec<Option<Target>> = Vec::with_capacity(offer.paths.len());
        let mut wanted = Vec::new();
        for (i, (entry, safe)) in offer.manifest.entries.iter().zip(&offer.paths).enumerate() {
            if stop_prep.is_stopped() {
                return Ok(PrepareOutcome::Stopped);
            }
            let top_slot = safe
                .segments()
                .first()
                .and_then(|first| top_slot_by_name.get(first.as_str()).copied());
            let mut path = canonical_dir.clone();
            for (n, seg) in safe.segments().iter().enumerate() {
                if n == 0 {
                    path.push(rename_top(seg));
                } else {
                    path.push(seg);
                }
                check_beneath(&canonical_dir, &path)?;
                if n.saturating_add(1) < safe.segments().len() || entry.kind == EntryKind::Dir {
                    if stop_prep.is_stopped() {
                        return Ok(PrepareOutcome::Stopped);
                    }
                    let created_dir = {
                        let mut st = state_prep.lock();
                        if st.abandoned {
                            return Ok(PrepareOutcome::Stopped);
                        }
                        let created = make_dir(&path)?;
                        if created {
                            st.dirs.push(path.clone());
                        }
                        created
                    };
                    if created_dir {
                        on_dir(&path);
                        if let Some(ref hook) = pre_publish {
                            hook(&path).map_err(Error::Io)?;
                        }
                        if stop_prep.is_stopped() {
                            return Ok(PrepareOutcome::Stopped);
                        }
                    }
                }
            }
            if entry.kind == EntryKind::File {
                let entry_idx = i as u64;
                if let Some(slot) = top_slot {
                    if safe.segments().len() == 1 {
                        top_file_slots.insert(entry_idx, slot);
                    } else {
                        top_dir_file_slots.insert(entry_idx, slot);
                        top_dirs_with_files.insert(slot);
                        top_dirs_present.insert(slot);
                    }
                }
                wanted.push((entry_idx, Vec::new()));
                targets.push(Some(Target {
                    entry: entry.clone(),
                    final_path: path,
                }));
            } else {
                if let Some(slot) = top_slot {
                    top_dirs_present.insert(slot);
                }
                targets.push(None);
            }
        }
        if stop_prep.is_stopped() {
            return Ok(PrepareOutcome::Stopped);
        }
        prep_cleanup.keep = true;
        Ok(PrepareOutcome::Ready(Box::new(PreparedReceive {
            offer,
            canonical_dir,
            renames,
            top_file_slots,
            top_dir_file_slots,
            top_dirs_with_files,
            top_dirs_present,
            targets,
            wanted,
        })))
    });

    let prep = tokio::select! {
        biased;
        () = stop.stopped() => {
            let (e, joined) = tokio::join!(
                tell_stopped(conn, fallback, &mut chan.sealer, &mut chan.send, transfer_id),
                tokio::time::timeout(STOP_NOTICE, &mut prep),
            );
            if joined.is_ok() {
                cleanup.prep_done = None;
            }
            cleanup.clean_blocking().await;
            return Err(e);
        }
        res = &mut prep => {
            cleanup.prep_done = None;
            match res.map_err(|_| Error::Protocol("preparation task failed"))? {
                Ok(outcome) => outcome,
                Err(e) => {
                    cleanup.clean_blocking().await;
                    if !peer_closed(conn) {
                        conn.close(0u32.into(), b"done");
                    }
                    return Err(e);
                }
            }
        }
    };

    let PreparedReceive {
        offer,
        canonical_dir,
        renames,
        top_file_slots,
        top_dir_file_slots,
        top_dirs_with_files,
        top_dirs_present,
        targets,
        wanted,
    } = match prep {
        PrepareOutcome::Stopped => {
            cleanup.clean_blocking().await;
            return Err(tell_stopped(
                conn,
                fallback,
                &mut chan.sealer,
                &mut chan.send,
                transfer_id,
            )
            .await);
        }
        PrepareOutcome::NoSpace(io_err) => {
            cleanup.clean_blocking().await;
            return Err(reject_no_space(conn, &mut chan, transfer_id, io_err).await);
        }
        PrepareOutcome::Ready(prepared) => *prepared,
    };
    let dest = dest_owned.as_path();

    let pad_chunks = offer.padded_chunks;
    if let Err(e) = send_control(
        &mut chan.sealer,
        &mut chan.send,
        &Control::Accept {
            transfer_id,
            wanted: wanted.clone(),
            progress: offer.reports,
            padded_chunks: pad_chunks,
        },
    )
    .await
    {
        cleanup.clean_blocking().await;
        return Err(e);
    }

    let total = offer.manifest.total_size;
    let targets = Arc::new(targets);
    let claimed = Arc::new(std::sync::Mutex::new(HashSet::new()));
    let done = Arc::new(AtomicU64::new(0));
    let permits = Arc::new(Semaphore::new(PARALLEL_STREAMS));
    cleanup.permits = Some(Arc::clone(&permits));
    let (result_tx, mut result_rx) = mpsc::channel::<Result<(u64, Option<PathBuf>)>>(16);

    // Control messages from the sender (a cancel) arrive on their own task.
    let SecureChannel {
        mut sealer,
        opener,
        mut send,
        recv,
        ..
    } = chan;
    let (_reader, mut ctl_rx) = control_reader(opener, recv);
    // Every data stream task belongs to this call: returning or aborting for
    // any reason aborts the ones still running and keeps shutdown tracked on
    // `stop` until partial files and directories are cleaned up (#528, #891).
    cleanup.streams = Some(tokio::task::JoinSet::new());

    let top_file_slots_set: HashSet<usize> = top_file_slots.values().copied().collect();
    let mut top_placed: Vec<Option<PathBuf>> = vec![None; renames.len()];
    let mut top_dirs_with_ok_files: HashSet<usize> = HashSet::new();

    let mut report = ReceiveReport::default();
    let mut pending = wanted.len();
    let mut last_activity = tokio::time::Instant::now();
    let done_at_check = Arc::clone(&done);
    let mut seen_bytes = 0u64;
    // Tell a sender that asked for it how much has arrived (#211).
    let mut told = 0u64;
    let mut report_tick = tokio::time::interval(PROGRESS_EVERY);
    report_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut stopped_notified = false;
    let outcome: Result<()> = async {
        while pending > 0 {
            // Give up if nothing at all moves for a while: keep-alives alone
            // would otherwise hold the receiver forever.
            let now_bytes = done_at_check.load(Ordering::Relaxed);
            if now_bytes != seen_bytes {
                seen_bytes = now_bytes;
                last_activity = tokio::time::Instant::now();
            }
            let deadline = last_activity
                .checked_add(INACTIVITY_TIMEOUT)
                .unwrap_or(last_activity);
            tokio::select! {
                biased;
                () = stop.stopped() => {
                    // Halt placement and abandon running streams immediately so
                    // they stop decrypting, fsyncing, or placing files while
                    // `tell_stopped` sends the cancel notice, without dropping
                    // RecvStreams yet (#92, #528, #651).
                    cleanup.abandon();
                    stopped_notified = true;
                    let e = tell_stopped(conn, fallback, &mut sealer, &mut send, transfer_id).await;
                    if let Some(streams) = cleanup.streams.as_mut() {
                        streams.abort_all();
                    }
                    return Err(e);
                }
                msg = ctl_rx.recv() => match msg {
                    Some(Ok(Control::Cancel { reason, .. })) => return Err(Error::Cancelled(reason)),
                    Some(Ok(_)) => return Err(Error::Protocol("unexpected control message")),
                    Some(Err(e)) => return Err(e),
                    None => return Err(control_ended(conn)),
                },
                Some(r) = result_rx.recv() => {
                    last_activity = tokio::time::Instant::now();
                    let (index, placed_opt) = match r {
                        Ok(v) => v,
                        Err(e) if matches!(e, Error::Stopped) || stop.is_stopped() => {
                            cleanup.abandon();
                            stopped_notified = true;
                            let e = tell_stopped(conn, fallback, &mut sealer, &mut send, transfer_id).await;
                            if let Some(streams) = cleanup.streams.as_mut() {
                                streams.abort_all();
                            }
                            return Err(e);
                        }
                        // Local I/O errors (including `pre_publish` rejections)
                        // must fail immediately without waiting on or being
                        // masked by a concurrent peer cancel (#891).
                        Err(e @ Error::Io(_)) => return Err(e),
                        // A stream can break because the sender stopped; its
                        // cancel may still be on the way on the control stream.
                        Err(e) => return Err(cancel_or(e, &mut ctl_rx, conn).await),
                    };
                    let ok = if let Some(placed_path) = placed_opt {
                        if let Some(&slot) = top_file_slots.get(&index) {
                            let name = placed_path
                                .file_name()
                                .ok_or(Error::Protocol("bad file name"))?;
                            if let Some(out_slot) = top_placed.get_mut(slot) {
                                *out_slot = Some(dest.join(name));
                            }
                        } else if let Some(&slot) = top_dir_file_slots.get(&index) {
                            top_dirs_with_ok_files.insert(slot);
                        }
                        report.files_ok = report.files_ok.saturating_add(1);
                        true
                    } else {
                        report.files_failed = report.files_failed.saturating_add(1);
                        false
                    };
                    send_control(&mut sealer, &mut send,
                        &Control::EntryDone { transfer_id, index, ok }).await?;
                    pending = pending.saturating_sub(1);
                }
                stream = conn.accept_uni() => {
                    let stream = match stream {
                        Ok(s) => s,
                        Err(_) if stop.is_stopped() => {
                            cleanup.abandon();
                            stopped_notified = true;
                            let e = tell_stopped(conn, fallback, &mut sealer, &mut send, transfer_id).await;
                            if let Some(streams) = cleanup.streams.as_mut() {
                                streams.abort_all();
                            }
                            return Err(e);
                        }
                        Err(e) => return Err(e.into()),
                    };
                    let tx = result_tx.clone();
                    let (targets, claimed, ck, done, progress, permits, stop_stream, gate, state) = (
                        targets.clone(), claimed.clone(), offer.content_key.clone(),
                        done.clone(), progress.clone(), permits.clone(), stop.clone(),
                        Arc::clone(&gate), Arc::clone(&state),
                    );
                    if let Some(streams) = cleanup.streams.as_mut() {
                        // The permit is waited for inside the task, so this loop
                        // keeps hearing stops, cancels and the inactivity timer.
                        streams.spawn(async move {
                            let r = match permits.acquire_owned().await {
                                Ok(permit) => {
                                    receive_stream(stream, permit, targets, claimed, ck, transfer_id, pad_chunks, done, total, progress, stop_stream, gate, state).await
                                }
                                Err(_) => Err(Error::Protocol("semaphore closed")),
                            };
                            let _ = tx.send(r).await;
                        });
                        // Reap finished tasks so the set does not grow.
                        while streams.try_join_next().is_some() {}
                    }
                }
                _ = report_tick.tick(), if offer.reports => {
                    let bytes = done_at_check.load(Ordering::Relaxed);
                    if bytes != told {
                        send_control(&mut sealer, &mut send,
                            &Control::Received { transfer_id, bytes }).await?;
                        told = bytes;
                    }
                }
                () = tokio::time::sleep_until(deadline) => {
                    if done_at_check.load(Ordering::Relaxed) == seen_bytes {
                        return Err(Error::Connect(crate::error::msg::SENDER_STOPPED_SENDING.into()));
                    }
                }
            }
        }
        Ok(())
    }
    .await;
    if let Err(mut e) = outcome {
        // Halt placement, tell the sender if a local stop raced with another
        // error branch, close the connection immediately on remote cancel so
        // a stopped sender enters passive draining right away (#651), wait for
        // every async stream task, blocking writer (`permits`), and tracked
        // blocking placement or unlink task (`gate`) to finish, then remove
        // any remaining partials and empty created folders.
        cleanup.abandon();
        if !stopped_notified && (matches!(e, Error::Stopped) || stop.is_stopped()) {
            e = tell_stopped(conn, fallback, &mut sealer, &mut send, transfer_id).await;
        }
        if !matches!(e, Error::Stopped) && !peer_closed(conn) {
            conn.close(0u32.into(), b"done");
        }
        if let Some(streams) = cleanup.streams.as_mut() {
            streams.shutdown().await;
        }
        let _ = cleanup.streams.take();
        // Bound the wait for blocking writers so a stop during `flush()` or
        // `sync_all()` on slow/hung storage stays inside the 1.5 s `STOPPING`
        // budget; if timed out, `cleanup.clean_blocking()` keeps `permits`
        // registered on `stop` so `Stop::wait_cleanup()` waits until the
        // writer finishes and `GuardedPart` unlinks the `.part` file (#341, #891).
        if tokio::time::timeout(
            Duration::from_millis(500),
            permits.acquire_many(u32::try_from(PARALLEL_STREAMS).unwrap_or(4)),
        )
        .await
        .is_ok()
        {
            cleanup.permits = None;
        }
        gate.shutdown().await;
        cleanup.clean_blocking().await;
        return Err(e);
    }
    let _ = cleanup.streams.take();
    cleanup.permits = None;
    gate.shutdown().await;
    let created_top_dirs: HashSet<PathBuf> = state
        .lock()
        .dirs
        .iter()
        .filter(|dir| dir.parent() == Some(canonical_dir.as_path()))
        .cloned()
        .collect();
    let mut failed_dir_roots: HashSet<&std::ffi::OsStr> = HashSet::new();
    for (slot, (_, to)) in renames.iter().enumerate() {
        if top_file_slots_set.contains(&slot) {
            continue;
        }
        let canonical_top = canonical_dir.join(to);
        let has_ok_files = top_dirs_with_ok_files.contains(&slot);
        if top_dirs_present.contains(&slot)
            && (has_ok_files
                || (created_top_dirs.contains(&canonical_top)
                    && !top_dirs_with_files.contains(&slot)))
        {
            if let Some(out_slot) = top_placed.get_mut(slot) {
                *out_slot = Some(dest.join(to));
            }
        } else if top_dirs_with_files.contains(&slot) && !has_ok_files {
            failed_dir_roots.insert(std::ffi::OsStr::new(to));
        }
    }
    if !failed_dir_roots.is_empty() {
        let dirs_to_remove: Vec<PathBuf> = state
            .lock()
            .dirs
            .iter()
            .filter(|dir| {
                dir.strip_prefix(&canonical_dir)
                    .ok()
                    .and_then(|rel| rel.components().next())
                    .and_then(|c| match c {
                        std::path::Component::Normal(name) => Some(name),
                        _ => None,
                    })
                    .is_some_and(|name| failed_dir_roots.contains(name))
            })
            .cloned()
            .collect();
        if !dirs_to_remove.is_empty() {
            let _ = tokio::task::spawn_blocking(move || {
                remove_created_dirs(&dirs_to_remove);
            })
            .await;
        }
    }
    cleanup.keep = true;
    report.placed = top_placed.into_iter().flatten().collect();
    report.bytes = done.load(Ordering::Relaxed);
    let _ = send.finish();
    // Wait briefly for the sender to close, so our last messages arrive.
    let _ = tokio::time::timeout(Duration::from_secs(5), conn.closed()).await;
    Ok(report)
}

/// Backoff delays (50 ms total) for bounded retries when Windows antivirus,
/// search indexing, or FAT/exFAT delete-pending handles briefly block an
/// unlink or empty-directory removal (#92).
const FS_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(10),
    Duration::from_millis(15),
    Duration::from_millis(25),
];

/// Maximum total retry sleep `CreatedDirs::drop` may spend across all created
/// folders in one cancelled transfer, so a transfer with many non-empty
/// folders never stalls cleanup (#92).
const RMDIR_RETRY_BUDGET: Duration = Duration::from_millis(200);

/// Win32 `ERROR_SHARING_VIOLATION` (`32`), reported as `Uncategorized` by Rust
/// `std` on Windows when antivirus, search indexing, or delete-pending handles
/// briefly hold a file or folder (#92).
const WIN_ERROR_SHARING_VIOLATION: i32 = 32;

/// Win32 `ERROR_LOCK_VIOLATION` (`33`), reported as `Uncategorized` by Rust
/// `std` on Windows for transient byte-range or share locks (#92).
const WIN_ERROR_LOCK_VIOLATION: i32 = 33;

/// Win32 `ERROR_DIR_NOT_EMPTY` (`145`), returned by `RemoveDirectoryW` when a
/// folder still contains an entry or a delete-pending handle (#92).
const WIN_ERROR_DIR_NOT_EMPTY: i32 = 145;

/// Pure platform-parameterized classifier for transient destination-probe
/// unlink errors so Windows raw OS codes are tested on all hosts without ever
/// misclassifying POSIX `errno 32` (`EPIPE`) on non-Windows systems (#92).
fn is_transient_unlink_parts(kind: std::io::ErrorKind, raw: Option<i32>, windows: bool) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ResourceBusy
    ) || (windows
        && matches!(
            raw,
            Some(WIN_ERROR_SHARING_VIOLATION | WIN_ERROR_LOCK_VIOLATION)
        ))
}

/// Whether `err` from unlinking the destination probe file may be a transient
/// Windows antivirus/indexer sharing or access lock rather than a permanent
/// error (#92).
fn is_transient_unlink_error(err: &std::io::Error) -> bool {
    is_transient_unlink_parts(err.kind(), err.raw_os_error(), cfg!(windows))
}

/// Retry unlinking `probe` briefly on transient sharing/access errors while
/// treating `NotFound` as harmless and propagating persistent or non-transient
/// failures unchanged (#92).
fn unlink_probe_with_retry<U, S>(probe: &Path, mut unlink: U, mut sleep: S) -> Result<()>
where
    U: FnMut(&Path) -> std::io::Result<()>,
    S: FnMut(Duration),
{
    let mut delays = FS_RETRY_DELAYS.iter().copied();
    loop {
        match unlink(probe) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) if is_transient_unlink_error(&e) => match delays.next() {
                Some(delay) => sleep(delay),
                None => return Err(Error::Io(e)),
            },
            Err(e) => return Err(Error::Io(e)),
        }
    }
}

/// Pure platform-parameterized classifier for transient empty-folder removal
/// errors so Windows raw OS codes are tested on all hosts without ever
/// misclassifying POSIX `errno 32` (`EPIPE`) on non-Windows systems (#92).
fn is_transient_rmdir_parts(kind: std::io::ErrorKind, raw: Option<i32>, windows: bool) -> bool {
    matches!(
        kind,
        std::io::ErrorKind::DirectoryNotEmpty
            | std::io::ErrorKind::PermissionDenied
            | std::io::ErrorKind::ResourceBusy
    ) || (windows
        && matches!(
            raw,
            Some(WIN_ERROR_SHARING_VIOLATION | WIN_ERROR_LOCK_VIOLATION | WIN_ERROR_DIR_NOT_EMPTY)
        ))
}

/// Whether `err` from removing an empty created directory may be a transient
/// Windows delete-pending or antivirus/indexer sharing/access lock (#92).
fn is_transient_rmdir_error(err: &std::io::Error) -> bool {
    is_transient_rmdir_parts(err.kind(), err.raw_os_error(), cfg!(windows))
}

/// Remove `dirs` deepest-first, retrying briefly on transient Windows
/// delete-pending / sharing errors within `RMDIR_RETRY_BUDGET` while skipping
/// ancestors of directories that remained non-empty and never panicking (#92).
fn remove_created_dirs_with_retry<R, S>(dirs: &[PathBuf], mut rmdir: R, mut sleep: S)
where
    R: FnMut(&Path) -> std::io::Result<()>,
    S: FnMut(Duration),
{
    let mut budget = RMDIR_RETRY_BUDGET;
    let mut kept: HashSet<&Path> = HashSet::new();
    for dir in dirs.iter().rev() {
        if kept.contains(dir.as_path()) {
            if let Some(parent) = dir.parent() {
                kept.insert(parent);
            }
            continue;
        }
        let mut delays = FS_RETRY_DELAYS.iter().copied();
        let removed = loop {
            match rmdir(dir) {
                Ok(()) => break true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break true,
                Err(e) if is_transient_rmdir_error(&e) => {
                    match delays.next().filter(|d| *d <= budget) {
                        Some(delay) => {
                            budget = budget.saturating_sub(delay);
                            sleep(delay);
                        }
                        None => break false,
                    }
                }
                Err(_) => break false,
            }
        };
        if !removed && let Some(parent) = dir.parent() {
            kept.insert(parent);
        }
    }
}

fn remove_created_dirs(dirs: &[PathBuf]) {
    remove_created_dirs_with_retry(dirs, |d| std::fs::remove_dir(d), std::thread::sleep);
}

#[cfg(test)]
fn probe_destination_with_unlink<U>(dir: &Path, unlink: U) -> Result<()>
where
    U: FnMut(&Path) -> std::io::Result<()>,
{
    probe_destination_with_retry(dir, unlink, std::thread::sleep)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn file(path: &[&str]) -> Entry {
        Entry {
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            kind: EntryKind::File,
            size: 1,
            hash: Some([0; 32]),
            mtime: None,
        }
    }

    /// A stop cuts a file whose data is still on the way, even when the
    /// sender has handed all of it to the connection already: the stream
    /// is reset, so the receiver cannot complete the file from what
    /// arrives after the stop (#193). Before, the stream was dropped,
    /// which ends it cleanly, and the receiver read the whole file.
    #[tokio::test]
    async fn stop_cuts_a_file_still_on_the_way() {
        // ~1.2 MB/s, so the file takes several seconds to arrive. It fits
        // the stream window, so the sender hands all of it to the
        // connection at once. What is on the way at the stop is bounded by
        // the relay pipe's queue (path::QUEUE datagrams, about 1.3 MB),
        // well under what is left to send.
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let size = 6 * limits::CHUNK_SIZE;
        let dir = std::env::temp_dir().join(format!("td-cut-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("cut.bin");
        std::fs::write(&source, vec![7u8; usize::try_from(size).unwrap()]).unwrap();
        let entry = Entry {
            path: vec!["cut.bin".into()],
            kind: EntryKind::File,
            size,
            hash: Some([0; 32]),
            mtime: None,
        };
        let stop = Stop::new();
        let done = Arc::new(AtomicU64::new(0));
        let task = tokio::spawn(send_entry_until_stopped(
            sender.clone(),
            stop.clone(),
            Arc::new(Semaphore::new(1)),
            Source::Path(source),
            entry,
            0,
            ContentKey::generate().unwrap(),
            [1; 16],
            false,
            done.clone(),
        ));
        let mut stream = receiver.accept_uni().await.unwrap();
        expect_frame(&mut stream, 1024).await.unwrap();
        expect_frame(&mut stream, MAX_FRAME).await.unwrap();
        // The first chunk is here; the rest is still on the way, although
        // the sender has handed all of it over.
        assert_eq!(done.load(Ordering::Relaxed), size);
        stop.stop();
        assert!(matches!(task.await.unwrap(), Err(Error::Stopped)));
        let mut buf = vec![0u8; 64 * 1024];
        let end = loop {
            match stream.read(&mut buf).await {
                Ok(Some(_)) => {}
                other => break other,
            }
        };
        assert!(
            matches!(end, Err(quinn::ReadError::Reset(code)) if code == STREAM_STOPPED),
            "the file was not cut: {end:?}"
        );
        // The receiver reports it as the sender stopping, even before the
        // cancel message arrives.
        assert!(matches!(Error::from(end.unwrap_err()), Error::Cancelled(r) if r == "stopped"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Both ends of a transfer over `over_slow_relay`, with a secure
    /// channel between them.
    async fn secure_pair(
        sender: &quinn::Connection,
        receiver: &quinn::Connection,
    ) -> (SecureChannel, SecureChannel, DeviceKeys, Certificate) {
        let (sk, rk) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let (sc, rc) = (
            crate::pairing::issue_certificate(&sk),
            crate::pairing::issue_certificate(&rk),
        );
        let input = |keys, peer| crate::secure::HandshakeInput {
            keys,
            peer,
            psk: [3; 32],
            mailbox_id: [4; 16],
        };
        let (s, r) = tokio::join!(
            crate::secure::handshake(sender, input(&sk, &rc), false),
            crate::secure::handshake(receiver, input(&rk, &sc), true),
        );
        (s.unwrap(), r.unwrap(), sk, sc)
    }

    /// The sender's bar shows what has arrived, not what QUIC has taken
    /// (#211). Over a slow path the whole file fits QUIC's buffers, so
    /// before, the sender showed it all sent while most of it was still on
    /// the way.
    #[tokio::test]
    async fn sender_progress_follows_what_arrived() {
        progress_over_a_slow_path(true).await;
    }

    /// A receiver that does not report (as before #211) gets no reports
    /// asked of it, and its sender shows only a lower bound.
    #[tokio::test]
    async fn sender_estimates_progress_without_reports() {
        progress_over_a_slow_path(false).await;
    }

    #[test]
    fn reports_must_grow_within_what_was_asked() {
        assert_eq!(check_report(0, None, 10).unwrap(), 0);
        assert_eq!(check_report(10, Some(3), 10).unwrap(), 10);
        assert!(check_report(11, None, 10).is_err());
        assert!(check_report(3, Some(3), 10).is_err());
        assert!(check_report(2, Some(3), 10).is_err());
    }

    /// The receiver stops while its streams wait for data that is slow to
    /// come: the sender hears it stopped, and nothing is left behind.
    #[tokio::test]
    async fn receiver_stops_while_waiting_for_data() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dir = std::env::temp_dir().join(format!("td-rstop-{}", std::process::id()));
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        std::fs::create_dir_all(src.join("f")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        for n in 0..2 {
            std::fs::write(src.join("f").join(format!("{n}.bin")), vec![1u8; 4 << 20]).unwrap();
        }
        let (entries, _) = scan(&[src.join("f")]).unwrap();
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let on_receive: Progress = {
            let stop = stop.clone();
            Arc::new(move |n, _| {
                if n >= 1 << 20 {
                    stop.stop();
                }
            })
        };
        let r = accept(&receiver, rchan, offer, &dest, on_receive, &stop).await;
        assert!(matches!(r, Err(Error::Stopped)), "{r:?}");
        let s = tokio::time::timeout(Duration::from_secs(10), send)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
            "{s:?}"
        );
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A sender and receiver over a relay stand-in that forwards up to 16
    /// sender datagrams per millisecond (~9 MB/s): slow enough to catch a
    /// multi-megabyte transfer in flight, without queueing > 2 s of packets
    /// behind Tokio's 1 ms timer wheel.
    async fn paced_pair() -> (quinn::Connection, quinn::Connection) {
        use crate::transport::{
            EndpointKey, Paths, endpoint, receiver_connection, sender_connection,
        };
        use std::net::{SocketAddr, UdpSocket};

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
            while let Some(first) = a_out.recv().await {
                tokio::time::sleep(Duration::from_millis(1)).await;
                let _ = b_in.send(first).await;
                for _ in 1..16 {
                    let Ok(d) = a_out.try_recv() else { break };
                    let _ = b_in.send(d).await;
                }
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

    /// The sender stops mid-transfer (#359): both sides end within 2 s, the
    /// receiver hears `Cancelled("stopped")` rather than a connection error,
    /// and partial files and created folders are removed.
    #[tokio::test]
    async fn sender_stops_while_sending() {
        let (sender, receiver) = paced_pair().await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dir = std::env::temp_dir().join(format!("td-sstop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        std::fs::create_dir_all(src.join("f")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        for n in 0..3 {
            std::fs::write(src.join("f").join(format!("{n}.bin")), vec![2u8; 6 << 20]).unwrap();
        }
        let (entries, _) = scan(&[src.join("f")]).unwrap();
        let stop = Stop::new();
        let send = {
            let (sender, stop) = (sender.clone(), stop.clone());
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &stop,
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let started = Arc::new(tokio::sync::Notify::new());
        let on_receive: Progress = {
            let started = Arc::clone(&started);
            Arc::new(move |n, _| {
                if n >= 1 << 20 {
                    started.notify_one();
                }
            })
        };
        let recv = tokio::spawn(async move {
            accept(&receiver, rchan, offer, &dest, on_receive, &Stop::new()).await
        });
        tokio::time::timeout(Duration::from_secs(10), started.notified())
            .await
            .unwrap();
        let stopped_at = tokio::time::Instant::now();
        stop.stop();
        let s = tokio::time::timeout(Duration::from_secs(2), send)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(s, Err(Error::Stopped)), "{s:?}");
        let r = tokio::time::timeout(Duration::from_secs(2), recv)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(r, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
            "{r:?}"
        );
        assert!(stopped_at.elapsed() < Duration::from_secs(2));
        assert_eq!(std::fs::read_dir(dir.join("dest")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #512, #555: when the receiver's cancel and initial `CONNECTION_CLOSE`
    /// are lost and the receiver's connection finishes draining (three probe
    /// timeouts) before the sender's next packet arrives, the sender still
    /// hears that the receiver stopped instead of getting a stateless reset
    /// (`Error::Connect("reset by peer")`).
    #[tokio::test]
    async fn receiver_stops_when_stop_packets_are_lost() {
        let crate::transport::testing::CuttableDirect {
            sender_conn: sender,
            receiver_conn: receiver,
            sender_ep: _sender_ep,
            receiver_ep,
            sender_cut: _sender_cut,
            receiver_cut,
            sender_fallback,
            receiver_fallback,
        } = crate::transport::testing::over_cuttable_direct().await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dir = tempfile::tempdir().unwrap();
        let (src, dest) = (dir.path().join("src"), dir.path().join("dest"));
        std::fs::create_dir_all(src.join("f")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(src.join("f").join("0.bin"), vec![1u8; 1 << 20]).unwrap();
        let (entries, _) = scan(&[src.join("f")]).unwrap();
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files_on(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                    Some(&sender_fallback),
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        receiver_cut.trip_both_after_incoming(256 << 10);
        {
            let (cut, stop) = (receiver_cut.clone(), stop.clone());
            tokio::spawn(async move {
                cut.tripped().await;
                stop.stop();
            });
        }
        let r = accept_on(
            &receiver,
            rchan,
            offer,
            &dest,
            Arc::new(|_, _| {}),
            &stop,
            Some(&receiver_fallback),
        )
        .await;
        assert!(matches!(r, Err(Error::Stopped)), "{r:?}");
        drop(receiver);
        tokio::time::timeout(Duration::from_secs(5), receiver_ep.wait_idle())
            .await
            .unwrap();
        receiver_cut.set(false, false);
        let s = tokio::time::timeout(Duration::from_secs(10), send)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
            "{s:?}"
        );
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);
    }

    /// Symmetric case of `receiver_stops_when_stop_packets_are_lost`: the
    /// sender stops while its outgoing datagrams are lost, its connection
    /// finishes draining, and the receiver's next packet still gets the
    /// saved `CONNECTION_CLOSE` instead of a stateless reset (#512, #555).
    #[tokio::test]
    async fn sender_stops_when_stop_packets_are_lost() {
        let crate::transport::testing::CuttableDirect {
            sender_conn: sender,
            receiver_conn: receiver,
            sender_ep,
            receiver_ep: _receiver_ep,
            sender_cut,
            receiver_cut: _receiver_cut,
            sender_fallback,
            receiver_fallback,
        } = crate::transport::testing::over_cuttable_direct().await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dir = tempfile::tempdir().unwrap();
        let (src, dest) = (dir.path().join("src"), dir.path().join("dest"));
        std::fs::create_dir_all(src.join("f")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(src.join("f").join("0.bin"), vec![1u8; 1 << 20]).unwrap();
        let (entries, _) = scan(&[src.join("f")]).unwrap();
        let stop = Stop::new();
        let send = {
            let (sender, stop) = (sender.clone(), stop.clone());
            tokio::spawn(async move {
                send_files_on(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    false,
                    Arc::new(|_, _| {}),
                    &stop,
                    Some(&sender_fallback),
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        sender_cut.trip_outgoing_after(256 << 10);
        {
            let (cut, stop) = (sender_cut.clone(), stop.clone());
            tokio::spawn(async move {
                cut.tripped().await;
                stop.stop();
            });
        }
        let recv_dest = dest.clone();
        let recv = tokio::spawn(async move {
            accept_on(
                &receiver,
                rchan,
                offer,
                &recv_dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
                Some(&receiver_fallback),
            )
            .await
        });
        let s = tokio::time::timeout(Duration::from_secs(10), send)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(s, Err(Error::Stopped)), "{s:?}");
        drop(sender);
        tokio::time::timeout(Duration::from_secs(5), sender_ep.wait_idle())
            .await
            .unwrap();
        sender_cut.set(false, false);
        let r = tokio::time::timeout(Duration::from_secs(10), recv)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(r, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
            "{r:?}"
        );
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);
    }

    /// If the peer already sent `STOP_SENDING` on the control stream before
    /// `tell_stopped` writes `Control::Cancel`, `WriteError::Stopped` still
    /// counts as heard so post-drain linger is not armed (#555).
    #[tokio::test]
    async fn tell_stopped_does_not_linger_when_peer_already_stopped_control_stream() {
        let crate::transport::testing::CuttableDirect {
            sender_conn: sender,
            receiver_conn: receiver,
            sender_ep: _sender_ep,
            receiver_ep: _receiver_ep,
            sender_cut: _sender_cut,
            receiver_cut: _receiver_cut,
            sender_fallback,
            receiver_fallback: _receiver_fallback,
        } = crate::transport::testing::over_cuttable_direct().await;
        let (mut schan, mut rchan, _skeys, _scert) = secure_pair(&sender, &receiver).await;
        rchan.recv.stop(0u32.into()).unwrap();
        // Wait for the peer's `STOP_SENDING` frame to reach `schan.send`
        // before `tell_stopped` writes to it.
        assert!(matches!(schan.send.stopped().await, Ok(Some(_))));
        let err = tell_stopped(
            &sender,
            Some(&sender_fallback),
            &mut schan.sealer,
            &mut schan.send,
            [9u8; 16],
        )
        .await;
        assert!(matches!(err, Error::Stopped));
        assert!(!sender_fallback.lingers());
    }

    /// Aborting `accept` mid-receive (as `linux/src/quit.rs` does when a
    /// stopped transfer exceeds its 1.5 s quit budget) removes partial `.part`
    /// files and empty created folders before the task's drop completes (#528).
    #[tokio::test]
    async fn aborted_accept_removes_partial_files_and_created_dirs() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(2)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dir = std::env::temp_dir().join(format!("td-rabort-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        std::fs::create_dir_all(src.join("f").join("sub")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(src.join("f").join("sub").join("0.bin"), vec![7u8; 4 << 20]).unwrap();
        let (entries, _) = scan(&[src.join("f")]).unwrap();
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let wrote = Arc::new(tokio::sync::Notify::new());
        let on_receive: Progress = {
            let wrote = Arc::clone(&wrote);
            Arc::new(move |n, _| {
                if n >= 512 << 10 {
                    wrote.notify_one();
                }
            })
        };
        let dest_in_task = dest.clone();
        let recv_task = tokio::spawn(async move {
            accept(
                &receiver,
                rchan,
                offer,
                &dest_in_task,
                on_receive,
                &Stop::new(),
            )
            .await
        });
        wrote.notified().await;
        recv_task.abort();
        let join_err = recv_task.await.unwrap_err();
        assert!(join_err.is_cancelled());
        // Right when the aborted `accept` task finishes unwinding (before any
        // detached child tasks may have finished unwinding on other threads),
        // neither `.totaldrop-*.part` nor created folders may remain in `dest`.
        let remaining: Vec<_> = std::fs::read_dir(&dest)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert!(
            remaining.is_empty(),
            "left behind in dest after abort: {remaining:?}"
        );
        send.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// When a multi-file receive is stopped and aborted after one file has
    /// already been verified and placed, that whole file stays while the
    /// in-flight `.part` file and its empty folder are removed (#528).
    #[tokio::test]
    async fn aborted_accept_keeps_whole_placed_files_and_removes_partials() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(2)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dir = std::env::temp_dir().join(format!("td-rabort-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        std::fs::create_dir_all(src.join("f").join("00_done")).unwrap();
        std::fs::create_dir_all(src.join("f").join("01_pending")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        let small = vec![3u8; 4096];
        std::fs::write(src.join("f").join("00_done").join("a.bin"), &small).unwrap();
        std::fs::write(
            src.join("f").join("01_pending").join("b.bin"),
            vec![9u8; 4 << 20],
        )
        .unwrap();
        let (entries, _) = scan(&[src.join("f")]).unwrap();
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let ready = Arc::new(tokio::sync::Notify::new());
        let placed_small = dest.join("f").join("00_done").join("a.bin");
        let on_receive: Progress = {
            let (ready, placed_small) = (Arc::clone(&ready), placed_small.clone());
            Arc::new(move |n, _| {
                if n >= (512 << 10) && placed_small.exists() {
                    ready.notify_one();
                }
            })
        };
        let stop = Stop::new();
        let stop_in_task = stop.clone();
        let dest_in_task = dest.clone();
        let recv_task = tokio::spawn(async move {
            accept(
                &receiver,
                rchan,
                offer,
                &dest_in_task,
                on_receive,
                &stop_in_task,
            )
            .await
        });
        ready.notified().await;
        stop.stop();
        tokio::task::yield_now().await;
        recv_task.abort();
        let _ = recv_task.await;
        assert_eq!(std::fs::read(&placed_small).unwrap(), small);
        assert!(
            !dest.join("f").join("01_pending").exists(),
            "empty pending folder or .part file remained"
        );
        send.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How the test receiver takes an offer.
    #[derive(Clone, Copy, PartialEq)]
    enum Take {
        /// Like the CLI after #313: a text in memory, files on disk.
        AsShown,
        /// Always on disk, like a receiver before #313 or one that saves.
        Saved,
    }

    /// Sends `entries` (as a text when `text`) and receives them into a
    /// fresh folder as `take` says. Returns whether the receiver saw a
    /// text, its report, what the sender heard, and the folder.
    async fn send_text(
        entries: Vec<SourceEntry>,
        text: bool,
        take: Take,
        tag: &str,
    ) -> (bool, ReceiveReport, Result<SendReport>, PathBuf) {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dest = std::env::temp_dir().join(format!("td-text-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::create_dir_all(&dest).unwrap();
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    text,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let shown = offer.summary.text;
        let report = if shown && take == Take::AsShown {
            accept_text(&receiver, rchan, offer, &Stop::new()).await
        } else {
            accept(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
            )
            .await
        }
        .unwrap();
        let sent = send.await.unwrap();
        (shown, report, sent, dest)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        n.sort();
        n
    }

    /// One file entry holding `bytes` under `path`, with `hash`.
    fn bytes_entry(path: &[&str], bytes: &[u8], hash: [u8; 32]) -> SourceEntry {
        SourceEntry {
            entry: Entry {
                path: path.iter().map(|p| (*p).to_owned()).collect(),
                kind: EntryKind::File,
                size: bytes.len() as u64,
                hash: Some(hash),
                mtime: None,
            },
            source: Some(Source::Bytes(Arc::from(bytes))),
        }
    }

    /// A text arrives as a text: shown, with nothing written to disk (#313).
    #[tokio::test]
    async fn a_text_is_shown_not_saved() {
        let words = "Merhaba 🌸\nhttps://totaldrop.app";
        let entry = text_entry(words, "text.txt").unwrap();
        let (shown, report, sent, dest) = send_text(vec![entry], true, Take::AsShown, "new").await;
        assert!(shown);
        assert_eq!(report.text.as_deref(), Some(words));
        assert_eq!((report.files_ok, report.files_failed), (1, 0));
        assert!(report.placed.is_empty());
        assert!(names(&dest).is_empty(), "{:?}", names(&dest));
        assert!(sent.is_ok(), "{sent:?}");
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// A receiver that saves (or one from before #313, which ignores the
    /// mark) gets the text as the file it also is.
    #[tokio::test]
    async fn a_saved_text_is_a_file() {
        let entry = text_entry("hello", "text.txt").unwrap();
        let (shown, report, _, dest) = send_text(vec![entry], true, Take::Saved, "old").await;
        assert!(shown);
        assert_eq!(report.text, None);
        assert_eq!(names(&dest), ["text.txt"]);
        assert_eq!(std::fs::read(dest.join("text.txt")).unwrap(), b"hello");
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// The mark on anything but one small top-level file is ignored:
    /// files are saved as files.
    #[tokio::test]
    async fn only_one_small_file_can_be_a_text() {
        let two = vec![
            text_entry("a", "a.txt").unwrap(),
            text_entry("b", "b.txt").unwrap(),
        ];
        let (shown, report, _, dest) = send_text(two, true, Take::AsShown, "two").await;
        assert!(!shown);
        assert_eq!(report.text, None);
        assert_eq!(names(&dest), ["a.txt", "b.txt"]);
        let _ = std::fs::remove_dir_all(&dest);

        let big = vec![0x41_u8; usize::try_from(MAX_TEXT).unwrap() + 1];
        let entry = bytes_entry(&["big.txt"], &big, *blake3::hash(&big).as_bytes());
        let (shown, _, _, dest) = send_text(vec![entry], true, Take::AsShown, "big").await;
        assert!(!shown);
        assert_eq!(names(&dest), ["big.txt"]);
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// An empty file is not a text: a sender never marks one, and a
    /// receiver does not take one as a text either.
    #[tokio::test]
    async fn an_empty_file_is_not_a_text() {
        let entry = bytes_entry(&["t.txt"], b"", *blake3::hash(b"").as_bytes());
        let (shown, report, _, dest) = send_text(vec![entry], true, Take::AsShown, "empty").await;
        assert!(!shown);
        assert_eq!(report.text, None);
        assert_eq!(names(&dest), ["t.txt"]);
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// A single file below a folder is not a text either.
    #[tokio::test]
    async fn a_nested_file_is_not_a_text() {
        let entry = bytes_entry(&["d", "t.txt"], b"x", *blake3::hash(b"x").as_bytes());
        let (shown, report, _, dest) = send_text(vec![entry], true, Take::AsShown, "nest").await;
        assert!(!shown);
        assert_eq!(report.text, None);
        assert_eq!(std::fs::read(dest.join("d").join("t.txt")).unwrap(), b"x");
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// Bytes that are not UTF-8 are not shown, and nothing is saved: the
    /// file is counted as failed and the sender hears so.
    #[tokio::test]
    async fn a_text_that_is_not_utf8_is_dropped() {
        let bytes = [0xff_u8, 0xfe, 0x00, 0x41];
        let entry = bytes_entry(&["odd.txt"], &bytes, *blake3::hash(&bytes).as_bytes());
        let (shown, report, sent, dest) = send_text(vec![entry], true, Take::AsShown, "odd").await;
        assert!(shown);
        assert_eq!(report.text, None);
        assert_eq!((report.files_ok, report.files_failed), (0, 1));
        assert!(names(&dest).is_empty());
        assert!(
            !matches!(
                sent,
                Ok(SendReport {
                    files_failed: 0,
                    ..
                })
            ),
            "{sent:?}"
        );
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// A text whose hash does not match is not shown.
    #[tokio::test]
    async fn a_text_with_the_wrong_hash_is_dropped() {
        let entry = bytes_entry(&["t.txt"], b"hello", *blake3::hash(b"other").as_bytes());
        let (shown, report, _, dest) = send_text(vec![entry], true, Take::AsShown, "hash").await;
        assert!(shown);
        assert_eq!(report.text, None);
        assert_eq!((report.files_ok, report.files_failed), (0, 1));
        assert!(names(&dest).is_empty());
        let _ = std::fs::remove_dir_all(&dest);
    }

    #[test]
    fn text_limits() {
        assert!(text_entry("", "t.txt").is_err());
        assert!(text_entry(&"a".repeat(usize::try_from(MAX_TEXT).unwrap()), "t.txt").is_ok());
        assert!(text_entry(&"a".repeat(usize::try_from(MAX_TEXT).unwrap() + 1), "t.txt").is_err());
        assert!(text_entry("x", "../t.txt").is_err());
    }

    #[test]
    fn the_estimate_never_runs_ahead() {
        assert_eq!(lower_bound(0, MAX_IN_FLIGHT), 0);
        assert_eq!(lower_bound(0, MAX_IN_FLIGHT + 5), 5);
        assert_eq!(lower_bound(9, MAX_IN_FLIGHT + 5), 9);
        assert_eq!(MAX_IN_FLIGHT, 32 << 20);
    }

    /// Send one file over a slow path and check the sender's bar never
    /// shows more than had arrived. One chunk of slack covers a report
    /// racing the receiver's own progress callback.
    async fn progress_over_a_slow_path(reports: bool) {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let size = 6 * limits::CHUNK_SIZE;
        let dir =
            std::env::temp_dir().join(format!("td-progress-{reports}-{}", std::process::id()));
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(src.join("p.bin"), vec![5u8; usize::try_from(size).unwrap()]).unwrap();
        let (entries, _) = scan(&[src.join("p.bin")]).unwrap();

        let arrived = Arc::new(AtomicU64::new(0));
        let ahead = Arc::new(AtomicU64::new(0));
        let last_shown = Arc::new(AtomicU64::new(0));
        let between = Arc::new(AtomicU64::new(0));
        let on_receive: Progress = {
            let arrived = arrived.clone();
            Arc::new(move |n, _| {
                arrived.fetch_max(n, Ordering::SeqCst);
            })
        };
        let on_send: Progress = {
            let (arrived, ahead, last_shown, between) = (
                arrived.clone(),
                ahead.clone(),
                last_shown.clone(),
                between.clone(),
            );
            Arc::new(move |n, total| {
                assert_eq!(total, size);
                if n > 0 && n < size {
                    between.fetch_add(1, Ordering::SeqCst);
                }
                let got = arrived.load(Ordering::SeqCst);
                ahead.fetch_max(n.saturating_sub(got), Ordering::SeqCst);
                last_shown.store(n, Ordering::SeqCst);
            })
        };
        let stop = Stop::new();
        let send = {
            let (sender, stop) = (sender.clone(), stop.clone());
            tokio::spawn(async move {
                send_files(&sender, schan, &skeys, entries, false, on_send, &stop).await
            })
        };
        let mut rchan = rchan;
        let mut offer = receive_offer(&mut rchan, &scert).await.unwrap();
        assert!(offer.reports);
        // As an old receiver: it ignores the field, so it never reports. A
        // report sent anyway would fail the sender.
        offer.reports = reports;
        let received = accept(&receiver, rchan, offer, &dest, on_receive, &stop)
            .await
            .unwrap();
        let sent = send.await.unwrap().unwrap();
        assert_eq!((sent.files_ok, received.files_ok), (1, 1));
        let ahead = ahead.load(Ordering::SeqCst);
        assert!(
            ahead <= limits::CHUNK_SIZE,
            "the sender showed {ahead} bytes more than had arrived"
        );
        // It still ends at everything, and with reports it moves on the
        // way there.
        assert_eq!(last_shown.load(Ordering::SeqCst), size);
        if reports {
            assert!(between.load(Ordering::SeqCst) > 0, "no report was shown");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn entry_checks() {
        assert!(check_entries([file(&["a.txt"]), file(&["b.txt"])].iter()).is_ok());
        assert!(check_entries([file(&["A.txt"]), file(&["a.TXT"])].iter()).is_err());
        assert!(check_entries([file(&["a"]), file(&["a", "b"])].iter()).is_err());
        assert!(check_entries([file(&[".."])].iter()).is_err());
        assert!(check_entries([file(&["x", "CON.txt"])].iter()).is_err());
    }

    #[test]
    fn free_names() {
        let dir = std::env::temp_dir().join(format!("td-free-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let none = HashSet::new();
        assert_eq!(free_name(&dir, "a.txt", &none).unwrap(), "a.txt");
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        assert_eq!(free_name(&dir, "a.txt", &none).unwrap(), "a (2).txt");
        std::fs::write(dir.join("a (2).txt"), b"x").unwrap();
        assert_eq!(free_name(&dir, "a.txt", &none).unwrap(), "a (3).txt");
        let taken: HashSet<String> = ["a (3).txt".to_owned()].into();
        assert_eq!(free_name(&dir, "a.txt", &taken).unwrap(), "a (4).txt");
        assert_eq!(free_name(&dir, ".hidden", &none).unwrap(), ".hidden");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn placement_never_replaces_a_file() {
        let dir = std::env::temp_dir().join(format!("td-place-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"old").unwrap();
        std::fs::write(dir.join(".tmp1"), b"new").unwrap();
        let placed = place_no_clobber(&dir.join(".tmp1"), &dir, "a.txt").unwrap();
        assert_eq!(placed, dir.join("a (2).txt"));
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"old");
        assert_eq!(std::fs::read(&placed).unwrap(), b"new");
        assert!(!dir.join(".tmp1").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn paths_must_stay_beneath_the_destination() {
        let dest = Path::new("/tmp/dest");
        assert!(check_beneath(dest, &dest.join("a").join("b")).is_ok());
        assert!(check_beneath(dest, Path::new("/etc/passwd")).is_err());
        assert!(check_beneath(dest, &dest.join("..").join("x")).is_err());
    }

    #[test]
    fn destination_checks() {
        let mut tag = [0u8; 6];
        getrandom::fill(&mut tag).unwrap();
        let base = std::env::temp_dir().join(format!(
            "totaldrop-dest-{}",
            tag.iter().map(|b| format!("{b:02x}")).collect::<String>()
        ));
        let real = base.join("real");
        std::fs::create_dir_all(&real).unwrap();
        // A folder, and a symbolic link to it given as the folder.
        assert_eq!(check_destination(&real).unwrap(), real);
        #[cfg(unix)]
        {
            let link = base.join("link");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert_eq!(check_destination(&link).unwrap(), link);
        }
        // Missing, and a file.
        let missing = check_destination(&base.join("nope")).unwrap_err();
        assert!(matches!(missing, Error::Io(ref e) if e.kind() == std::io::ErrorKind::NotFound));
        std::fs::write(base.join("f"), b"x").unwrap();
        let file = check_destination(&base.join("f")).unwrap_err();
        assert!(matches!(file, Error::Io(ref e) if e.kind() == std::io::ErrorKind::NotADirectory));
        // The probe leaves nothing behind.
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), 0);
        std::fs::remove_dir_all(&base).unwrap();
    }

    fn temp_test_dir(label: &str) -> PathBuf {
        let mut tag = [0u8; 6];
        getrandom::fill(&mut tag).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "td-455-{label}-{}",
            tag.iter().map(|b| format!("{b:02x}")).collect::<String>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// #455: directory creation runs on `spawn_blocking` rather than stalling
    /// a single-threaded async executor, checks `stop` between directories,
    /// cleans up directories already created, and tells the sender.
    #[test]
    fn directory_creation_runs_off_the_async_thread_and_stops_cleanly() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let runtime_thread = std::thread::current().id();
        let base = temp_test_dir("dirs");
        let dest = base.join("dest");
        std::fs::create_dir_all(&dest).unwrap();

        rt.block_on(async {
            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let entries = vec![
                bytes_entry(
                    &["dir_a", "sub", "one.bin"],
                    b"hello",
                    *blake3::hash(b"hello").as_bytes(),
                ),
                bytes_entry(
                    &["dir_b", "sub", "two.bin"],
                    b"world",
                    *blake3::hash(b"world").as_bytes(),
                ),
            ];
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                    )
                    .await
                })
            };

            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let stop = Stop::new();
            let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
            let (resume_tx, resume_rx) = std::sync::mpsc::channel::<()>();
            let dirs_created = Arc::new(AtomicU64::new(0));
            let ran_off_async_thread = Arc::new(std::sync::atomic::AtomicBool::new(false));

            let stopper = {
                let stop = stop.clone();
                tokio::spawn(async move {
                    entered_rx.await.unwrap();
                    stop.stop();
                    resume_tx.send(()).unwrap();
                })
            };

            let dirs_seen = Arc::clone(&dirs_created);
            let off_thread = Arc::clone(&ran_off_async_thread);
            let mut entered_tx = Some(entered_tx);
            let r = accept_with_hooks(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &stop,
                None,
                |p| fs4::available_space(p),
                probe_destination_writable,
                move |_dir| {
                    let seen = dirs_seen.fetch_add(1, Ordering::SeqCst).saturating_add(1);
                    off_thread.store(
                        std::thread::current().id() != runtime_thread,
                        Ordering::SeqCst,
                    );
                    if seen == 2
                        && let Some(tx) = entered_tx.take()
                    {
                        let _ = tx.send(());
                        assert!(
                            resume_rx.recv_timeout(Duration::from_secs(10)).is_ok(),
                            "directory creation blocked the single-threaded async runtime"
                        );
                    }
                },
            )
            .await;

            stopper.await.unwrap();
            assert!(
                ran_off_async_thread.load(Ordering::SeqCst),
                "directory creation ran on the async runtime thread"
            );
            assert_eq!(
                dirs_created.load(Ordering::SeqCst),
                2,
                "stop did not halt directory creation before dir_b"
            );
            assert!(
                matches!(r, Err(Error::Stopped)),
                "expected Stopped, got {r:?}"
            );
            let s = tokio::time::timeout(Duration::from_secs(5), send)
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
                "expected Cancelled(\"stopped\"), got {s:?}"
            );
            assert_eq!(
                std::fs::read_dir(&dest).unwrap().count(),
                0,
                "created directory was not removed on stop"
            );
        });

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #455: pressing stop while a directory syscall is still hung notifies
    /// the sender immediately via `tokio::select!` without waiting for the
    /// blocking syscall to return first.
    #[tokio::test]
    async fn stop_notifies_sender_before_hung_directory_syscall_returns() {
        let base = temp_test_dir("hung-stop");
        let dest = base.join("dest");
        std::fs::create_dir_all(&dest).unwrap();

        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let entries = vec![bytes_entry(
            &["dir_a", "one.bin"],
            b"hello",
            *blake3::hash(b"hello").as_bytes(),
        )];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel::<()>();

        let recv_task = {
            let receiver = receiver.clone();
            let dest_clone = dest.clone();
            let stop_clone = stop.clone();
            let mut entered_tx = Some(entered_tx);
            tokio::spawn(async move {
                accept_with_hooks(
                    &receiver,
                    rchan,
                    offer,
                    &dest_clone,
                    Arc::new(|_, _| {}),
                    &stop_clone,
                    None,
                    |p| fs4::available_space(p),
                    probe_destination_writable,
                    move |_dir| {
                        if let Some(tx) = entered_tx.take() {
                            let _ = tx.send(());
                            assert!(
                                resume_rx.recv_timeout(Duration::from_secs(10)).is_ok(),
                                "hung directory syscall was never resumed"
                            );
                        }
                    },
                )
                .await
            })
        };

        entered_rx.await.unwrap();
        // Trigger stop while `on_dir` is still blocked on `resume_rx`.
        stop.stop();
        // Prove the sender receives Control::Cancel("stopped") BEFORE the
        // hung syscall is unblocked!
        let s = tokio::time::timeout(Duration::from_secs(5), send)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
            "expected sender to hear Cancelled(\"stopped\") while syscall is hung, got {s:?}"
        );

        // Now unblock the hung syscall and verify receiver cleanup completes.
        resume_tx.send(()).unwrap();
        let r = tokio::time::timeout(Duration::from_secs(5), recv_task)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(r, Err(Error::Stopped)),
            "expected Stopped, got {r:?}"
        );
        assert_eq!(
            std::fs::read_dir(&dest).unwrap().count(),
            0,
            "created directory must be removed once the blocking task finishes"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #455: when free space on `dest` is less than `offer.manifest.total_size`
    /// OR when the destination write probe fails with `StorageFull` /
    /// `QuotaExceeded` (e.g. 0 free inodes or user quota exhausted), `accept`
    /// rejects with `RejectReason::NoSpace`, returns `Cause::DiskFull` locally,
    /// and creates nothing under `dest` — both when the sender closes on error
    /// like `PreparedSend::run_with` and when the receiver immediately closes
    /// with `b"done"` like `IncomingOffer::accept_with`.
    #[tokio::test]
    async fn insufficient_disk_space_rejects_with_no_space() {
        let base = temp_test_dir("nospace");

        type SpaceHook = Box<dyn FnOnce(&Path) -> std::io::Result<u64> + Send>;
        type ProbeHook = Box<dyn FnOnce(&Path) -> Result<()> + Send>;
        let cases: Vec<(&str, bool, SpaceHook, ProbeHook, std::io::ErrorKind)> = vec![
            (
                "short-bytes-sender-closes",
                true,
                Box::new(|_| Ok(4095)),
                Box::new(probe_destination_writable),
                std::io::ErrorKind::StorageFull,
            ),
            (
                "short-bytes-receiver-closes-first",
                false,
                Box::new(|_| Ok(4095)),
                Box::new(probe_destination_writable),
                std::io::ErrorKind::StorageFull,
            ),
            (
                "probe-storage-full",
                true,
                Box::new(|_| Ok(u64::MAX)),
                Box::new(|_| {
                    Err(Error::Io(std::io::Error::new(
                        std::io::ErrorKind::StorageFull,
                        "no inodes left",
                    )))
                }),
                std::io::ErrorKind::StorageFull,
            ),
            (
                "probe-quota-exceeded",
                true,
                Box::new(|_| Err(std::io::Error::from(std::io::ErrorKind::Unsupported))),
                Box::new(|_| {
                    Err(Error::Io(std::io::Error::new(
                        std::io::ErrorKind::QuotaExceeded,
                        "disk quota exceeded",
                    )))
                }),
                std::io::ErrorKind::QuotaExceeded,
            ),
        ];

        for (label, sender_closes_on_err, space_fn, probe_fn, expected_kind) in cases {
            let dest = base.join(label);
            std::fs::create_dir_all(&dest).unwrap();

            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let payload = vec![0x5a_u8; 4096];
            let entries = vec![bytes_entry(
                &["album", "photo.bin"],
                &payload,
                *blake3::hash(&payload).as_bytes(),
            )];
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    let r = send_files(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                    )
                    .await;
                    if sender_closes_on_err && r.is_err() {
                        sender.close(0u32.into(), b"failed");
                    }
                    r
                })
            };

            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let r = accept_with_hooks(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
                None,
                space_fn,
                probe_fn,
                |_| {},
            )
            .await;
            // Match IncomingOffer::accept_with closing right after accept returns.
            receiver.close(0u32.into(), b"done");

            let err = r.unwrap_err();
            assert!(
                matches!(err, Error::Io(ref e) if e.kind() == expected_kind),
                "case {label}: expected {expected_kind:?} Io error, got {err:?}"
            );
            assert_eq!(err.cause(), crate::error::Cause::DiskFull, "case {label}");

            let s = tokio::time::timeout(Duration::from_secs(5), send)
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(s, Err(Error::Rejected(RejectReason::NoSpace))),
                "case {label}: expected Rejected(NoSpace), got {s:?}"
            );
            assert_eq!(
                std::fs::read_dir(&dest).unwrap().count(),
                0,
                "case {label}: rejecting for low space must create nothing under dest"
            );
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #455: exact fit (`free == total_size`), 0-byte offers (`free == 0`), and
    /// filesystems where `available_space` returns `Err` all proceed normally.
    #[tokio::test]
    async fn exact_space_zero_byte_and_unqueryable_filesystems_accept() {
        let base = temp_test_dir("space-ok");
        assert!(
            fs4::available_space(&base).is_ok(),
            "fs4::available_space should succeed on the temporary directory"
        );

        type SpaceHook = Box<dyn FnOnce(&Path) -> std::io::Result<u64> + Send>;
        let cases: Vec<(&str, &[u8], SpaceHook)> = vec![
            ("exact", b"exact-fit", Box::new(|_| Ok(9))),
            ("zero", b"", Box::new(|_| Ok(0))),
            (
                "unsupported",
                b"virtual-fs",
                Box::new(|_| Err(std::io::Error::from(std::io::ErrorKind::Unsupported))),
            ),
        ];

        for (name, bytes, space_fn) in cases {
            let dest = base.join(name);
            std::fs::create_dir_all(&dest).unwrap();
            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let entries = vec![bytes_entry(
                &["item.bin"],
                bytes,
                *blake3::hash(bytes).as_bytes(),
            )];
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                    )
                    .await
                })
            };
            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let received = accept_with_hooks(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
                None,
                space_fn,
                probe_destination_writable,
                |_| {},
            )
            .await
            .unwrap();
            let sent = send.await.unwrap().unwrap();
            assert_eq!((sent.files_ok, received.files_ok), (1, 1), "case {name}");
            assert_eq!(std::fs::read(dest.join("item.bin")).unwrap(), bytes);
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #651: the control stream is given higher QUIC priority than bulk file
    /// streams so `Control::Cancel` preempts queued file data on busy paths.
    #[tokio::test]
    async fn control_stream_has_higher_priority_than_bulk_data_streams() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, rchan, _skeys, _scert) = secure_pair(&sender, &receiver).await;
        let bulk = sender.open_uni().await.unwrap();
        let bulk_prio = bulk.priority().unwrap();
        assert!(
            schan.send.priority().unwrap() > bulk_prio,
            "sender control stream priority should exceed bulk stream priority"
        );
        assert!(
            rchan.send.priority().unwrap() > bulk_prio,
            "receiver control stream priority should exceed bulk stream priority"
        );
    }

    /// #651: `accept` closes the QUIC connection as soon as it receives
    /// `Control::Cancel` (without waiting for the caller's outer close), so a
    /// stopped sender observes `peer_closed` and skips passive draining.
    #[tokio::test]
    async fn accept_closes_connection_immediately_on_sender_cancel() {
        let (sender, receiver) = paced_pair().await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let base = std::env::temp_dir().join(format!(
            "td-cancel-close-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let (src, dest) = (base.join("src"), base.join("dest"));
        std::fs::create_dir_all(src.join("f")).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        for n in 0..2 {
            std::fs::write(src.join("f").join(format!("{n}.bin")), vec![3u8; 4 << 20]).unwrap();
        }
        let (entries, _) = scan(&[src.join("f")]).unwrap();
        let stop = Stop::new();
        let send = {
            let (sender, stop) = (sender.clone(), stop.clone());
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &stop,
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let started = Arc::new(tokio::sync::Notify::new());
        let on_receive: Progress = {
            let started = Arc::clone(&started);
            Arc::new(move |n, _| {
                if n >= 512 * 1024 {
                    started.notify_one();
                }
            })
        };
        let recv = {
            let receiver = receiver.clone();
            let dest = dest.clone();
            tokio::spawn(async move {
                accept(&receiver, rchan, offer, &dest, on_receive, &Stop::new()).await
            })
        };
        tokio::time::timeout(Duration::from_secs(10), started.notified())
            .await
            .unwrap();
        stop.stop();
        let s = tokio::time::timeout(Duration::from_secs(5), send)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(s, Err(Error::Stopped)), "{s:?}");
        let r = tokio::time::timeout(Duration::from_secs(5), recv)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(r, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
            "{r:?}"
        );
        assert!(
            matches!(
                receiver.close_reason(),
                Some(quinn::ConnectionError::LocallyClosed)
            ),
            "accept should close the connection locally on cancel: {:?}",
            receiver.close_reason()
        );
        assert!(
            peer_closed(&sender),
            "sender should see peer's close to skip passive draining: {:?}",
            sender.close_reason()
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// #92: retargeting a destination symlink mid-transfer must never split
    /// files across two folders or escape the originally resolved destination,
    /// while `ReceiveReport::placed` keeps the user's spelling (`dest_link`).
    #[cfg(unix)]
    #[tokio::test]
    async fn retargeting_destination_symlink_mid_transfer_keeps_files_in_original_folder() {
        let base = temp_test_dir("symlink-retarget");
        let dir_a = base.join("dir_a");
        let dir_b = base.join("dir_b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();
        std::fs::write(dir_a.join("existing.txt"), b"old-a").unwrap();
        std::fs::write(dir_b.join("untouched.txt"), b"old-b").unwrap();

        let dest_link = base.join("dest_link");
        std::os::unix::fs::symlink(&dir_a, &dest_link).unwrap();
        assert_eq!(check_destination(&dest_link).unwrap(), dest_link);

        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let entries = vec![
            bytes_entry(
                &["existing.txt"],
                b"new-top",
                *blake3::hash(b"new-top").as_bytes(),
            ),
            bytes_entry(
                &["sub_one", "first.bin"],
                b"first-payload",
                *blake3::hash(b"first-payload").as_bytes(),
            ),
            bytes_entry(
                &["sub_two", "second.bin"],
                b"second-payload",
                *blake3::hash(b"second-payload").as_bytes(),
            ),
        ];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let retarget_link = dest_link.clone();
        let retarget_to = dir_b.clone();
        let mut retargeted = false;
        let report = accept_with_hooks(
            &receiver,
            rchan,
            offer,
            &dest_link,
            Arc::new(|_, _| {}),
            &Stop::new(),
            None,
            |p| fs4::available_space(p),
            probe_destination_writable,
            move |_dir| {
                if !retargeted {
                    retargeted = true;
                    std::fs::remove_file(&retarget_link).unwrap();
                    std::os::unix::fs::symlink(&retarget_to, &retarget_link).unwrap();
                }
            },
        )
        .await
        .unwrap();

        let sent = send.await.unwrap().unwrap();
        assert_eq!((sent.files_ok, report.files_ok), (3, 3));
        assert_eq!(
            report.placed,
            vec![
                dest_link.join("existing (2).txt"),
                dest_link.join("sub_one"),
                dest_link.join("sub_two"),
            ]
        );
        assert_eq!(std::fs::read(dir_a.join("existing.txt")).unwrap(), b"old-a");
        assert_eq!(
            std::fs::read(dir_a.join("existing (2).txt")).unwrap(),
            b"new-top"
        );
        assert_eq!(
            std::fs::read(dir_a.join("sub_one/first.bin")).unwrap(),
            b"first-payload"
        );
        assert_eq!(
            std::fs::read(dir_a.join("sub_two/second.bin")).unwrap(),
            b"second-payload"
        );
        assert_eq!(names(&dir_b), ["untouched.txt"]);
        assert_eq!(
            std::fs::read(dir_b.join("untouched.txt")).unwrap(),
            b"old-b"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #92: once `stop.stop()` fires right before placement, zero files may be
    /// placed at `final_path`.
    #[tokio::test]
    async fn no_file_placement_runs_after_stop() {
        let base = temp_test_dir("no-place-after-stop");
        let dest = base.join("dest");
        std::fs::create_dir_all(&dest).unwrap();

        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let payload = b"complete-chunk-before-stop";
        let entries = vec![bytes_entry(
            &["sub", "item.bin"],
            payload,
            *blake3::hash(payload).as_bytes(),
        )];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let progress_stop = stop.clone();
        // Trigger `stop.stop()` the instant the final byte has been written to
        // `.part`, right before sync and placement run.
        let on_receive: Progress = Arc::new(move |done, total| {
            if done >= total {
                progress_stop.stop();
            }
        });
        let r = accept(&receiver, rchan, offer, &dest, on_receive, &stop).await;
        assert!(
            matches!(r, Err(Error::Stopped)),
            "expected Stopped, got {r:?}"
        );
        let s = tokio::time::timeout(Duration::from_secs(5), send)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
            "expected sender Cancelled(\"stopped\"), got {s:?}"
        );
        assert!(
            names(&dest).is_empty(),
            "no file or created directory may remain after stop: {:?}",
            names(&dest)
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #92: `probe_destination_writable` propagates unlink errors other than
    /// `NotFound` so mounts that allow file creation without unlink fail
    /// `check_destination` immediately instead of silently leaving probe and
    /// `.part` files behind.
    #[test]
    fn destination_probe_propagates_unlink_failure() {
        let base = temp_test_dir("probe-unlink");
        let created_probe = std::sync::Mutex::new(None::<PathBuf>);
        let err = probe_destination_with_unlink(&base, |p| {
            assert!(
                p.exists(),
                "probe file must exist and be closed when unlinked"
            );
            *created_probe.lock().unwrap() = Some(p.to_path_buf());
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "ACL denies delete_child",
            ))
        })
        .unwrap_err();
        if let Some(p) = created_probe.lock().unwrap().take() {
            let _ = std::fs::remove_file(p);
        }
        assert!(
            matches!(err, Error::Io(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied),
            "expected PermissionDenied, got {err:?}"
        );
        assert_eq!(err.cause(), crate::error::Cause::NoPermission);

        // `NotFound` during unlink (e.g. removed concurrently) is harmless.
        probe_destination_with_unlink(&base, |p| {
            std::fs::remove_file(p).unwrap();
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        })
        .unwrap();

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #92: transient unlink errors (Windows antivirus / search indexer locks)
    /// recover on bounded short retries while persistent `PermissionDenied`
    /// and non-transient errors still fail deterministically.
    #[test]
    fn destination_probe_retries_transient_unlink_and_fails_on_persistent_or_non_transient() {
        let base = temp_test_dir("probe-unlink-retry");

        // (a) Transient `PermissionDenied` recovers on attempt 3.
        {
            let mut attempts = 0usize;
            let mut sleeps = Vec::new();
            let mut probe_path = None::<PathBuf>;
            probe_destination_with_retry(
                &base,
                |p| {
                    attempts = attempts.saturating_add(1);
                    probe_path = Some(p.to_path_buf());
                    if attempts < 3 {
                        Err(std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            "transient antivirus lock",
                        ))
                    } else {
                        std::fs::remove_file(p)
                    }
                },
                |d| sleeps.push(d),
            )
            .unwrap();
            assert_eq!(attempts, 3);
            assert_eq!(
                sleeps,
                vec![Duration::from_millis(10), Duration::from_millis(15)]
            );
            assert!(
                !probe_path.unwrap().exists(),
                "probe file must be removed once unlink recovers"
            );
        }

        // (a2) Transient `ResourceBusy` recovers on attempt 2.
        {
            let mut attempts = 0usize;
            let mut sleeps = Vec::new();
            let mut probe_path = None::<PathBuf>;
            probe_destination_with_retry(
                &base,
                |p| {
                    attempts = attempts.saturating_add(1);
                    probe_path = Some(p.to_path_buf());
                    if attempts == 1 {
                        Err(std::io::Error::from(std::io::ErrorKind::ResourceBusy))
                    } else {
                        std::fs::remove_file(p)
                    }
                },
                |d| sleeps.push(d),
            )
            .unwrap();
            assert_eq!(attempts, 2);
            assert_eq!(sleeps, vec![Duration::from_millis(10)]);
            assert!(!probe_path.unwrap().exists());
        }

        // (a3) Transient `PermissionDenied` followed by `NotFound` recovers.
        {
            let mut attempts = 0usize;
            let mut sleeps = Vec::new();
            let mut probe_path = None::<PathBuf>;
            probe_destination_with_retry(
                &base,
                |p| {
                    attempts = attempts.saturating_add(1);
                    probe_path = Some(p.to_path_buf());
                    if attempts == 1 {
                        Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
                    } else {
                        Err(std::io::Error::from(std::io::ErrorKind::NotFound))
                    }
                },
                |d| sleeps.push(d),
            )
            .unwrap();
            if let Some(p) = probe_path {
                let _ = std::fs::remove_file(p);
            }
            assert_eq!(attempts, 2);
            assert_eq!(sleeps, vec![Duration::from_millis(10)]);
        }

        // (b) Persistent `PermissionDenied` exhausts all retries and still fails.
        {
            let mut attempts = 0usize;
            let mut sleeps = Vec::new();
            let mut probe_path = None::<PathBuf>;
            let err = probe_destination_with_retry(
                &base,
                |p| {
                    attempts = attempts.saturating_add(1);
                    probe_path = Some(p.to_path_buf());
                    Err(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "ACL denies delete_child",
                    ))
                },
                |d| sleeps.push(d),
            )
            .unwrap_err();
            if let Some(p) = probe_path {
                let _ = std::fs::remove_file(p);
            }
            assert!(
                matches!(err, Error::Io(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied),
                "expected PermissionDenied, got {err:?}"
            );
            assert_eq!(err.cause(), crate::error::Cause::NoPermission);
            assert_eq!(attempts, 4);
            assert_eq!(sleeps, FS_RETRY_DELAYS);
        }

        // (c) Non-transient error fails immediately on attempt 1 without retry.
        {
            let mut attempts = 0usize;
            let mut sleeps = Vec::new();
            let mut probe_path = None::<PathBuf>;
            let err = probe_destination_with_retry(
                &base,
                |p| {
                    attempts = attempts.saturating_add(1);
                    probe_path = Some(p.to_path_buf());
                    Err(std::io::Error::from(std::io::ErrorKind::ReadOnlyFilesystem))
                },
                |d| sleeps.push(d),
            )
            .unwrap_err();
            if let Some(p) = probe_path {
                let _ = std::fs::remove_file(p);
            }
            assert!(
                matches!(err, Error::Io(ref e) if e.kind() == std::io::ErrorKind::ReadOnlyFilesystem),
                "expected ReadOnlyFilesystem, got {err:?}"
            );
            assert_eq!(err.cause(), crate::error::Cause::ReadOnly);
            assert_eq!(attempts, 1);
            assert!(sleeps.is_empty());
        }

        // (d) Pure Windows/POSIX error-code classification checks.
        assert!(is_transient_unlink_parts(
            std::io::ErrorKind::Other,
            Some(WIN_ERROR_SHARING_VIOLATION),
            true,
        ));
        assert!(is_transient_unlink_parts(
            std::io::ErrorKind::Other,
            Some(WIN_ERROR_LOCK_VIOLATION),
            true,
        ));
        assert!(!is_transient_unlink_parts(
            std::io::ErrorKind::Other,
            Some(WIN_ERROR_DIR_NOT_EMPTY),
            true,
        ));
        assert!(!is_transient_unlink_parts(
            std::io::ErrorKind::Other,
            Some(2),
            true,
        ));
        assert!(!is_transient_unlink_parts(
            std::io::ErrorKind::BrokenPipe,
            Some(WIN_ERROR_SHARING_VIOLATION),
            false,
        ));
        assert!(!is_transient_unlink_parts(
            std::io::ErrorKind::Other,
            Some(5),
            false,
        ));

        #[cfg(not(windows))]
        {
            let mut attempts = 0usize;
            let mut sleeps = Vec::new();
            let mut probe_path = None::<PathBuf>;
            let err = probe_destination_with_retry(
                &base,
                |p| {
                    attempts = attempts.saturating_add(1);
                    probe_path = Some(p.to_path_buf());
                    Err(std::io::Error::from_raw_os_error(
                        WIN_ERROR_SHARING_VIOLATION,
                    ))
                },
                |d| sleeps.push(d),
            )
            .unwrap_err();
            if let Some(p) = probe_path {
                let _ = std::fs::remove_file(p);
            }
            assert!(
                matches!(err, Error::Io(ref e) if e.kind() == std::io::ErrorKind::BrokenPipe),
                "POSIX errno 32 (EPIPE) must not be retried as Windows sharing violation: {err:?}"
            );
            assert_eq!(attempts, 1);
            assert!(sleeps.is_empty());
        }

        #[cfg(windows)]
        {
            let mut attempts = 0usize;
            let mut sleeps = Vec::new();
            probe_destination_with_retry(
                &base,
                |p| {
                    attempts = attempts.saturating_add(1);
                    if attempts < 3 {
                        Err(std::io::Error::from_raw_os_error(
                            WIN_ERROR_SHARING_VIOLATION,
                        ))
                    } else {
                        std::fs::remove_file(p)
                    }
                },
                |d| sleeps.push(d),
            )
            .unwrap();
            assert_eq!(attempts, 3);
            assert_eq!(
                sleeps,
                vec![Duration::from_millis(10), Duration::from_millis(15)]
            );
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #92: `CreatedDirs::drop` retries transient empty-directory removal
    /// errors deepest-first within a bounded total sleep budget, short-circuits
    /// ancestors of non-empty folders, and never panics on persistent failure.
    #[test]
    fn created_dirs_drop_retries_transient_rmdir_and_bounds_non_empty_cleanup() {
        let base = temp_test_dir("created-dirs-retry");

        // (a) Transient `DirectoryNotEmpty` and `PermissionDenied` recover
        // deepest-first on real nested temporary directories.
        {
            let a = base.join("nested-a");
            let a_b = a.join("nested-b");
            std::fs::create_dir_all(&a_b).unwrap();
            let dirs = vec![a.clone(), a_b.clone()];
            let mut child_attempts = 0usize;
            let mut parent_attempts = 0usize;
            let mut order = Vec::new();
            let mut sleeps = Vec::new();
            remove_created_dirs_with_retry(
                &dirs,
                |dir| {
                    order.push(dir.to_path_buf());
                    if dir == a_b {
                        child_attempts = child_attempts.saturating_add(1);
                        if child_attempts < 3 {
                            return Err(std::io::Error::from(
                                std::io::ErrorKind::DirectoryNotEmpty,
                            ));
                        }
                    } else if dir == a {
                        parent_attempts = parent_attempts.saturating_add(1);
                        if parent_attempts < 2 {
                            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
                        }
                    }
                    std::fs::remove_dir(dir)
                },
                |d| sleeps.push(d),
            );
            assert!(!a_b.exists());
            assert!(!a.exists());
            assert_eq!(child_attempts, 3);
            assert_eq!(parent_attempts, 2);
            assert_eq!(order, vec![a_b.clone(), a_b.clone(), a_b, a.clone(), a]);
            assert_eq!(
                sleeps,
                vec![
                    Duration::from_millis(10),
                    Duration::from_millis(15),
                    Duration::from_millis(10),
                ]
            );
        }

        // (b) Persistent `DirectoryNotEmpty` on child `a/b` stops after 4
        // attempts without panic and short-circuits ancestor `a`.
        {
            let a = base.join("kept-a");
            let a_b = a.join("kept-b");
            let dirs = vec![a.clone(), a_b.clone()];
            let mut child_attempts = 0usize;
            let mut parent_attempts = 0usize;
            let mut sleeps = Vec::new();
            remove_created_dirs_with_retry(
                &dirs,
                |dir| {
                    if dir == a_b {
                        child_attempts = child_attempts.saturating_add(1);
                    } else if dir == a {
                        parent_attempts = parent_attempts.saturating_add(1);
                    }
                    Err(std::io::Error::from(std::io::ErrorKind::DirectoryNotEmpty))
                },
                |d| sleeps.push(d),
            );
            assert_eq!(child_attempts, 4);
            assert_eq!(parent_attempts, 0);
            assert_eq!(sleeps, FS_RETRY_DELAYS);
        }

        // (c) Non-transient `ReadOnlyFilesystem` fails immediately without retry.
        {
            let dir = base.join("readonly-dir");
            let dirs = vec![dir];
            let mut attempts = 0usize;
            let mut sleeps = Vec::new();
            remove_created_dirs_with_retry(
                &dirs,
                |_| {
                    attempts = attempts.saturating_add(1);
                    Err(std::io::Error::from(std::io::ErrorKind::ReadOnlyFilesystem))
                },
                |d| sleeps.push(d),
            );
            assert_eq!(attempts, 1);
            assert!(sleeps.is_empty());
        }

        // (d) `NotFound` is treated as already removed and parent is attempted.
        {
            let parent = base.join("gone-parent");
            let child = parent.join("gone-child");
            let dirs = vec![parent.clone(), child.clone()];
            let mut child_attempts = 0usize;
            let mut parent_attempts = 0usize;
            let mut sleeps = Vec::new();
            remove_created_dirs_with_retry(
                &dirs,
                |dir| {
                    if dir == child {
                        child_attempts = child_attempts.saturating_add(1);
                        Err(std::io::Error::from(std::io::ErrorKind::NotFound))
                    } else {
                        parent_attempts = parent_attempts.saturating_add(1);
                        Ok(())
                    }
                },
                |d| sleeps.push(d),
            );
            assert_eq!(child_attempts, 1);
            assert_eq!(parent_attempts, 1);
            assert!(sleeps.is_empty());
        }

        // (e) `RMDIR_RETRY_BUDGET` caps total sleep across 10 non-empty sibling
        // folders while still removing an empty sibling visited last.
        {
            let empty_sibling = base.join("budget-empty");
            std::fs::create_dir_all(&empty_sibling).unwrap();
            let mut dirs = vec![empty_sibling.clone()];
            let mut nonempty_siblings = Vec::new();
            for idx in 0..10usize {
                let d = base.join(format!("budget-nonempty-{idx}"));
                nonempty_siblings.push(d.clone());
                dirs.push(d);
            }
            let mut attempted: HashSet<PathBuf> = HashSet::new();
            let mut sleeps = Vec::new();
            remove_created_dirs_with_retry(
                &dirs,
                |dir| {
                    attempted.insert(dir.to_path_buf());
                    if dir == empty_sibling {
                        std::fs::remove_dir(dir)
                    } else {
                        Err(std::io::Error::from(std::io::ErrorKind::DirectoryNotEmpty))
                    }
                },
                |d| sleeps.push(d),
            );
            let total_sleep = sleeps
                .iter()
                .copied()
                .fold(Duration::ZERO, Duration::saturating_add);
            assert!(
                total_sleep <= RMDIR_RETRY_BUDGET,
                "total sleep {total_sleep:?} exceeded budget {RMDIR_RETRY_BUDGET:?}"
            );
            for sibling in &nonempty_siblings {
                assert!(
                    attempted.contains(sibling),
                    "expected sibling {sibling:?} to be attempted at least once"
                );
            }
            assert!(
                !empty_sibling.exists(),
                "empty sibling visited after budget exhaustion must still be removed"
            );
        }

        // (f) Pure Windows/POSIX error-code classification checks.
        assert!(is_transient_rmdir_parts(
            std::io::ErrorKind::Other,
            Some(WIN_ERROR_SHARING_VIOLATION),
            true,
        ));
        assert!(is_transient_rmdir_parts(
            std::io::ErrorKind::Other,
            Some(WIN_ERROR_LOCK_VIOLATION),
            true,
        ));
        assert!(is_transient_rmdir_parts(
            std::io::ErrorKind::Other,
            Some(WIN_ERROR_DIR_NOT_EMPTY),
            true,
        ));
        assert!(!is_transient_rmdir_parts(
            std::io::ErrorKind::Other,
            Some(2),
            true,
        ));
        assert!(!is_transient_rmdir_parts(
            std::io::ErrorKind::BrokenPipe,
            Some(WIN_ERROR_SHARING_VIOLATION),
            false,
        ));

        #[cfg(windows)]
        {
            let win_dir = base.join("win-sharing");
            std::fs::create_dir_all(&win_dir).unwrap();
            let dirs = vec![win_dir.clone()];
            let mut attempts = 0usize;
            let mut sleeps = Vec::new();
            remove_created_dirs_with_retry(
                &dirs,
                |dir| {
                    attempts = attempts.saturating_add(1);
                    if attempts == 1 {
                        Err(std::io::Error::from_raw_os_error(
                            WIN_ERROR_SHARING_VIOLATION,
                        ))
                    } else {
                        std::fs::remove_dir(dir)
                    }
                },
                |d| sleeps.push(d),
            );
            assert!(!win_dir.exists());
            assert_eq!(attempts, 2);
            assert_eq!(sleeps, vec![Duration::from_millis(10)]);
        }

        // (g) Real-FS `CreatedDirs` drop removes empty nested folders deepest-first
        // and leaves a folder holding a file intact without panicking.
        {
            let empty_parent = base.join("real-empty-parent");
            let empty_child = empty_parent.join("real-empty-child");
            let non_empty = base.join("real-non-empty");
            std::fs::create_dir_all(&empty_child).unwrap();
            std::fs::create_dir_all(&non_empty).unwrap();
            let kept_file = non_empty.join("placed.txt");
            std::fs::write(&kept_file, b"ok").unwrap();
            let state = Arc::new(ReceiveShared::default());
            state.lock().dirs = vec![non_empty.clone(), empty_parent.clone(), empty_child.clone()];
            let created = ReceiveCleanup::new(state);
            drop(created);
            assert!(!empty_child.exists());
            assert!(!empty_parent.exists());
            assert!(non_empty.exists());
            assert!(kept_file.exists());
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #92: stopping right after the secure handshake finishes (before offer /
    /// accept) returns `Error::Stopped` on the stopping side and
    /// `Error::Cancelled("stopped")` on the peer without leaking an offer or
    /// raising a protocol error.
    #[tokio::test]
    async fn stopping_right_after_handshake_finishes() {
        // Case 1: sender stops right after handshake finishes.
        {
            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let stop = Stop::new();
            stop.stop();
            let entries = vec![bytes_entry(
                &["secret.txt"],
                b"hello",
                *blake3::hash(b"hello").as_bytes(),
            )];
            let (sent, offered) = tokio::join!(
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &stop,
                ),
                receive_offer(&mut rchan, &scert),
            );
            assert!(
                matches!(sent, Err(Error::Stopped)),
                "expected sender Stopped, got {sent:?}"
            );
            assert!(
                matches!(offered, Err(Error::Cancelled(ref r)) if r == "stopped"),
                "expected receiver Cancelled(\"stopped\"), got {offered:?}"
            );
        }

        // Case 2: receiver stops right after receiving the offer (before accept/decline).
        {
            let base = temp_test_dir("stop-after-handshake-recv");
            let dest = base.join("dest");
            std::fs::create_dir_all(&dest).unwrap();
            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let entries = vec![bytes_entry(
                &["secret.txt"],
                b"hello",
                *blake3::hash(b"hello").as_bytes(),
            )];
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                    )
                    .await
                })
            };
            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let stop = Stop::new();
            stop.stop();
            let recv_res = accept(&receiver, rchan, offer, &dest, Arc::new(|_, _| {}), &stop).await;
            assert!(
                matches!(recv_res, Err(Error::Stopped)),
                "expected receiver Stopped, got {recv_res:?}"
            );
            let sent = tokio::time::timeout(Duration::from_secs(5), send)
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(sent, Err(Error::Cancelled(ref r)) if r == "stopped"),
                "expected sender Cancelled(\"stopped\"), got {sent:?}"
            );
            assert!(names(&dest).is_empty());
            let _ = std::fs::remove_dir_all(&base);
        }
    }

    /// #92: if one file's placement has already begun when `stop.stop()` fires,
    /// `accept` notifies the sender without waiting on that placement, waits
    /// for the in-flight placement task to finish before returning, and never
    /// starts placing any subsequent file.
    #[tokio::test]
    async fn accept_waits_for_in_flight_placement_and_blocks_subsequent_placements() {
        let base = temp_test_dir("inflight-place-stop");
        let dest = base.join("dest");
        std::fs::create_dir_all(&dest).unwrap();

        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(10)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        // `first.bin` is a single 3-byte frame and reaches `hook` first while
        // `second.bin` (two chunks over the 10 ms link) is still arriving; once
        // `first.bin` enters `hook`, `stop.stop()` fires so `second.bin` must
        // neither be placed nor leave any `.part` or empty directory behind.
        let second_payload = vec![0x7a_u8; 1_100_000];
        let entries = vec![
            bytes_entry(&["first.bin"], b"one", *blake3::hash(b"one").as_bytes()),
            bytes_entry(
                &["nested", "second.bin"],
                &second_payload,
                *blake3::hash(&second_payload).as_bytes(),
            ),
        ];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel::<()>();
        let entered_tx = std::sync::Mutex::new(Some(entered_tx));
        let resume_rx = std::sync::Mutex::new(Some(resume_rx));
        let place_calls = Arc::new(AtomicU64::new(0));
        let place_calls_hook = Arc::clone(&place_calls);

        let hook: PlacementHook = Arc::new(move || {
            let call = place_calls_hook.fetch_add(1, Ordering::SeqCst);
            if call == 0 {
                if let Some(tx) = entered_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                let rx = resume_rx.lock().unwrap().take().unwrap();
                assert!(
                    rx.recv_timeout(Duration::from_secs(10)).is_ok(),
                    "in-flight placement was never resumed"
                );
            }
            Ok(())
        });

        let recv_task = {
            let receiver = receiver.clone();
            let dest_clone = dest.clone();
            let stop_clone = stop.clone();
            tokio::spawn(async move {
                accept_with_all_hooks(
                    &receiver,
                    rchan,
                    offer,
                    &dest_clone,
                    Arc::new(|_, _| {}),
                    &stop_clone,
                    None,
                    |p| fs4::available_space(p),
                    probe_destination_writable,
                    |_| {},
                    Some(hook),
                )
                .await
            })
        };

        entered_rx.await.unwrap();
        stop.stop();

        // Sender hears `Cancelled("stopped")` while the first placement is
        // still blocked inside `hook`.
        let sent = tokio::time::timeout(Duration::from_secs(5), send)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(sent, Err(Error::Cancelled(ref r)) if r == "stopped"),
            "expected sender Cancelled(\"stopped\"), got {sent:?}"
        );
        // `accept` must NOT return while the in-flight placement task is still
        // running.
        tokio::task::yield_now().await;
        assert!(
            !recv_task.is_finished(),
            "accept returned while an in-flight placement task was still running"
        );

        resume_tx.send(()).unwrap();
        let recv_res = tokio::time::timeout(Duration::from_secs(5), recv_task)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(recv_res, Err(Error::Stopped)),
            "expected Stopped, got {recv_res:?}"
        );
        assert_eq!(
            place_calls.load(Ordering::SeqCst),
            1,
            "no second placement may run once stop has fired"
        );
        // `first.bin` finished its already-started placement, while `nested/`
        // had its `.part` file unlinked on the tracked task BEFORE `CreatedDirs`
        // removed `nested/`.
        assert_eq!(names(&dest), ["first.bin"]);

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #92: when a stream task observes `stop` first and sends
    /// `Err(Error::Stopped)` on `result_tx` before `stop.stopped()` wins
    /// `select!` (as well as when `stop.stop()` races across concurrent streams,
    /// and when parallel streams place files concurrently without serializing on
    /// a `Mutex`), `accept` always runs `tell_stopped` (notifying the sender
    /// with `Error::Cancelled("stopped")`) and removes all `.part` files and
    /// empty created folders.
    #[tokio::test]
    async fn stream_stopped_result_always_notifies_sender_and_cleans_dirs() {
        let base = temp_test_dir("stream-stopped-notify");

        // 1. Deterministic `Some(r) = result_rx.recv() => Err(Error::Stopped)`
        //    branch: `stop.stopped()` remains `Pending` when the stream sends
        //    `Err(Error::Stopped)` onto `result_tx`, reproducing the exact
        //    window where a stream task observes `stop` first. Without the
        //    `Err(Error::Stopped)` guard on `result_rx`, `accept` would fall
        //    into `cancel_or` (skipping `tell_stopped` so the sender hangs).
        {
            let dest = base.join("deterministic-result-rx");
            std::fs::create_dir_all(&dest).unwrap();

            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let second_payload = vec![0x33_u8; 512 * 1024];
            let entries = vec![
                bytes_entry(
                    &["a", "one.bin"],
                    b"first",
                    *blake3::hash(b"first").as_bytes(),
                ),
                bytes_entry(
                    &["b", "two.bin"],
                    &second_payload,
                    *blake3::hash(&second_payload).as_bytes(),
                ),
            ];
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                    )
                    .await
                })
            };

            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let stop = Stop::new();
            let hook: PlacementHook = Arc::new(|| Err(Error::Stopped));
            let r = accept_with_all_hooks(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &stop,
                None,
                |p| fs4::available_space(p),
                probe_destination_writable,
                |_| {},
                Some(hook),
            )
            .await;
            assert!(
                matches!(r, Err(Error::Stopped)),
                "expected receiver Stopped on result_rx branch, got {r:?}"
            );
            let s = tokio::time::timeout(Duration::from_secs(5), send)
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
                "expected sender Cancelled(\"stopped\") on result_rx branch, got {s:?}"
            );
            assert!(
                names(&dest).is_empty(),
                "both `a/` and `b/` and their `.part` files must be removed, got {:?}",
                names(&dest)
            );
        }

        // 2. End-to-end `Stop::stop()` race across concurrent streams.
        for round in 0..5_u32 {
            let dest = base.join(format!("race-{round}"));
            std::fs::create_dir_all(&dest).unwrap();

            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let entries = vec![
                bytes_entry(&["a", "one.bin"], b"", *blake3::hash(b"").as_bytes()),
                bytes_entry(&["b", "two.bin"], b"", *blake3::hash(b"").as_bytes()),
            ];
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                    )
                    .await
                })
            };

            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let stop = Stop::new();
            let stop_hook = stop.clone();
            let calls = Arc::new(AtomicU64::new(0));
            let calls_hook = Arc::clone(&calls);
            let hook: PlacementHook = Arc::new(move || {
                if calls_hook.fetch_add(1, Ordering::SeqCst) == 0 {
                    stop_hook.stop();
                }
                Ok(())
            });
            let r = accept_with_all_hooks(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &stop,
                None,
                |p| fs4::available_space(p),
                probe_destination_writable,
                |_| {},
                Some(hook),
            )
            .await;
            assert!(
                matches!(r, Err(Error::Stopped)),
                "round {round}: expected receiver Stopped, got {r:?}"
            );
            let s = tokio::time::timeout(Duration::from_secs(5), send)
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
                "round {round}: expected sender Cancelled(\"stopped\"), got {s:?}"
            );
            for entry_name in names(&dest) {
                let sub = dest.join(&entry_name);
                assert!(
                    !names(&sub).is_empty(),
                    "round {round}: empty directory {entry_name:?} leaked after stop"
                );
            }
        }

        // 3. Parallel placements run concurrently without serializing on a Mutex:
        //    stream 0 waits inside `hook` until stream 1 enters `hook` too.
        {
            let dest = base.join("parallel-placements");
            std::fs::create_dir_all(&dest).unwrap();

            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let entries = vec![
                bytes_entry(&["one.bin"], b"alpha", *blake3::hash(b"alpha").as_bytes()),
                bytes_entry(&["two.bin"], b"bravo", *blake3::hash(b"bravo").as_bytes()),
            ];
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                    )
                    .await
                })
            };

            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let (second_tx, second_rx) = std::sync::mpsc::channel::<()>();
            let second_tx = std::sync::Mutex::new(Some(second_tx));
            let second_rx = std::sync::Mutex::new(Some(second_rx));
            let entered = Arc::new(AtomicU64::new(0));
            let entered_hook = Arc::clone(&entered);
            let hook: PlacementHook = Arc::new(move || {
                let n = entered_hook.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    let rx = second_rx.lock().unwrap().take().unwrap();
                    assert!(
                        rx.recv_timeout(Duration::from_secs(5)).is_ok(),
                        "placements were serialized instead of running concurrently"
                    );
                } else if n == 1
                    && let Some(tx) = second_tx.lock().unwrap().take()
                {
                    let _ = tx.send(());
                }
                Ok(())
            });
            let report = accept_with_all_hooks(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
                None,
                |p| fs4::available_space(p),
                probe_destination_writable,
                |_| {},
                Some(hook),
            )
            .await
            .unwrap();
            let sent = send.await.unwrap().unwrap();
            assert_eq!((sent.files_ok, report.files_ok), (2, 2));
            assert_eq!(names(&dest), ["one.bin", "two.bin"]);
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    /// #92: when the receiver never answers an offer, `send_files` keeps the
    /// QUIC session alive via keep-alives and times out right at
    /// `DECISION_TIMEOUT` (10 minutes) with `RECEIVER_DID_NOT_ANSWER`, verified
    /// deterministically in milliseconds via `tokio::time::pause`.
    #[tokio::test]
    async fn decision_timeout_fires_after_ten_minutes_with_paused_clock() {
        tokio::time::pause();
        let wall = std::time::Instant::now();

        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let entries = vec![bytes_entry(
            &["doc.txt"],
            b"waiting",
            *blake3::hash(b"waiting").as_bytes(),
        )];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let _offer = receive_offer(&mut rchan, &scert).await.unwrap();
        tokio::task::yield_now().await;

        // Step virtual time in 1-second increments up to 9m59s so 2-second QUIC
        // keep-alives traverse the simulated 1 ms link without tripping the
        // 30-second QUIC idle timeout.
        for _ in 0..599 {
            tokio::time::advance(Duration::from_secs(1)).await;
        }
        tokio::task::yield_now().await;
        assert!(
            !send.is_finished(),
            "decision timeout must not fire before 10 minutes"
        );

        for _ in 0..2 {
            tokio::time::advance(Duration::from_secs(1)).await;
        }
        let res = send.await.unwrap();
        assert!(
            matches!(res, Err(Error::Connect(ref m)) if m == crate::error::msg::RECEIVER_DID_NOT_ANSWER),
            "expected RECEIVER_DID_NOT_ANSWER, got {res:?}"
        );
        assert!(
            wall.elapsed() < Duration::from_secs(5),
            "paused-clock test took {:?}",
            wall.elapsed()
        );
    }

    /// #92: when `conn.close(0, b"stopped")` overtakes `Control::Cancel` so no
    /// `Control::Cancel` frame ever reaches the peer (meaning `cancel_or`
    /// cannot rescue it from a control message), both `send_files` and
    /// `accept` / `accept_text` still report `Error::Cancelled("stopped")`.
    #[tokio::test]
    async fn close_overtaking_cancel_reports_cancelled_without_cancel_or() {
        // 1. Receiver queues Cancel and immediately closes without waiting for
        //    `send.stopped()`, and also closes mid-transfer without sending
        //    Cancel at all; `send_files` reports `Cancelled("stopped")`.
        for send_cancel_frame in [true, false] {
            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(20)).await;
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let payload = vec![0x42_u8; 64 * 1024];
            let entries = vec![bytes_entry(
                &["a.bin"],
                &payload,
                *blake3::hash(&payload).as_bytes(),
            )];
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                    )
                    .await
                })
            };
            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let tid = offer.transfer_id();
            if send_cancel_frame {
                // Queue Cancel and immediately close: Quinn drops unsent stream
                // data on `conn.close`, so `CONNECTION_CLOSE(b"stopped")`
                // overtakes the `Control::Cancel` frame.
                let _ = send_control(
                    &mut rchan.sealer,
                    &mut rchan.send,
                    &Control::Cancel {
                        transfer_id: tid,
                        reason: "stopped".into(),
                    },
                )
                .await;
                receiver.close(0u32.into(), b"stopped");
            } else {
                // Accept so `send_files` enters the data-stream loop, then
                // close with `b"stopped"` and no `Control::Cancel` at all.
                send_control(
                    &mut rchan.sealer,
                    &mut rchan.send,
                    &Control::Accept {
                        transfer_id: tid,
                        wanted: vec![(0, Vec::new())],
                        progress: false,
                        padded_chunks: false,
                    },
                )
                .await
                .unwrap();
                let mut uni = receiver.accept_uni().await.unwrap();
                expect_frame(&mut uni, 1024).await.unwrap();
                receiver.close(0u32.into(), b"stopped");
            }
            let sent = tokio::time::timeout(Duration::from_secs(5), send)
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(sent, Err(Error::Cancelled(ref r)) if r == "stopped"),
                "send_cancel_frame={send_cancel_frame}: expected Cancelled(\"stopped\"), got {sent:?}"
            );
        }

        // 2. Sender closes with `b"stopped"` while receiver is in `accept`
        //    (mid-stream, with no `Control::Cancel` sent at all, so `cancel_or`
        //    sees no `Control::Cancel` message) and in `accept_text`.
        {
            let base = temp_test_dir("close-overtakes-cancel");
            let dest = base.join("dest");
            std::fs::create_dir_all(&dest).unwrap();

            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(5)).await;
            let (mut schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let payload = vec![0x24_u8; 64 * 1024];
            let entry = Entry {
                path: vec!["half.bin".into()],
                kind: EntryKind::File,
                size: payload.len() as u64,
                hash: Some(*blake3::hash(&payload).as_bytes()),
                mtime: None,
            };
            let tid = [9u8; 16];
            let ck = ContentKey::generate().unwrap();
            let manifest = Manifest {
                transfer_id: tid,
                entries: vec![entry],
                total_size: payload.len() as u64,
                chunk_size: limits::CHUNK_SIZE,
            };
            let signature = skeys.sign(&manifest.signed_bytes());
            send_control(
                &mut schan.sealer,
                &mut schan.send,
                &Control::Offer {
                    manifest,
                    content_key: (*ck.as_bytes()).into(),
                    signature,
                    progress: false,
                    text: false,
                    padding: Vec::new(),
                    padded_chunks: false,
                },
            )
            .await
            .unwrap();

            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let peer_task = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    let msg = recv_control(&mut schan.opener, &mut schan.recv)
                        .await
                        .unwrap();
                    assert!(matches!(msg, Control::Accept { .. }));
                    // Open a data stream and write only the header so the
                    // receiver is mid-stream, then close with `b"stopped"` and
                    // NO `Control::Cancel` message at all.
                    let mut uni = sender.open_uni().await.unwrap();
                    let header = DataHeader {
                        transfer_id: tid,
                        entry: 0,
                        first_chunk: 0,
                    };
                    write_frame(&mut uni, &header.encode()).await.unwrap();
                    sender.close(0u32.into(), b"stopped");
                })
            };

            let recv_res = accept(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
            )
            .await;
            peer_task.await.unwrap();
            assert!(
                matches!(recv_res, Err(Error::Cancelled(ref r)) if r == "stopped"),
                "expected receiver Cancelled(\"stopped\"), got {recv_res:?}"
            );
            assert!(names(&dest).is_empty());

            let _ = std::fs::remove_dir_all(&base);
        }

        // 3. `accept_text` when sender's `b"stopped"` close overtakes Cancel.
        {
            let (sender, receiver) =
                crate::transport::testing::over_slow_relay(Duration::from_millis(5)).await;
            let (mut schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let words = b"short text";
            let tid = [11u8; 16];
            let ck = ContentKey::generate().unwrap();
            let manifest = Manifest {
                transfer_id: tid,
                entries: vec![Entry {
                    path: vec!["text.txt".into()],
                    kind: EntryKind::File,
                    size: words.len() as u64,
                    hash: Some(*blake3::hash(words).as_bytes()),
                    mtime: None,
                }],
                total_size: words.len() as u64,
                chunk_size: limits::CHUNK_SIZE,
            };
            let signature = skeys.sign(&manifest.signed_bytes());
            send_control(
                &mut schan.sealer,
                &mut schan.send,
                &Control::Offer {
                    manifest,
                    content_key: (*ck.as_bytes()).into(),
                    signature,
                    progress: false,
                    text: true,
                    padding: Vec::new(),
                    padded_chunks: false,
                },
            )
            .await
            .unwrap();

            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let peer_task = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    let _ = recv_control(&mut schan.opener, &mut schan.recv)
                        .await
                        .unwrap();
                    sender.close(0u32.into(), b"stopped");
                })
            };
            let recv_res = accept_text(&receiver, rchan, offer, &Stop::new()).await;
            peer_task.await.unwrap();
            assert!(
                matches!(recv_res, Err(Error::Cancelled(ref r)) if r == "stopped"),
                "expected accept_text Cancelled(\"stopped\"), got {recv_res:?}"
            );
        }
    }

    #[test]
    fn check_entries_rejects_case_colliding_directory_prefixes() {
        let mk_file = |path: &[&str]| Entry {
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            kind: EntryKind::File,
            size: 1,
            hash: Some([1u8; 32]),
            mtime: None,
        };
        let mk_dir = |path: &[&str]| Entry {
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            kind: EntryKind::Dir,
            size: 0,
            hash: None,
            mtime: None,
        };

        // Two files in differently-cased intermediate dirs must be rejected (#767).
        let implicit_collision = [mk_file(&["foo", "a.txt"]), mk_file(&["FOO", "b.txt"])];
        assert!(matches!(
            check_entries(implicit_collision.iter()),
            Err(Error::InvalidOffer(_))
        ));

        // Explicit Dir vs differently-cased file parent must be rejected (#767).
        let explicit_collision = [mk_dir(&["Alpha"]), mk_file(&["alpha", "x.txt"])];
        assert!(matches!(
            check_entries(explicit_collision.iter()),
            Err(Error::InvalidOffer(_))
        ));

        // Nested sub-directory prefix case mismatch must be rejected (#767).
        let nested_collision = [
            mk_file(&["root", "Sub", "1.txt"]),
            mk_file(&["root", "sub", "2.txt"]),
        ];
        assert!(matches!(
            check_entries(nested_collision.iter()),
            Err(Error::InvalidOffer(_))
        ));

        // Consistent casing passes.
        let consistent = [
            mk_dir(&["Foo"]),
            mk_file(&["Foo", "a.txt"]),
            mk_file(&["Foo", "b.txt"]),
        ];
        assert!(check_entries(consistent.iter()).is_ok());
    }

    #[test]
    fn free_name_truncates_utf8_safely_within_max_segment_bytes() {
        let dir = std::env::temp_dir().join(format!("td-free-name-255-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let taken = HashSet::new();

        // 255-byte ASCII filename already exists on disk.
        let ascii_255 = format!("{}.txt", "a".repeat(251));
        assert_eq!(ascii_255.len(), limits::MAX_SEGMENT_BYTES);
        std::fs::write(dir.join(&ascii_255), b"old").unwrap();
        let next = free_name(&dir, &ascii_255, &taken).unwrap();
        assert!(next.len() <= limits::MAX_SEGMENT_BYTES);
        assert!(next.ends_with(" (2).txt"));
        assert!(validate_path(&[next.as_str()]).is_ok());

        // 254-byte multi-byte Turkish UTF-8 filename (`ğ` is 2 bytes).
        let utf8_254 = format!("{}.txt", "ğ".repeat(125));
        assert_eq!(utf8_254.len(), 254);
        std::fs::write(dir.join(&utf8_254), b"old").unwrap();
        let next_utf8 = free_name(&dir, &utf8_254, &taken).unwrap();
        assert!(next_utf8.len() <= limits::MAX_SEGMENT_BYTES);
        assert!(next_utf8.ends_with(" (2).txt"));
        assert!(validate_path(&[next_utf8.as_str()]).is_ok());

        // Pathological 255-byte extension with 1-byte stem.
        let huge_ext = format!("x.{}", "b".repeat(253));
        assert_eq!(huge_ext.len(), limits::MAX_SEGMENT_BYTES);
        std::fs::write(dir.join(&huge_ext), b"old").unwrap();
        let next_ext = free_name(&dir, &huge_ext, &taken).unwrap();
        assert!(next_ext.len() <= limits::MAX_SEGMENT_BYTES);
        assert!(next_ext.ends_with(" (2)"));
        assert!(validate_path(&[next_ext.as_str()]).is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn control_message_cap_matches_session_message_cap() {
        assert_eq!(
            totaldrop_proto::wire::MAX_CONTROL_MESSAGE,
            totaldrop_crypto::channel::MAX_SESSION_MESSAGE
        );
    }

    #[tokio::test]
    async fn receive_offer_times_out_against_silent_sender() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (_schan, mut rchan, _skeys, scert) = secure_pair(&sender, &receiver).await;
        // Sender never sends Control::Offer.
        let err = receive_offer_with_timeout(&mut rchan, &scert, Duration::from_millis(100))
            .await
            .unwrap_err();
        assert_eq!(err.cause(), crate::error::Cause::TimedOut);
    }

    #[tokio::test]
    async fn stop_during_premature_entry_done_drain_is_not_reported_as_success() {
        let base =
            std::env::temp_dir().join(format!("td-premature-entry-done-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join("big.bin");
        // Larger than STREAM_WINDOW (8 MiB) so send_entry blocks in QUIC flow control
        // when the malicious receiver never reads the data stream.
        std::fs::write(&file, vec![0x42u8; 10 * 1024 * 1024]).unwrap();
        let (entries, _) = scan(&[file]).unwrap();

        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let stop = Stop::new();
        let stop_trigger = stop.clone();

        let recv_task = tokio::spawn(async move {
            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let tid = offer.transfer_id();
            send_control(
                &mut rchan.sealer,
                &mut rchan.send,
                &Control::Accept {
                    transfer_id: tid,
                    wanted: vec![(0, Vec::new())],
                    progress: false,
                    padded_chunks: false,
                },
            )
            .await
            .unwrap();
            // Send premature EntryDone without reading the 10 MiB uni stream.
            send_control(
                &mut rchan.sealer,
                &mut rchan.send,
                &Control::EntryDone {
                    transfer_id: tid,
                    index: 0,
                    ok: true,
                },
            )
            .await
            .unwrap();
            tokio::time::sleep(Duration::from_millis(120)).await;
            stop_trigger.stop();
            // Keep connection alive briefly while sender observes stop.
            tokio::time::sleep(Duration::from_millis(300)).await;
            let _ = rchan;
        });

        let send_res = send_files_on(
            &sender,
            schan,
            &skeys,
            entries,
            false,
            false,
            Arc::new(|_, _| {}),
            &stop,
            None,
        )
        .await;
        recv_task.await.unwrap();
        assert!(
            matches!(send_res, Err(Error::Stopped)),
            "stop during premature EntryDone drain must return Err(Stopped), got {send_res:?}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn pre_publish_hook_runs_on_created_dirs_and_staged_part_before_final_path_and_tracks_actual_placed()
     {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().to_path_buf();

        let top_payload = b"top-level-file";
        let nested_payload = b"nested-file";
        let entries = vec![
            bytes_entry(
                &["report.txt"],
                top_payload,
                *blake3::hash(top_payload).as_bytes(),
            ),
            bytes_entry(
                &["Nested", "sub", "item.txt"],
                nested_payload,
                *blake3::hash(nested_payload).as_bytes(),
            ),
        ];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let events_hook = Arc::clone(&events);
        let dest_hook = std::fs::canonicalize(&dest).unwrap();
        let hook: PrePublishHook = Arc::new(move |p: &Path| {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_owned();
            if p.is_dir() {
                events_hook.lock().unwrap().push(format!("dir:{name}"));
            } else {
                assert!(
                    name.starts_with(".totaldrop-") && name.ends_with(".part"),
                    "pre_publish must run on staged .part file, got {p:?}"
                );
                if p.parent() == Some(dest_hook.as_path()) {
                    assert!(
                        !dest_hook.join("report.txt").exists(),
                        "final path must not exist before pre_publish finishes"
                    );
                    // Simulate another process claiming report.txt right before
                    // placement so no-clobber places report (2).txt.
                    std::fs::write(dest_hook.join("report.txt"), b"existing")?;
                    events_hook.lock().unwrap().push("part:top".to_owned());
                } else {
                    events_hook.lock().unwrap().push("part:nested".to_owned());
                }
            }
            Ok(())
        });

        let report = accept_with_hook(
            &receiver,
            rchan,
            offer,
            &dest,
            Arc::new(|_, _| {}),
            &Stop::new(),
            Some(hook),
        )
        .await
        .unwrap();
        let _ = send.await.unwrap().unwrap();
        let seen = events.lock().unwrap().clone();
        assert_eq!(
            seen.get(0..2),
            Some(["dir:Nested".to_owned(), "dir:sub".to_owned()].as_slice())
        );
        assert!(seen.contains(&"part:top".to_owned()));
        assert!(seen.contains(&"part:nested".to_owned()));
        assert_eq!(report.files_ok, 2);
        assert_eq!(report.files_failed, 0);
        assert_eq!(
            report.placed,
            vec![dest.join("report (2).txt"), dest.join("Nested")]
        );
    }

    #[tokio::test]
    async fn pre_publish_hook_error_on_part_or_dir_fails_closed_and_cleans_up() {
        // 1. Fail on newly created directory during prep.
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().to_path_buf();

        let payload = b"dir-hook-fail";
        let entries = vec![bytes_entry(
            &["Outer", "inner", "file.bin"],
            payload,
            *blake3::hash(payload).as_bytes(),
        )];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let dir_hook: PrePublishHook = Arc::new(|p: &Path| {
            if p.file_name().and_then(|n| n.to_str()) == Some("inner") {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated dir tag error",
                ))
            } else {
                Ok(())
            }
        });
        let err = accept_with_hook(
            &receiver,
            rchan,
            offer,
            &dest,
            Arc::new(|_, _| {}),
            &Stop::new(),
            Some(dir_hook),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, Error::Io(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied),
            "expected PermissionDenied, got {err:?}"
        );
        let _ = send.await;
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);

        // 2. Fail on verified staged .part file inside a newly created directory.
        let (sender2, receiver2) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan2, mut rchan2, skeys2, scert2) = secure_pair(&sender2, &receiver2).await;
        let tmp2 = tempfile::tempdir().unwrap();
        let dest2 = tmp2.path().to_path_buf();

        let payload2 = b"part-hook-fail";
        let entries2 = vec![bytes_entry(
            &["Nested", "secret.bin"],
            payload2,
            *blake3::hash(payload2).as_bytes(),
        )];
        let send2 = {
            let sender = sender2.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan2,
                    &skeys2,
                    entries2,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };
        let offer2 = receive_offer(&mut rchan2, &scert2).await.unwrap();
        let part_hook: PrePublishHook = Arc::new(|p: &Path| {
            if p.is_dir() {
                Ok(())
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "simulated ENOTSUP",
                ))
            }
        });
        let err2 = accept_with_hook(
            &receiver2,
            rchan2,
            offer2,
            &dest2,
            Arc::new(|_, _| {}),
            &Stop::new(),
            Some(part_hook),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err2, Error::Io(ref e) if e.kind() == std::io::ErrorKind::Unsupported),
            "expected Unsupported, got {err2:?}"
        );
        let _ = send2.await;
        assert_eq!(std::fs::read_dir(&dest2).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn placed_excludes_failed_top_level_files_and_all_failed_directories() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let tmp = tempfile::tempdir().unwrap();
        let real_dest = tmp.path().join("real");
        std::fs::create_dir_all(&real_dest).unwrap();
        #[cfg(unix)]
        let dest = {
            let link = tmp.path().join("link");
            std::os::unix::fs::symlink(&real_dest, &link).unwrap();
            link
        };
        #[cfg(not(unix))]
        let dest = real_dest.clone();

        let good = b"good-bytes";
        let bad = b"bad-bytes";
        let good_hash = *blake3::hash(good).as_bytes();
        let bad_hash = *blake3::hash(b"different").as_bytes();
        let entries = vec![
            bytes_entry(&["good.txt"], good, good_hash),
            bytes_entry(&["bad.txt"], bad, bad_hash),
            bytes_entry(&["Bad", "nested", "bad.bin"], bad, bad_hash),
            bytes_entry(&["Bad2", "ok.bin"], good, good_hash),
            bytes_entry(&["Mixed", "ok.txt"], good, good_hash),
            bytes_entry(&["Mixed", "bad.txt"], bad, bad_hash),
            SourceEntry {
                entry: Entry {
                    path: vec!["OnlyDir".to_owned()],
                    kind: EntryKind::Dir,
                    size: 0,
                    hash: None,
                    mtime: None,
                },
                source: None,
            },
        ];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let report = accept_with_hook(
            &receiver,
            rchan,
            offer,
            &dest,
            Arc::new(|_, _| {}),
            &Stop::new(),
            None,
        )
        .await
        .unwrap();
        let _ = send.await;
        assert_eq!((report.files_ok, report.files_failed), (3, 3));
        assert_eq!(
            report.placed,
            vec![
                dest.join("good.txt"),
                dest.join("Bad2"),
                dest.join("Mixed"),
                dest.join("OnlyDir"),
            ]
        );
        assert!(real_dest.join("good.txt").is_file());
        assert!(!real_dest.join("bad.txt").exists());
        assert!(!real_dest.join("Bad").exists());
        assert!(real_dest.join("Bad2").join("ok.bin").is_file());
        assert!(real_dest.join("Mixed").join("ok.txt").is_file());
        assert!(!real_dest.join("Mixed").join("bad.txt").exists());
        assert!(real_dest.join("OnlyDir").is_dir());
    }

    #[tokio::test]
    async fn placed_includes_raced_preexisting_top_level_dir_with_ok_files() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().to_path_buf();
        let real_dest = std::fs::canonicalize(&dest).unwrap();

        let good = b"raced-root-ok";
        let good_hash = *blake3::hash(good).as_bytes();
        let entries = vec![
            SourceEntry {
                entry: Entry {
                    path: vec!["FirstDir".to_owned()],
                    kind: EntryKind::Dir,
                    size: 0,
                    hash: None,
                    mtime: None,
                },
                source: None,
            },
            bytes_entry(&["RacedRoot", "ok.txt"], good, good_hash),
            SourceEntry {
                entry: Entry {
                    path: vec!["RacedRoot", "empty_sub"]
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                    kind: EntryKind::Dir,
                    size: 0,
                    hash: None,
                    mtime: None,
                },
                source: None,
            },
        ];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let raced_root = real_dest.join("RacedRoot");
        let report = accept_with_all_and_pre_publish_hooks(
            &receiver,
            rchan,
            offer,
            &dest,
            Arc::new(|_, _| {}),
            &Stop::new(),
            None,
            |p| fs4::available_space(p),
            probe_destination_writable,
            move |p| {
                if p.file_name().and_then(|n| n.to_str()) == Some("FirstDir") {
                    std::fs::create_dir(&raced_root).unwrap();
                }
            },
            None,
            None,
        )
        .await
        .unwrap();
        let _ = send.await;
        assert_eq!((report.files_ok, report.files_failed), (1, 0));
        assert_eq!(
            report.placed,
            vec![dest.join("FirstDir"), dest.join("RacedRoot")]
        );
        assert!(real_dest.join("RacedRoot").join("ok.txt").is_file());
        assert!(real_dest.join("RacedRoot").join("empty_sub").is_dir());
    }

    #[tokio::test]
    async fn pre_publish_stop_on_part_aborts_without_placing_file() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().to_path_buf();

        let payload = b"stop-during-part-hook";
        let entries = vec![bytes_entry(
            &["stopped.bin"],
            payload,
            *blake3::hash(payload).as_bytes(),
        )];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let stop_hook = stop.clone();
        let hook: PrePublishHook = Arc::new(move |_p: &Path| {
            stop_hook.stop();
            Ok(())
        });
        let err = accept_with_hook(
            &receiver,
            rchan,
            offer,
            &dest,
            Arc::new(|_, _| {}),
            &stop,
            Some(hook),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, Error::Stopped),
            "expected Error::Stopped, got {err:?}"
        );
        let _ = send.await;
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn stop_sending_delivers_cancel_without_waiting_for_blocked_send_task() {
        struct DropFlag(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(5)).await;
        let (mut schan, mut rchan, _, _) = secure_pair(&sender, &receiver).await;

        let peer = {
            let receiver = receiver.clone();
            tokio::spawn(async move {
                let msg = recv_control(&mut rchan.opener, &mut rchan.recv)
                    .await
                    .unwrap();
                receiver.close(0u32.into(), b"done");
                msg
            })
        };

        let aborted = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut tasks = tokio::task::JoinSet::new();
        {
            let aborted = Arc::clone(&aborted);
            tasks.spawn(async move {
                let _flag = DropFlag(aborted);
                std::future::pending::<Result<()>>().await
            });
        }

        let res = tokio::time::timeout(
            Duration::from_secs(1),
            stop_sending(
                &sender,
                None,
                &mut schan.sealer,
                &mut schan.send,
                [9; 16],
                &mut tasks,
            ),
        )
        .await;
        assert!(
            matches!(res, Ok(Error::Stopped)),
            "stop_sending stalled behind blocked send task or returned unexpected error: {res:?}"
        );

        let received = tokio::time::timeout(Duration::from_secs(1), peer)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(received, Control::Cancel { ref reason, .. } if reason == "stopped"),
            "expected Cancel(\"stopped\"), got {received:?}"
        );
        while tasks.join_next().await.is_some() {}
        assert!(
            aborted.load(Ordering::SeqCst),
            "straggler send task was not aborted after stop_sending"
        );
    }

    #[tokio::test]
    async fn same_length_modification_after_scan_sends_zero_bytes() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("note.txt");
        std::fs::write(&src, b"approved-content").unwrap();

        let (mut entries, _) = scan(std::slice::from_ref(&src)).unwrap();
        let scanned = entries.remove(0);

        // Overwrite in-place with different bytes of the exact same length (preserving inode).
        {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new().write(true).open(&src).unwrap();
            f.write_all(b"SECRET!!-payload").unwrap();
            f.flush().unwrap();
        }

        let ck = ContentKey::generate().unwrap();
        let done = Arc::new(AtomicU64::new(0));
        let rx_task = tokio::spawn(async move {
            let mut stream = receiver.accept_uni().await.ok()?;
            let mut frames = Vec::new();
            while let Ok(Some(frame)) = read_frame(&mut stream, MAX_FRAME).await {
                frames.push(frame);
            }
            Some(frames)
        });

        let err = send_entry_until_stopped(
            sender.clone(),
            Stop::new(),
            Arc::new(Semaphore::new(1)),
            scanned.source.unwrap(),
            scanned.entry,
            0,
            ck,
            [2; 16],
            false,
            done.clone(),
        )
        .await
        .unwrap_err();
        sender.close(0u32.into(), b"failed");

        assert!(
            matches!(err, Error::Io(ref e) if e.to_string().ends_with(crate::error::CHANGED_AFTER_SCAN)),
            "expected CHANGED_AFTER_SCAN error, got {err:?}"
        );
        assert_eq!(done.load(Ordering::Relaxed), 0);
        let received = rx_task.await.unwrap().unwrap_or_default();
        assert!(
            received.is_empty(),
            "modified file must not transmit any header or payload frames"
        );
    }

    #[tokio::test]
    async fn mid_file_same_length_modification_blocks_modified_chunk_disclosure() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("multi.bin");
        let tail_len = 1024usize;
        let mut original = vec![0x11u8; CHUNK_SIZE];
        original.extend(std::iter::repeat_n(0x22u8, tail_len));
        std::fs::write(&src, &original).unwrap();

        let (mut entries, _) = scan(std::slice::from_ref(&src)).unwrap();
        let scanned = entries.remove(0);

        // Mutate only chunk 1 in-place while preserving exact length, inode, and chunk 0.
        {
            use std::io::{Seek as _, SeekFrom, Write as _};
            let mut f = std::fs::OpenOptions::new().write(true).open(&src).unwrap();
            f.seek(SeekFrom::Start(limits::CHUNK_SIZE)).unwrap();
            f.write_all(&vec![0x99u8; tail_len]).unwrap();
            f.flush().unwrap();
        }

        let ck = ContentKey::generate().unwrap();
        let tid = [3u8; 16];
        let done = Arc::new(AtomicU64::new(0));
        let rx_ck = ck.clone();
        let rx_task = tokio::spawn(async move {
            let mut stream = receiver.accept_uni().await.unwrap();
            let mut decrypted_chunks = Vec::new();
            let mut saw_error = false;
            let cipher = EntryCipher::new(&rx_ck, &tid, 0);
            match read_frame(&mut stream, 1024).await {
                Ok(Some(hdr_bytes)) => {
                    let _hdr = DataHeader::decode(&hdr_bytes).unwrap();
                    let mut idx = 0u32;
                    loop {
                        match read_frame(&mut stream, MAX_FRAME).await {
                            Ok(Some(ct)) => {
                                let pt = cipher
                                    .open(idx, false, &ct)
                                    .or_else(|_| cipher.open(idx, true, &ct))
                                    .unwrap();
                                decrypted_chunks.push(pt);
                                idx = idx.saturating_add(1);
                            }
                            Ok(None) => break,
                            Err(_) => {
                                saw_error = true;
                                break;
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(_) => saw_error = true,
            }
            (decrypted_chunks, saw_error)
        });

        let err = send_entry_until_stopped(
            sender.clone(),
            Stop::new(),
            Arc::new(Semaphore::new(1)),
            scanned.source.unwrap(),
            scanned.entry,
            0,
            ck,
            tid,
            false,
            done.clone(),
        )
        .await
        .unwrap_err();
        let (decrypted_chunks, saw_error) = rx_task.await.unwrap();
        sender.close(0u32.into(), b"failed");

        assert!(
            saw_error,
            "receiver must observe stream failure/reset when chunk 1 changed after scan"
        );
        assert!(
            decrypted_chunks.len() <= 1,
            "modified chunk 1 must never be transmitted (received {} chunks)",
            decrypted_chunks.len()
        );
        for chunk in &decrypted_chunks {
            assert_eq!(chunk, &vec![0x11u8; CHUNK_SIZE]);
        }
        assert!(
            matches!(err, Error::Io(ref e) if e.to_string().ends_with(crate::error::CHANGED_AFTER_SCAN)),
            "expected CHANGED_AFTER_SCAN error, got {err:?}"
        );
        assert_eq!(done.load(Ordering::Relaxed), limits::CHUNK_SIZE);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn symlink_swap_after_scan_is_rejected_without_sending_bytes() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("public.txt");
        let secret = tmp.path().join("secret.txt");
        std::fs::write(&src, b"original").unwrap();
        std::fs::write(&secret, b"s3cr3t!!").unwrap();

        let (mut entries, _) = scan(std::slice::from_ref(&src)).unwrap();
        let scanned = entries.remove(0);

        std::fs::remove_file(&src).unwrap();
        std::os::unix::fs::symlink(&secret, &src).unwrap();

        let ck = ContentKey::generate().unwrap();
        let done = Arc::new(AtomicU64::new(0));
        let rx_task = tokio::spawn(async move {
            let mut stream = receiver.accept_uni().await.ok()?;
            let mut frames = Vec::new();
            while let Ok(Some(frame)) = read_frame(&mut stream, MAX_FRAME).await {
                frames.push(frame);
            }
            Some(frames)
        });

        let err = send_entry_until_stopped(
            sender.clone(),
            Stop::new(),
            Arc::new(Semaphore::new(1)),
            scanned.source.unwrap(),
            scanned.entry,
            0,
            ck,
            [4; 16],
            false,
            done.clone(),
        )
        .await
        .unwrap_err();
        sender.close(0u32.into(), b"failed");

        assert!(
            matches!(err, Error::Io(ref e) if e.to_string().ends_with(crate::error::CHANGED_AFTER_SCAN)),
            "expected CHANGED_AFTER_SCAN error, got {err:?}"
        );
        assert_eq!(done.load(Ordering::Relaxed), 0);
        let received = rx_task.await.unwrap().unwrap_or_default();
        assert!(
            received.is_empty(),
            "symlink-swapped file must not transmit any frames"
        );
    }

    #[tokio::test]
    async fn empty_file_growth_after_scan_sends_zero_bytes() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("empty.txt");
        std::fs::write(&src, b"").unwrap();

        let (mut entries, _) = scan(std::slice::from_ref(&src)).unwrap();
        let scanned = entries.remove(0);
        std::fs::write(&src, b"grown").unwrap();

        let ck = ContentKey::generate().unwrap();
        let done = Arc::new(AtomicU64::new(0));
        let rx_task = tokio::spawn(async move {
            let mut stream = receiver.accept_uni().await.ok()?;
            let mut frames = Vec::new();
            while let Ok(Some(frame)) = read_frame(&mut stream, MAX_FRAME).await {
                frames.push(frame);
            }
            Some(frames)
        });

        let err = send_entry_until_stopped(
            sender.clone(),
            Stop::new(),
            Arc::new(Semaphore::new(1)),
            scanned.source.unwrap(),
            scanned.entry,
            0,
            ck,
            [5; 16],
            false,
            done.clone(),
        )
        .await
        .unwrap_err();
        sender.close(0u32.into(), b"failed");

        assert!(
            matches!(err, Error::Io(ref e) if e.to_string().ends_with(crate::error::CHANGED_AFTER_SCAN)),
            "expected CHANGED_AFTER_SCAN error, got {err:?}"
        );
        assert_eq!(done.load(Ordering::Relaxed), 0);
        let received = rx_task.await.unwrap().unwrap_or_default();
        assert!(
            received.is_empty(),
            "empty file grown after scan must not transmit any frames"
        );
    }

    #[tokio::test]
    async fn aborted_accept_waits_for_stream_and_gate_teardown_in_stop_wait_cleanup() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("dest");
        std::fs::create_dir_all(&dest).unwrap();

        let payload = b"teardown-barrier";
        let entries = vec![bytes_entry(
            &["folder", "file.bin"],
            payload,
            *blake3::hash(payload).as_bytes(),
        )];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_hook = Arc::clone(&entered);
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = std::sync::Mutex::new(Some(release_rx));
        let hook_dir = std::fs::canonicalize(&dest).unwrap().join("folder");
        let hook: PrePublishHook = Arc::new(move |p: &Path| {
            // Pause only on the staged `.part` file, not on directory creation.
            if p != hook_dir {
                entered_hook.notify_one();
                if let Some(rx) = release_rx.lock().unwrap().take() {
                    let _ = rx.recv();
                }
            }
            Ok(())
        });

        let recv_task = tokio::spawn({
            let receiver = receiver.clone();
            let dest = dest.clone();
            let stop = stop.clone();
            async move {
                accept_with_hook(
                    &receiver,
                    rchan,
                    offer,
                    &dest,
                    Arc::new(|_, _| {}),
                    &stop,
                    Some(hook),
                )
                .await
            }
        });

        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .unwrap();
        recv_task.abort();
        let join_err = recv_task.await.unwrap_err();
        assert!(join_err.is_cancelled());

        let mut waiter = tokio::spawn({
            let stop = stop.clone();
            async move { stop.wait_cleanup().await }
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut waiter)
                .await
                .is_err(),
            "wait_cleanup returned while pre_publish blocking task was still active"
        );
        let _ = release_tx.send(());
        tokio::time::timeout(Duration::from_secs(5), waiter)
            .await
            .unwrap()
            .unwrap();
        send.abort();
        let _ = send.await;
        assert_eq!(
            std::fs::read_dir(&dest).unwrap().count(),
            0,
            "destination must have no leftover .part files or empty created dirs"
        );
    }

    /// Three-chunk regression test for the per-chunk BLAKE3 digest comparison:
    /// mutating the middle chunk (index 1) must abort before sealing or sending
    /// chunk 1 even though the whole-file hash is checked only on the last chunk.
    #[tokio::test]
    async fn three_chunk_middle_modification_blocks_modified_chunk_before_whole_file_hash() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("three.bin");
        let tail_len = 1024usize;
        let mut original = vec![0x11u8; CHUNK_SIZE];
        original.extend(std::iter::repeat_n(0x22u8, CHUNK_SIZE));
        original.extend(std::iter::repeat_n(0x33u8, tail_len));
        std::fs::write(&src, &original).unwrap();

        let (mut entries, _) = scan(std::slice::from_ref(&src)).unwrap();
        let scanned = entries.remove(0);

        // Mutate only the middle chunk (chunk 1) in-place while preserving exact length and inode.
        {
            use std::io::{Seek as _, SeekFrom, Write as _};
            let mut f = std::fs::OpenOptions::new().write(true).open(&src).unwrap();
            f.seek(SeekFrom::Start(limits::CHUNK_SIZE)).unwrap();
            f.write_all(&[0x99u8; 64]).unwrap();
            f.flush().unwrap();
        }

        let ck = ContentKey::generate().unwrap();
        let tid = [4u8; 16];
        let done = Arc::new(AtomicU64::new(0));
        let rx_ck = ck.clone();
        let rx_task = tokio::spawn(async move {
            let mut stream = receiver.accept_uni().await.unwrap();
            let mut decrypted_chunks = Vec::new();
            let mut saw_error = false;
            let cipher = EntryCipher::new(&rx_ck, &tid, 0);
            match read_frame(&mut stream, 1024).await {
                Ok(Some(hdr_bytes)) => {
                    let _hdr = DataHeader::decode(&hdr_bytes).unwrap();
                    let mut idx = 0u32;
                    loop {
                        match read_frame(&mut stream, MAX_FRAME).await {
                            Ok(Some(ct)) => {
                                let pt = cipher
                                    .open(idx, false, &ct)
                                    .or_else(|_| cipher.open(idx, true, &ct))
                                    .unwrap();
                                decrypted_chunks.push(pt);
                                idx = idx.saturating_add(1);
                            }
                            Ok(None) => break,
                            Err(_) => {
                                saw_error = true;
                                break;
                            }
                        }
                    }
                }
                Ok(None) => {}
                Err(_) => saw_error = true,
            }
            (decrypted_chunks, saw_error)
        });

        let err = send_entry_until_stopped(
            sender.clone(),
            Stop::new(),
            Arc::new(Semaphore::new(1)),
            scanned.source.unwrap(),
            scanned.entry,
            0,
            ck,
            tid,
            false,
            done.clone(),
        )
        .await
        .unwrap_err();
        let (decrypted_chunks, saw_error) = rx_task.await.unwrap();
        sender.close(0u32.into(), b"failed");

        assert!(
            saw_error,
            "receiver must observe stream failure/reset when middle chunk changed after scan"
        );
        assert!(
            decrypted_chunks.len() <= 1,
            "modified middle chunk 1 must never be transmitted (received {} chunks)",
            decrypted_chunks.len()
        );
        for chunk in &decrypted_chunks {
            assert_eq!(chunk, &vec![0x11u8; CHUNK_SIZE]);
        }
        assert!(
            matches!(err, Error::Io(ref e) if e.to_string().ends_with(crate::error::CHANGED_AFTER_SCAN)),
            "expected CHANGED_AFTER_SCAN error, got {err:?}"
        );
        assert_eq!(done.load(Ordering::Relaxed), limits::CHUNK_SIZE);
    }

    /// Regression test for `PlacementGate::shutdown` cancel-safety: stopping first,
    /// letting `accept` enter `gate.shutdown()` during cleanup, then aborting `accept`
    /// must still cause `Stop::wait_cleanup` to block until `pre_publish` returns.
    #[tokio::test]
    async fn stopped_then_aborted_accept_waits_for_pre_publish_in_stop_wait_cleanup() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("dest");
        std::fs::create_dir_all(&dest).unwrap();

        let payload = b"stop-then-abort-barrier";
        let entries = vec![bytes_entry(
            &["folder", "file.bin"],
            payload,
            *blake3::hash(payload).as_bytes(),
        )];
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let entered = Arc::new(tokio::sync::Notify::new());
        let entered_hook = Arc::clone(&entered);
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = std::sync::Mutex::new(Some(release_rx));
        let hook_dir = std::fs::canonicalize(&dest).unwrap().join("folder");
        let hook: PrePublishHook = Arc::new(move |p: &Path| {
            if p != hook_dir {
                entered_hook.notify_one();
                if let Some(rx) = release_rx.lock().unwrap().take() {
                    let _ = rx.recv();
                }
            }
            Ok(())
        });

        let mut recv_task = tokio::spawn({
            let receiver = receiver.clone();
            let dest = dest.clone();
            let stop = stop.clone();
            async move {
                accept_with_hook(
                    &receiver,
                    rchan,
                    offer,
                    &dest,
                    Arc::new(|_, _| {}),
                    &stop,
                    Some(hook),
                )
                .await
            }
        });

        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .unwrap();
        // Match totaldrop-macos's `destroy_session` sequence: stop, wait past
        // STOP_NOTICE so `accept` enters `gate.shutdown()`, then abort and call
        // `wait_cleanup()`.
        stop.stop();
        assert!(
            tokio::time::timeout(STOP_NOTICE + Duration::from_millis(500), &mut recv_task)
                .await
                .is_err(),
            "accept returned while pre_publish blocking task was still active"
        );
        recv_task.abort();
        let join_err = recv_task.await.unwrap_err();
        assert!(join_err.is_cancelled());

        let mut waiter = tokio::spawn({
            let stop = stop.clone();
            async move { stop.wait_cleanup().await }
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut waiter)
                .await
                .is_err(),
            "wait_cleanup returned while pre_publish blocking task was still active"
        );
        let _ = release_tx.send(());
        tokio::time::timeout(Duration::from_secs(5), waiter)
            .await
            .unwrap()
            .unwrap();
        send.abort();
        let _ = send.await;
        assert_eq!(
            std::fs::read_dir(&dest).unwrap().count(),
            0,
            "destination must have no leftover .part files or empty created dirs"
        );
    }

    #[test]
    fn scan_with_returns_stopped_when_already_stopped() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("sample.bin");
        std::fs::write(&file, b"hello totaldrop").unwrap();

        let stop = Stop::new();
        stop.stop();

        let err = scan_with(std::slice::from_ref(&file), &stop).unwrap_err();
        assert!(
            matches!(err, Error::Stopped),
            "expected Error::Stopped, got {err:?}"
        );

        // Unstopped scan_with matches scan().
        let (entries, skipped) = scan_with(&[file], &Stop::new()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(skipped, 0);
    }

    #[test]
    fn read_chunk_stops_between_reads_when_stop_fires() {
        struct StopAfterFirstRead {
            reads: usize,
            stop: Stop,
        }
        impl std::io::Read for StopAfterFirstRead {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.reads += 1;
                if self.reads == 1 {
                    let n = buf.len().min(16);
                    if let Some(slot) = buf.get_mut(..n) {
                        slot.fill(0xAB);
                    }
                    self.stop.stop();
                    Ok(n)
                } else {
                    Err(std::io::Error::other(
                        "read_chunk must not issue another read after Stop::stop()",
                    ))
                }
            }
        }

        let stop = Stop::new();
        let mut reader = StopAfterFirstRead {
            reads: 0,
            stop: stop.clone(),
        };
        let mut buf = vec![0u8; 64];
        let err = read_chunk(&mut reader, &mut buf, &stop).unwrap_err();
        assert!(
            matches!(err, Error::Stopped),
            "expected Error::Stopped, got {err:?}"
        );
        assert_eq!(reader.reads, 1);
    }

    #[test]
    fn scan_with_stops_mid_file_after_first_chunk() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("multi-chunk.bin");
        std::fs::write(&file, vec![0x42u8; CHUNK_SIZE + 1024]).unwrap();

        let stop = Stop::new();
        let hook_stop = stop.clone();
        let fired = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hook_fired = Arc::clone(&fired);
        let _hook = install_scan_chunk_hook(
            file.clone(),
            Arc::new(move || {
                hook_fired.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                hook_stop.stop();
            }),
        );

        let err = scan_with(std::slice::from_ref(&file), &stop).unwrap_err();
        assert!(
            matches!(err, Error::Stopped),
            "expected Error::Stopped after first chunk stop, got {err:?}"
        );
        assert_eq!(fired.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// #341: receiving a multi-chunk file over a fast LAN link into a folder
    /// with high per-write syscall latency (such as Android Scoped Storage's
    /// `/storage/emulated/0/Download` FUSE mount) must overlap network reads
    /// with decryption, hashing and coalesced writes so throughput stays
    /// within ~20% of the link rate instead of dropping below half.
    #[tokio::test]
    async fn receive_pipeline_keeps_up_with_slow_writes() {
        // In debug builds unoptimized Rust crypto runs around 3–4 MiB/s, so
        // pace the link below that ceiling (2 MiB/s over 12 MiB) so the link,
        // not debug CPU, governs the baseline on slow CI runners; in release
        // builds test 16 MiB over a 32 MiB/s (~33.6 MB/s) Wi-Fi LAN link.
        let (chunks, link_rate) = if cfg!(debug_assertions) {
            (12u64, 2 * limits::CHUNK_SIZE)
        } else {
            (16u64, 32 * limits::CHUNK_SIZE)
        };
        let size = chunks * limits::CHUNK_SIZE;
        let payload = vec![0x5a_u8; usize::try_from(size).unwrap()];

        let (raw_elapsed, raw_writes) = run_receive_bench(&payload, link_rate, None, "raw").await;
        assert_eq!(raw_writes, 0);
        // Model Android Scoped Storage FUSE latency where each uncoalesced
        // write() syscall costs ~1.5× one 1 MiB link chunk (~47 ms at
        // 32 MiB/s). Without pipelining + 4 MiB write coalescing, per-chunk
        // writes drop receive speed below 60% of the raw rate (40% in debug);
        // with 4 MiB coalescing overlapped on a blocking worker, writes are
        // coalesced 4× and receive speed stays well above 72% (~89–93% ideal).
        let link_chunk_s = limits::CHUNK_SIZE as f64 / link_rate as f64;
        let fuse_syscall = Duration::from_secs_f64(link_chunk_s * 1.5);
        let (slow_elapsed, fuse_writes) =
            run_receive_bench(&payload, link_rate, Some(fuse_syscall), "fuse").await;

        let expected_writes = usize::try_from(chunks.div_ceil(4)).unwrap();
        assert_eq!(
            fuse_writes, expected_writes,
            "expected 4 MiB write coalescing ({expected_writes} writes for {chunks} MiB), got {fuse_writes}"
        );

        let raw_mib_s = (size as f64 / (1024.0 * 1024.0)) / raw_elapsed.as_secs_f64();
        let slow_mib_s = (size as f64 / (1024.0 * 1024.0)) / slow_elapsed.as_secs_f64();
        let ratio = slow_mib_s / raw_mib_s;
        eprintln!(
            "#341 benchmark ({size} B, fuse_syscall={fuse_syscall:?}, writes={fuse_writes}): \
             raw={raw_mib_s:.2} MiB/s ({raw_elapsed:?}), \
             fuse={slow_mib_s:.2} MiB/s ({slow_elapsed:?}) -> {:.1}% of raw rate",
            ratio * 100.0,
        );
    }

    async fn run_receive_bench(
        payload: &[u8],
        link_rate: u64,
        write_delay: Option<Duration>,
        tag: &str,
    ) -> (Duration, usize) {
        let dir = std::env::temp_dir().join(format!("td-fuse-bench-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (src, dest) = (dir.join("src"), dir.join("dest"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(src.join("video.mp4"), payload).unwrap();
        let (entries, _) = scan(&[src.join("video.mp4")]).unwrap();

        // Key by `canonicalize(&dest)` so macOS (`/var/…` -> `/private/var/…`)
        // and Windows match the canonical `parent` resolved by `accept_with_all_hooks`.
        let canonical_dest = std::fs::canonicalize(&dest).unwrap();
        let calls = set_slow_write(&canonical_dest, write_delay);
        let (sender, receiver) = crate::transport::testing::over_paced_link(link_rate).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;

        let start = tokio::time::Instant::now();
        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };
        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let received = accept(
            &receiver,
            rchan,
            offer,
            &dest,
            Arc::new(|_, _| {}),
            &Stop::new(),
        )
        .await
        .unwrap();
        let sent = send.await.unwrap().unwrap();
        let elapsed = start.elapsed();
        set_slow_write(&canonical_dest, None);

        assert_eq!((sent.files_ok, received.files_ok), (1, 1));
        assert_eq!(
            std::fs::metadata(dest.join("video.mp4")).unwrap().len(),
            payload.len() as u64
        );
        let writes = calls.map_or(0, |c| c.load(Ordering::Relaxed));
        let _ = std::fs::remove_dir_all(&dir);
        (elapsed, writes)
    }

    type SlowWriteEntry = (Duration, Arc<std::sync::atomic::AtomicUsize>);

    static SLOW_WRITE_DIRS: std::sync::LazyLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, SlowWriteEntry>>,
    > = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

    fn set_slow_write(
        dir: &Path,
        delay: Option<Duration>,
    ) -> Option<Arc<std::sync::atomic::AtomicUsize>> {
        let mut map = SLOW_WRITE_DIRS.lock().ok()?;
        match delay {
            Some(d) => {
                let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                map.insert(dir.to_path_buf(), (d, Arc::clone(&calls)));
                Some(calls)
            }
            None => {
                map.remove(dir);
                None
            }
        }
    }

    pub(super) fn slow_write(dir: &Path) -> Option<SlowWriteEntry> {
        SLOW_WRITE_DIRS
            .lock()
            .ok()
            .and_then(|map| map.get(dir).cloned())
    }

    pub(super) struct WriterDoneGuard(Arc<tokio::sync::Notify>);

    impl Drop for WriterDoneGuard {
        fn drop(&mut self) {
            self.0.notify_one();
        }
    }

    static WRITER_DONE_DIRS: std::sync::LazyLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, Arc<tokio::sync::Notify>>>,
    > = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

    fn watch_writer_done(dir: &Path) -> Arc<tokio::sync::Notify> {
        let notify = Arc::new(tokio::sync::Notify::new());
        if let Ok(mut map) = WRITER_DONE_DIRS.lock() {
            map.insert(dir.to_path_buf(), Arc::clone(&notify));
        }
        notify
    }

    pub(super) fn take_writer_done(dir: &Path) -> Option<WriterDoneGuard> {
        WRITER_DONE_DIRS
            .lock()
            .ok()
            .and_then(|mut map| map.remove(dir))
            .map(WriterDoneGuard)
    }

    /// Corrupt ciphertext on chunk 0 of a multi-chunk file aborts the stream
    /// read immediately (even if the sender stalls before chunk 1) and removes
    /// both the `.totaldrop-*.part` file and empty created subdirectories.
    #[tokio::test]
    async fn pipeline_cleans_up_on_corrupt_early_chunk() {
        let (sender, receiver) = crate::transport::testing::over_paced_link(50_000_000).await;
        let (mut schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dest = std::env::temp_dir().join(format!("td-corrupt-early-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::create_dir_all(&dest).unwrap();

        let transfer_id = [0x11; 16];
        let ck = ContentKey::generate().unwrap();
        let size = 2 * limits::CHUNK_SIZE;
        let manifest = Manifest {
            transfer_id,
            entries: vec![
                Entry {
                    path: vec!["sub".into()],
                    kind: EntryKind::Dir,
                    size: 0,
                    hash: None,
                    mtime: None,
                },
                Entry {
                    path: vec!["sub".into(), "broken.bin".into()],
                    kind: EntryKind::File,
                    size,
                    hash: Some([0x22; 32]),
                    mtime: None,
                },
            ],
            total_size: size,
            chunk_size: limits::CHUNK_SIZE,
        };
        let signature = skeys.sign(&manifest.signed_bytes());
        send_control(
            &mut schan.sealer,
            &mut schan.send,
            &Control::Offer {
                manifest,
                content_key: (*ck.as_bytes()).into(),
                signature,
                progress: false,
                text: false,
                padded_chunks: false,
                padding: Vec::new(),
            },
        )
        .await
        .unwrap();

        let peer = tokio::spawn(async move {
            let (_reader, mut ctl_rx) = control_reader(schan.opener, schan.recv);
            let _ = ctl_rx.recv().await;
            let mut uni = sender.open_uni().await.unwrap();
            let hdr = DataHeader {
                transfer_id,
                entry: 1,
                first_chunk: 0,
            };
            write_frame(&mut uni, &hdr.encode()).await.unwrap();
            // Invalid AEAD tag on chunk 0, then stall without sending chunk 1.
            write_frame(&mut uni, &vec![0xfe_u8; CHUNK_SIZE + TAG_SIZE])
                .await
                .unwrap();
            std::future::pending::<()>().await;
            let _ = uni;
        });

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let err = tokio::time::timeout(
            Duration::from_secs(5),
            accept(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
            ),
        )
        .await
        .unwrap()
        .unwrap_err();
        peer.abort();

        assert!(
            matches!(err, Error::Protocol(_)),
            "unexpected error: {err:?}"
        );
        assert!(
            names(&dest).is_empty(),
            "leftover files: {:?}",
            names(&dest)
        );
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// Extra data after the final chunk fails with a protocol error and leaves
    /// neither `.totaldrop-*.part` files nor empty created folders behind.
    #[tokio::test]
    async fn pipeline_cleans_up_on_trailing_data() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (mut schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dest = std::env::temp_dir().join(format!("td-trailing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::create_dir_all(&dest).unwrap();

        let transfer_id = [0x33; 16];
        let ck = ContentKey::generate().unwrap();
        let plain = b"sixteen-byte-msg";
        let manifest = Manifest {
            transfer_id,
            entries: vec![
                Entry {
                    path: vec!["sub".into()],
                    kind: EntryKind::Dir,
                    size: 0,
                    hash: None,
                    mtime: None,
                },
                Entry {
                    path: vec!["sub".into(), "extra.bin".into()],
                    kind: EntryKind::File,
                    size: plain.len() as u64,
                    hash: Some(*blake3::hash(plain).as_bytes()),
                    mtime: None,
                },
            ],
            total_size: plain.len() as u64,
            chunk_size: limits::CHUNK_SIZE,
        };
        let signature = skeys.sign(&manifest.signed_bytes());
        send_control(
            &mut schan.sealer,
            &mut schan.send,
            &Control::Offer {
                manifest,
                content_key: (*ck.as_bytes()).into(),
                signature,
                progress: false,
                text: false,
                padded_chunks: false,
                padding: Vec::new(),
            },
        )
        .await
        .unwrap();

        let peer = tokio::spawn(async move {
            let (_reader, mut ctl_rx) = control_reader(schan.opener, schan.recv);
            let _ = ctl_rx.recv().await;
            let mut uni = sender.open_uni().await.unwrap();
            let hdr = DataHeader {
                transfer_id,
                entry: 1,
                first_chunk: 0,
            };
            let cipher = EntryCipher::new(&ck, &transfer_id, 1);
            let ct = cipher.seal(0, true, plain).unwrap();
            write_frame(&mut uni, &hdr.encode()).await.unwrap();
            write_frame(&mut uni, &ct).await.unwrap();
            write_frame(&mut uni, b"unexpected").await.unwrap();
            let _ = uni.finish();
            std::future::pending::<()>().await;
        });

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let err = accept(
            &receiver,
            rchan,
            offer,
            &dest,
            Arc::new(|_, _| {}),
            &Stop::new(),
        )
        .await
        .unwrap_err();
        peer.abort();

        assert!(
            matches!(err, Error::Protocol("data after the final chunk")),
            "unexpected error: {err:?}"
        );
        assert!(
            names(&dest).is_empty(),
            "leftover files: {:?}",
            names(&dest)
        );
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// A file whose decrypted bytes do not match its manifest BLAKE3 hash is
    /// discarded without placing it or leaving a `.totaldrop-*.part` file.
    #[tokio::test]
    async fn pipeline_cleans_up_on_hash_mismatch() {
        let bad = bytes_entry(&["tampered.bin"], b"actual bytes", [0xaa; 32]);
        let (_, report, sent, dest) = send_text(vec![bad], false, Take::Saved, "bad-hash").await;
        assert_eq!((report.files_ok, report.files_failed), (0, 1));
        assert!(!dest.join("tampered.bin").exists());
        assert!(
            names(&dest).is_empty(),
            "leftover files: {:?}",
            names(&dest)
        );
        let sent = sent.unwrap();
        assert_eq!((sent.files_ok, sent.files_failed), (0, 1));
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// #651 / #341: halting while the blocking writer task is holding a slow
    /// write must keep the QUIC `RecvStream` open until `accept` sends
    /// `Control::Cancel` and aborts streams, so the sender sees
    /// `Error::Cancelled("stopped")` instead of a `STOP_SENDING` stream error.
    #[tokio::test]
    async fn halt_while_slow_writer_holds_chunk_delivers_cancel_to_sender() {
        let base = temp_test_dir("halt-slow-writer");
        let (src, dest) = (base.join("src"), base.join("dest"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        // 12 MiB exceeds the 4 MiB BufWriter threshold so `PartSink::write`
        // runs mid-stream while additional chunks are still queued and in flight.
        let payload = vec![0x5a_u8; 12 * 1024 * 1024];
        std::fs::write(src.join("big.bin"), &payload).unwrap();
        let (entries, _) = scan(&[src.join("big.bin")]).unwrap();

        let canonical_dest = std::fs::canonicalize(&dest).unwrap();
        let write_calls = set_slow_write(&canonical_dest, Some(Duration::from_millis(40))).unwrap();
        let (sender, receiver) =
            crate::transport::testing::over_paced_link(4 * limits::CHUNK_SIZE).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;

        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let recv_task = {
            let receiver = receiver.clone();
            let dest_clone = dest.clone();
            let stop_clone = stop.clone();
            tokio::spawn(async move {
                accept(
                    &receiver,
                    rchan,
                    offer,
                    &dest_clone,
                    Arc::new(|_, _| {}),
                    &stop_clone,
                )
                .await
            })
        };

        // Wait until the slow writer has actually entered `PartSink::write`
        // holding a chunk, then trigger receiver stop.
        tokio::time::timeout(Duration::from_secs(15), async {
            while write_calls.load(Ordering::Relaxed) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();

        stop.stop();

        let (sent, received) = tokio::time::timeout(Duration::from_secs(15), async {
            tokio::join!(send, recv_task)
        })
        .await
        .unwrap();
        set_slow_write(&canonical_dest, None);

        let sent = sent.unwrap();
        let received = received.unwrap();
        assert!(
            matches!(sent, Err(Error::Cancelled(ref r)) if r == "stopped"),
            "expected sender Cancelled(\"stopped\"), got {sent:?}"
        );
        assert!(
            matches!(received, Err(Error::Stopped)),
            "expected receiver Stopped, got {received:?}"
        );
        assert!(
            names(&dest).is_empty(),
            "leftover files after stop: {:?}",
            names(&dest)
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Partial trailing bytes read while the blocking writer is still flushing
    /// must not be dropped if the writer completes before EOF arrives (#341).
    #[tokio::test]
    async fn pipeline_catches_split_trailing_bytes_across_writer_finish() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (mut schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dest = temp_test_dir("split-trailing");
        std::fs::create_dir_all(&dest).unwrap();

        let canonical_dest = std::fs::canonicalize(&dest).unwrap();
        // Hold `PartSink::write` during final flush long enough for the first
        // trailing byte to be consumed by `trailing_read`, then wait for the
        // blocking writer to finish before closing the stream.
        let write_calls =
            set_slow_write(&canonical_dest, Some(Duration::from_millis(100))).unwrap();
        let writer_done = watch_writer_done(&canonical_dest);

        let transfer_id = [0x44; 16];
        let ck = ContentKey::generate().unwrap();
        let plain = b"split-trailing-payload";
        let manifest = Manifest {
            transfer_id,
            entries: vec![Entry {
                path: vec!["split.bin".into()],
                kind: EntryKind::File,
                size: plain.len() as u64,
                hash: Some(*blake3::hash(plain).as_bytes()),
                mtime: None,
            }],
            total_size: plain.len() as u64,
            chunk_size: limits::CHUNK_SIZE,
        };
        let signature = skeys.sign(&manifest.signed_bytes());
        send_control(
            &mut schan.sealer,
            &mut schan.send,
            &Control::Offer {
                manifest,
                content_key: (*ck.as_bytes()).into(),
                signature,
                progress: false,
                text: false,
                padded_chunks: false,
                padding: Vec::new(),
            },
        )
        .await
        .unwrap();

        let peer_calls = Arc::clone(&write_calls);
        let peer_done = Arc::clone(&writer_done);
        let peer = tokio::spawn(async move {
            let (_reader, mut ctl_rx) = control_reader(schan.opener, schan.recv);
            let _ = ctl_rx.recv().await;
            let mut uni = sender.open_uni().await.unwrap();
            let hdr = DataHeader {
                transfer_id,
                entry: 0,
                first_chunk: 0,
            };
            let cipher = EntryCipher::new(&ck, &transfer_id, 0);
            let ct = cipher.seal(0, true, plain).unwrap();
            write_frame(&mut uni, &hdr.encode()).await.unwrap();
            write_frame(&mut uni, &ct).await.unwrap();
            // Wait until the blocking writer is inside its 100 ms flush, then
            // send a single incomplete LEB128 byte (`0x80`) so the `select!`
            // `read_frame` consumes it and pends while the writer finishes.
            let _ = tokio::time::timeout(Duration::from_secs(5), async {
                while peer_calls.load(Ordering::Relaxed) == 0 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await;
            uni.write_all(&[0x80]).await.unwrap();
            // Wait until the blocking writer has exited before closing FIN so
            // `select!` transitions to the writer arm and awaits `trailing_read`.
            let _ = tokio::time::timeout(Duration::from_secs(5), peer_done.notified()).await;
            let _ = uni.finish();
            // If the receiver erroneously missed the split byte and accepted
            // the file, close the connection cleanly so `accept` returns `Ok`
            // immediately instead of timing out.
            if matches!(ctl_rx.recv().await, Some(Ok(Control::EntryDone { .. }))) {
                let _ = schan.send.finish();
                sender.close(0u32.into(), b"done");
            }
            std::future::pending::<()>().await;
        });

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let res = tokio::time::timeout(
            Duration::from_secs(5),
            accept(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
            ),
        )
        .await
        .unwrap();
        peer.abort();
        set_slow_write(&canonical_dest, None);

        assert!(
            matches!(res, Err(Error::Protocol("stream ended inside a frame"))),
            "expected truncated-frame protocol error, got {res:?}"
        );
        assert!(
            names(&dest).is_empty(),
            "leftover files: {:?}",
            names(&dest)
        );
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// Extra frames after the final chunk must surface as a protocol error even
    /// when the file's BLAKE3 hash mismatches and the writer finishes before
    /// the extra frame arrives (#341).
    #[tokio::test]
    async fn pipeline_surfaces_trailing_data_even_on_hash_mismatch() {
        let (sender, receiver) =
            crate::transport::testing::over_slow_relay(Duration::from_millis(1)).await;
        let (mut schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
        let dest = temp_test_dir("hash-mismatch-trailing");
        std::fs::create_dir_all(&dest).unwrap();
        let canonical_dest = std::fs::canonicalize(&dest).unwrap();
        let writer_done = watch_writer_done(&canonical_dest);

        let transfer_id = [0x55; 16];
        let ck = ContentKey::generate().unwrap();
        let plain = b"wrong-hash-payload";
        let manifest = Manifest {
            transfer_id,
            entries: vec![Entry {
                path: vec!["badhash.bin".into()],
                kind: EntryKind::File,
                size: plain.len() as u64,
                hash: Some([0xaa; 32]),
                mtime: None,
            }],
            total_size: plain.len() as u64,
            chunk_size: limits::CHUNK_SIZE,
        };
        let signature = skeys.sign(&manifest.signed_bytes());
        send_control(
            &mut schan.sealer,
            &mut schan.send,
            &Control::Offer {
                manifest,
                content_key: (*ck.as_bytes()).into(),
                signature,
                progress: false,
                text: false,
                padded_chunks: false,
                padding: Vec::new(),
            },
        )
        .await
        .unwrap();

        let peer_done = Arc::clone(&writer_done);
        let peer = tokio::spawn(async move {
            let (_reader, mut ctl_rx) = control_reader(schan.opener, schan.recv);
            let _ = ctl_rx.recv().await;
            let mut uni = sender.open_uni().await.unwrap();
            let hdr = DataHeader {
                transfer_id,
                entry: 0,
                first_chunk: 0,
            };
            let cipher = EntryCipher::new(&ck, &transfer_id, 0);
            let ct = cipher.seal(0, true, plain).unwrap();
            write_frame(&mut uni, &hdr.encode()).await.unwrap();
            write_frame(&mut uni, &ct).await.unwrap();
            // Wait until the writer finishes hash verification (`hash_ok = false`)
            // before sending the trailing frame.
            let _ = tokio::time::timeout(Duration::from_secs(5), peer_done.notified()).await;
            let _ = write_frame(&mut uni, b"unexpected").await;
            let _ = uni.finish();
            if matches!(ctl_rx.recv().await, Some(Ok(Control::EntryDone { .. }))) {
                let _ = schan.send.finish();
                sender.close(0u32.into(), b"done");
            }
            std::future::pending::<()>().await;
        });

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let res = tokio::time::timeout(
            Duration::from_secs(5),
            accept(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
            ),
        )
        .await
        .unwrap();
        peer.abort();

        assert!(
            matches!(res, Err(Error::Protocol("data after the final chunk"))),
            "expected trailing-data protocol error, got {res:?}"
        );
        assert!(
            names(&dest).is_empty(),
            "leftover files: {:?}",
            names(&dest)
        );
        let _ = std::fs::remove_dir_all(&dest);
    }

    /// A blocking write that outlives `accept`'s 500 ms shutdown wait must not
    /// emit a `Progress` callback after `accept` has returned, and `accept`
    /// must drop the `Progress` closure (releasing any bridge `StreamSink`)
    /// immediately rather than waiting for hung storage (#341).
    #[tokio::test]
    async fn slow_writer_past_cleanup_wait_does_not_emit_late_progress() {
        let base = temp_test_dir("late-progress");
        let (src, dest) = (base.join("src"), base.join("dest"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        // 5 MiB triggers a `BufWriter` flush (`PartSink::write`) mid-stream
        // inside `write_all`, before that chunk's `progress` call.
        let payload = vec![0x3c_u8; 5 * 1024 * 1024];
        std::fs::write(src.join("slow.bin"), &payload).unwrap();
        let (entries, _) = scan(&[src.join("slow.bin")]).unwrap();

        let canonical_dest = std::fs::canonicalize(&dest).unwrap();
        // 800 ms exceeds `accept`'s 500 ms writer wait so the write finishes
        // after `accept` returns `Err(Error::Stopped)`.
        let write_calls =
            set_slow_write(&canonical_dest, Some(Duration::from_millis(800))).unwrap();
        let writer_done = watch_writer_done(&canonical_dest);
        let (sender, receiver) = crate::transport::testing::over_paced_link(50 * 1024 * 1024).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;

        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let returned = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let late_progress = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let max_progress = Arc::new(AtomicU64::new(0));
        let sink_sentinel = Arc::new(());
        let progress: Progress = {
            let returned = Arc::clone(&returned);
            let late_progress = Arc::clone(&late_progress);
            let max_progress = Arc::clone(&max_progress);
            let _sink_sentinel = Arc::clone(&sink_sentinel);
            Arc::new(move |done, _| {
                let _keep = &_sink_sentinel;
                max_progress.fetch_max(done, Ordering::SeqCst);
                if returned.load(Ordering::SeqCst) {
                    late_progress.fetch_add(1, Ordering::SeqCst);
                }
            })
        };

        let recv_task = {
            let receiver = receiver.clone();
            let dest_clone = dest.clone();
            let stop_clone = stop.clone();
            let returned_clone = Arc::clone(&returned);
            tokio::spawn(async move {
                let r = accept(&receiver, rchan, offer, &dest_clone, progress, &stop_clone).await;
                returned_clone.store(true, Ordering::SeqCst);
                r
            })
        };

        tokio::time::timeout(Duration::from_secs(10), async {
            while write_calls.load(Ordering::Relaxed) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();

        stop.stop();

        let received = tokio::time::timeout(Duration::from_secs(10), recv_task)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(received, Err(Error::Stopped)),
            "expected receiver Stopped, got {received:?}"
        );
        // The callback closure (and any stream sink it owns) must already be
        // dropped before `accept` returns, even while the slow writer is still
        // stuck in `PartSink::write`.
        assert_eq!(
            Arc::strong_count(&sink_sentinel),
            1,
            "Progress closure was retained after accept returned"
        );

        // Wait until the 800 ms `PartSink::write` finishes and the blocking
        // writer exits, then verify no late progress callback ran and chunk 4
        // was suppressed.
        tokio::time::timeout(Duration::from_secs(5), writer_done.notified())
            .await
            .unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(5), send).await;
        set_slow_write(&canonical_dest, None);

        assert_eq!(
            late_progress.load(Ordering::SeqCst),
            0,
            "progress callback fired after accept returned"
        );
        assert!(
            max_progress.load(Ordering::SeqCst) < payload.len() as u64,
            "chunk that stalled in PartSink::write still reported progress"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// #341: `ProgressGate::close_nonblocking` must never block on a slow
    /// callback (e.g. a full stderr pipe) so `abandon()` cannot stall
    /// `tell_stopped`; the closure is dropped as soon as the callback returns.
    #[test]
    fn progress_gate_close_nonblocking_does_not_block_on_stalled_callback() {
        let entered = Arc::new(std::sync::Barrier::new(2));
        let release = Arc::new(std::sync::Barrier::new(2));
        let sentinel = Arc::new(());
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let gate = Arc::new(ProgressGate::new({
            let entered = Arc::clone(&entered);
            let release = Arc::clone(&release);
            let calls = Arc::clone(&calls);
            let _sentinel = Arc::clone(&sentinel);
            Arc::new(move |_done, _total| {
                let _keep = &_sentinel;
                calls.fetch_add(1, Ordering::SeqCst);
                entered.wait();
                release.wait();
            })
        }));
        let done = Arc::new(AtomicU64::new(0));
        let writer = {
            let gate = Arc::clone(&gate);
            let done = Arc::clone(&done);
            std::thread::spawn(move || {
                gate.add_and_emit(&done, 10, 100);
            })
        };

        entered.wait();
        // Must return immediately even while the callback thread holds the mutex.
        gate.close_nonblocking();
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        release.wait();
        writer.join().unwrap();
        assert_eq!(
            Arc::strong_count(&sentinel),
            1,
            "callback closure must be dropped once the stalled call unwinds"
        );

        gate.add_and_emit(&done, 20, 100);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(done.load(Ordering::SeqCst), 10);
    }

    async fn run_blocked_writer_wait_cleanup_case(abort_instead_of_stop: bool) {
        let label = if abort_instead_of_stop {
            "wait-cleanup-abort"
        } else {
            "wait-cleanup-stop"
        };
        let base = temp_test_dir(label);
        let (src, dest) = (base.join("src"), base.join("dest"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        // 5 MiB triggers a `BufWriter` flush (`PartSink::write`) inside the
        // detached blocking writer while `accept` handles stop/abort.
        let payload = vec![0x4d_u8; 5 * 1024 * 1024];
        std::fs::write(src.join("slow.bin"), &payload).unwrap();
        let (entries, _) = scan(&[src.join("slow.bin")]).unwrap();

        let canonical_dest = std::fs::canonicalize(&dest).unwrap();
        let write_calls =
            set_slow_write(&canonical_dest, Some(Duration::from_millis(1500))).unwrap();
        let writer_done = watch_writer_done(&canonical_dest);
        let (sender, receiver) = crate::transport::testing::over_paced_link(50 * 1024 * 1024).await;
        let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;

        let send = {
            let sender = sender.clone();
            tokio::spawn(async move {
                send_files(
                    &sender,
                    schan,
                    &skeys,
                    entries,
                    false,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            })
        };

        let offer = receive_offer(&mut rchan, &scert).await.unwrap();
        let stop = Stop::new();
        let recv_task = {
            let receiver = receiver.clone();
            let dest_clone = dest.clone();
            let stop_clone = stop.clone();
            tokio::spawn(async move {
                accept(
                    &receiver,
                    rchan,
                    offer,
                    &dest_clone,
                    Arc::new(|_, _| {}),
                    &stop_clone,
                )
                .await
            })
        };

        tokio::time::timeout(Duration::from_secs(10), async {
            while write_calls.load(Ordering::Relaxed) == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();

        if abort_instead_of_stop {
            recv_task.abort();
            let err = tokio::time::timeout(Duration::from_secs(5), recv_task)
                .await
                .unwrap()
                .unwrap_err();
            assert!(err.is_cancelled());
        } else {
            stop.stop();
            let received = tokio::time::timeout(Duration::from_secs(5), recv_task)
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(received, Err(Error::Stopped)),
                "expected receiver Stopped, got {received:?}"
            );
        }

        // `Stop::wait_cleanup` must NOT return immediately while the detached
        // blocking writer is still executing its 1.5 s `PartSink::write`.
        assert!(
            tokio::time::timeout(Duration::from_millis(150), stop.wait_cleanup())
                .await
                .is_err(),
            "Stop::wait_cleanup returned before the blocked writer exited ({label})"
        );

        tokio::time::timeout(Duration::from_secs(10), stop.wait_cleanup())
            .await
            .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(50), writer_done.notified())
                .await
                .is_ok(),
            "writer had not signaled completion when Stop::wait_cleanup returned ({label})"
        );
        set_slow_write(&canonical_dest, None);
        let _ = tokio::time::timeout(Duration::from_secs(5), send).await;
        assert!(
            names(&dest).is_empty(),
            "leftover files after Stop::wait_cleanup ({label}): {:?}",
            names(&dest)
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn stop_wait_cleanup_waits_for_blocked_writer_on_stop() {
        run_blocked_writer_wait_cleanup_case(false).await;
    }

    #[tokio::test]
    async fn stop_wait_cleanup_waits_for_blocked_writer_on_abort() {
        run_blocked_writer_wait_cleanup_case(true).await;
    }

    #[test]
    fn unpad_chunk_validates_lengths_and_zero_padding() {
        const KIB: usize = 1024;
        // Unpadded cases.
        assert_eq!(unpad_chunk(b"hello", 5, true, false).unwrap(), b"hello");
        assert_eq!(unpad_chunk(b"hello", 5, false, true).unwrap(), b"hello");
        assert!(matches!(
            unpad_chunk(b"hi", 5, true, false),
            Err(Error::Protocol("chunk has the wrong length"))
        ));

        // Padded last chunk: exact power-of-two bucket (64 KiB..1 MiB) with all-zero tail succeeds.
        let all_zero_64k = vec![0u8; 64 * KIB];
        assert_eq!(unpad_chunk(&all_zero_64k, 0, true, true).unwrap(), b"");
        let mut padded_64k = vec![0u8; 64 * KIB];
        padded_64k.get_mut(..5).unwrap().copy_from_slice(b"hello");
        assert_eq!(unpad_chunk(&padded_64k, 5, true, true).unwrap(), b"hello");
        assert!(matches!(
            unpad_chunk(&padded_64k, 0, true, true),
            Err(Error::Protocol("invalid chunk padding"))
        ));

        // 100 KiB payload rounds up to 128 KiB bucket.
        let mut padded_128k = vec![0u8; 128 * KIB];
        padded_128k.get_mut(..100 * KIB).unwrap().fill(0x5A);
        assert_eq!(
            unpad_chunk(&padded_128k, (100 * KIB) as u64, true, true)
                .unwrap()
                .len(),
            100 * KIB
        );

        // Full 1 MiB chunk stays 1 MiB.
        let padded_1m = vec![0x33u8; CHUNK_SIZE];
        assert_eq!(
            unpad_chunk(&padded_1m, CHUNK_SIZE as u64, true, true)
                .unwrap()
                .len(),
            CHUNK_SIZE
        );

        // Non-zero byte at start or end of padding tail fails closed.
        *padded_64k.get_mut(5).unwrap() = 1;
        assert!(matches!(
            unpad_chunk(&padded_64k, 5, true, true),
            Err(Error::Protocol("invalid chunk padding"))
        ));
        *padded_64k.get_mut(5).unwrap() = 0;
        *padded_64k.last_mut().unwrap() = 0x80;
        assert!(matches!(
            unpad_chunk(&padded_64k, 5, true, true),
            Err(Error::Protocol("invalid chunk padding"))
        ));

        // Wrong bucket length (unpadded or oversized bucket for want=5) fails closed.
        assert!(matches!(
            unpad_chunk(b"hello", 5, true, true),
            Err(Error::Protocol("chunk has the wrong length"))
        ));
        let mut wrong_bucket = vec![0u8; CHUNK_SIZE];
        wrong_bucket.get_mut(..5).unwrap().copy_from_slice(b"hello");
        assert!(matches!(
            unpad_chunk(&wrong_bucket, 5, true, true),
            Err(Error::Protocol("chunk has the wrong length"))
        ));
        // Want larger than CHUNK_SIZE fails closed.
        assert!(matches!(
            unpad_chunk(&vec![0u8; CHUNK_SIZE], (CHUNK_SIZE as u64) + 1, true, true),
            Err(Error::Protocol("chunk has the wrong length"))
        ));
    }

    #[tokio::test]
    async fn padded_files_and_text_pad_wire_offer_and_final_chunks_and_verify_integrity() {
        let base = temp_test_dir("padded-files");
        let src = base.join("src");
        let dest = base.join("dest");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dest).unwrap();

        // Cover every critical bucket boundary: 0B (64 KiB), 5B (64 KiB),
        // 100 KiB (128 KiB), exact 1 MiB (1 MiB), 1 MiB + 1B (1 MiB + 64 KiB,
        // buffer-reuse leak check!), and exact 2 MiB.
        let data_empty: Vec<u8> = Vec::new();
        let data_small = b"hello".to_vec();
        let data_100k = vec![0x7Au8; 100 * 1024];
        let data_exact_1m = vec![0x42u8; CHUNK_SIZE];
        let mut data_1m_plus_1 = vec![0xABu8; CHUNK_SIZE];
        data_1m_plus_1.push(0xCD);
        let data_exact_2m = vec![0x33u8; CHUNK_SIZE * 2];

        std::fs::write(src.join("empty.bin"), &data_empty).unwrap();
        std::fs::write(src.join("small.bin"), &data_small).unwrap();
        std::fs::write(src.join("mid100k.bin"), &data_100k).unwrap();
        std::fs::write(src.join("exact1m.bin"), &data_exact_1m).unwrap();
        std::fs::write(src.join("one_over.bin"), &data_1m_plus_1).unwrap();
        std::fs::write(src.join("exact2m.bin"), &data_exact_2m).unwrap();

        // 1. Inspect raw wire Offer (4 KiB multiple) and raw wire chunk ciphertexts
        //    (power-of-two bucket 64 KiB..1 MiB + TAG_SIZE) on 0B, 100 KiB, and 1 MiB + 1B files.
        {
            let direct = crate::transport::testing::over_cuttable_direct().await;
            let (sender, receiver) = (direct.sender_conn.clone(), direct.receiver_conn.clone());
            let (schan, mut rchan, skeys, _scert) = secure_pair(&sender, &receiver).await;
            let (entries, _) = scan(&[
                src.join("empty.bin"),
                src.join("mid100k.bin"),
                src.join("one_over.bin"),
            ])
            .unwrap();
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files_on(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        true,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                        None,
                    )
                    .await
                })
            };

            // Read raw decrypted Offer bytes to verify 4 KiB padding on the wire.
            let raw_ct = expect_frame(&mut rchan.recv, (16 << 20) + 2048)
                .await
                .unwrap();
            let raw_offer = rchan.opener.open(&raw_ct).unwrap();
            assert_eq!(
                raw_offer.len() % totaldrop_proto::wire::MANIFEST_PAD_BYTES,
                0,
                "wire offer len {} is not a multiple of 4 KiB",
                raw_offer.len()
            );
            let Control::Offer {
                manifest,
                content_key,
                padded_chunks,
                ..
            } = Control::decode(&raw_offer).unwrap()
            else {
                unreachable!("expected offer");
            };
            assert!(padded_chunks);
            let tid = manifest.transfer_id;
            let ck = ContentKey::from_bytes(*content_key);

            send_control(
                &mut rchan.sealer,
                &mut rchan.send,
                &Control::Accept {
                    transfer_id: tid,
                    wanted: vec![(0, Vec::new()), (1, Vec::new()), (2, Vec::new())],
                    progress: false,
                    padded_chunks: true,
                },
            )
            .await
            .unwrap();

            for _ in 0..3 {
                let mut uni = receiver.accept_uni().await.unwrap();
                let hdr = DataHeader::decode(&expect_frame(&mut uni, 1024).await.unwrap()).unwrap();
                let entry = manifest
                    .entries
                    .get(usize::try_from(hdr.entry).unwrap())
                    .unwrap();
                let chunks = chunk_count(entry.size).unwrap();
                let cipher = EntryCipher::new(&ck, &tid, hdr.entry);
                let mut remaining = entry.size;
                for i in 0..chunks {
                    let ct = expect_frame(&mut uni, MAX_FRAME).await.unwrap();
                    let last = i + 1 == chunks;
                    let want = remaining.min(limits::CHUNK_SIZE);
                    let expected_plain = if last {
                        totaldrop_proto::wire::padded_chunk_len(want)
                    } else {
                        CHUNK_SIZE
                    };
                    assert_eq!(
                        ct.len(),
                        expected_plain + TAG_SIZE,
                        "entry {} chunk {i} (want={want}) ciphertext len was {}",
                        hdr.entry,
                        ct.len()
                    );
                    let plain = cipher.open(u32::try_from(i).unwrap(), last, &ct).unwrap();
                    let data = unpad_chunk(&plain, want, last, true).unwrap();
                    assert_eq!(data.len() as u64, want);
                    remaining -= want;
                }
                send_control(
                    &mut rchan.sealer,
                    &mut rchan.send,
                    &Control::EntryDone {
                        transfer_id: tid,
                        index: hdr.entry,
                        ok: true,
                    },
                )
                .await
                .unwrap();
            }
            let report = send.await.unwrap().unwrap();
            assert_eq!(report.files_ok, 3);
            assert_eq!(
                report.bytes,
                (data_100k.len() + data_1m_plus_1.len()) as u64
            );
        }

        // 2. Full high-level padded transfer of all 5 boundary files via receive_offer + accept.
        {
            let direct = crate::transport::testing::over_cuttable_direct().await;
            let (sender, receiver) = (direct.sender_conn.clone(), direct.receiver_conn.clone());
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let (entries, _) = scan(std::slice::from_ref(&src)).unwrap();
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files_on(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        false,
                        true,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                        None,
                    )
                    .await
                })
            };
            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            assert!(offer.padded_chunks);
            let rec = accept(
                &receiver,
                rchan,
                offer,
                &dest,
                Arc::new(|_, _| {}),
                &Stop::new(),
            )
            .await
            .unwrap();
            let sent = send.await.unwrap().unwrap();
            assert_eq!((sent.files_ok, rec.files_ok), (6, 6));
            let expected_total = (data_small.len()
                + data_100k.len()
                + data_exact_1m.len()
                + data_1m_plus_1.len()
                + data_exact_2m.len()) as u64;
            assert_eq!(sent.bytes, expected_total);
            assert_eq!(rec.bytes, expected_total);
            assert_eq!(
                std::fs::read(dest.join("src/empty.bin")).unwrap(),
                data_empty
            );
            assert_eq!(
                std::fs::read(dest.join("src/small.bin")).unwrap(),
                data_small
            );
            assert_eq!(
                std::fs::read(dest.join("src/mid100k.bin")).unwrap(),
                data_100k
            );
            assert_eq!(
                std::fs::read(dest.join("src/exact1m.bin")).unwrap(),
                data_exact_1m
            );
            assert_eq!(
                std::fs::read(dest.join("src/one_over.bin")).unwrap(),
                data_1m_plus_1
            );
            assert_eq!(
                std::fs::read(dest.join("src/exact2m.bin")).unwrap(),
                data_exact_2m
            );
        }

        // 3. Padded text transfer (12B short text + exact 1 MiB text).
        for text_payload in ["hello world!".to_owned(), "T".repeat(CHUNK_SIZE)] {
            let direct = crate::transport::testing::over_cuttable_direct().await;
            let (sender, receiver) = (direct.sender_conn.clone(), direct.receiver_conn.clone());
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let entry = text_entry(&text_payload, TEXT_FILE).unwrap();
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files_on(
                        &sender,
                        schan,
                        &skeys,
                        vec![entry],
                        true,
                        true,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                        None,
                    )
                    .await
                })
            };
            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            assert!(offer.summary.text && offer.padded_chunks);
            let rec = accept_text(&receiver, rchan, offer, &Stop::new())
                .await
                .unwrap();
            let sent = send.await.unwrap().unwrap();
            assert_eq!((sent.files_ok, rec.files_ok), (1, 1));
            assert_eq!(rec.text.as_deref(), Some(text_payload.as_str()));
        }

        // 4. Backward compatibility: padded sender talks to an old receiver that omits Accept key 4.
        for is_text in [false, true] {
            let direct = crate::transport::testing::over_cuttable_direct().await;
            let (sender, receiver) = (direct.sender_conn.clone(), direct.receiver_conn.clone());
            let (schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let entries = if is_text {
                vec![text_entry("compat text", TEXT_FILE).unwrap()]
            } else {
                scan(&[src.join("small.bin")]).unwrap().0
            };
            let send = {
                let sender = sender.clone();
                tokio::spawn(async move {
                    send_files_on(
                        &sender,
                        schan,
                        &skeys,
                        entries,
                        is_text,
                        true,
                        Arc::new(|_, _| {}),
                        &Stop::new(),
                        None,
                    )
                    .await
                })
            };
            let mut offer = receive_offer(&mut rchan, &scert).await.unwrap();
            // Simulate an older receiver that does not know padded_chunks (Accept omits key 4).
            offer.padded_chunks = false;
            if is_text {
                let rec = accept_text(&receiver, rchan, offer, &Stop::new())
                    .await
                    .unwrap();
                assert_eq!(rec.text.as_deref(), Some("compat text"));
            } else {
                let compat_dest = base.join("compat-dest");
                std::fs::create_dir_all(&compat_dest).unwrap();
                let rec = accept(
                    &receiver,
                    rchan,
                    offer,
                    &compat_dest,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
                .unwrap();
                assert_eq!(rec.files_ok, 1);
                assert_eq!(
                    std::fs::read(compat_dest.join("small.bin")).unwrap(),
                    data_small
                );
            }
            let sent = send.await.unwrap().unwrap();
            assert_eq!(sent.files_ok, 1);
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[tokio::test]
    async fn adversarial_bad_chunk_padding_fails_closed_for_files_and_text() {
        for (is_text, bad_case) in [
            (false, "short"),
            (false, "nonzero_start"),
            (false, "nonzero_end"),
            (true, "short"),
            (true, "nonzero_start"),
            (true, "nonzero_end"),
        ] {
            let base = temp_test_dir(&format!("adv-pad-{is_text}-{bad_case}"));
            let dest = base.join("dest");
            std::fs::create_dir_all(&dest).unwrap();

            let direct = crate::transport::testing::over_cuttable_direct().await;
            let (sender, receiver) = (direct.sender_conn.clone(), direct.receiver_conn.clone());
            let (mut schan, mut rchan, skeys, scert) = secure_pair(&sender, &receiver).await;
            let payload = b"secret bytes";
            let tid = [42u8; 16];
            let ck = ContentKey::generate().unwrap();
            let manifest = Manifest {
                transfer_id: tid,
                entries: vec![Entry {
                    path: vec!["item.txt".into()],
                    kind: EntryKind::File,
                    size: payload.len() as u64,
                    hash: Some(*blake3::hash(payload).as_bytes()),
                    mtime: None,
                }],
                total_size: payload.len() as u64,
                chunk_size: limits::CHUNK_SIZE,
            };
            let signature = skeys.sign(&manifest.signed_bytes());
            send_control(
                &mut schan.sealer,
                &mut schan.send,
                &Control::Offer {
                    manifest,
                    content_key: (*ck.as_bytes()).into(),
                    signature,
                    progress: false,
                    text: is_text,
                    padding: Vec::new(),
                    padded_chunks: true,
                },
            )
            .await
            .unwrap();

            let offer = receive_offer(&mut rchan, &scert).await.unwrap();
            let peer = {
                let sender = sender.clone();
                let ck = ck.clone();
                tokio::spawn(async move {
                    let msg = recv_control(&mut schan.opener, &mut schan.recv)
                        .await
                        .unwrap();
                    assert!(matches!(
                        msg,
                        Control::Accept {
                            padded_chunks: true,
                            ..
                        }
                    ));
                    let mut uni = sender.open_uni().await.unwrap();
                    let hdr = DataHeader {
                        transfer_id: tid,
                        entry: 0,
                        first_chunk: 0,
                    };
                    write_frame(&mut uni, &hdr.encode()).await.unwrap();
                    let cipher = EntryCipher::new(&ck, &tid, 0);
                    let bucket = totaldrop_proto::wire::padded_chunk_len(payload.len() as u64);
                    let plain = match bad_case {
                        "short" => payload.to_vec(),
                        "nonzero_start" => {
                            let mut p = vec![0u8; bucket];
                            p.get_mut(..payload.len()).unwrap().copy_from_slice(payload);
                            *p.get_mut(payload.len()).unwrap() = 0x01;
                            p
                        }
                        "nonzero_end" => {
                            let mut p = vec![0u8; bucket];
                            p.get_mut(..payload.len()).unwrap().copy_from_slice(payload);
                            *p.last_mut().unwrap() = 0xFF;
                            p
                        }
                        _ => unreachable!(),
                    };
                    let ct = cipher.seal(0, true, &plain).unwrap();
                    write_frame(&mut uni, &ct).await.unwrap();
                    let _ = uni.finish();
                })
            };

            let res = if is_text {
                accept_text(&receiver, rchan, offer, &Stop::new()).await
            } else {
                accept(
                    &receiver,
                    rchan,
                    offer,
                    &dest,
                    Arc::new(|_, _| {}),
                    &Stop::new(),
                )
                .await
            };
            peer.await.unwrap();
            let expected_msg = if bad_case == "short" {
                "chunk has the wrong length"
            } else {
                "invalid chunk padding"
            };
            assert!(
                matches!(res, Err(Error::Protocol(m)) if m == expected_msg),
                "is_text={is_text} bad_case={bad_case}: expected {expected_msg:?}, got {res:?}"
            );
            assert!(names(&dest).is_empty(), "partial file leaked on {bad_case}");
            let _ = std::fs::remove_dir_all(&base);
        }
    }
}
