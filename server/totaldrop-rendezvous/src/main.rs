// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
//! `totaldrop-rendezvous`: run the rendezvous server.
//!
//! Usage:
//! `totaldrop-rendezvous [ADDRESS:PORT] [--trusted-proxy <IP>]...`
//!
//! Default listen address: `127.0.0.1:4000`.
//! Optional environment variable: `TOTALDROP_TRUSTED_PROXIES` (comma-separated
//! proxy IPs, merged with `--trusted-proxy` flags).
//!
//! Put a TLS 1.3 terminator in front of it for anything but local testing.
//! `X-Forwarded-For` is ignored unless the direct TCP peer IP is explicitly
//! configured as a trusted proxy (`X-Real-IP` and RFC 7239 `Forwarded` are
//! always ignored). Trusting loopback (`127.0.0.1` or `::1`) lets any local
//! process on the same host pick its rate-limit bucket and is suitable only
//! for dedicated single-tenant hosts.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};

const DEFAULT_ADDR: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 4000));
const TRUSTED_PROXIES_ENV: &str = "TOTALDROP_TRUSTED_PROXIES";

const USAGE: &str = "\
usage: totaldrop-rendezvous [ADDRESS:PORT] [--trusted-proxy <IP>]...

Options:
  ADDRESS:PORT              Listen address (default: 127.0.0.1:4000)
  --trusted-proxy <IP>      Reverse-proxy peer IP trusted for X-Forwarded-For
                            rate limiting (repeatable; disabled by default;
                            X-Real-IP and RFC 7239 Forwarded are ignored)
  -h, --help                Show this help text

Environment:
  TOTALDROP_TRUSTED_PROXIES Comma-separated list of trusted proxy IPs (merged
                            with --trusted-proxy flags)

Security note: trusting loopback (127.0.0.1 / ::1) allows any local process on
the same host to choose its rate-limit bucket via X-Forwarded-For; use it only
on dedicated single-tenant hosts and ensure the reverse proxy overwrites
client-supplied X-Forwarded-For or appends the real client IP on the right.";

#[derive(Debug, PartialEq, Eq)]
enum ParsedCli {
    Help,
    Run {
        addr: SocketAddr,
        trusted_proxies: Vec<IpAddr>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliError {
    NonUtf8Arg,
    NonUtf8Env(&'static str),
    MissingFlagValue(&'static str),
    EmptyProxyIp { source: &'static str },
    InvalidProxyIp { source: &'static str, value: String },
    DisallowedProxyIp { source: &'static str, ip: IpAddr },
    UnknownOption(String),
    UnexpectedExtraArg(String),
    InvalidListenAddr(String),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonUtf8Arg => f.write_str("invalid non-UTF-8 command-line argument"),
            Self::NonUtf8Env(name) => write!(f, "invalid non-UTF-8 value in {name}"),
            Self::MissingFlagValue(flag) => write!(f, "{flag} requires an IP address"),
            Self::EmptyProxyIp { source } => write!(f, "empty IP address in {source}"),
            Self::InvalidProxyIp { source, value } => {
                write!(f, "invalid IP address {value:?} in {source}")
            }
            Self::DisallowedProxyIp { source, ip } => {
                write!(
                    f,
                    "disallowed unspecified or multicast IP address {ip} in {source}"
                )
            }
            Self::UnknownOption(arg) => write!(f, "unknown option: {arg:?}"),
            Self::UnexpectedExtraArg(arg) => write!(f, "unexpected extra argument: {arg:?}"),
            Self::InvalidListenAddr(arg) => write!(f, "invalid listen address: {arg:?}"),
        }
    }
}

fn push_unique_proxy(out: &mut Vec<IpAddr>, ip: IpAddr) {
    let normalized = totaldrop_rendezvous::normalize_ip(ip);
    if !out.contains(&normalized) {
        out.push(normalized);
    }
}

fn parse_proxy_ip(raw: &str, source: &'static str) -> Result<IpAddr, CliError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CliError::EmptyProxyIp { source });
    }
    let parsed = trimmed
        .parse::<IpAddr>()
        .map(totaldrop_rendezvous::normalize_ip)
        .map_err(|_| CliError::InvalidProxyIp {
            source,
            value: trimmed.to_owned(),
        })?;
    if parsed.is_unspecified() || parsed.is_multicast() {
        return Err(CliError::DisallowedProxyIp { source, ip: parsed });
    }
    Ok(parsed)
}

fn parse_env_proxies(raw: &str) -> Result<Vec<IpAddr>, CliError> {
    let mut out = Vec::new();
    if raw.trim().is_empty() {
        return Ok(out);
    }
    for part in raw.split(',') {
        let ip = parse_proxy_ip(part, TRUSTED_PROXIES_ENV)?;
        push_unique_proxy(&mut out, ip);
    }
    Ok(out)
}

fn parse_args<I>(args: I, env_proxies: Option<&OsStr>) -> Result<ParsedCli, CliError>
where
    I: IntoIterator<Item = OsString>,
{
    let mut addr: Option<SocketAddr> = None;
    let mut cli_proxies: Vec<IpAddr> = Vec::new();
    let mut iter = args.into_iter();
    while let Some(arg_os) = iter.next() {
        let arg = arg_os.into_string().map_err(|_| CliError::NonUtf8Arg)?;
        if arg == "-h" || arg == "--help" {
            return Ok(ParsedCli::Help);
        }
        if arg == "--trusted-proxy" {
            let val_os = iter
                .next()
                .ok_or(CliError::MissingFlagValue("--trusted-proxy"))?;
            let val = val_os.into_string().map_err(|_| CliError::NonUtf8Arg)?;
            let ip = parse_proxy_ip(&val, "--trusted-proxy")?;
            push_unique_proxy(&mut cli_proxies, ip);
            continue;
        }
        if let Some(val) = arg.strip_prefix("--trusted-proxy=") {
            let ip = parse_proxy_ip(val, "--trusted-proxy")?;
            push_unique_proxy(&mut cli_proxies, ip);
            continue;
        }
        if arg.starts_with('-') {
            return Err(CliError::UnknownOption(arg));
        }
        if addr.is_some() {
            return Err(CliError::UnexpectedExtraArg(arg));
        }
        let parsed = arg
            .parse::<SocketAddr>()
            .map_err(|_| CliError::InvalidListenAddr(arg))?;
        addr = Some(parsed);
    }

    let mut trusted_proxies = match env_proxies {
        Some(raw_os) => {
            let raw = raw_os
                .to_str()
                .ok_or(CliError::NonUtf8Env(TRUSTED_PROXIES_ENV))?;
            parse_env_proxies(raw)?
        }
        None => Vec::new(),
    };
    for ip in cli_proxies {
        push_unique_proxy(&mut trusted_proxies, ip);
    }

    let addr = addr.unwrap_or(DEFAULT_ADDR);

    Ok(ParsedCli::Run {
        addr,
        trusted_proxies,
    })
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let env_proxies = std::env::var_os(TRUSTED_PROXIES_ENV);
    let (addr, trusted_proxies) =
        match parse_args(std::env::args_os().skip(1), env_proxies.as_deref()) {
            Ok(ParsedCli::Help) => {
                println!("{USAGE}");
                return std::process::ExitCode::SUCCESS;
            }
            Ok(ParsedCli::Run {
                addr,
                trusted_proxies,
            }) => (addr, trusted_proxies),
            Err(err) => {
                eprintln!("{err}");
                eprintln!("{USAGE}");
                return std::process::ExitCode::from(2);
            }
        };
    let config = totaldrop_rendezvous::Config {
        trusted_proxies,
        ..totaldrop_rendezvous::Config::default()
    };
    match totaldrop_rendezvous::spawn(addr, config).await {
        Ok((local, _server, task)) => {
            // The only thing ever printed: where we listen. No client data is logged.
            eprintln!("totaldrop-rendezvous listening on {local}");
            let _ = task.await;
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cannot listen on {addr}: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn default_has_no_trusted_proxies() {
        assert_eq!(
            parse_args(args(&[]), None).unwrap(),
            ParsedCli::Run {
                addr: "127.0.0.1:4000".parse().unwrap(),
                trusted_proxies: Vec::new(),
            }
        );
    }

    #[test]
    fn cli_and_env_trusted_proxies_normalize_and_deduplicate() {
        assert_eq!(
            parse_args(
                args(&[
                    "--trusted-proxy",
                    "::ffff:127.0.0.1",
                    "127.0.0.1:4100",
                    "--trusted-proxy=::1",
                    "--trusted-proxy",
                    "127.0.0.1",
                ]),
                Some(OsStr::new(" 10.0.0.1 , ::ffff:10.0.0.1 ")),
            )
            .unwrap(),
            ParsedCli::Run {
                addr: "127.0.0.1:4100".parse().unwrap(),
                trusted_proxies: vec![
                    "10.0.0.1".parse().unwrap(),
                    "127.0.0.1".parse().unwrap(),
                    "::1".parse().unwrap(),
                ],
            }
        );
    }

    #[test]
    fn empty_or_whitespace_env_is_disabled() {
        assert_eq!(
            parse_args(args(&[]), Some(OsStr::new("   "))).unwrap(),
            ParsedCli::Run {
                addr: "127.0.0.1:4000".parse().unwrap(),
                trusted_proxies: Vec::new(),
            }
        );
    }

    #[test]
    fn help_flag_is_recognised() {
        assert_eq!(
            parse_args(args(&["--help"]), None).unwrap(),
            ParsedCli::Help
        );
        assert_eq!(parse_args(args(&["-h"]), None).unwrap(), ParsedCli::Help);
        // --help still works even when TOTALDROP_TRUSTED_PROXIES is malformed.
        assert_eq!(
            parse_args(args(&["--help"]), Some(OsStr::new("not-an-ip"))).unwrap(),
            ParsedCli::Help
        );
    }

    #[test]
    fn invalid_cli_and_env_inputs_return_specific_errors() {
        assert_eq!(
            parse_args(args(&["not-an-addr"]), None),
            Err(CliError::InvalidListenAddr("not-an-addr".into()))
        );
        assert_eq!(
            parse_args(args(&["127.0.0.1:4000", "127.0.0.1:4001"]), None),
            Err(CliError::UnexpectedExtraArg("127.0.0.1:4001".into()))
        );
        assert_eq!(
            parse_args(args(&["--unknown"]), None),
            Err(CliError::UnknownOption("--unknown".into()))
        );
        assert_eq!(
            parse_args(args(&["--trusted-proxy"]), None),
            Err(CliError::MissingFlagValue("--trusted-proxy"))
        );
        assert_eq!(
            parse_args(args(&["--trusted-proxy", "--help"]), None),
            Err(CliError::InvalidProxyIp {
                source: "--trusted-proxy",
                value: "--help".into(),
            })
        );
        assert_eq!(
            parse_args(args(&["--trusted-proxy", "not-an-ip"]), None),
            Err(CliError::InvalidProxyIp {
                source: "--trusted-proxy",
                value: "not-an-ip".into(),
            })
        );
        assert_eq!(
            parse_args(args(&["--trusted-proxy", "127.0.0.1,::1"]), None),
            Err(CliError::InvalidProxyIp {
                source: "--trusted-proxy",
                value: "127.0.0.1,::1".into(),
            })
        );
        assert_eq!(
            parse_args(args(&["--trusted-proxy=127.0.0.1:80"]), None),
            Err(CliError::InvalidProxyIp {
                source: "--trusted-proxy",
                value: "127.0.0.1:80".into(),
            })
        );
        assert_eq!(
            parse_args(args(&["--trusted-proxy="]), None),
            Err(CliError::EmptyProxyIp {
                source: "--trusted-proxy",
            })
        );
        assert_eq!(
            parse_args(args(&[]), Some(OsStr::new("127.0.0.1,"))),
            Err(CliError::EmptyProxyIp {
                source: TRUSTED_PROXIES_ENV,
            })
        );
        assert_eq!(
            parse_args(args(&[]), Some(OsStr::new(",127.0.0.1"))),
            Err(CliError::EmptyProxyIp {
                source: TRUSTED_PROXIES_ENV,
            })
        );
        assert_eq!(
            parse_args(args(&[]), Some(OsStr::new("127.0.0.1,,::1"))),
            Err(CliError::EmptyProxyIp {
                source: TRUSTED_PROXIES_ENV,
            })
        );
        assert_eq!(
            parse_args(args(&[]), Some(OsStr::new("127.0.0.1,bogus"))),
            Err(CliError::InvalidProxyIp {
                source: TRUSTED_PROXIES_ENV,
                value: "bogus".into(),
            })
        );
        assert_eq!(
            parse_args(args(&[]), Some(OsStr::new("127.0.0.1/24"))),
            Err(CliError::InvalidProxyIp {
                source: TRUSTED_PROXIES_ENV,
                value: "127.0.0.1/24".into(),
            })
        );
    }

    #[test]
    fn unspecified_and_multicast_proxy_ips_are_rejected() {
        for (raw, expected) in [
            ("0.0.0.0", "0.0.0.0"),
            ("::", "::"),
            ("::ffff:0.0.0.0", "0.0.0.0"),
            ("224.0.0.1", "224.0.0.1"),
            ("::ffff:224.0.0.1", "224.0.0.1"),
            ("ff02::1", "ff02::1"),
        ] {
            assert_eq!(
                parse_args(args(&["--trusted-proxy", raw]), None),
                Err(CliError::DisallowedProxyIp {
                    source: "--trusted-proxy",
                    ip: expected.parse().unwrap(),
                }),
                "cli {raw}"
            );
            assert_eq!(
                parse_args(args(&[]), Some(OsStr::new(raw))),
                Err(CliError::DisallowedProxyIp {
                    source: TRUSTED_PROXIES_ENV,
                    ip: expected.parse().unwrap(),
                }),
                "env {raw}"
            );
        }
    }

    #[test]
    fn cli_error_display_escapes_control_and_bidi_characters() {
        let opt = CliError::UnknownOption("--bad\x1b[31m\u{202e}".into()).to_string();
        assert!(!opt.contains('\x1b'));
        assert!(!opt.contains('\u{202e}'));
        assert!(opt.contains("\\u{1b}"));

        let extra = CliError::UnexpectedExtraArg("foo\x1b[0m".into()).to_string();
        assert!(!extra.contains('\x1b'));

        let addr = CliError::InvalidListenAddr("addr\r\n".into()).to_string();
        assert!(!addr.contains('\r'));
        assert!(!addr.contains('\n'));
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_cli_and_env_inputs_fail_cleanly_without_panicking() {
        use std::os::unix::ffi::OsStrExt as _;

        let bad = OsStr::from_bytes(b"\xff");
        assert_eq!(
            parse_args(vec![bad.to_os_string()], None),
            Err(CliError::NonUtf8Arg)
        );
        assert_eq!(
            parse_args(
                vec![OsString::from("--trusted-proxy"), bad.to_os_string()],
                None
            ),
            Err(CliError::NonUtf8Arg)
        );
        assert_eq!(
            parse_args(args(&[]), Some(bad)),
            Err(CliError::NonUtf8Env(TRUSTED_PROXIES_ENV))
        );
        // --help succeeds even when TOTALDROP_TRUSTED_PROXIES is non-UTF-8.
        assert_eq!(
            parse_args(args(&["--help"]), Some(bad)),
            Ok(ParsedCli::Help)
        );
    }
}
