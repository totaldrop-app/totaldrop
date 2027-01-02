// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//
//! Stopping a transfer from another task, so the other side hears about it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use tokio::sync::Notify;

/// A handle that stops a transfer. Clones share one state; stopping is
/// final. A stopped sender or receiver tells the other side (a `cancel`
/// message, best effort), stops its streams, removes partial files and
/// returns [`crate::Error::Stopped`].
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<Inner>);

/// Summary of staging items that could not be removed by cleanup passes
/// associated with a [`Stop`] handle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CleanupOutcome {
    /// Partial (`.part`) files that remain after cleanup attempts.
    pub pending_parts: usize,
    /// Empty created directories that remain after cleanup attempts.
    pub pending_dirs: usize,
}

impl CleanupOutcome {
    /// Whether every tracked partial file and empty created directory was removed.
    pub fn is_clean(&self) -> bool {
        self.pending_parts == 0 && self.pending_dirs == 0
    }
}

#[derive(Debug, Default)]
struct LeftoverCounts(std::sync::Mutex<(usize, usize)>);

/// Per-operation cleanup outcome slot registered once with [`Stop`].
///
/// Replacing the counts on every cleanup pass avoids double-counting across
/// synchronous drop cleanup and later retry passes, and the mutex ensures
/// readers never observe a torn `(pending_parts, pending_dirs)` pair.
#[derive(Debug, Clone)]
pub(crate) struct CleanupSlot(Arc<LeftoverCounts>);

impl CleanupSlot {
    pub(crate) fn set(&self, pending_parts: usize, pending_dirs: usize) {
        let mut counts = self
            .0
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *counts = (pending_parts, pending_dirs);
    }

    #[cfg(test)]
    pub(crate) fn clear(&self) {
        self.set(0, 0);
    }
}

#[derive(Debug, Default)]
struct Inner {
    notify: Notify,
    stopped: AtomicBool,
    cleanup_notify: Notify,
    active_cleanups: AtomicUsize,
    cleanup_slots: std::sync::Mutex<Vec<Arc<LeftoverCounts>>>,
}

pub(crate) struct CleanupDec(Arc<Inner>);

impl Drop for CleanupDec {
    fn drop(&mut self) {
        if self.0.active_cleanups.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0.cleanup_notify.notify_waiters();
        }
    }
}

impl Stop {
    /// A handle that has not been stopped.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stop the transfer. Calling it again does nothing.
    pub fn stop(&self) {
        if !self.0.stopped.swap(true, Ordering::SeqCst) {
            self.0.notify.notify_waiters();
        }
    }

    /// Whether [`Stop::stop`] was called.
    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::SeqCst)
    }

    /// Resolves once the transfer is stopped; at once if it already is.
    pub async fn stopped(&self) {
        let notified = self.0.notify.notified();
        tokio::pin!(notified);
        // Register before checking, so a stop in between is not missed.
        notified.as_mut().enable();
        if self.is_stopped() {
            return;
        }
        notified.await;
    }

    /// Marks an in-process cleanup or teardown operation active until the
    /// returned guard is dropped (used by blocking scan workers that cannot
    /// depend on an ambient Tokio runtime handle).
    pub(crate) fn begin_cleanup(&self) -> CleanupDec {
        self.0.active_cleanups.fetch_add(1, Ordering::SeqCst);
        CleanupDec(Arc::clone(&self.0))
    }

    /// Registers a single leftover-count slot for one receive or cleanup worker.
    ///
    /// Drops any already-released single-owner slot whose counts are `(0, 0)` so
    /// reusing a [`Stop`] handle cannot grow `cleanup_slots` monotonically while
    /// preserving leftover counts from finished workers.
    pub(crate) fn register_cleanup_slot(&self) -> CleanupSlot {
        let slot = Arc::new(LeftoverCounts::default());
        let mut slots = self
            .0
            .cleanup_slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        slots.retain(|existing| {
            if Arc::strong_count(existing) > 1 {
                return true;
            }
            let counts = existing
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *counts != (0, 0)
        });
        slots.push(Arc::clone(&slot));
        CleanupSlot(slot)
    }

    /// Records a background cleanup task (such as aborted receive stream or
    /// placement shutdown) that must finish before teardown reports complete.
    ///
    /// Note: requires an active ambient Tokio runtime handle (`Handle::try_current`).
    /// If called outside a Tokio runtime, the task handle cannot be spawned onto
    /// a waiter here and is not tracked by [`Stop::wait_cleanup`].
    pub(crate) fn register_cleanup(&self, handle: tokio::task::JoinHandle<()>) {
        if handle.is_finished() {
            return;
        }
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        // Increment before spawning so a concurrent `wait_cleanup` sees the task
        // immediately, and keep the counter elevated until `handle` completes
        // even if a `wait_cleanup` caller times out or is dropped.
        let guard = self.begin_cleanup();
        rt.spawn(async move {
            let _guard = guard;
            let _ = handle.await;
        });
    }

    /// Waits for every background cleanup task registered on this handle
    /// (callers aborting an active `accept` task should await the aborted
    /// task handle first so `ReceiveCleanup::drop` registers it).
    ///
    /// Cancel-safe: dropping a timed-out future or calling this concurrently
    /// from multiple clones does not consume pending cleanup registrations.
    pub async fn wait_cleanup(&self) {
        loop {
            let notified = self.0.cleanup_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.0.active_cleanups.load(Ordering::SeqCst) == 0 {
                break;
            }
            notified.await;
        }
    }

    /// Returns the total unremoved partial files and empty created directories
    /// currently recorded across cleanup slots registered on this handle.
    pub fn cleanup_outcome(&self) -> CleanupOutcome {
        let slots = self
            .0
            .cleanup_slots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out = CleanupOutcome::default();
        for slot in slots.iter() {
            let (pending_parts, pending_dirs) = *slot
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            out.pending_parts = out.pending_parts.saturating_add(pending_parts);
            out.pending_dirs = out.pending_dirs.saturating_add(pending_dirs);
        }
        out
    }

    /// Waits for every registered cleanup task and returns the resulting
    /// leftover counts.
    pub async fn wait_cleanup_outcome(&self) -> CleanupOutcome {
        self.wait_cleanup().await;
        self.cleanup_outcome()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn stopped_resolves_for_every_waiter_and_after_the_fact() {
        let stop = Stop::new();
        let a = tokio::spawn({
            let s = stop.clone();
            async move { s.stopped().await }
        });
        let b = tokio::spawn({
            let s = stop.clone();
            async move { s.stopped().await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        stop.stop();
        tokio::time::timeout(Duration::from_secs(1), a)
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), b)
            .await
            .unwrap()
            .unwrap();
        // A waiter that comes later returns at once.
        tokio::time::timeout(Duration::from_millis(50), stop.stopped())
            .await
            .unwrap();
        assert!(stop.is_stopped());
    }

    #[tokio::test]
    async fn wait_cleanup_awaits_registered_tasks() {
        let stop = Stop::new();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        let done = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&done);
        let handle = tokio::spawn(async move {
            let _ = release_rx.await;
            flag.store(true, Ordering::SeqCst);
        });
        stop.register_cleanup(handle);
        let waiter = tokio::spawn({
            let s = stop.clone();
            async move { s.wait_cleanup().await }
        });
        assert!(!done.load(Ordering::SeqCst));
        assert!(!waiter.is_finished());
        let _ = release_tx.send(());
        tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap();
        assert!(done.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn wait_cleanup_blocks_concurrent_and_post_timeout_callers() {
        let stop = Stop::new();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        let done = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&done);
        let handle = tokio::spawn(async move {
            let _ = release_rx.await;
            flag.store(true, Ordering::SeqCst);
        });
        stop.register_cleanup(handle);

        // First caller times out; registration must remain active.
        assert!(
            tokio::time::timeout(Duration::from_millis(30), stop.wait_cleanup())
                .await
                .is_err()
        );
        assert!(!done.load(Ordering::SeqCst));

        // Second post-timeout caller and a concurrent third caller must both block.
        let mut w1 = tokio::spawn({
            let s = stop.clone();
            async move { s.wait_cleanup().await }
        });
        let mut w2 = tokio::spawn({
            let s = stop.clone();
            async move { s.wait_cleanup().await }
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(30), &mut w1)
                .await
                .is_err()
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(30), &mut w2)
                .await
                .is_err()
        );

        let _ = release_tx.send(());
        tokio::time::timeout(Duration::from_secs(1), w1)
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), w2)
            .await
            .unwrap()
            .unwrap();
        assert!(done.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn wait_cleanup_blocks_until_begin_cleanup_guard_drops() {
        let stop = Stop::new();
        let guard = stop.begin_cleanup();
        let mut waiter = tokio::spawn({
            let s = stop.clone();
            async move { s.wait_cleanup().await }
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(30), &mut waiter)
                .await
                .is_err()
        );
        drop(guard);
        tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn cleanup_outcome_tracks_leftovers_without_double_counting() {
        let stop = Stop::new();
        assert_eq!(stop.wait_cleanup_outcome().await, CleanupOutcome::default());
        assert!(stop.cleanup_outcome().is_clean());

        let slot_a = stop.register_cleanup_slot();
        let slot_b = stop.register_cleanup_slot();
        let guard = stop.begin_cleanup();

        // Repeated updates replace slot counts instead of accumulating.
        slot_a.set(2, 3);
        slot_a.set(1, 2);
        slot_b.set(0, 1);
        assert_eq!(
            stop.cleanup_outcome(),
            CleanupOutcome {
                pending_parts: 1,
                pending_dirs: 3,
            }
        );
        assert!(!stop.cleanup_outcome().is_clean());

        let waiter = tokio::spawn({
            let s = stop.clone();
            async move { s.wait_cleanup_outcome().await }
        });
        assert!(!waiter.is_finished());

        slot_a.set(1, 0);
        drop(guard);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), waiter)
                .await
                .unwrap()
                .unwrap(),
            CleanupOutcome {
                pending_parts: 1,
                pending_dirs: 1,
            }
        );

        slot_a.clear();
        slot_b.clear();
        assert!(stop.wait_cleanup_outcome().await.is_clean());
    }

    #[test]
    fn cleanup_outcome_reads_never_tear_across_concurrent_updates() {
        let stop = Stop::new();
        let slot = stop.register_cleanup_slot();
        slot.set(1, 0);
        let done = Arc::new(AtomicBool::new(false));
        let done_reader = Arc::clone(&done);
        let stop_reader = stop.clone();

        let reader = std::thread::spawn(move || {
            let mut polls = 0usize;
            while !done_reader.load(Ordering::Acquire) {
                let outcome = stop_reader.cleanup_outcome();
                assert!(
                    (outcome.pending_parts == 1 && outcome.pending_dirs == 0)
                        || (outcome.pending_parts == 0 && outcome.pending_dirs == 1),
                    "observed torn outcome: {outcome:?}"
                );
                polls = polls.saturating_add(1);
            }
            polls
        });

        for i in 0..100_000usize {
            if i % 2 == 0 {
                slot.set(0, 1);
            } else {
                slot.set(1, 0);
            }
        }
        done.store(true, Ordering::Release);
        let _polls = reader.join().unwrap();
    }

    #[test]
    fn register_cleanup_slot_prunes_clean_dropped_slots_only() {
        let stop = Stop::new();
        let dropped_clean = stop.register_cleanup_slot();
        dropped_clean.set(0, 0);
        drop(dropped_clean);

        let dropped_leftover = stop.register_cleanup_slot();
        dropped_leftover.set(2, 1);
        drop(dropped_leftover);

        let live_clean = stop.register_cleanup_slot();
        let _new_slot = stop.register_cleanup_slot();

        // Only dropped_leftover, live_clean, and _new_slot remain.
        assert_eq!(stop.0.cleanup_slots.lock().unwrap().len(), 3);
        assert_eq!(
            stop.cleanup_outcome(),
            CleanupOutcome {
                pending_parts: 2,
                pending_dirs: 1,
            }
        );
        drop(live_clean);
    }
}
