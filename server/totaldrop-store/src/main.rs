// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: AGPL-3.0-or-later
//
//! `totaldrop-store`: run the offline encrypted container store server.
//!
//! Usage: `totaldrop-store [ADDRESS:PORT]`, default `127.0.0.1:4200`. In
//! production a TLS terminator serves `https://<host>/v0/store/...` on TCP 443
//! and forwards plain HTTP/1.1 to this listener.

use std::net::SocketAddr;

fn parse(arg: Option<String>, default: &str) -> Option<SocketAddr> {
    arg.unwrap_or_else(|| default.into()).parse().ok()
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(addr) = parse(args.next(), "127.0.0.1:4200") else {
        eprintln!("usage: totaldrop-store [ADDRESS:PORT]");
        return std::process::ExitCode::from(2);
    };
    if args.next().is_some() {
        eprintln!("usage: totaldrop-store [ADDRESS:PORT]");
        return std::process::ExitCode::from(2);
    }
    match totaldrop_store::spawn(addr, totaldrop_store::Config::default()).await {
        Ok((local, _server, task)) => {
            // The only thing ever printed: where we listen. Nothing about
            // clients or containers is logged.
            eprintln!("totaldrop-store listening on {local}");
            tokio::select! {
                _ = task => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cannot listen: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
