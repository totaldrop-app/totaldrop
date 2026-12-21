// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! `totaldrop`: the command-line client.

use std::io::{IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::Duration;

use clap::{
    Arg as ClapArg, ArgAction, CommandFactory as _, FromArgMatches as _, Parser, Subcommand,
};
use totaldrop_core::store::{
    IncomingLink, StoreReceiveOptions, StoreSendOptions, container_id_from_arg,
    delete_link_with_token, report_abuse, send_link, send_text_link,
};
use totaldrop_core::{
    Event, Events, IncomingOffer, PathOptions, PreparedSend, ReceiveOptions, SendOptions, Stop,
};
use totaldrop_l10n::{Arg, Domain, Strings, is_yes, reveal_controls as visible, reveal_text};
use totaldrop_proto::TransferCode;
use totaldrop_proto::store::{
    AbuseCategory, DEFAULT_TTL_SECS, MAX_TTL_SECS, MIN_TTL_SECS, OfflineLink,
};

mod sandbox;

// The doc comments are the English help; `help` puts each in the person's
// language from l10n/cli under the key named next to it.
#[derive(Parser)]
#[command(
    name = "totaldrop",
    version,
    about = "Send any file to anyone, anywhere, end-to-end encrypted."
)]
struct Cli {
    /// Rendezvous server. Only wss:// is allowed, except ws:// on this machine.
    #[arg(long, global = true, env = "TOTALDROP_SERVER")]
    server: Option<String>,
    /// Relay for when no direct path works. When receiving, the sender's
    /// relay is used only if it is this same address. An empty value turns
    /// the relay off.
    #[arg(long, global = true, env = "TOTALDROP_RELAY")]
    relay: Option<String>,
    /// STUN server (host:port) that tells this device its public address.
    /// An empty value turns it off.
    #[arg(long, global = true, env = "TOTALDROP_STUN")]
    stun: Option<String>,
    /// Never connect directly and announce no IP address: everything goes
    /// through the relay. Slower, but the other side never learns your
    /// address. When receiving, the sender must use the same relay.
    #[arg(long, global = true)]
    relay_only: bool,
    /// Path to a signed CBOR community relay directory (off by default).
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        conflicts_with = "relay",
        requires_all = ["relay_directory_key", "community_relay"]
    )]
    relay_directory: Option<PathBuf>,
    /// Trusted 32-byte Ed25519 public key in hex (64 chars; repeatable for key rotation).
    #[arg(
        long,
        global = true,
        value_name = "HEX",
        conflicts_with = "relay",
        requires_all = ["relay_directory", "community_relay"]
    )]
    relay_directory_key: Vec<String>,
    /// Explicitly choose a relay ID from the verified community relay directory.
    #[arg(
        long,
        global = true,
        value_name = "ID",
        conflicts_with = "relay",
        requires_all = ["relay_directory", "relay_directory_key"]
    )]
    community_relay: Option<String>,
    /// Minimum accepted directory sequence number for anti-rollback (default: 0).
    #[arg(
        long,
        global = true,
        value_name = "N",
        conflicts_with = "relay",
        requires_all = ["relay_directory", "relay_directory_key", "community_relay"]
    )]
    relay_directory_min_sequence: Option<u64>,
    /// Store server for offline links. Only https:// is allowed, except
    /// http:// on this machine.
    #[arg(long, global = true, env = "TOTALDROP_STORE")]
    store: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Send files and folders, and print a transfer code for the receiver.
    Send {
        /// Files or folders to send; - sends the text read from standard
        /// input.
        #[arg(required_unless_present = "text", conflicts_with = "text")]
        paths: Vec<PathBuf>,
        /// Send this text instead of files: the receiver sees it rather
        /// than a file.
        #[arg(long)]
        text: Option<String>,
        /// Use a three-word code (33 bits) instead of two.
        #[arg(long, conflicts_with = "link")]
        strong: bool,
        /// Upload an encrypted copy and print a link that works while you are
        /// offline.
        #[arg(long)]
        link: bool,
        /// How long the offline link lasts, between 1h and 7d (default 7d).
        #[arg(long, requires = "link", value_name = "DURATION")]
        expires: Option<String>,
    },
    /// Receive files with a transfer code, for example 7-harbor-rocket.
    Receive {
        /// The transfer code you were given.
        code: String,
        /// Folder to save into (default: the current folder; in Flatpak,
        /// ~/Downloads/TotalDrop).
        #[arg(long, short)]
        out: Option<PathBuf>,
        /// Accept without asking.
        #[arg(long, short)]
        yes: bool,
    },
    /// Check a transfer code and show its canonical form.
    Code {
        /// A transfer code, for example 7-harbor-rocket.
        code: String,
    },
    /// Delete an offline link before it expires.
    Revoke {
        /// The offline link or its container identifier.
        #[arg(allow_hyphen_values = true)]
        link: String,
        /// The delete token printed when the link was created.
        #[arg(
            long,
            env = "TOTALDROP_DELETE_TOKEN",
            value_name = "TOKEN",
            allow_hyphen_values = true
        )]
        token: String,
    },
    /// Report an abusive offline link to the store server without sending its key.
    Report {
        /// The offline link or its container identifier.
        #[arg(allow_hyphen_values = true)]
        link: String,
        /// Reason for the report: malware, illegal, harassment, spam or other.
        #[arg(long, value_name = "CATEGORY")]
        category: String,
    },
}

/// Write a line to standard error without panicking if the terminal has hung
/// up (`EIO` on `SIGHUP`) or the pipe has closed.
fn errln(msg: &str) {
    let _ = writeln!(std::io::stderr(), "{msg}");
}

/// Prints events to stderr; progress at most once per percent.
fn printer(s: Arc<Strings>) -> Events {
    let last = Arc::new(AtomicU64::new(u64::MAX));
    Arc::new(move |event| match event {
        Event::Waiting => errln(&s.get("cliWaiting", &[])),
        Event::Connected { words } => {
            errln(&s.get("cliConnected", &[]));
            let words = words.join(" ");
            errln(&s.get("cliVerification", &[("words", Arg::Text(&words))]));
        }
        Event::Progress { done, total } => {
            let pct = done.saturating_mul(100).checked_div(total).unwrap_or(100);
            if last.swap(pct, Ordering::Relaxed) != pct {
                let (done_s, total_s) = (s.bytes(done), s.bytes(total));
                let line = s.get(
                    "cliProgress",
                    &[
                        ("percent", Arg::Count(pct)),
                        ("done", Arg::Text(&done_s)),
                        ("total", Arg::Text(&total_s)),
                    ],
                );
                // On a terminal, clear the rest of the line: a shorter
                // translation must not leave old characters behind.
                let clear = if std::io::stderr().is_terminal() {
                    "\x1b[K"
                } else {
                    ""
                };
                let _ = write!(std::io::stderr(), "\r{line}{clear}");
                let _ = std::io::stderr().flush();
                if done >= total {
                    errln("");
                }
            }
        }
    })
}

/// Help text keys of the arguments, by command (`""` for the top level) and
/// argument id.
const ARG_HELP: [(&str, &str, &str); 22] = [
    ("", "server", "cliHelpServer"),
    ("", "relay", "cliHelpRelay"),
    ("", "stun", "cliHelpStun"),
    ("", "relay_only", "cliHelpRelayOnly"),
    ("", "relay_directory", "cliHelpRelayDirectory"),
    ("", "relay_directory_key", "cliHelpRelayDirectoryKey"),
    ("", "community_relay", "cliHelpCommunityRelay"),
    (
        "",
        "relay_directory_min_sequence",
        "cliHelpRelayDirectoryMinSequence",
    ),
    ("", "store", "cliHelpStore"),
    ("send", "paths", "cliHelpSendPaths"),
    ("send", "strong", "cliHelpSendStrong"),
    ("send", "text", "cliHelpSendText"),
    ("send", "link", "cliHelpSendLink"),
    ("send", "expires", "cliHelpSendExpires"),
    ("receive", "code", "cliHelpReceiveCode"),
    ("receive", "out", "cliHelpReceiveOut"),
    ("receive", "yes", "cliHelpReceiveYes"),
    ("code", "code", "cliHelpCodeCode"),
    ("revoke", "link", "cliHelpRevokeLink"),
    ("revoke", "token", "cliHelpRevokeToken"),
    ("report", "link", "cliHelpReportLink"),
    ("report", "category", "cliHelpReportCategory"),
];

/// Help text keys of the commands.
const COMMAND_HELP: [(&str, &str); 6] = [
    ("", "cliHelpAbout"),
    ("send", "cliHelpSend"),
    ("receive", "cliHelpReceive"),
    ("code", "cliHelpCode"),
    ("revoke", "cliHelpRevoke"),
    ("report", "cliHelpReport"),
];

/// The command line with its help in the language of `s`: descriptions,
/// headings and the help and version flags. Clap's own error messages
/// stay English.
fn help(s: &Strings) -> clap::Command {
    // A command's own options, then the shared ones, then help and version.
    const SHARED: usize = 100;
    const LAST: usize = 1000;
    let t = |key: &str| s.get(key, &[]);
    let (options, arguments) = (t("cliHelpOptions"), t("cliHelpArguments"));
    let template = format!(
        "{{about-with-newline}}\n{}: {{usage}}\n\n{{all-args}}{{after-help}}",
        t("cliHelpUsage")
    );
    let localize = |name: &str, cmd: clap::Command| {
        let mut cmd = cmd
            .help_template(template.clone())
            .subcommand_help_heading(t("cliHelpCommands"))
            .disable_help_flag(true)
            .arg(
                ClapArg::new("help")
                    .short('h')
                    .long("help")
                    .action(ArgAction::Help)
                    .help(t("cliHelpHelp"))
                    .display_order(LAST),
            );
        if let Some((_, key)) = COMMAND_HELP.iter().find(|(c, _)| *c == name) {
            cmd = cmd.about(t(key));
        }
        let ids: Vec<String> = cmd
            .get_arguments()
            .map(|a| a.get_id().to_string())
            .collect();
        for (i, id) in ids.into_iter().enumerate() {
            cmd = cmd.mut_arg(&id, |a| {
                // The shared options follow a command's own.
                let a = if name.is_empty() && a.get_display_order() < LAST {
                    a.display_order(SHARED.saturating_add(i))
                } else {
                    a
                };
                let a = match ARG_HELP.iter().find(|(c, i, _)| *c == name && *i == id) {
                    Some((_, _, key)) => a.help(t(key)),
                    None => a,
                };
                let heading = if a.is_positional() {
                    &arguments
                } else {
                    &options
                };
                a.help_heading(heading.clone())
            });
        }
        cmd
    };
    let cmd = Cli::command()
        .styles(clap::builder::styling::Styles::plain())
        .disable_version_flag(true)
        .arg(
            ClapArg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Version)
                .help(t("cliHelpVersion"))
                .display_order(LAST),
        );
    let mut cmd = localize("", cmd).mut_subcommands(|sub| {
        let name = sub.get_name().to_owned();
        localize(&name, sub)
    });
    // Clap adds `help` as a command only when it builds the parser. Built
    // here, `help help` lists the commands instead of taking them as
    // arguments, and its own lines stay English; nothing else changes.
    cmd.build();
    cmd.mut_subcommand("help", |h| h.about(t("cliHelpHelpCommand")))
}

fn server(cli: Option<String>) -> String {
    cli.unwrap_or_else(|| totaldrop_core::rendezvous::DEFAULT_SERVER.to_owned())
}

fn gateway() -> totaldrop_core::portmap::Gateway {
    #[cfg(debug_assertions)]
    if let Ok(val) = std::env::var("TOTALDROP_TEST_GATEWAY") {
        if val.is_empty() {
            return totaldrop_core::portmap::Gateway::Off;
        }
        if let Ok(addr) = val.parse::<std::net::SocketAddr>()
            && addr.ip().is_loopback()
        {
            return totaldrop_core::portmap::Gateway::At(addr);
        }
    }
    totaldrop_core::portmap::Gateway::Auto
}

fn store_url(cli: Option<String>) -> String {
    cli.unwrap_or_else(|| totaldrop_core::store::DEFAULT_STORE.to_owned())
}

/// Parse an offline link expiry duration such as `1h`, `24h`, `3d`, or `7d`
/// into seconds within `MIN_TTL_SECS..=MAX_TTL_SECS`.
fn parse_expires(raw: &str) -> Result<u64, ()> {
    let trimmed = raw.trim();
    if trimmed.len() < 2 {
        return Err(());
    }
    let unit = trimmed.as_bytes().last().copied().ok_or(())?;
    let mult: u64 = match unit {
        b's' | b'S' => 1,
        b'm' | b'M' => 60,
        b'h' | b'H' => 3_600,
        b'd' | b'D' => 86_400,
        _ => return Err(()),
    };
    let num_str = trimmed.get(..trimmed.len().saturating_sub(1)).ok_or(())?;
    if num_str.is_empty() || !num_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(());
    }
    let value: u64 = num_str.parse().map_err(|_| ())?;
    let secs = value.checked_mul(mult).ok_or(())?;
    if !(MIN_TTL_SECS..=MAX_TTL_SECS).contains(&secs) {
        return Err(());
    }
    Ok(secs)
}

fn format_duration(secs: u64) -> String {
    if secs.is_multiple_of(86_400) {
        format!("{}d", secs / 86_400)
    } else if secs.is_multiple_of(3_600) {
        format!("{}h", secs / 3_600)
    } else if secs.is_multiple_of(60) {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

fn paths(relay: Option<String>, stun: Option<String>, relay_only: bool) -> PathOptions {
    PathOptions {
        relay: relay.unwrap_or_else(|| totaldrop_core::relay::DEFAULT_RELAY.to_owned()),
        stun: stun.unwrap_or_else(|| totaldrop_core::relay::DEFAULT_STUN.to_owned()),
        relay_only,
        gateway: gateway(),
        network_change: None,
    }
}

/// Resolve an explicitly opted-in community relay from a signed CBOR directory,
/// or leave `relay` unchanged when no community relay flags were supplied (off
/// by default).
fn resolve_relay(
    relay: Option<String>,
    relay_directory: Option<&std::path::Path>,
    relay_directory_keys: &[String],
    community_relay: Option<&str>,
    min_sequence: Option<u64>,
    now_unix_secs: u64,
) -> Result<Option<String>, String> {
    let any_community = relay_directory.is_some()
        || !relay_directory_keys.is_empty()
        || community_relay.is_some()
        || min_sequence.is_some();
    if !any_community {
        return Ok(relay);
    }
    if relay.is_some() {
        return Err(
            "--community-relay cannot be combined with --relay or TOTALDROP_RELAY".to_owned(),
        );
    }
    let Some(dir_path) = relay_directory else {
        return Err("community relay opt-in requires --relay-directory".to_owned());
    };
    let Some(relay_id) = community_relay else {
        return Err("community relay opt-in requires --community-relay".to_owned());
    };
    if relay_directory_keys.is_empty() {
        return Err(
            "community relay opt-in requires at least one --relay-directory-key".to_owned(),
        );
    }
    let mut trusted_keys = Vec::with_capacity(relay_directory_keys.len());
    for hex in relay_directory_keys {
        let key = totaldrop_core::relay_directory::TrustedDirectoryKey::from_hex(hex).ok_or_else(
            || {
                "invalid --relay-directory-key: expected 64 hexadecimal characters (32-byte Ed25519 public key)".to_owned()
            },
        )?;
        trusted_keys.push(key);
    }
    let raw = read_directory_file(dir_path)?;
    let verified = totaldrop_core::relay_directory::verify_relay_directory(
        &raw,
        &trusted_keys,
        now_unix_secs,
        min_sequence.unwrap_or(0),
    )
    .map_err(|e| format!("community relay directory verification failed: {e}"))?;
    let chosen = verified
        .select(relay_id)
        .map_err(|e| format!("community relay selection failed: {e}"))?;
    totaldrop_core::relay::check_url(&chosen.url)
        .map_err(|e| format!("community relay URL rejected: {e}"))?;
    Ok(Some(chosen.url.clone()))
}

fn read_directory_file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    // Inspect metadata before opening so directories, FIFOs, sockets, and
    // device nodes are rejected without blocking on open().
    let meta =
        std::fs::metadata(path).map_err(|e| format!("could not open relay directory: {e}"))?;
    if !meta.is_file() {
        return Err("relay directory path must be a regular file".to_owned());
    }
    let file =
        std::fs::File::open(path).map_err(|e| format!("could not open relay directory: {e}"))?;
    let opened = file
        .metadata()
        .map_err(|e| format!("could not inspect relay directory: {e}"))?;
    if !opened.is_file() {
        return Err("relay directory path must be a regular file".to_owned());
    }
    let limit = u64::try_from(
        totaldrop_proto::relay_directory::MAX_RELAY_DIRECTORY_BYTES.saturating_add(1),
    )
    .unwrap_or(u64::MAX);
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(file, limit), &mut raw)
        .map_err(|e| format!("could not read relay directory: {e}"))?;
    if raw.len() > totaldrop_proto::relay_directory::MAX_RELAY_DIRECTORY_BYTES {
        return Err(format!(
            "community relay directory verification failed: {}",
            totaldrop_proto::relay_directory::RelayDirectoryError::TooLarge
        ));
    }
    Ok(raw)
}

fn now_unix_secs() -> Result<u64, String> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| "system clock is before the Unix epoch".to_owned())
}

/// How long a stopped transfer may take to tell the other side and end
/// before it is dropped so its router port can close; matches the desktop
/// window's quit bound (#433, #527).
const STOPPING: Duration = Duration::from_millis(1500);

/// How long an aborted task gets to unwind and drop what it held.
const ABORTED: Duration = Duration::from_millis(200);

/// Stops the transfer on `SIGINT`, `SIGTERM` or `SIGHUP` and remembers which
/// signal arrived (`130`, `143` or `129`) for the process's exit code (#527).
struct SignalStop {
    stop: Stop,
    code: Arc<AtomicU8>,
}

impl SignalStop {
    fn new() -> Self {
        Self {
            stop: Stop::new(),
            code: Arc::new(AtomicU8::new(0)),
        }
    }

    /// Register the signal handlers on `runtime` before any transfer starts,
    /// so no signal slips past. Ctrl-C tells the person how to exit at once
    /// with a second Ctrl-C; `SIGTERM` and `SIGHUP` stop quietly because a
    /// closing terminal or session may send both together. On Linux, an
    /// inherited ignored `SIGHUP` (such as under `nohup`) is left ignored.
    fn install(&self, runtime: &tokio::runtime::Runtime, s: &Arc<Strings>) -> Stop {
        let (handle, code, s) = (self.stop.clone(), Arc::clone(&self.code), Arc::clone(s));
        let _enter = runtime.enter();
        #[cfg(unix)]
        let (mut interrupt, mut terminate, mut hangup) = {
            use tokio::signal::unix::{SignalKind, signal};
            (
                signal(SignalKind::interrupt()).ok(),
                signal(SignalKind::terminate()).ok(),
                if sighup_ignored() {
                    None
                } else {
                    signal(SignalKind::hangup()).ok()
                },
            )
        };
        runtime.spawn(async move {
            #[cfg(unix)]
            let first = {
                async fn recv(sig: &mut Option<tokio::signal::unix::Signal>) -> Option<()> {
                    match sig {
                        Some(s) => s.recv().await,
                        None => None,
                    }
                }
                tokio::select! {
                    Some(()) = recv(&mut interrupt) => 130_u8,
                    Some(()) = recv(&mut terminate) => 143_u8,
                    Some(()) = recv(&mut hangup) => 129_u8,
                    else => return,
                }
            };
            #[cfg(not(unix))]
            let first = if tokio::signal::ctrl_c().await.is_ok() {
                130_u8
            } else {
                return;
            };
            let _ = code.compare_exchange(0, first, Ordering::AcqRel, Ordering::Acquire);
            if first == 130 {
                errln("");
                errln(&s.get("cliStopping", &[]));
            }
            handle.stop();
            #[cfg(unix)]
            let again = first == 130
                && match &mut interrupt {
                    Some(i) => i.recv().await.is_some(),
                    None => false,
                };
            #[cfg(not(unix))]
            let again = tokio::signal::ctrl_c().await.is_ok();
            if again {
                std::process::exit(130);
            }
        });
        self.stop.clone()
    }

    fn exit_code(&self) -> ExitCode {
        match self.code.load(Ordering::Acquire) {
            0 => ExitCode::from(130),
            c => ExitCode::from(c),
        }
    }
}

/// The outcome of [`run_then_release`]: `Some` of the work's result, `None`
/// when a stopped task did not finish within `stopping` and was dropped so
/// its router port could release (#527), or the panic it ended with (#433).
type Ran<T> = Result<Option<T>, Box<dyn std::any::Any + Send>>;

/// Run `work`, then `release`, on `runtime`. `release` runs also when `work`
/// panics or when `stop` fires and a silent peer keeps `work` waiting past
/// `stopping`: what the work held (a router port, #433, #527) is dropped and
/// its release sent while the runtime still runs. The caller resumes a panic
/// afterwards.
fn run_then_release<T: Send + 'static>(
    runtime: &tokio::runtime::Runtime,
    stop: &Stop,
    stopping: Duration,
    work: impl std::future::Future<Output = T> + Send + 'static,
    release: impl std::future::Future<Output = ()>,
) -> Ran<T> {
    // As a task, a panic or post-stop abort unwinds only the task: its locals
    // drop while the runtime runs, and a panic comes back as a value.
    let outcome = runtime.block_on(async {
        let mut task = runtime.spawn(work);
        tokio::select! {
            res = &mut task => Some(res),
            () = stop.stopped() => match tokio::time::timeout(stopping, &mut task).await {
                Ok(res) => Some(res),
                Err(_) => {
                    task.abort();
                    match tokio::time::timeout(ABORTED, &mut task).await {
                        Ok(Ok(val)) => Some(Ok(val)),
                        Ok(Err(e)) if e.is_panic() => Some(Err(e)),
                        Ok(Err(_)) | Err(_) => None,
                    }
                }
            },
        }
    });
    let ran = match outcome {
        Some(Ok(val)) => Ok(Some(val)),
        None => Ok(None),
        Some(Err(e)) => Err(match e.try_into_panic() {
            Ok(panic) => panic,
            // Not cancelled by `stop`, and no panic hook saw it: told here,
            // and kept as a panic so it is not lost.
            Err(e) => {
                errln(&format!("totaldrop: {e}"));
                Box::new(e.to_string())
            }
        }),
    };
    runtime.block_on(release);
    ran
}

/// What a send sends: files, or a text (#313).
enum What {
    Files(Vec<PathBuf>),
    Text(String),
}

/// What `send` was asked to send: `--text`, `-` alone for the text on
/// standard input, or files (`./-` for a file named `-`). A text must be
/// UTF-8, not empty, and at most [`totaldrop_core::MAX_TEXT`] bytes; the
/// person is told otherwise. Reading from a `terminal`, they are told how
/// to end the text.
fn what_to_send(
    s: &Strings,
    paths: Vec<PathBuf>,
    text: Option<String>,
    stdin: &mut impl std::io::Read,
    terminal: bool,
) -> Result<What, Failure> {
    let text = match (text, paths.as_slice()) {
        (Some(t), _) => t,
        (None, [one]) if one.as_os_str() == "-" => {
            if terminal {
                // A Windows console ends input with Ctrl-Z, then Enter.
                let key = if cfg!(windows) {
                    "cliTypeTextWindows"
                } else {
                    "cliTypeText"
                };
                eprintln!("{}", s.get(key, &[]));
            }
            let mut bytes = Vec::new();
            // One byte more than allowed is enough to know it is too long.
            let limit = totaldrop_core::MAX_TEXT.saturating_add(1);
            std::io::Read::read_to_end(&mut std::io::Read::take(stdin, limit), &mut bytes)?;
            if bytes.len() as u64 > totaldrop_core::MAX_TEXT {
                return Err(too_long(s));
            }
            match String::from_utf8(bytes) {
                Ok(t) => t,
                Err(_) => {
                    eprintln!("totaldrop: {}", s.get("cliTextNotUtf8", &[]));
                    return Err(Failure::Shown);
                }
            }
        }
        (None, _) if paths.iter().any(|p| p.as_os_str() == "-") => {
            eprintln!("totaldrop: {}", s.get("cliDashAlone", &[]));
            return Err(Failure::Shown);
        }
        _ => return Ok(What::Files(paths)),
    };
    if text.is_empty() {
        eprintln!("totaldrop: {}", s.get("cliTextEmpty", &[]));
        return Err(Failure::Shown);
    }
    if text.len() as u64 > totaldrop_core::MAX_TEXT {
        return Err(too_long(s));
    }
    Ok(What::Text(text))
}

fn too_long(s: &Strings) -> Failure {
    let size = s.bytes(totaldrop_core::MAX_TEXT);
    eprintln!(
        "totaldrop: {}",
        s.get("cliTextTooLong", &[("size", Arg::Text(&size))])
    );
    Failure::Shown
}

/// A received text as the terminal should show it ([`reveal_text`]);
/// into a pipe or a file it goes as it came.
fn shown_text(text: &str, terminal: bool) -> String {
    if terminal {
        reveal_text(text)
    } else {
        text.to_owned()
    }
}

async fn send(
    s: Arc<Strings>,
    server: String,
    paths: PathOptions,
    what: What,
    strong: bool,
    stop: Stop,
) -> Result<(), Failure> {
    errln(&s.get("cliPreparing", &[]));
    let opts = SendOptions {
        server,
        words: if strong { 3 } else { 2 },
        paths,
    };
    let is_text = matches!(what, What::Text(_));
    let prepared = tokio::select! {
        r = async {
            match &what {
                What::Files(files) => PreparedSend::new(&opts, files.clone()).await,
                What::Text(text) => PreparedSend::text(&opts, text, totaldrop_core::TEXT_FILE).await,
            }
        } => r?,
        () = stop.stopped() => return Err(totaldrop_core::Error::Stopped.into()),
    };
    let (entries, total) = prepared.totals();
    if prepared.skipped() > 0 {
        let n = u64::try_from(prepared.skipped()).unwrap_or(u64::MAX);
        errln(&s.get("cliSkipping", &[("count", Arg::Count(n))]));
    }
    let size = s.bytes(total);
    let entries = u64::try_from(entries).unwrap_or(u64::MAX);
    if is_text {
        errln(&s.get("cliSendingText", &[("size", Arg::Text(&size))]));
    } else {
        errln(&s.get(
            "cliSending",
            &[("count", Arg::Count(entries)), ("size", Arg::Text(&size))],
        ));
    }
    errln("");
    errln(&s.get("cliRunThis", &[]));
    // The command itself is never translated: it is what the other side types.
    let _ = writeln!(std::io::stdout(), "totaldrop receive {}", prepared.code());
    let _ = std::io::stdout().flush();
    errln("");
    let report = prepared.run_with(printer(Arc::clone(&s)), stop).await?;
    if report.files_failed > 0 {
        let n = u64::try_from(report.files_failed).unwrap_or(u64::MAX);
        errln(&s.get("cliSendSomeFailed", &[("count", Arg::Count(n))]));
    } else {
        let n = u64::try_from(report.files_ok).unwrap_or(u64::MAX);
        errln(&s.get("cliSendDone", &[("count", Arg::Count(n))]));
    }
    Ok(())
}

async fn send_offline_link(
    s: Arc<Strings>,
    store: String,
    ttl_secs: u64,
    what: What,
    stop: Stop,
) -> Result<(), Failure> {
    errln(&s.get("cliPreparing", &[]));
    let opts = StoreSendOptions {
        store_url: store,
        ttl_secs,
    };
    let receipt = match what {
        What::Files(files) => send_link(&opts, files, printer(Arc::clone(&s)), &stop).await?,
        What::Text(text) => {
            send_text_link(
                &opts,
                &text,
                totaldrop_core::TEXT_FILE,
                printer(Arc::clone(&s)),
                &stop,
            )
            .await?
        }
    };
    if receipt.skipped > 0 {
        let n = u64::try_from(receipt.skipped).unwrap_or(u64::MAX);
        eprintln!("{}", s.get("cliSkipping", &[("count", Arg::Count(n))]));
    }
    let duration = format_duration(ttl_secs);
    eprintln!(
        "{}",
        s.get("cliLinkReady", &[("duration", Arg::Text(&duration))])
    );
    // Print the shareable link alone on stdout so scripts and pipes can capture it cleanly.
    println!("{}", receipt.link);
    eprintln!();
    eprintln!("{}", s.get("cliRunThis", &[]));
    eprintln!("  totaldrop receive {}", receipt.link);
    let token = receipt.delete_token_b64url();
    eprintln!(
        "{}",
        s.get("cliLinkDeleteToken", &[("token", Arg::Text(&token))])
    );
    Ok(())
}

async fn revoke_link(
    s: Arc<Strings>,
    store: String,
    link: String,
    token: String,
    stop: Stop,
) -> Result<(), Failure> {
    let id = container_id_from_arg(&link)?;
    let opts = StoreReceiveOptions::new(store);
    delete_link_with_token(&opts, id, &token, &stop).await?;
    eprintln!("{}", s.get("cliLinkRevoked", &[]));
    Ok(())
}

async fn report_link(
    s: Arc<Strings>,
    store: String,
    link: String,
    category: AbuseCategory,
    stop: Stop,
) -> Result<(), Failure> {
    let id = container_id_from_arg(&link)?;
    let opts = StoreReceiveOptions::new(store);
    report_abuse(&opts, id, category, None, &stop).await?;
    eprintln!("{}", s.get("cliLinkReported", &[]));
    Ok(())
}

/// The code as parsed, in its English form, and the line that says it back
/// before connecting. A pasted code can carry a direction override, so the
/// terminal may show it in another order than the parser reads; the person
/// sees the code that is used, in plain ASCII (#149).
fn connecting_line(
    s: &Strings,
    typed: &str,
) -> Result<(String, String), totaldrop_proto::CodeError> {
    let code = TransferCode::parse(typed)?.to_english();
    let line = s.get("cliConnectingCode", &[("code", Arg::Text(&code))]);
    Ok((code, line))
}

struct ReceiveRequest {
    server: String,
    store: String,
    paths: PathOptions,
    code: String,
    out: Option<PathBuf>,
    yes: bool,
}

async fn receive(s: Arc<Strings>, req: ReceiveRequest, stop: Stop) -> Result<(), Failure> {
    let ReceiveRequest {
        server,
        store,
        paths,
        code,
        out,
        yes,
    } = req;
    let sandboxed = sandbox::sandboxed();
    let dest = match out {
        Some(d) => d,
        None => {
            let d =
                sandbox::default_destination(sandboxed, std::env::current_dir, sandbox::downloads)?;
            if sandboxed {
                // Flatpak makes it at start; if that failed, the check below
                // names the folder.
                let _ = std::fs::create_dir_all(&d);
            }
            d
        }
    };
    // Check the destination, as the core will, before the code is used up.
    let dest = match totaldrop_core::check_destination(&dest) {
        Ok(d) => d,
        Err(totaldrop_core::Error::Io(e)) => {
            // Said here, with the folder's name: better than any generic
            // sentence main could choose.
            errln(&format!(
                "totaldrop: {}",
                destination_error_line(&s, &dest, e.kind())
            ));
            return Err(Failure::Shown);
        }
        Err(e) => return Err(e.into()),
    };
    // Inside Flatpak a writable folder may still be memory only: refuse it
    // before the code is used up, rather than say "Saved" for a file that
    // goes with the sandbox (#350).
    if sandboxed
        && let Ok(table) = std::fs::read_to_string("/proc/self/mountinfo")
        && let Ok(real) = std::fs::canonicalize(&dest)
        && !sandbox::kept(&table, &real)
    {
        errln(&format!(
            "totaldrop: {}",
            folder_not_kept_line(&s, &dest, &sandbox::downloads())
        ));
        return Err(Failure::Shown);
    }
    if OfflineLink::looks_like_link(&code) {
        return receive_offline_link(s, store, code, dest, yes, stop).await;
    }
    let (code, line) = connecting_line(&s, &code).map_err(totaldrop_core::Error::Code)?;
    errln(&line);
    let offer =
        IncomingOffer::connect_with(&ReceiveOptions { server, paths }, &code, &stop).await?;
    let summary = offer.summary().clone();
    errln(&s.get("cliConnected", &[]));
    let words = offer.words().join(" ");
    errln(&s.get("cliVerification", &[("words", Arg::Text(&words))]));
    let size = s.bytes(summary.total_size);
    let count = |n: usize| Arg::Count(u64::try_from(n).unwrap_or(u64::MAX));
    let prompt = if summary.text {
        // A text is shown here, not saved (#313).
        errln(&s.get("cliOfferedText", &[("size", Arg::Text(&size))]));
        s.get("cliPromptShow", &[])
    } else {
        errln(&s.get(
            "cliOffered",
            &[
                ("files", count(summary.files)),
                ("dirs", count(summary.dirs)),
                ("size", Arg::Text(&size)),
            ],
        ));
        for name in summary.top_level.iter().take(10) {
            errln(&format!("  {}", visible(name)));
        }
        if summary.top_level.len() > 10 {
            let more = summary.top_level.len().saturating_sub(10);
            errln(&format!(
                "  {}",
                s.get("cliAndMore", &[("count", count(more))])
            ));
        }
        save_prompt(&s, &dest)
    };
    let yes_words = s.get("cliYes", &[]);
    let accepted = if yes {
        Some(true)
    } else {
        let answer = tokio::task::spawn_blocking(move || {
            // The answer shows in the log only when both are terminals.
            let typed = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
            let line = ask(
                &prompt,
                &mut std::io::stdin().lock(),
                &mut std::io::stderr(),
                typed,
            );
            line.map(|l| is_yes(&l, &yes_words))
        });
        tokio::select! {
            // Join error or a read error on stdin (such as `EIO` when a
            // controlling terminal closes alongside `SIGHUP`) is not a
            // normal "no": stop cleanly rather than exiting with 0 or 1.
            a = answer => a.ok().flatten(),
            // A signal at the question declines, so the sender is not left waiting.
            () = stop.stopped() => None,
        }
    };
    let Some(accepted) = accepted else {
        // Best effort: the sender may be gone already; stopping is the answer.
        let _ = offer.decline().await;
        // When PTY hangup (`EIO` on stdin) woke `ask` just ahead of `SIGHUP`
        // reaching the signal task, give the signal task a moment to record
        // `129` before reading the exit code.
        if !stop.is_stopped() {
            let _ = tokio::time::timeout(Duration::from_millis(50), stop.stopped()).await;
        }
        return Err(totaldrop_core::Error::Stopped.into());
    };
    if !accepted {
        let declined = offer.decline().await;
        // On BSD/macOS a closing terminal can wake `ask` with EOF (`Some("")`)
        // alongside `SIGHUP`; if a signal arrived by now, report the stop.
        if stop.is_stopped() {
            return Err(totaldrop_core::Error::Stopped.into());
        }
        declined?;
        errln(&s.get("cliDeclined", &[]));
        return Ok(());
    }
    let report = if summary.text {
        // In memory: nothing of a text is written to disk (#313).
        offer.accept_text_with(&stop).await?
    } else {
        offer
            .accept_with(&dest, printer(Arc::clone(&s)), &stop)
            .await?
    };
    if let Some(text) = &report.text {
        let terminal = std::io::stdout().is_terminal();
        let mut out = std::io::stdout().lock();
        write!(out, "{}", shown_text(text, terminal))?;
        if terminal && !text.ends_with('\n') {
            writeln!(out)?;
        }
        out.flush()?;
    }
    for p in &report.placed {
        let name = visible(&p.display().to_string());
        errln(&s.get("cliSaved", &[("name", Arg::Text(&name))]));
    }
    if report.files_failed > 0 {
        let n = u64::try_from(report.files_failed).unwrap_or(u64::MAX);
        errln(&s.get("cliReceiveSomeFailed", &[("count", Arg::Count(n))]));
    }
    Ok(())
}

async fn receive_offline_link(
    s: Arc<Strings>,
    store: String,
    link: String,
    dest: PathBuf,
    yes: bool,
    stop: Stop,
) -> Result<(), Failure> {
    eprintln!("{}", s.get("cliConnectingLink", &[]));
    let opts = StoreReceiveOptions::new(store);
    let incoming = IncomingLink::fetch(&opts, &link, &stop).await?;
    let summary = incoming.summary().clone();
    let size = s.bytes(summary.total_size);
    let count = |n: usize| Arg::Count(u64::try_from(n).unwrap_or(u64::MAX));
    let prompt = if summary.text {
        eprintln!("{}", s.get("cliOfferedText", &[("size", Arg::Text(&size))]));
        s.get("cliPromptShow", &[])
    } else {
        eprintln!(
            "{}",
            s.get(
                "cliOffered",
                &[
                    ("files", count(summary.files)),
                    ("dirs", count(summary.dirs)),
                    ("size", Arg::Text(&size)),
                ],
            )
        );
        for name in summary.top_level.iter().take(10) {
            eprintln!("  {}", visible(name));
        }
        if summary.top_level.len() > 10 {
            let more = summary.top_level.len().saturating_sub(10);
            eprintln!("  {}", s.get("cliAndMore", &[("count", count(more))]));
        }
        let shown = dest.display().to_string();
        s.get("cliPromptSave", &[("folder", Arg::Text(&shown))])
    };
    let yes_words = s.get("cliYes", &[]);
    let accepted = yes || {
        let answer = tokio::task::spawn_blocking(move || {
            let typed = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
            let line = ask(
                &prompt,
                &mut std::io::stdin().lock(),
                &mut std::io::stderr(),
                typed,
            );
            line.is_some_and(|l| is_yes(&l, &yes_words))
        });
        tokio::select! {
            a = answer => a.unwrap_or(false),
            () = stop.stopped() => false,
        }
    };
    if stop.is_stopped() {
        return Err(totaldrop_core::Error::Stopped.into());
    }
    if !accepted {
        eprintln!("{}", s.get("cliDeclined", &[]));
        return Ok(());
    }
    let report = if summary.text {
        incoming.download_text(&stop).await?
    } else {
        incoming
            .download_to(&dest, printer(Arc::clone(&s)), &stop)
            .await?
    };
    if let Some(text) = &report.text {
        let terminal = std::io::stdout().is_terminal();
        let mut out = std::io::stdout().lock();
        write!(out, "{}", shown_text(text, terminal))?;
        if terminal && !text.ends_with('\n') {
            writeln!(out)?;
        }
        out.flush()?;
    }
    for p in &report.placed {
        let name = visible(&p.display().to_string());
        eprintln!("{}", s.get("cliSaved", &[("name", Arg::Text(&name))]));
    }
    if report.files_failed > 0 {
        let n = u64::try_from(report.files_failed).unwrap_or(u64::MAX);
        eprintln!(
            "{}",
            s.get("cliReceiveSomeFailed", &[("count", Arg::Count(n))])
        );
    }
    Ok(())
}

/// Asks `prompt` on `out` and reads one line of answer from `input`:
/// `None` on a read error, empty at the end of input. A terminal echoes what
/// is `typed`, Enter included; an answer from a pipe or a file is not
/// echoed, and Ctrl-D echoes no Enter, so then the line is ended here and
/// what comes next does not follow the question (#163).
fn ask(
    prompt: &str,
    input: &mut impl std::io::BufRead,
    out: &mut impl std::io::Write,
    typed: bool,
) -> Option<String> {
    let _ = write!(out, "{prompt}");
    let _ = out.flush();
    let mut line = String::new();
    let read = input.read_line(&mut line);
    if !typed || !line.ends_with('\n') {
        let _ = writeln!(out);
    }
    read.ok().map(|_| line)
}

fn destination_error_line(s: &Strings, dest: &Path, kind: std::io::ErrorKind) -> String {
    let shown = visible(&dest.display().to_string());
    let key = match kind {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => "cliNoFolder",
        _ => "cliFolderNotWritable",
    };
    s.get(key, &[("folder", Arg::Text(&shown))])
}

fn folder_not_kept_line(s: &Strings, folder: &Path, downloads: &Path) -> String {
    let shown = visible(&folder.display().to_string());
    let kept = visible(&downloads.display().to_string());
    s.get(
        "cliFolderNotKept",
        &[
            ("folder", Arg::Text(&shown)),
            ("downloads", Arg::Text(&kept)),
        ],
    )
}

fn save_prompt(s: &Strings, dest: &Path) -> String {
    let shown = visible(&dest.display().to_string());
    s.get("cliPromptSave", &[("folder", Arg::Text(&shown))])
}

fn exit_clap(err: &clap::Error) -> ExitCode {
    // `help()` sets `Styles::plain()` so Clap emits no ANSI sequences of its
    // own; `.ansi()` bypasses `anstream`'s stripper so untrusted 7-bit ESC
    // sequences in arguments or `argv[0]` reach `reveal_text` intact (#778).
    let safe = reveal_text(&err.render().ansi().to_string());
    if err.use_stderr() {
        let mut out = std::io::stderr().lock();
        let _ = write!(out, "{safe}");
        if !safe.ends_with('\n') {
            let _ = writeln!(out);
        }
        let _ = out.flush();
    } else {
        let mut out = std::io::stdout().lock();
        let _ = write!(out, "{safe}");
        if !safe.ends_with('\n') {
            let _ = writeln!(out);
        }
        let _ = out.flush();
    }
    ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(2))
}

fn main() -> ExitCode {
    let strings = Arc::new(Strings::system(Domain::Cli));
    let matches = match help(&strings).try_get_matches() {
        Ok(m) => m,
        Err(e) => return exit_clap(&e),
    };
    let mut cli = match Cli::from_arg_matches(&matches) {
        Ok(cli) => cli,
        Err(e) => {
            let mut cmd = help(&strings);
            return exit_clap(&e.format(&mut cmd));
        }
    };
    if cli.relay_directory.is_some()
        || !cli.relay_directory_key.is_empty()
        || cli.community_relay.is_some()
        || cli.relay_directory_min_sequence.is_some()
    {
        let resolved = now_unix_secs().and_then(|now| {
            resolve_relay(
                cli.relay.take(),
                cli.relay_directory.as_deref(),
                &cli.relay_directory_key,
                cli.community_relay.as_deref(),
                cli.relay_directory_min_sequence,
                now,
            )
        });
        match resolved {
            Ok(url) => cli.relay = url,
            Err(msg) => {
                eprintln!("totaldrop: {}", visible(&msg));
                return ExitCode::from(2);
            }
        }
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("totaldrop: {}", visible(&e.to_string()));
            return ExitCode::FAILURE;
        }
    };
    let route = paths(cli.relay, cli.stun, cli.relay_only);
    if route.relay_only && route.relay.is_empty() {
        eprintln!("totaldrop: {}", strings.get("cliRelayOnlyNeedsRelay", &[]));
        return ExitCode::from(2);
    }
    let strings_for_exit = Arc::clone(&strings);
    let signal = SignalStop::new();
    let sending = matches!(cli.command, Command::Send { .. });
    let result = match cli.command {
        Command::Code { code } => {
            return match TransferCode::parse(&code) {
                Ok(c) => {
                    println!("code:      {c}");
                    println!("canonical: {}", c.canonical());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    errln(&format!("totaldrop: invalid code: {e}"));
                    ExitCode::from(2)
                }
            };
        }
        Command::Send {
            paths,
            text,
            strong,
            link,
            expires,
        } => {
            let ttl_secs = match expires {
                Some(raw) => match parse_expires(&raw) {
                    Ok(secs) => secs,
                    Err(()) => {
                        errln(&format!(
                            "totaldrop: {}",
                            strings.get("cliErrInvalidExpires", &[])
                        ));
                        return ExitCode::from(2);
                    }
                },
                None => DEFAULT_TTL_SECS,
            };
            match what_to_send(
                &strings,
                paths,
                text,
                &mut std::io::stdin().lock(),
                std::io::stdin().is_terminal(),
            ) {
                Ok(what) if link => {
                    let stop = signal.install(&runtime, &strings);
                    run_then_release(
                        &runtime,
                        &signal.stop,
                        STOPPING,
                        send_offline_link(strings, store_url(cli.store), ttl_secs, what, stop),
                        async {},
                    )
                }
                // A port the router opened over UPnP is closed with an HTTP
                // request, which dies with the runtime; wait for it, briefly
                // (#406), also after a panic (#433) or a signal (#527).
                Ok(what) => {
                    let stop = signal.install(&runtime, &strings);
                    run_then_release(
                        &runtime,
                        &signal.stop,
                        STOPPING,
                        send(strings, server(cli.server), route, what, strong, stop),
                        totaldrop_core::portmap::released(),
                    )
                }
                Err(e) => Ok(Some(Err(e))),
            }
        }
        Command::Receive { code, out, yes } => run_then_release(
            &runtime,
            &signal.stop,
            STOPPING,
            receive(
                strings,
                ReceiveRequest {
                    server: server(cli.server),
                    store: store_url(cli.store),
                    paths: route,
                    code,
                    out,
                    yes,
                },
                signal.install(&runtime, &strings_for_exit),
            ),
            totaldrop_core::portmap::released(),
        ),
        Command::Revoke { link, token } => {
            let stop = signal.install(&runtime, &strings);
            run_then_release(
                &runtime,
                &signal.stop,
                STOPPING,
                revoke_link(strings, store_url(cli.store), link, token, stop),
                async {},
            )
        }
        Command::Report { link, category } => {
            let Some(cat) = AbuseCategory::parse(category.trim()) else {
                errln(&format!(
                    "totaldrop: {}",
                    strings.get("cliErrInvalidCategory", &[])
                ));
                return ExitCode::from(2);
            };
            let stop = signal.install(&runtime, &strings);
            run_then_release(
                &runtime,
                &signal.stop,
                STOPPING,
                report_link(strings, store_url(cli.store), link, cat, stop),
                async {},
            )
        }
    };
    let result = match result {
        Ok(Some(result)) => result,
        Ok(None) => Err(Failure::Core(totaldrop_core::Error::Stopped)),
        Err(panic) => {
            // The panic hook, or `run_then_release` for a task that was
            // cancelled, has printed the message already.
            runtime.shutdown_background();
            std::panic::resume_unwind(panic);
        }
    };
    // A question still waiting for a line on stdin, or hashing a stopped
    // send left running, must not keep the process alive.
    runtime.shutdown_background();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Shown) => ExitCode::FAILURE,
        Err(Failure::Core(totaldrop_core::Error::Stopped)) => {
            errln(&strings_for_exit.get("cliStopped", &[]));
            signal.exit_code()
        }
        Err(Failure::Core(e)) => {
            // One sentence in the person's language, then the detail for a
            // bug report, which stays English.
            errln(&format!(
                "totaldrop: {}",
                strings_for_exit.get(error_key(&e, sending), &[])
            ));
            // Why, also in the person's language (#212).
            let cause = e.cause().as_str();
            if !cause.is_empty() {
                errln(&format!(
                    "  {}",
                    strings_for_exit.get(&format!("cause{cause}"), &[])
                ));
            }
            errln(&detail_line(&e));
            ExitCode::FAILURE
        }
    }
}

/// The English detail of an error, for a bug report. It can carry text the
/// other side chose (the reason of its `cancel`, its QUIC close reason), so
/// every control and hidden character is named, as in a received name (T17).
fn detail_line(e: &totaldrop_core::Error) -> String {
    format!("  ({})", visible(&e.to_string()))
}

/// The message for each kind of failure, as the apps show it. Every variant
/// is listed, so a new one has to be given a message. What the server says
/// when no sender uses a code reaches a sender only when its own code
/// expired with nobody coming.
fn error_key(e: &totaldrop_core::Error, sending: bool) -> &'static str {
    use totaldrop_core::Error as E;
    use totaldrop_proto::wire::RejectReason;
    match e {
        E::WrongCode => "cliErrWrongCode",
        E::PeerLeft => "cliErrPeerLeft",
        E::Rejected(RejectReason::Declined) => "cliErrDeclined",
        E::Rejected(RejectReason::TooLarge | RejectReason::NoSpace) => "cliErrNoRoom",
        E::Rejected(RejectReason::Invalid) => "cliErrInvalidOffer",
        E::Cancelled(_) => "cliErrCancelled",
        E::Code(_) => "cliErrInvalidCode",
        E::Link(_) => "cliErrInvalidLink",
        // Only waiting gives "mailbox expired"; allocating does not.
        E::Rendezvous(r) if sending && r == "mailbox expired" => "cliErrCodeExpired",
        E::Rendezvous(_) if e.is_code_not_in_use() => "cliErrCodeNotInUse",
        E::Rendezvous(_) if e.is_bad_server_address() => "cliErrBadServer",
        E::Rendezvous(_) if e.is_rate_limited() => "cliErrRateLimited",
        E::Rendezvous(_) | E::RendezvousTimeout => "cliErrServer",
        E::Store(_) if e.is_store_not_found() => "cliErrLinkNotFound",
        E::Store(_) if e.is_bad_store_address() => "cliErrBadStore",
        E::Store(_) if e.is_store_rate_limited() => "cliErrRateLimited",
        E::Store(_) if e.is_store_too_large() => "cliErrLinkTooLarge",
        E::Store(_) => "cliErrStore",
        E::Connect(_) => "cliErrConnect",
        E::InvalidOffer(_) => "cliErrInvalidOffer",
        E::Io(_) => "cliErrStorage",
        E::Stopped => "cliStopped",
        E::Protocol(_) | E::Random => "cliErrOther",
    }
}

/// How a command ends badly: an error to explain, or one already explained.
#[derive(Debug)]
enum Failure {
    Core(totaldrop_core::Error),
    /// Already printed, in the person's words.
    Shown,
}

impl From<totaldrop_core::Error> for Failure {
    fn from(e: totaldrop_core::Error) -> Self {
        Failure::Core(e)
    }
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Failure::Core(e.into())
    }
}

/// On Linux, checks `/proc/self/status` `SigIgn` bit 0 (`SIGHUP`, signal 1)
/// without `unsafe` so a process launched under `nohup` (or `trap '' HUP`)
/// keeps ignoring `SIGHUP` instead of installing a handler (#527).
#[cfg(unix)]
fn sighup_ignored() -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("TOTALDROP_TEST_CATCH_HUP").is_some() {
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::path::Path;

    use super::{
        ARG_HELP, COMMAND_HELP, Cli, Command, What, ask, connecting_line, destination_error_line,
        detail_line, error_key, folder_not_kept_line, format_duration, help, now_unix_secs,
        parse_expires, paths, proc_status_ignores_sighup, resolve_relay, run_then_release,
        save_prompt, shown_text, what_to_send,
    };
    use clap::FromArgMatches as _;
    use totaldrop_core::relay_directory::{DirectorySigningKey, sign_relay_directory};
    use totaldrop_core::{Error, Stop};
    use totaldrop_l10n::{Domain, Strings, reveal_text};
    use totaldrop_proto::relay_directory::{CommunityRelay, MAX_RELAY_DIRECTORY_BYTES};
    use totaldrop_proto::store::LinkError;
    use totaldrop_proto::wire::RejectReason;

    /// A panic in a send or receive must not skip the release of a router
    /// port (#433). The work holds something whose drop starts a release
    /// on the runtime, as a UPnP mapping does; the release step must see
    /// it finish, and the panic comes back to the caller.
    #[test]
    #[allow(clippy::panic)]
    fn a_panic_in_the_work_still_releases_what_it_held() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        struct Held(Arc<AtomicBool>);
        impl Drop for Held {
            fn drop(&mut self) {
                let done = Arc::clone(&self.0);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    done.store(true, Ordering::SeqCst);
                });
            }
        }

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let stop = Stop::new();
        let done = Arc::new(AtomicBool::new(false));
        let held = Held(Arc::clone(&done));
        let seen = Arc::clone(&done);
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_then_release(
                &runtime,
                &stop,
                Duration::from_secs(2),
                async move {
                    let _held = held;
                    tokio::task::yield_now().await;
                    panic!("a bug in the transfer");
                },
                async move {
                    let _ = tokio::time::timeout(Duration::from_secs(2), async {
                        while !seen.load(Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                    })
                    .await;
                },
            )
        }));
        assert!(
            matches!(ran, Ok(Err(_))),
            "the panic comes back as a value, after the release"
        );
        assert!(done.load(Ordering::SeqCst), "the release finished");
    }

    /// A stopped transfer waiting on a silent peer past `stopping` is dropped
    /// before `release` runs, so its held router port still closes within the
    /// bounded quit timeout (#527).
    #[test]
    fn a_stopped_work_that_does_not_end_in_time_is_dropped_and_releases() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};

        struct Held {
            dropped: Arc<AtomicBool>,
            released: Arc<AtomicBool>,
            release_entered: Option<tokio::sync::oneshot::Receiver<()>>,
            cleanup_done: Option<tokio::sync::oneshot::Sender<()>>,
        }
        impl Drop for Held {
            fn drop(&mut self) {
                self.dropped.store(true, Ordering::SeqCst);
                let released = Arc::clone(&self.released);
                let release_entered = self.release_entered.take();
                let cleanup_done = self.cleanup_done.take();
                tokio::spawn(async move {
                    if let Some(rx) = release_entered {
                        let _ = rx.await;
                    }
                    released.store(true, Ordering::SeqCst);
                    if let Some(tx) = cleanup_done {
                        let _ = tx.send(());
                    }
                });
            }
        }

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let stop = Stop::new();
        let (dropped, released, dropped_before_release) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let (release_entered_tx, release_entered_rx) = tokio::sync::oneshot::channel();
        let (cleanup_done_tx, cleanup_done_rx) = tokio::sync::oneshot::channel();
        let held = Held {
            dropped: Arc::clone(&dropped),
            released: Arc::clone(&released),
            release_entered: Some(release_entered_rx),
            cleanup_done: Some(cleanup_done_tx),
        };
        let (d, seen) = (Arc::clone(&dropped), Arc::clone(&dropped_before_release));
        stop.stop();
        let started = Instant::now();
        let ran = run_then_release(
            &runtime,
            &stop,
            Duration::from_millis(50),
            async move {
                let _held = held;
                std::future::pending::<()>().await
            },
            async move {
                seen.store(d.load(Ordering::SeqCst), Ordering::SeqCst);
                let _ = release_entered_tx.send(());
                let _ = tokio::time::timeout(Duration::from_secs(2), cleanup_done_rx).await;
            },
        );
        assert!(matches!(ran, Ok(None)));
        assert!(
            dropped_before_release.load(Ordering::SeqCst),
            "held resource dropped before release began"
        );
        assert!(released.load(Ordering::SeqCst), "release finished");
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    /// `--help` speaks the person's language, as every other line does
    /// (#171): each description, the headings and the help flag.
    #[test]
    fn help_is_in_the_persons_language() {
        let strings = |tag: &str| {
            Strings::new(
                Domain::Cli,
                &[totaldrop_l10n::locale::parse(tag).unwrap()],
                None,
            )
        };
        help(&strings("en")).debug_assert();
        // Every non-help, non-version CLI argument must have a localized key in ARG_HELP.
        let raw_cmd = <Cli as clap::CommandFactory>::command();
        for arg in raw_cmd.get_arguments() {
            let id = arg.get_id().as_str();
            if !matches!(id, "help" | "version") {
                assert!(
                    ARG_HELP.iter().any(|(c, i, _)| c.is_empty() && *i == id),
                    "top-level argument `{id}` is missing from ARG_HELP"
                );
            }
        }
        for sub in raw_cmd.get_subcommands() {
            let sub_name = sub.get_name();
            for arg in sub.get_arguments() {
                let id = arg.get_id().as_str();
                if !matches!(id, "help" | "version") {
                    assert!(
                        ARG_HELP
                            .iter()
                            .any(|(c, i, _)| (c.is_empty() || *c == sub_name) && *i == id),
                        "subcommand `{sub_name}` argument `{id}` is missing from ARG_HELP"
                    );
                }
            }
        }
        let tr = strings("tr");
        let mut cmd = help(&tr);
        let text = |cmd: &mut clap::Command, name: &str| match name {
            "" => cmd.render_help().to_string(),
            _ => cmd
                .find_subcommand_mut(name)
                .unwrap()
                .render_help()
                .to_string(),
        };
        for name in ["", "send", "receive", "code", "revoke", "report"] {
            let shown = text(&mut cmd, name);
            let mut keys: Vec<&str> = ARG_HELP
                .iter()
                .filter(|(c, _, _)| c.is_empty() || *c == name)
                .map(|(_, _, k)| *k)
                .collect();
            keys.extend(
                COMMAND_HELP
                    .iter()
                    .filter(|(c, _)| *c == name)
                    .map(|(_, k)| *k),
            );
            keys.extend(["cliHelpUsage", "cliHelpOptions", "cliHelpHelp"]);
            if !name.is_empty() {
                keys.push("cliHelpArguments");
            }
            for key in keys {
                let line = tr.get(key, &[]);
                assert!(shown.contains(&line), "{name}: {key} missing:\n{shown}");
            }
            for english in ["Usage", "Options", "Print help", "Arguments"] {
                assert!(!shown.contains(english), "{name}: {english} in:\n{shown}");
            }
        }
    }

    /// The code is said back before connecting, in its logical order and
    /// plain ASCII: an override such as U+202E can show a pasted code in
    /// another order on screen than the one the parser reads (#149).
    #[test]
    fn the_parsed_code_is_said_before_connecting() {
        let strings = |tag: &str| {
            Strings::new(
                Domain::Cli,
                &[totaldrop_l10n::locale::parse(tag).unwrap()],
                None,
            )
        };
        let en = strings("en");
        for typed in [
            "7-harbor-rocket",
            "\u{202E}7-harbor-rocket\u{202C}",
            "7 HARBOR \u{202E}rocket",
            "\u{0667}-840-1499",
        ] {
            let (code, line) = connecting_line(&en, typed).unwrap();
            assert_eq!(code, "7-harbor-rocket");
            assert_eq!(line, "Connecting with 7-harbor-rocket…", "{typed:?}");
            assert!(code.is_ascii());
        }
        let (_, line) = connecting_line(&strings("tr"), "\u{202E}7-harbor-rocket").unwrap();
        assert_eq!(line, "7-harbor-rocket koduyla bağlanılıyor…");
        assert!(connecting_line(&en, "7-harbor").is_err());
    }

    /// `-` alone reads the text from standard input; `--text` takes it as
    /// given; anything else is files, and `-` among files is refused (#313).
    #[test]
    fn what_send_sends() {
        let s = Strings::new(
            Domain::Cli,
            &[totaldrop_l10n::locale::parse("en").unwrap()],
            None,
        );
        let none = &mut std::io::empty();
        let what =
            what_to_send(&s, vec!["-".into()], None, &mut &b"hi there\n"[..], false).unwrap();
        assert!(matches!(what, What::Text(t) if t == "hi there\n"));
        let what = what_to_send(&s, vec![], Some("note".into()), none, false).unwrap();
        assert!(matches!(what, What::Text(t) if t == "note"));
        let what = what_to_send(&s, vec!["a".into(), "./-".into()], None, none, false).unwrap();
        assert!(matches!(what, What::Files(f) if f.len() == 2));
        assert!(what_to_send(&s, vec!["a".into(), "-".into()], None, none, false).is_err());
        // Empty, not UTF-8, too long: said, and nothing is sent.
        assert!(what_to_send(&s, vec!["-".into()], None, none, false).is_err());
        assert!(
            what_to_send(&s, vec!["-".into()], None, &mut &[0xff_u8, 0xfe][..], false).is_err()
        );
        let long = vec![b'a'; usize::try_from(totaldrop_core::MAX_TEXT).unwrap() + 1];
        assert!(what_to_send(&s, vec!["-".into()], None, &mut &long[..], false).is_err());
        let exact = vec![b'a'; usize::try_from(totaldrop_core::MAX_TEXT).unwrap()];
        assert!(what_to_send(&s, vec!["-".into()], None, &mut &exact[..], false).is_ok());
    }

    /// A received text cannot move the cursor or hide its words in a
    /// terminal; into a pipe it goes unchanged.
    #[test]
    fn a_received_text_shows_its_hidden_characters() {
        let text = "one\ttwo\r\nred\u{1b}[31m \u{202e}evil\nfake\rreal\r\t\n";
        let shown = shown_text(text, true);
        assert!(!shown.contains('\u{1b}') && !shown.contains('\u{202e}'));
        assert!(shown.contains("<U+001B>") && shown.contains("<U+202E>"));
        assert!(shown.starts_with("one\ttwo\nred"));
        // Only a \r that ends a line goes; one inside a line is named.
        assert!(
            shown.ends_with("\nfake<U+000D>real<U+000D>\t\n"),
            "{shown:?}"
        );
        assert_eq!(shown_text("end\r", true), "end<U+000D>");
        assert_eq!(shown_text(text, false), text);
    }

    /// An answer that is not typed (a pipe or a file) is not echoed, so the
    /// question ends its own line: what comes next starts on a new one (#163).
    #[test]
    fn an_answer_from_a_pipe_ends_the_line() {
        for (typed, shown) in [(false, "Save? \n"), (true, "Save? ")] {
            let mut out = Vec::new();
            let line = ask("Save? ", &mut &b"y\n"[..], &mut out, typed);
            assert_eq!(line.as_deref(), Some("y\n"));
            assert_eq!(String::from_utf8(out).unwrap(), shown, "typed: {typed}");
        }
        // Nothing to read: no answer, and the line still ends.
        let mut out = Vec::new();
        assert_eq!(
            ask("Save? ", &mut &b""[..], &mut out, false).as_deref(),
            Some("")
        );
        assert_eq!(out, b"Save? \n");
        // Ctrl-D at a terminal: no Enter is echoed, so the line ends here.
        let mut out = Vec::new();
        assert_eq!(
            ask("Save? ", &mut &b""[..], &mut out, true).as_deref(),
            Some("")
        );
        assert_eq!(out, b"Save? \n");
    }

    /// Every kind of failure has its own sentence in English and in
    /// Turkish (not an English fallback).
    #[test]
    fn every_error_has_a_translated_message() {
        let errors = [
            Error::WrongCode,
            Error::PeerLeft,
            Error::Rendezvous("connection closed".into()),
            Error::Rendezvous("unknown nameplate".into()),
            Error::Rendezvous("the server address must start with wss://".into()),
            Error::Rendezvous("too many requests".into()),
            Error::Connect("x".into()),
            Error::Protocol("x"),
            Error::InvalidOffer("x".into()),
            Error::Rejected(RejectReason::Declined),
            Error::Rejected(RejectReason::TooLarge),
            Error::Rejected(RejectReason::NoSpace),
            Error::Rejected(RejectReason::Invalid),
            Error::Cancelled("stopped".into()),
            Error::Stopped,
            Error::Io(std::io::Error::other("x")),
            Error::Code(totaldrop_proto::TransferCode::parse("x").unwrap_err()),
            Error::Link(LinkError::BadFormat),
            Error::Store("connection closed".into()),
            Error::Store("not found or expired".into()),
            Error::Store("store server URL is not valid".into()),
            Error::Store("too many requests".into()),
            Error::Store("container too large".into()),
            Error::Random,
            Error::RendezvousTimeout,
        ];
        let strings = |tag: &str| {
            Strings::new(
                Domain::Cli,
                &[totaldrop_l10n::locale::parse(tag).unwrap()],
                None,
            )
        };
        let (en, tr) = (strings("en"), strings("tr"));
        for e in &errors {
            for sending in [false, true] {
                let key = error_key(e, sending);
                assert!(en.keys().contains(key), "{key}");
                assert_ne!(
                    en.get(key, &[]),
                    tr.get(key, &[]),
                    "{key} is not in Turkish"
                );
            }
        }
        // The cause line the command line adds (#212) comes from the app
        // strings, in the person's language too.
        // Every cause the core can name has one, so the apps have it too.
        for cause in totaldrop_core::Cause::ALL {
            let key = format!("cause{}", cause.as_str());
            assert!(en.keys().contains(key.as_str()), "{key}");
            assert_ne!(
                en.get(&key, &[]),
                tr.get(&key, &[]),
                "{key} is not in Turkish"
            );
        }
        let timed_out = Error::Connect("timed out".into());
        assert_eq!(timed_out.cause(), totaldrop_core::Cause::TimedOut);
        assert_eq!(error_key(&errors[3], false), "cliErrCodeNotInUse");
        assert_eq!(error_key(&errors[4], false), "cliErrBadServer");
        assert_eq!(error_key(&errors[5], false), "cliErrRateLimited");
        assert_eq!(error_key(&errors[5], true), "cliErrRateLimited");
        assert_eq!(error_key(&errors[2], false), "cliErrServer");
        // The sender's own code expired with nobody coming (#164).
        let expired = Error::Rendezvous("mailbox expired".into());
        assert_eq!(error_key(&expired, true), "cliErrCodeExpired");
        assert_eq!(error_key(&expired, false), "cliErrCodeNotInUse");
        // A failed claim of the sender's own number is not that.
        let claim = Error::Rendezvous("unknown nameplate".into());
        assert_eq!(error_key(&claim, true), "cliErrCodeNotInUse");
        assert_eq!(
            Error::RendezvousTimeout.cause(),
            totaldrop_core::Cause::TimedOut
        );
        assert_eq!(error_key(&Error::RendezvousTimeout, false), "cliErrServer");
        assert_eq!(error_key(&Error::RendezvousTimeout, true), "cliErrServer");
    }

    /// The detail of an error can carry text the other side chose: the
    /// reason of its `cancel`, or its QUIC close reason. Its control
    /// characters are named, not acted on by the terminal (T17).
    #[test]
    fn the_error_detail_names_the_other_sides_controls() {
        let hostile = "\u{1b}[2J\u{9b}31mok\u{7}";
        for e in [
            Error::Cancelled(hostile.into()),
            Error::Connect(format!("closed by peer: 0: {hostile}")),
        ] {
            let line = detail_line(&e);
            assert!(line.contains("<U+001B>[2J<U+009B>31mok<U+0007>"), "{line}");
            assert!(!line.chars().any(char::is_control), "{line:?}");
        }
        assert_eq!(
            detail_line(&Error::Cancelled("stopped".into())),
            "  (cancelled by the other side: stopped)"
        );
    }

    fn hex_encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    struct TempFile(std::path::PathBuf);

    impl TempFile {
        fn write(name: &str, bytes: &[u8]) -> Self {
            let mut rnd = [0u8; 6];
            getrandom::fill(&mut rnd).unwrap();
            let path = std::env::temp_dir()
                .join(format!("totaldrop-cli-{name}-{}.cbor", hex_encode(&rnd)));
            std::fs::write(&path, bytes).unwrap();
            Self(path)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn sample_community_relays() -> Vec<CommunityRelay> {
        vec![
            CommunityRelay {
                id: "eu-fra-1".to_owned(),
                url: "wss://fra1.relay.example.org/v0/relay".to_owned(),
                region: "EU Central (Frankfurt)".to_owned(),
                operator: "Example Community".to_owned(),
            },
            CommunityRelay {
                id: "us-nyc-1".to_owned(),
                url: "wss://nyc1.relay.example.org:8443/v0/relay".to_owned(),
                region: "US East (New York)".to_owned(),
                operator: "North America Ops".to_owned(),
            },
        ]
    }

    fn parse_cli(args: &[&str]) -> Result<Cli, clap::Error> {
        let en = Strings::new(
            Domain::Cli,
            &[totaldrop_l10n::locale::parse("en").unwrap()],
            None,
        );
        let matches = help(&en).try_get_matches_from(args)?;
        Cli::from_arg_matches(&matches)
    }

    #[test]
    fn community_relays_are_off_by_default() {
        let cli = parse_cli(&["totaldrop", "code", "7-harbor-rocket"]).unwrap();
        assert!(cli.relay.is_none());
        assert!(cli.relay_directory.is_none());
        assert!(cli.relay_directory_key.is_empty());
        assert!(cli.community_relay.is_none());
        assert!(cli.relay_directory_min_sequence.is_none());

        let resolved = resolve_relay(
            cli.relay,
            cli.relay_directory.as_deref(),
            &cli.relay_directory_key,
            cli.community_relay.as_deref(),
            cli.relay_directory_min_sequence,
            now_unix_secs().unwrap(),
        )
        .unwrap();
        assert!(resolved.is_none());
        assert_eq!(
            paths(resolved, None, false).relay,
            totaldrop_core::relay::DEFAULT_RELAY
        );

        let explicit = resolve_relay(
            Some("wss://custom.example.org/v0/relay".to_owned()),
            None,
            &[],
            None,
            None,
            1_500,
        )
        .unwrap();
        assert_eq!(
            explicit.as_deref(),
            Some("wss://custom.example.org/v0/relay")
        );
    }

    #[test]
    fn explicit_community_relay_opt_in_resolves_verified_url_with_rotation_and_min_sequence() {
        let old_signer = DirectorySigningKey::generate().unwrap();
        let new_signer = DirectorySigningKey::generate().unwrap();
        let dir =
            sign_relay_directory(&new_signer, 3, 1_000, 2_000, sample_community_relays()).unwrap();
        let file = TempFile::write("valid", &dir.encode());
        let path_str = file.path().to_str().unwrap();
        let old_hex = hex_encode(&old_signer.public_key());
        let new_hex = hex_encode(&new_signer.public_key());

        let cli = parse_cli(&[
            "totaldrop",
            "receive",
            "7-harbor-rocket",
            "--relay-directory",
            path_str,
            "--relay-directory-key",
            &old_hex,
            "--relay-directory-key",
            &new_hex,
            "--community-relay",
            "us-nyc-1",
            "--relay-directory-min-sequence",
            "3",
            "--relay-only",
        ])
        .unwrap();
        assert_eq!(cli.relay_directory_min_sequence, Some(3));
        let resolved = resolve_relay(
            cli.relay,
            cli.relay_directory.as_deref(),
            &cli.relay_directory_key,
            cli.community_relay.as_deref(),
            cli.relay_directory_min_sequence,
            1_500,
        )
        .unwrap();

        assert_eq!(
            resolved.as_deref(),
            Some("wss://nyc1.relay.example.org:8443/v0/relay")
        );
        let route = paths(resolved, None, cli.relay_only);
        assert_eq!(route.relay, "wss://nyc1.relay.example.org:8443/v0/relay");
        assert!(route.relay_only);
    }

    #[test]
    fn community_relay_rejects_tampered_expired_rollback_non_regular_oversized_and_unknown_id() {
        let signer = DirectorySigningKey::generate().unwrap();
        let key_hex = hex_encode(&signer.public_key());
        let dir =
            sign_relay_directory(&signer, 5, 1_000, 2_000, sample_community_relays()).unwrap();

        // Tampered directory bytes.
        let mut tampered = dir.clone();
        tampered.relays.first_mut().unwrap().url = "wss://attacker.example.org/v0/relay".to_owned();
        let tampered_file = TempFile::write("tampered", &tampered.encode());
        let err = resolve_relay(
            None,
            Some(tampered_file.path()),
            std::slice::from_ref(&key_hex),
            Some("eu-fra-1"),
            None,
            1_500,
        )
        .unwrap_err();
        assert!(err.contains("signature verification failed"), "{err}");

        // Valid file tested for expired, rollback, unknown relay ID, invalid hex key.
        let valid_file = TempFile::write("valid2", &dir.encode());
        let expired_err = resolve_relay(
            None,
            Some(valid_file.path()),
            std::slice::from_ref(&key_hex),
            Some("eu-fra-1"),
            None,
            2_500,
        )
        .unwrap_err();
        assert!(expired_err.contains("expired"), "{expired_err}");

        let rollback_err = resolve_relay(
            None,
            Some(valid_file.path()),
            std::slice::from_ref(&key_hex),
            Some("eu-fra-1"),
            Some(6),
            1_500,
        )
        .unwrap_err();
        assert!(
            rollback_err.contains("sequence 5 is older than minimum 6"),
            "{rollback_err}"
        );

        let missing_id_err = resolve_relay(
            None,
            Some(valid_file.path()),
            std::slice::from_ref(&key_hex),
            Some("missing-relay"),
            None,
            1_500,
        )
        .unwrap_err();
        assert!(missing_id_err.contains("not found"), "{missing_id_err}");

        let bad_hex_err = resolve_relay(
            None,
            Some(valid_file.path()),
            &["not-hex".to_owned()],
            Some("eu-fra-1"),
            None,
            1_500,
        )
        .unwrap_err();
        assert!(bad_hex_err.contains("64 hexadecimal"), "{bad_hex_err}");

        // Oversized directory file rejected before full read.
        let oversized_file = TempFile::write(
            "oversized",
            &vec![0u8; MAX_RELAY_DIRECTORY_BYTES.saturating_add(10)],
        );
        let size_err = resolve_relay(
            None,
            Some(oversized_file.path()),
            std::slice::from_ref(&key_hex),
            Some("eu-fra-1"),
            None,
            1_500,
        )
        .unwrap_err();
        assert!(size_err.contains("exceeds"), "{size_err}");

        // Non-regular directory path (a folder) rejected before opening.
        let dir_err = resolve_relay(
            None,
            Some(std::env::temp_dir().as_path()),
            std::slice::from_ref(&key_hex),
            Some("eu-fra-1"),
            None,
            1_500,
        )
        .unwrap_err();
        assert!(dir_err.contains("must be a regular file"), "{dir_err}");

        // On Unix, device nodes such as /dev/null are non-regular and rejected before opening.
        #[cfg(unix)]
        {
            let dev_err = resolve_relay(
                None,
                Some(std::path::Path::new("/dev/null")),
                std::slice::from_ref(&key_hex),
                Some("eu-fra-1"),
                None,
                1_500,
            )
            .unwrap_err();
            assert!(dev_err.contains("must be a regular file"), "{dev_err}");
        }

        // Nonexistent directory file.
        let missing_file_err = resolve_relay(
            None,
            Some(std::path::Path::new("/nonexistent/totaldrop/dir.cbor")),
            std::slice::from_ref(&key_hex),
            Some("eu-fra-1"),
            None,
            1_500,
        )
        .unwrap_err();
        assert!(
            missing_file_err.contains("could not open"),
            "{missing_file_err}"
        );
    }

    #[test]
    fn community_relay_rejects_conflicting_and_partial_flags() {
        let key = "00".repeat(32);
        // Conflicting with --relay (both explicit URL and empty "--relay ''").
        for relay_val in ["wss://relay.example.org/v0/relay", ""] {
            let err = parse_cli(&[
                "totaldrop",
                "--relay",
                relay_val,
                "--relay-directory",
                "dir.cbor",
                "--relay-directory-key",
                &key,
                "--community-relay",
                "eu-fra-1",
                "code",
                "7-harbor-rocket",
            ])
            .err()
            .unwrap();
            assert_eq!(
                err.kind(),
                clap::error::ErrorKind::ArgumentConflict,
                "relay={relay_val:?}: {err}"
            );
        }

        // Partial flag specifications must fail with MissingRequiredArgument.
        for partial in [
            vec![
                "totaldrop",
                "--community-relay",
                "eu-fra-1",
                "code",
                "7-harbor-rocket",
            ],
            vec![
                "totaldrop",
                "--relay-directory",
                "dir.cbor",
                "code",
                "7-harbor-rocket",
            ],
            vec![
                "totaldrop",
                "--relay-directory-key",
                &key,
                "code",
                "7-harbor-rocket",
            ],
            vec![
                "totaldrop",
                "--relay-directory-min-sequence",
                "2",
                "code",
                "7-harbor-rocket",
            ],
            vec![
                "totaldrop",
                "--relay-directory",
                "dir.cbor",
                "--relay-directory-key",
                &key,
                "code",
                "7-harbor-rocket",
            ],
            vec![
                "totaldrop",
                "--relay-directory",
                "dir.cbor",
                "--community-relay",
                "eu-fra-1",
                "code",
                "7-harbor-rocket",
            ],
            vec![
                "totaldrop",
                "--relay-directory-key",
                &key,
                "--community-relay",
                "eu-fra-1",
                "code",
                "7-harbor-rocket",
            ],
        ] {
            let err = parse_cli(&partial).err().unwrap();
            assert_eq!(
                err.kind(),
                clap::error::ErrorKind::MissingRequiredArgument,
                "{partial:?}: {err}"
            );
        }

        // Defensive checks directly on resolve_relay with exact error assertions.
        let conflict_err = resolve_relay(
            Some("wss://relay.example.org/v0/relay".to_owned()),
            Some(std::path::Path::new("dir.cbor")),
            std::slice::from_ref(&key),
            Some("eu-fra-1"),
            None,
            1_500,
        )
        .unwrap_err();
        assert!(
            conflict_err.contains("cannot be combined with --relay"),
            "{conflict_err}"
        );

        let missing_dir_err = resolve_relay(
            None,
            None,
            std::slice::from_ref(&key),
            Some("eu-fra-1"),
            None,
            1_500,
        )
        .unwrap_err();
        assert!(
            missing_dir_err.contains("requires --relay-directory"),
            "{missing_dir_err}"
        );

        let missing_id_flag_err = resolve_relay(
            None,
            Some(std::path::Path::new("dir.cbor")),
            std::slice::from_ref(&key),
            None,
            None,
            1_500,
        )
        .unwrap_err();
        assert!(
            missing_id_flag_err.contains("requires --community-relay"),
            "{missing_id_flag_err}"
        );

        let missing_key_err = resolve_relay(
            None,
            Some(std::path::Path::new("dir.cbor")),
            &[],
            Some("eu-fra-1"),
            None,
            1_500,
        )
        .unwrap_err();
        assert!(
            missing_key_err.contains("requires at least one --relay-directory-key"),
            "{missing_key_err}"
        );
    }

    /// Every folder path formatted into `cliNoFolder`, `cliFolderNotWritable`,
    /// `cliFolderNotKept` (including `XDG_DOWNLOAD_DIR`) or `cliPromptSave`
    /// names hidden control and Bidi characters instead of sending them raw
    /// to the terminal (#778).
    #[test]
    fn destination_and_sandbox_lines_name_hidden_characters() {
        use totaldrop_l10n::is_hidden;
        let s = Strings::new(
            Domain::Cli,
            &[totaldrop_l10n::locale::parse("en").unwrap()],
            None,
        );
        let folder = Path::new("/tmp/out-\x1b[31m-\u{202e}fdp.exe");
        let downloads = Path::new("/home/ada/dl-\x1b]2;pwnd\x07-\u{2066}TotalDrop");

        let missing = destination_error_line(&s, folder, std::io::ErrorKind::NotFound);
        assert!(!missing.chars().any(is_hidden));
        assert!(missing.contains("/tmp/out-<U+001B>[31m-<U+202E>fdp.exe"));

        let unwritable = destination_error_line(&s, folder, std::io::ErrorKind::PermissionDenied);
        assert!(!unwritable.chars().any(is_hidden));
        assert!(unwritable.contains("Cannot write to"));
        assert!(unwritable.contains("/tmp/out-<U+001B>[31m-<U+202E>fdp.exe"));

        let not_kept = folder_not_kept_line(&s, folder, downloads);
        assert!(!not_kept.chars().any(is_hidden));
        assert!(not_kept.contains("/tmp/out-<U+001B>[31m-<U+202E>fdp.exe"));
        assert!(not_kept.contains("/home/ada/dl-<U+001B>]2;pwnd<U+0007>-<U+2066>TotalDrop"));

        let prompt = save_prompt(&s, folder);
        assert!(!prompt.chars().any(is_hidden));
        assert!(prompt.contains("/tmp/out-<U+001B>[31m-<U+202E>fdp.exe"));
    }

    /// Sanitising Clap's rendered `--help` with `reveal_text` preserves every
    /// localized CLI help screen unchanged (#778).
    #[test]
    fn reveal_text_preserves_localized_help_in_every_language() {
        let mut tags = totaldrop_l10n::available(Domain::Cli);
        tags.extend(totaldrop_l10n::PSEUDO.iter().map(|s| (*s).to_owned()));
        for tag in tags {
            let s = Strings::new(
                Domain::Cli,
                &[totaldrop_l10n::locale::parse(&tag).unwrap()],
                None,
            );
            let mut cmd = help(&s);
            for sub in ["", "send", "receive", "code"] {
                let rendered = match sub {
                    "" => cmd.render_help().ansi().to_string(),
                    _ => cmd
                        .find_subcommand_mut(sub)
                        .unwrap()
                        .render_help()
                        .ansi()
                        .to_string(),
                };
                assert!(!rendered.contains("<U+"), "{tag} {sub}: {rendered}");
                assert_eq!(reveal_text(&rendered), rendered, "{tag} {sub}");
            }
        }
    }

    #[test]
    fn proc_status_detects_ignored_sighup() {
        assert!(proc_status_ignores_sighup(
            "Name:\ttotaldrop\nSigIgn:\t0000000000000001\n"
        ));
        assert!(proc_status_ignores_sighup("SigIgn:\t0000000000001003\n"));
        assert!(!proc_status_ignores_sighup(
            "Name:\ttotaldrop\nSigIgn:\t0000000000000000\n"
        ));
        assert!(!proc_status_ignores_sighup("SigIgn:\t0000000000000002\n"));
        assert!(!proc_status_ignores_sighup("SigIgn:\tnot-hex\n"));
        assert!(!proc_status_ignores_sighup(""));
    }

    #[test]
    fn parse_and_format_expires_enforces_bounds() {
        assert_eq!(parse_expires("1h"), Ok(3_600));
        assert_eq!(parse_expires("24h"), Ok(86_400));
        assert_eq!(parse_expires("7d"), Ok(604_800));
        assert_eq!(parse_expires("3600s"), Ok(3_600));
        assert_eq!(parse_expires("60m"), Ok(3_600));
        assert!(parse_expires("0h").is_err());
        assert!(parse_expires("59m").is_err());
        assert!(parse_expires("8d").is_err());
        assert!(parse_expires("7").is_err());
        assert!(parse_expires("abc").is_err());
        assert!(parse_expires("999999999999999999999d").is_err());
        assert_eq!(format_duration(604_800), "7d");
        assert_eq!(format_duration(86_400), "1d");
        assert_eq!(format_duration(7_200), "2h");
        assert_eq!(format_duration(3_660), "61m");
        assert_eq!(format_duration(3_605), "3605s");
    }

    #[test]
    fn revoke_and_report_accept_hyphen_prefixed_base64url_tokens_and_ids() {
        let dash_token = "-U_example_delete_token_starting_with_dash1";
        let dash_id = "-ContainerIdStarting00";
        let https_link = "https://totaldrop.app/l#AAAAAAAAAAAAAAAAAAAAAA.BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";

        // 1. Revoke with full link and '-'-prefixed --token (reproduces #745 Windows CI failure).
        let cli = parse_cli(&["totaldrop", "revoke", https_link, "--token", dash_token]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Revoke { ref link, ref token } if link == https_link && token == dash_token
        ));

        // 2. Revoke with bare '-'-prefixed container ID and '-'-prefixed --token.
        let cli = parse_cli(&["totaldrop", "revoke", dash_id, "--token", dash_token]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Revoke { ref link, ref token } if link == dash_id && token == dash_token
        ));

        // 3. Revoke with --token given BEFORE the positional link (must not swallow --token!).
        let cli = parse_cli(&["totaldrop", "revoke", "--token", dash_token, dash_id]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Revoke { ref link, ref token } if link == dash_id && token == dash_token
        ));

        // 4. Report with bare '-'-prefixed container ID.
        let cli = parse_cli(&["totaldrop", "report", dash_id, "--category", "spam"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Report { ref link, ref category } if link == dash_id && category == "spam"
        ));
    }
}
