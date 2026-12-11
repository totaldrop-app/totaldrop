// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! Finishing the window's work before the process exits (#433).
//!
//! `main` ends with `std::process::exit`, and the runtime is a static that
//! is never dropped. A transfer still running when the window closes, or a
//! UPnP delete started just before, would die with the process and leave a
//! router port open until its lease ends. So on quit the window stops what
//! runs, waits briefly for it to end, drops what has not, and then waits
//! for the ports to close.

use std::future::Future;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::Notify;
use tokio::task::AbortHandle;

/// How long a stopped transfer may take to tell the other side and end.
/// One still running then is dropped: its port mapping goes with it, and
/// the release starts. Telling a silent peer can take longer (`STOP_NOTICE`
/// is 2 s); the port matters more.
pub const STOPPING: Duration = Duration::from_millis(1500);

/// How long dropped tasks get to unwind on the runtime's threads.
const ABORTED: Duration = Duration::from_millis(200);

/// Transfers and declines, which may hold a router port.
pub static TRANSFERS: Tasks = Tasks::new();

/// Termination signals (`SIGTERM`, `SIGHUP`, `SIGINT`) caught while the
/// window lives (#527).
pub static SIGNALS: SignalExit = SignalExit::new();

/// Records a termination signal and asks the window's event loop to end so
/// [`finish`] can stop transfers and release router ports before exit (#527).
#[derive(Debug, Default)]
pub struct SignalExit {
    code: AtomicI32,
}

impl SignalExit {
    /// Unsignalled; `const`, so it can be a static.
    pub const fn new() -> Self {
        Self {
            code: AtomicI32::new(0),
        }
    }

    /// Whether a termination signal has already arrived.
    pub fn signaled(&self) -> bool {
        self.code.load(Ordering::Acquire) != 0
    }

    /// The process exit code: the signal's (`143` for `SIGTERM`, `129` for
    /// `SIGHUP`, `130` for `SIGINT`) if one ended the window, otherwise
    /// `app_code`.
    pub fn exit_code(&self, app_code: i32) -> i32 {
        let sig = self.code.load(Ordering::Acquire);
        if sig != 0 { sig } else { app_code }
    }

    /// Listen for `SIGTERM`, `SIGHUP` and `SIGINT` on `runtime` and call
    /// `quit_app` when the first arrives so the window's event loop ends and
    /// [`finish`] runs (#527). On Linux, an inherited ignored `SIGHUP` (as
    /// under `nohup`) is left ignored.
    #[cfg(unix)]
    pub fn watch(&'static self, runtime: &tokio::runtime::Runtime, quit_app: fn()) {
        use tokio::signal::unix::{Signal, SignalKind, signal};

        async fn recv(sig: &mut Option<Signal>) -> Option<()> {
            match sig {
                Some(s) => s.recv().await,
                None => None,
            }
        }

        let _enter = runtime.enter();
        let (mut terminate, mut hangup, mut interrupt) = (
            signal(SignalKind::terminate()).ok(),
            if sighup_ignored() {
                None
            } else {
                signal(SignalKind::hangup()).ok()
            },
            signal(SignalKind::interrupt()).ok(),
        );
        runtime.spawn(async move {
            let first = tokio::select! {
                Some(()) = recv(&mut terminate) => 143,
                Some(()) = recv(&mut hangup) => 129,
                Some(()) = recv(&mut interrupt) => 130,
                else => return,
            };
            let _ = self
                .code
                .compare_exchange(0, first, Ordering::AcqRel, Ordering::Acquire);
            quit_app();
            // A second Ctrl-C at a terminal exits at once; SIGHUP and
            // SIGTERM arriving together at logout must not cut port release
            // short.
            if first == 130 && recv(&mut interrupt).await.is_some() {
                std::process::exit(130);
            }
        });
    }
}

/// On Linux, checks `/proc/self/status` `SigIgn` bit 0 (`SIGHUP`, signal 1)
/// without `unsafe` so a process started under `nohup` keeps ignoring `SIGHUP`
/// (#527).
#[cfg(unix)]
fn sighup_ignored() -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("TOTALDROP_TEST_QUIT_SIGNAL").is_some()
        || std::env::var_os("TOTALDROP_TEST_CATCH_HUP").is_some()
    {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .is_some_and(|s| proc_status_ignores_sighup(&s))
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[cfg(any(target_os = "linux", test))]
fn proc_status_ignores_sighup(status: &str) -> bool {
    status.lines().any(|line| {
        line.strip_prefix("SigIgn:")
            .and_then(|hex| u64::from_str_radix(hex.trim(), 16).ok())
            .is_some_and(|mask| (mask & 1) != 0)
    })
}

/// The tasks that run, so quitting can wait for them and drop the rest.
#[derive(Debug)]
pub struct Tasks {
    running: AtomicUsize,
    idle: Notify,
    handles: Mutex<Vec<AbortHandle>>,
}

impl Default for Tasks {
    fn default() -> Self {
        Self::new()
    }
}

impl Tasks {
    /// No task running; `const`, so it can be a static.
    pub const fn new() -> Self {
        Self {
            running: AtomicUsize::new(0),
            idle: Notify::const_new(),
            handles: Mutex::new(Vec::new()),
        }
    }

    /// Run `work` on `runtime`, counted from this call until it ends or is
    /// dropped, also when it panics, and droppable by [`finish`].
    pub fn spawn(
        &'static self,
        runtime: &tokio::runtime::Runtime,
        work: impl Future<Output = ()> + Send + 'static,
    ) {
        let running = Running::new(self);
        let task = runtime.spawn(async move {
            let _running = running;
            work.await;
        });
        if let Ok(mut handles) = self.handles.lock() {
            handles.retain(|h| !h.is_finished());
            handles.push(task.abort_handle());
        }
    }

    /// Resolves once no counted task runs; at once if none does.
    pub async fn idle(&self) {
        loop {
            // Register before checking, so an end in between is not missed.
            let ended = self.idle.notified();
            tokio::pin!(ended);
            ended.as_mut().enable();
            if self.running.load(Ordering::Acquire) == 0 {
                return;
            }
            ended.await;
        }
    }

    /// Drop every task still running.
    fn abort_all(&self) {
        if let Ok(handles) = self.handles.lock() {
            for h in handles.iter() {
                h.abort();
            }
        }
    }
}

/// One counted task, counted while it lives.
struct Running(&'static Tasks);

impl Running {
    fn new(tasks: &'static Tasks) -> Self {
        tasks.running.fetch_add(1, Ordering::AcqRel);
        Self(tasks)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::AcqRel);
        self.0.idle.notify_waiters();
    }
}

/// Wait, at most `stopping`, until `tasks` have ended; drop the ones that
/// have not, so what they hold is released; then wait for `release`, which
/// bounds itself (`totaldrop_core::portmap::released`, at most 1.6 s).
/// Whether every task ended by itself.
pub async fn finish(tasks: &Tasks, release: impl Future<Output = ()>, stopping: Duration) -> bool {
    let ended = tokio::time::timeout(stopping, tasks.idle()).await.is_ok();
    if !ended {
        tasks.abort_all();
        let _ = tokio::time::timeout(ABORTED, tasks.idle()).await;
    }
    release.await;
    ended
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::{Tasks, finish};

    fn runtime() -> tokio::runtime::Runtime {
        #[allow(clippy::unwrap_used)]
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
    }

    /// Sets its flag when dropped, as a port mapping sends its release.
    struct Held(Arc<AtomicBool>);

    impl Drop for Held {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    fn flag() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(false))
    }

    /// Wait until `f` is set, at most `limit`.
    async fn set(f: Arc<AtomicBool>, limit: Duration) {
        let _ = tokio::time::timeout(limit, async {
            while !f.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
    }

    /// The window closed during a transfer: quitting waits until the
    /// stopped transfer has ended and dropped what it held, and only then
    /// for the release that drop started. The release records whether the
    /// drop came first, so a `finish` that waits for both at once fails.
    #[test]
    fn quitting_waits_for_a_stopped_transfer_and_its_release() {
        static TASKS: Tasks = Tasks::new();
        let rt = runtime();
        let stop = totaldrop_core::Stop::new();
        let (dropped, released) = (flag(), flag());
        let (held, r, s) = (
            Held(Arc::clone(&dropped)),
            Arc::clone(&released),
            stop.clone(),
        );
        TASKS.spawn(&rt, async move {
            let _held = held;
            s.stopped().await;
            // Telling the other side takes a moment.
            tokio::time::sleep(Duration::from_millis(30)).await;
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(30)).await;
                r.store(true, Ordering::SeqCst);
            });
        });
        stop.stop();
        let (r, d, seen) = (Arc::clone(&released), Arc::clone(&dropped), flag());
        let s = Arc::clone(&seen);
        let ended = rt.block_on(finish(
            &TASKS,
            async move {
                s.store(d.load(Ordering::SeqCst), Ordering::SeqCst);
                set(r, Duration::from_secs(2)).await;
            },
            Duration::from_secs(2),
        ));
        assert!(ended, "the transfer ended by itself");
        assert!(
            seen.load(Ordering::SeqCst),
            "it ended before the release wait began"
        );
        assert!(released.load(Ordering::SeqCst), "and its release finished");
    }

    /// A transfer that does not end in time is dropped, so what it holds
    /// is still released before the process exits (review of #433: a
    /// silent peer can keep a stopped send waiting for seconds). The drop
    /// comes before the release wait begins, or that wait would miss it.
    #[test]
    fn a_transfer_that_does_not_end_in_time_is_dropped() {
        static TASKS: Tasks = Tasks::new();
        let rt = runtime();
        let dropped = flag();
        let held = Held(Arc::clone(&dropped));
        TASKS.spawn(&rt, async move {
            let _held = held;
            std::future::pending::<()>().await;
        });
        let started = std::time::Instant::now();
        let (d, seen) = (Arc::clone(&dropped), flag());
        let s = Arc::clone(&seen);
        let ended = rt.block_on(finish(
            &TASKS,
            async move { s.store(d.load(Ordering::SeqCst), Ordering::SeqCst) },
            Duration::from_millis(50),
        ));
        assert!(!ended);
        assert!(
            seen.load(Ordering::SeqCst),
            "dropped before the release wait began"
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    /// Nothing running: quitting does not wait.
    #[test]
    fn nothing_running_ends_at_once() {
        static TASKS: Tasks = Tasks::new();
        let rt = runtime();
        assert!(rt.block_on(finish(&TASKS, async {}, Duration::from_millis(1))));
    }

    /// A task that waits is counted, and once dropped is not; a later
    /// task is counted again.
    #[test]
    fn a_waiting_task_is_counted_until_dropped() {
        static TASKS: Tasks = Tasks::new();
        let rt = runtime();
        let go = Arc::new(tokio::sync::Notify::new());
        let wait = Arc::clone(&go);
        TASKS.spawn(&rt, async move { wait.notified().await });
        assert!(!rt.block_on(finish(&TASKS, async {}, Duration::from_millis(20))));
        // It was dropped by then; a new task counts again.
        TASKS.spawn(&rt, async {});
        assert!(rt.block_on(finish(&TASKS, async {}, Duration::from_secs(1))));
        go.notify_waiters();
    }

    #[cfg(unix)]
    fn send_signal(sig: &str, pid: u32) {
        // Use POSIX `sh`'s built-in `kill` rather than an external `kill`
        // binary, which minimal packaging containers (such as AppImage) do not
        // install.
        let status = std::process::Command::new("sh")
            .args(["-c", "kill -s \"$1\" \"$2\"", "_", sig, &pid.to_string()])
            .status()
            .unwrap();
        assert!(status.success(), "kill -s {sig} {pid} failed: {status}");
    }

    /// `SIGTERM` and `SIGHUP` invoke the window quit callback and report
    /// their signal exit codes (`143` and `129`), while an unsignalled run
    /// keeps Qt's own exit code (#527). Signals are sent inside a dedicated
    /// child test process so process-wide signals cannot interrupt sibling
    /// tests (such as socket reads with timeouts in `sleep::tests`) or leave
    /// signal handlers installed in the runner.
    #[cfg(unix)]
    #[test]
    fn sigterm_and_sighup_quit_the_event_loop_and_record_exit_code() {
        use super::SignalExit;
        use tokio::sync::Notify;

        const VAR: &str = "TOTALDROP_TEST_QUIT_SIGNAL";

        if let Ok(sig) = std::env::var(VAR) {
            static EXIT: SignalExit = SignalExit::new();
            static QUIT: Notify = Notify::const_new();
            fn on_quit() {
                QUIT.notify_waiters();
            }

            let expected = if sig == "TERM" {
                143
            } else {
                assert_eq!(sig, "HUP");
                129
            };
            let rt = runtime();
            let notified = QUIT.notified();
            EXIT.watch(&rt, on_quit);
            send_signal(&sig, std::process::id());
            rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(2), notified)
                    .await
                    .unwrap();
            });
            assert!(EXIT.signaled());
            assert_eq!(EXIT.exit_code(0), expected);
            return;
        }

        static IDLE: SignalExit = SignalExit::new();
        assert!(!IDLE.signaled());
        assert_eq!(IDLE.exit_code(0), 0);
        assert_eq!(IDLE.exit_code(4), 4);

        let exe = std::env::current_exe().unwrap();
        for sig in ["TERM", "HUP"] {
            let out = std::process::Command::new(&exe)
                .env(VAR, sig)
                .args([
                    "--nocapture",
                    "sigterm_and_sighup_quit_the_event_loop_and_record_exit_code",
                ])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{sig} child failed ({}):\n{}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[test]
    fn proc_status_detects_ignored_sighup() {
        assert!(super::proc_status_ignores_sighup(
            "Name:\ttotaldrop\nSigIgn:\t0000000000000001\n"
        ));
        assert!(!super::proc_status_ignores_sighup(
            "Name:\ttotaldrop\nSigIgn:\t0000000000000002\n"
        ));
        assert!(!super::proc_status_ignores_sighup(""));
    }

    /// Under `nohup` (`trap '' HUP`), `SignalExit::watch` on Linux keeps
    /// ignoring `SIGHUP` while still catching `SIGTERM` (`143`) (#527).
    #[cfg(target_os = "linux")]
    #[test]
    fn ignored_sighup_is_not_caught_on_linux() {
        use super::SignalExit;
        use tokio::sync::Notify;

        const VAR: &str = "TOTALDROP_TEST_IGNORE_HUP";

        if std::env::var_os(VAR).is_some() {
            static EXIT: SignalExit = SignalExit::new();
            static QUIT: Notify = Notify::const_new();
            fn on_quit() {
                QUIT.notify_waiters();
            }

            assert!(super::sighup_ignored(), "child must inherit ignored SIGHUP");
            let rt = runtime();
            let notified = QUIT.notified();
            EXIT.watch(&rt, on_quit);
            let pid = std::process::id();
            send_signal("HUP", pid);
            send_signal("TERM", pid);
            rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(2), notified)
                    .await
                    .unwrap();
            });
            assert_eq!(EXIT.exit_code(0), 143);
            return;
        }

        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new("sh")
            .env(VAR, "1")
            .args([
                "-c",
                "trap '' HUP; exec \"$1\" --nocapture ignored_sighup_is_not_caught_on_linux",
                "_",
            ])
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "ignored-HUP child failed ({}):\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
