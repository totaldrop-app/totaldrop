// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! `Launcher`, what the command line, later launches (#178) and the global
//! keyboard shortcut (#54) ask the window to show, plus opening a confirmed
//! web link in the browser (#54). See [`crate::instance`] and
//! [`crate::shortcuts`].

use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use crate::instance;
use crate::shortcuts;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Qt string.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        /// Qt string list.
        type QStringList = cxx_qt_lib::QStringList;
    }

    #[namespace = "totaldrop"]
    unsafe extern "C++" {
        include!("totaldrop-linux/src/bridge/launcher.h");
        include!("totaldrop-linux/src/bridge/wayland_parent.h");

        /// Give Qt the token to activate the window with; see `launcher.h`.
        fn set_activation_token(token: &QString);

        /// Ask Qt's event loop to end from any thread; see `launcher.h`.
        fn quit_application();

        /// Focused/visible X11 window ID (0 on Wayland / headless); see
        /// `launcher.h`.
        fn parent_x11_xid() -> u64;

        /// Export the focused Wayland toplevel via `zxdg_exporter_v2` and ask
        /// for a fresh `xdg_activation_v1` token; see `wayland_parent.h`.
        fn acquire_wayland_dialog_context(handle: &mut QString, token: &mut QString) -> u64;

        /// Destroy a previously exported `zxdg_exported_v2` handle on the Qt
        /// GUI thread; see `wayland_parent.h`.
        fn release_wayland_parent(export_id: u64);

        /// Open a validated http(s) URL in the desktop's browser; see
        /// `launcher.h`.
        fn open_web_url_cpp(url: &QString) -> bool;
    }

    extern "RustQt" {
        /// Files, links, screens and global shortcuts for the window.
        #[qobject]
        #[qml_element]
        #[qproperty(bool, shortcut_ready, cxx_name = "shortcutReady")]
        #[qproperty(bool, shortcut_supported, cxx_name = "shortcutSupported")]
        #[qproperty(QString, shortcut_trigger, cxx_name = "shortcutTrigger")]
        #[qproperty(QString, shortcut_command, cxx_name = "shortcutCommand")]
        type Launcher = super::LauncherRust;

        /// This process's command line, as a list of items and
        /// `--screen=…` (the same list `opened` carries). Inside Flatpak,
        /// launches with local paths return empty here and arrive via
        /// `opened` once filtered off-thread (#357).
        #[qinvokable]
        #[cxx_name = "startArgs"]
        fn start_args(self: &Launcher) -> QStringList;

        /// Open a confirmed single `http://` or `https://` web link in the
        /// desktop's browser (#54). Returns `false` if `url` is not a valid
        /// single web URL or no handler opened it.
        #[qinvokable]
        #[cxx_name = "openWebUrl"]
        fn open_web_url(self: &Launcher, url: &QString) -> bool;

        /// Bind or change the desktop-wide "Send clipboard" keyboard
        /// shortcut through `org.freedesktop.portal.GlobalShortcuts` (#54).
        #[qinvokable]
        #[cxx_name = "configureShortcut"]
        fn configure_shortcut(self: &Launcher);

        /// A later launch or global shortcut asks for `args` (or first-launch
        /// Flatpak local paths finish off-thread filtering); the window comes
        /// to the front.
        #[qsignal]
        fn opened(self: Pin<&mut Launcher>, args: QStringList);
    }

    impl cxx_qt::Threading for Launcher {}
    impl cxx_qt::Initialize for Launcher {}
}

pub use qobject::quit_application;

/// Backing state of [`qobject::Launcher`].
#[derive(Default)]
pub struct LauncherRust {
    shortcut_ready: bool,
    shortcut_supported: bool,
    shortcut_trigger: QString,
    shortcut_command: QString,
    shortcuts: shortcuts::Handle,
}

fn list(items: Vec<String>) -> QStringList {
    items.iter().map(|s| QString::from(s.as_str())).collect()
}

/// Maximum encoded length accepted when passing an RFC 3986 web URL to Qt.
const MAX_STRICT_WEB_URL_BYTES: usize = 2048;

/// Whether `b` may appear unencoded in the path, query or fragment of an
/// RFC 3986 URI (`pchar / "/" / "?"`, excluding `%` and `#` which need
/// context checks).
fn is_rfc3986_tail_char(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'-' | b'.'
                | b'_'
                | b'~'
                | b'!'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'@'
                | b'/'
                | b'?'
        )
}

/// Encodes characters that WHATWG `url::Url` leaves unencoded in path, query
/// or fragment (`[`, `]`, `|`, `^`, `` ` ``, `{`, `}`, `"`, `<`, `>`, bare `%`,
/// or a second `#`) so `QUrl(url, QUrl::StrictMode)` accepts the URI while
/// preserving `scheme://authority` (including IPv6 brackets and port) and
/// existing `%XX` escapes (#54).
fn rfc3986_encode_normalized(clean: &str) -> Option<String> {
    use std::fmt::Write as _;

    let scheme_len = if clean.starts_with("https://") {
        8
    } else if clean.starts_with("http://") {
        7
    } else {
        return None;
    };
    let after_scheme = clean.get(scheme_len..)?;
    // WHATWG URL serialization for special schemes (`http`/`https`) always
    // writes an authority followed by a `/`-prefixed path (`https://host/`).
    debug_assert!(
        after_scheme.contains('/'),
        "WHATWG http(s) URL serialization always includes a '/' path"
    );
    let slash_offset = after_scheme.find('/')?;
    let split_at = scheme_len.checked_add(slash_offset)?;
    let origin = clean.get(..split_at)?;
    let rest = clean.get(split_at..)?.as_bytes();
    if origin.len() > MAX_STRICT_WEB_URL_BYTES {
        return None;
    }

    let mut out = String::with_capacity(clean.len());
    out.push_str(origin);
    let mut seen_hash = false;
    for (i, &b) in rest.iter().enumerate() {
        let next1 = i.checked_add(1).and_then(|j| rest.get(j));
        let next2 = i.checked_add(2).and_then(|j| rest.get(j));
        if b == b'%'
            && next1.is_some_and(u8::is_ascii_hexdigit)
            && next2.is_some_and(u8::is_ascii_hexdigit)
        {
            out.push('%');
        } else if b == b'#' && !seen_hash {
            seen_hash = true;
            out.push('#');
        } else if is_rfc3986_tail_char(b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
        if out.len() > MAX_STRICT_WEB_URL_BYTES {
            return None;
        }
    }
    Some(out)
}

/// Validates `raw` with [`totaldrop_proto::single_web_url`] and encodes its
/// path, query and fragment to strict RFC 3986 form for `QUrl::StrictMode`
/// (#54).
pub(crate) fn rfc3986_web_url(raw: &str) -> Option<String> {
    let clean = totaldrop_proto::single_web_url(raw)?;
    rfc3986_encode_normalized(&clean)
}

/// Re-validates and normalizes `raw` with [`rfc3986_web_url`] before handing
/// it to `open`, so non-web schemes, credentials, hidden format marks or
/// malformed addresses never reach `QDesktopServices::openUrl` (#54).
fn open_validated_web_url(raw: &str, open: impl FnOnce(&str) -> bool) -> bool {
    let Some(clean) = rfc3986_web_url(raw) else {
        return false;
    };
    open(&clean)
}

/// Validates the compositor Wayland handle from `acquire_wayland_dialog_context`
/// with [`shortcuts::valid_token`] so an invalid handle releases `export_id`
/// immediately on the GUI thread, passes non-empty activation tokens through
/// for `shortcuts::open_configure_dialog` to validate once, and falls back to
/// `parent_x11_xid` on X11 (#631).
fn build_dialog_context<F>(
    export_id: u64,
    raw_wayland_handle: &str,
    raw_wayland_token: &str,
    parent_xid: u64,
    release_now: impl FnOnce(u64),
    make_unexport: F,
) -> (Option<String>, Option<shortcuts::ParentWindow>)
where
    F: FnOnce(u64) -> Box<dyn FnOnce() + Send>,
{
    let token = (!raw_wayland_token.is_empty()).then(|| raw_wayland_token.to_owned());
    if let Some(handle) = shortcuts::valid_token(raw_wayland_handle) {
        let unexport = (export_id != 0).then(|| make_unexport(export_id));
        return (
            token,
            Some(shortcuts::ParentWindow::Wayland { handle, unexport }),
        );
    }
    if export_id != 0 {
        release_now(export_id);
    }
    let parent = (parent_xid != 0).then_some(shortcuts::ParentWindow::X11(parent_xid));
    (token, parent)
}

impl qobject::Launcher {
    fn start_args(&self) -> QStringList {
        let cwd = std::env::current_dir().unwrap_or_default();
        list(instance::start_args(std::env::args_os().skip(1), &cwd))
    }

    fn open_web_url(&self, url: &QString) -> bool {
        open_validated_web_url(&url.to_string(), |clean| {
            qobject::open_web_url_cpp(&QString::from(clean))
        })
    }

    fn configure_shortcut(&self) {
        let description = crate::bridge::texts::strings().get("sendClipboard", &[]);
        // Acquire Wayland xdg-foreign-v2 parent handle and a fresh
        // xdg-activation-v1 token on the Qt GUI thread (#631); on X11 or
        // headless, fall back to the X11 window ID (#54).
        let mut raw_handle = QString::default();
        let mut raw_token = QString::default();
        let export_id = qobject::acquire_wayland_dialog_context(&mut raw_handle, &mut raw_token);
        let parent_xid = if export_id == 0 {
            qobject::parent_x11_xid()
        } else {
            0
        };
        let qt_thread = self.qt_thread();
        let (token, parent) = build_dialog_context(
            export_id,
            &raw_handle.to_string(),
            &raw_token.to_string(),
            parent_xid,
            qobject::release_wayland_parent,
            |id| {
                Box::new(move || {
                    let _ = qt_thread.queue(move |_| {
                        qobject::release_wayland_parent(id);
                    });
                })
            },
        );
        self.rust().shortcuts.configure(description, token, parent);
    }
}

impl cxx_qt::Initialize for qobject::Launcher {
    fn initialize(mut self: Pin<&mut Self>) {
        let cmd = shortcuts::command_for(instance::Package::current());
        self.as_mut().set_shortcut_command(QString::from(cmd));

        let thread = self.qt_thread();
        instance::listen(move |o| {
            // Gone with the window: nothing is left to show it in.
            // `theme::host::init_env()` snapshotted every Rust-read env var
            // before worker threads started, so setting XDG_ACTIVATION_TOKEN
            // on the Qt GUI thread immediately before `opened` /
            // `requestActivate()` does not race with Rust `std::env` reads
            // (#178, #770).
            let _ = thread.queue(move |obj| {
                if let Some(t) = &o.token {
                    qobject::set_activation_token(&QString::from(t.as_str()));
                }
                obj.opened(list(o.request.args()));
            });
        });

        let state_thread = self.qt_thread();
        let act_thread = self.qt_thread();
        let handle = shortcuts::start(shortcuts::Callbacks {
            state: Box::new(move |supported, trigger| {
                let _ = state_thread.queue(move |mut obj| {
                    obj.as_mut().set_shortcut_ready(true);
                    obj.as_mut().set_shortcut_supported(supported);
                    obj.as_mut()
                        .set_shortcut_trigger(QString::from(trigger.as_str()));
                });
            }),
            activated: Box::new(move |token| {
                let _ = act_thread.queue(move |obj| {
                    if let Some(t) = &token {
                        qobject::set_activation_token(&QString::from(t.as_str()));
                    }
                    obj.opened(list(vec!["--screen=clipboard".to_owned()]));
                });
            }),
        });
        self.as_mut().rust_mut().shortcuts = handle;
    }
}

#[cfg(test)]
mod tests {
    use super::{open_validated_web_url, rfc3986_encode_normalized, rfc3986_web_url};

    #[test]
    fn dangerous_or_malformed_urls_never_reach_desktop_services() {
        for bad in [
            "",
            "   ",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "totaldrop://r/7-harbor-rocket",
            "https://user:pass@evil.example.com/",
            "https://google.com@evil.example.com/",
            "https://example.com/\u{202E}fdp.exe",
            "http://2130706433/",
            "http://0x7f.0.0.1/",
            "See https://totaldrop.app",
        ] {
            let mut called = false;
            let ok = open_validated_web_url(bad, |_| {
                called = true;
                true
            });
            assert!(!ok, "{bad:?} should return false");
            assert!(!called, "{bad:?} must not reach open_web_url_cpp");
        }
    }

    #[test]
    fn valid_web_urls_pass_normalized_punycode_and_propagate_result() {
        let mut seen = String::new();
        let ok = open_validated_web_url("  HTTPS://аррӏе.com/login\r\n", |clean| {
            seen = clean.to_owned();
            true
        });
        assert!(ok);
        assert_eq!(seen, "https://xn--80ak6aa92e.com/login");

        let failed = open_validated_web_url("https://totaldrop.app/docs", |_| false);
        assert!(!failed);
    }

    #[test]
    fn encodes_whatwg_characters_to_rfc3986_for_qurl_strict_mode() {
        let cases = [
            (
                "https://en.wikipedia.org/w/api.php?action=query&titles=A|B",
                "https://en.wikipedia.org/w/api.php?action=query&titles=A%7CB",
            ),
            (
                "https://example.com/items?filter[status]=open",
                "https://example.com/items?filter%5Bstatus%5D=open",
            ),
            (
                "https://example.com/p^1`2{3}\"4<5>6?q=^`{}\"<>#f^`{}\"<>[|]",
                "https://example.com/p%5E1%602%7B3%7D%224%3C5%3E6?q=%5E%60%7B%7D%22%3C%3E#f%5E%60%7B%7D%22%3C%3E%5B%7C%5D",
            ),
            (
                "https://example.com/100%?a=%20&b=%7c&c=%2G&d=%%20",
                "https://example.com/100%25?a=%20&b=%7c&c=%252G&d=%25%20",
            ),
            (
                "https://example.com/docs#sec#sub#third",
                "https://example.com/docs#sec%23sub%23third",
            ),
            (
                "http://[::1]:8080/path[1]|2",
                "http://[::1]:8080/path%5B1%5D%7C2",
            ),
            ("https://münchen.de/a|b", "https://xn--mnchen-3ya.de/a%7Cb"),
        ];
        for (raw, expected) in cases {
            let got = rfc3986_web_url(raw);
            assert_eq!(got.as_deref(), Some(expected), "input: {raw}");
            // Re-validating an already RFC 3986-encoded URL never double-encodes.
            assert_eq!(
                rfc3986_web_url(expected).as_deref(),
                Some(expected),
                "idempotence: {expected}"
            );
        }
    }

    #[test]
    fn rejects_urls_exceeding_strict_length_bound() {
        let prefix = "https://example.com/";
        let exact = format!("{prefix}{}", "|".repeat(676));
        let encoded = rfc3986_encode_normalized(&exact);
        assert_eq!(encoded.as_ref().map(String::len), Some(2048));

        let extracted = rfc3986_web_url(&exact).expect("676 pipes fit in 2048 encoded bytes");
        assert_eq!(extracted.len(), 2048);
        let mut opened = None;
        assert!(open_validated_web_url(&extracted, |clean| {
            opened = Some(clean.to_owned());
            true
        }));
        assert_eq!(opened.as_deref(), Some(extracted.as_str()));

        let one_over = format!("{prefix}{}", "|".repeat(677));
        assert_eq!(rfc3986_encode_normalized(&one_over), None);
        assert_eq!(rfc3986_web_url(&one_over), None);

        let seven_hundred = format!("{prefix}{}", "|".repeat(700));
        assert_eq!(rfc3986_web_url(&seven_hundred), None);

        let over_proto = format!("{prefix}{}", "a".repeat(2040));
        assert_eq!(rfc3986_web_url(&over_proto), None);
    }

    #[test]
    fn dialog_context_validates_wayland_strings_and_cleans_up_exports() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU64, Ordering};

        use super::build_dialog_context;
        use crate::shortcuts::ParentWindow;

        // 1. Valid Wayland handle + fresh activation token -> keeps export until drop.
        let released = Arc::new(AtomicU64::new(0));
        let rel_cb = Arc::clone(&released);
        let mut eager_1 = 0u64;
        let (tok, parent) = build_dialog_context(
            7,
            "wayland-export-handle_1",
            "xdg-act-token-42",
            0,
            |id| eager_1 = id,
            |id| {
                Box::new(move || {
                    rel_cb.store(id, Ordering::Release);
                })
            },
        );
        assert_eq!(eager_1, 0);
        assert_eq!(tok.as_deref(), Some("xdg-act-token-42"));
        assert!(matches!(
            parent.as_ref(),
            Some(ParentWindow::Wayland { handle, .. }) if handle == "wayland-export-handle_1"
        ));
        assert_eq!(released.load(Ordering::Acquire), 0);
        drop(parent);
        assert_eq!(released.load(Ordering::Acquire), 7);

        // 2. Malformed Wayland handle with non-zero export_id -> releases immediately.
        let mut eager_2 = 0u64;
        let mut deferred_2 = false;
        let (tok_bad, parent_bad) = build_dialog_context(
            9,
            "bad\nhandle",
            "good-token",
            0,
            |id| eager_2 = id,
            |_| {
                deferred_2 = true;
                Box::new(|| {})
            },
        );
        assert_eq!(eager_2, 9);
        assert!(!deferred_2);
        assert_eq!(tok_bad.as_deref(), Some("good-token"));
        assert!(parent_bad.is_none());

        // 3. Non-empty activation token is forwarded for shortcuts::open_configure_dialog
        // to validate once, while valid Wayland handle stays.
        let mut eager_3 = 0u64;
        let (tok_forwarded, parent_ok) = build_dialog_context(
            11,
            "good-handle",
            "bad token with space",
            0,
            |id| eager_3 = id,
            |_| Box::new(|| {}),
        );
        assert_eq!(eager_3, 0);
        assert_eq!(tok_forwarded.as_deref(), Some("bad token with space"));
        assert!(matches!(parent_ok, Some(ParentWindow::Wayland { .. })));

        // 4. Non-Wayland (export_id == 0) falls back to X11 XID.
        let mut eager_4 = 0u64;
        let mut deferred_4 = false;
        let (tok_x11, parent_x11) = build_dialog_context(
            0,
            "",
            "",
            0x2a,
            |id| eager_4 = id,
            |_| {
                deferred_4 = true;
                Box::new(|| {})
            },
        );
        assert_eq!(eager_4, 0);
        assert!(!deferred_4);
        assert_eq!(tok_x11, None);
        assert!(matches!(parent_x11, Some(ParentWindow::X11(0x2a))));
    }
}
