// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! End-to-end integration tests for offline links and the store server
//! (Protocol v0 section 9).
//!
//! When `TOTALDROP_TEST_STORE` is set (as in `.github/workflows/server.yml`
//! running `wrangler dev --local`), the shared contract tests target that
//! external Worker. Otherwise they spawn `totaldrop-store` in-process on
//! loopback, and also run Rust-server-specific clock-expiry and binary tests.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use totaldrop_core::store::{
    DeleteToken, IncomingLink, StoreReceiveOptions, StoreSendOptions, delete_link, fetch_link,
    receive_link, report_abuse, send_link, send_text_link,
};
use totaldrop_core::{Error, Stop, TEXT_FILE, no_events};
use totaldrop_proto::store::{
    ALLOC_PATH, AbuseCategory, CHALLENGE_PATH, MIN_TTL_SECS, OfflineLink, PowChallenge,
    PowSolution, StoreAllocRequest, encode_b64url, leading_zero_bits, manifest_path, pow_input,
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let mut rnd = [0u8; 6];
        getrandom::fill(&mut rnd).unwrap();
        let hex: String = rnd.iter().map(|b| format!("{b:02x}")).collect();
        let dir = std::env::temp_dir().join(format!("totaldrop-store-e2e-{name}-{hex}"));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn store_under_test() -> (
    String,
    Option<(totaldrop_store::Server, tokio::task::JoinHandle<()>)>,
) {
    if let Ok(url) = std::env::var("TOTALDROP_TEST_STORE")
        && !url.is_empty()
    {
        return (url, None);
    }
    let cfg = totaldrop_store::Config {
        pow_difficulty: 6,
        rate_burst: 500,
        sweep_interval: Duration::from_millis(50),
        ..totaldrop_store::Config::default()
    };
    let (url, server, task) = totaldrop_store::spawn_local(cfg).await.unwrap();
    (url, Some((server, task)))
}

fn decode_chunked_body(mut raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let crlf = raw
            .windows(2)
            .position(|w| w == b"\r\n")
            .expect("chunk size line terminated by CRLF");
        let size_line = std::str::from_utf8(&raw[..crlf]).expect("ASCII chunk size line");
        let size_hex = size_line.split(';').next().unwrap().trim();
        let chunk_len = usize::from_str_radix(size_hex, 16).expect("valid hex chunk size");
        raw = &raw[crlf + 2..];
        if chunk_len == 0 {
            break;
        }
        assert!(
            raw.len() >= chunk_len + 2,
            "truncated chunked body: need {} bytes, have {}",
            chunk_len + 2,
            raw.len()
        );
        out.extend_from_slice(&raw[..chunk_len]);
        assert_eq!(&raw[chunk_len..chunk_len + 2], b"\r\n");
        raw = &raw[chunk_len + 2..];
    }
    out
}

async fn raw_http_request(
    url_base: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> (u16, Vec<u8>) {
    let host_port = url_base.strip_prefix("http://").expect("loopback http URL");
    let mut stream = TcpStream::connect(host_port).await.unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host_port}\r\n");
    if !body.is_empty() || !matches!(method, "GET" | "DELETE") {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    req.push_str("Connection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    if !body.is_empty() {
        stream.write_all(body).await.unwrap();
    }
    let mut out = Vec::new();
    stream.read_to_end(&mut out).await.unwrap();
    let pos = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&out[..pos]);
    let status: u16 = head
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let is_chunked = head.lines().skip(1).any(|line| {
        line.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.split(',')
                    .any(|part| part.trim().eq_ignore_ascii_case("chunked"))
        })
    });
    let raw_body = &out[pos + 4..];
    let resp_body = if is_chunked {
        decode_chunked_body(raw_body)
    } else {
        raw_body.to_vec()
    };
    (status, resp_body)
}

#[test]
fn decode_chunked_body_decodes_multi_chunk_extensions_and_empty() {
    assert_eq!(decode_chunked_body(b"0\r\n\r\n"), b"");
    assert_eq!(
        decode_chunked_body(b"5;ext=1\r\nhello\r\n1\r\n \r\nA\r\nworld12345\r\n0\r\n\r\n"),
        b"hello world12345"
    );
}

#[tokio::test]
async fn multi_file_directory_and_text_link_round_trip_and_revocation() {
    let (url, guard) = store_under_test().await;
    let src = Scratch::new("src");
    let folder = src.0.join("project");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    let big_payload: Vec<u8> = (0..(1_048_576 + 12_345)).map(|i| (i % 251) as u8).collect();
    std::fs::write(folder.join("big.bin"), &big_payload).unwrap();
    std::fs::write(folder.join("sub").join("note.txt"), b"offline hello").unwrap();
    std::fs::write(folder.join("empty.dat"), b"").unwrap();

    let send_opts = StoreSendOptions {
        store_url: url.clone(),
        ttl_secs: MIN_TTL_SECS,
    };
    let recv_opts = StoreReceiveOptions::new(&url);
    let stop = Stop::new();

    // 1. Multi-file, multi-chunk (> 1 MiB), nested dir + empty file upload -> download -> verify.
    let receipt = send_link(&send_opts, vec![folder.clone()], no_events(), &stop)
        .await
        .unwrap();
    assert_eq!(receipt.files, 3);
    assert!(receipt.link.starts_with("https://totaldrop.app/l#"));
    assert!(receipt.scheme_link.starts_with("totaldrop://l/"));

    let dest = Scratch::new("dst");
    let report = receive_link(&recv_opts, &receipt.link, &dest.0, no_events(), &stop)
        .await
        .unwrap();
    assert_eq!(report.files_ok, 3);
    assert_eq!(report.files_failed, 0);
    assert_eq!(
        std::fs::read(dest.0.join("project").join("big.bin")).unwrap(),
        big_payload
    );
    assert_eq!(
        std::fs::read(dest.0.join("project").join("sub").join("note.txt")).unwrap(),
        b"offline hello"
    );
    assert_eq!(
        std::fs::read(dest.0.join("project").join("empty.dat")).unwrap(),
        b""
    );

    // Also works via totaldrop://l/ scheme URL.
    let dest2 = Scratch::new("dst-scheme");
    let report2 = receive_link(
        &recv_opts,
        &receipt.scheme_link,
        &dest2.0,
        no_events(),
        &stop,
    )
    .await
    .unwrap();
    assert_eq!(report2.files_ok, 3);

    // 2. Abuse report (202 Accepted) sends ONLY opaque container_id, never LinkKey.
    report_abuse(
        &recv_opts,
        receipt.container_id,
        AbuseCategory::Spam,
        Some("e2e test report".into()),
        &stop,
    )
    .await
    .unwrap();

    // 3. Wrong delete token returns error (403); valid delete token deletes (204) -> GET 404.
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

    // 4. Text link round-trip in memory.
    let text_receipt = send_text_link(
        &send_opts,
        "Hello offline text!\nLine 2.",
        TEXT_FILE,
        no_events(),
        &stop,
    )
    .await
    .unwrap();
    let incoming = IncomingLink::fetch(&recv_opts, &text_receipt.link, &stop)
        .await
        .unwrap();
    assert!(incoming.summary().text);
    let text_rep = incoming.download_text(&stop).await.unwrap();
    assert_eq!(text_rep.files_ok, 1);
    assert_eq!(
        text_rep.text.as_deref(),
        Some("Hello offline text!\nLine 2.")
    );
    delete_link(
        &recv_opts,
        text_receipt.container_id,
        &text_receipt.delete_token,
        &stop,
    )
    .await
    .unwrap();

    if let Some((_, task)) = guard {
        task.abort();
    }
}

#[tokio::test]
async fn origin_header_403_and_pow_replay_and_invalid_pow_rejected() {
    let (url, guard) = store_under_test().await;

    // Origin header -> 403 "browsers are not served\n".
    let (st, body) = raw_http_request(
        &url,
        "GET",
        CHALLENGE_PATH,
        &[("Origin", "https://browser.example")],
        b"",
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(body, b"browsers are not served\n");

    // Fetch real challenge, solve it, verify invalid MAC -> 403, valid -> 201, replay -> 403.
    let (st, chal_bytes) = raw_http_request(&url, "GET", CHALLENGE_PATH, &[], b"").await;
    assert_eq!(st, 200);
    let chal = PowChallenge::decode(&chal_bytes).unwrap();

    let mut solved_counter = None;
    for c in 0..2_000_000u64 {
        let _ = pow_input(
            &chal.nonce,
            chal.difficulty_bits,
            chal.expires_at,
            &chal.mac,
            c,
        );
        let d = totaldrop_core::store::pow_hash(
            &chal.nonce,
            chal.difficulty_bits,
            chal.expires_at,
            &chal.mac,
            c,
        );
        if leading_zero_bits(&d) >= u32::from(chal.difficulty_bits) {
            solved_counter = Some(c);
            break;
        }
    }
    let counter = solved_counter.expect("pow solved");
    let sol = PowSolution {
        nonce: chal.nonce,
        difficulty_bits: chal.difficulty_bits,
        expires_at: chal.expires_at,
        mac: chal.mac,
        counter,
    };

    // Tampered MAC -> 403.
    let mut bad_sol = sol.clone();
    bad_sol.mac[0] ^= 0x01;
    let bad_req = StoreAllocRequest {
        pow: bad_sol,
        ttl_secs: MIN_TTL_SECS,
        delete_token_hash: [0x11; 32],
        declared_bytes: 32,
        manifest_bytes: 32,
    };
    let (st, _) = raw_http_request(
        &url,
        "POST",
        ALLOC_PATH,
        &[("Content-Type", "application/cbor")],
        &bad_req.encode(),
    )
    .await;
    assert_eq!(st, 403);

    // Valid PoW -> 201; replaying same nonce -> 403.
    let ok_req = StoreAllocRequest {
        pow: sol,
        ttl_secs: MIN_TTL_SECS,
        delete_token_hash: [0x11; 32],
        declared_bytes: 32,
        manifest_bytes: 32,
    };
    let encoded = ok_req.encode();
    let (st, _) = raw_http_request(
        &url,
        "POST",
        ALLOC_PATH,
        &[("Content-Type", "application/cbor")],
        &encoded,
    )
    .await;
    assert_eq!(st, 201);
    let (st, _) = raw_http_request(
        &url,
        "POST",
        ALLOC_PATH,
        &[("Content-Type", "application/cbor")],
        &encoded,
    )
    .await;
    assert_eq!(st, 403);

    if let Some((_, task)) = guard {
        task.abort();
    }
}

#[tokio::test]
async fn expired_ttl_returns_404_immediately_and_sweeps_hard_deleted() {
    // Runs against an in-process Rust store server so we can deterministically
    // advance the clock past TTL without waiting an hour.
    let cfg = totaldrop_store::Config {
        pow_difficulty: 4,
        sweep_interval: Duration::from_secs(3600),
        ..totaldrop_store::Config::default()
    };
    let (url, server, task) = totaldrop_store::spawn_local(cfg).await.unwrap();
    let send_opts = StoreSendOptions {
        store_url: url.clone(),
        ttl_secs: MIN_TTL_SECS,
    };
    let recv_opts = StoreReceiveOptions::new(&url);
    let stop = Stop::new();

    let receipt = send_text_link(&send_opts, "short-lived", TEXT_FILE, no_events(), &stop)
        .await
        .unwrap();
    assert_eq!(server.container_count(), 1);
    assert!(fetch_link(&recv_opts, &receipt.link, &stop).await.is_ok());

    // Advance clock past TTL -> immediate 404 BEFORE sweeper runs!
    server.advance_clock(MIN_TTL_SECS + 1);
    let err = fetch_link(&recv_opts, &receipt.link, &stop)
        .await
        .unwrap_err();
    assert!(err.is_store_not_found());
    let (st, _) =
        raw_http_request(&url, "GET", &manifest_path(receipt.container_id), &[], b"").await;
    assert_eq!(st, 404);

    // Sweeper hard-deletes expired container.
    assert_eq!(server.sweep_now(), 1);
    assert_eq!(server.container_count(), 0);
    task.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wrong_key_fails_closed_and_cli_binary_end_to_end_works() {
    let (url, guard) = store_under_test().await;
    let src = Scratch::new("cli-src");
    let file = src.0.join("secret.txt");
    std::fs::write(&file, b"cli offline payload").unwrap();

    // 1. Run real `totaldrop send --link --expires 2h` binary!
    let mut send_cmd = Command::new(env!("CARGO_BIN_EXE_totaldrop"));
    for var in [
        "TOTALDROP_SERVER",
        "TOTALDROP_RELAY",
        "TOTALDROP_STUN",
        "TOTALDROP_STORE",
        "TOTALDROP_DELETE_TOKEN",
        "LANGUAGE",
        "LC_MESSAGES",
        "LC_NUMERIC",
    ] {
        send_cmd.env_remove(var);
    }
    let send_out = send_cmd
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
        .args(["--store", &url, "send", "--link", "--expires", "2h"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        send_out.status.success(),
        "send failed: {}",
        String::from_utf8_lossy(&send_out.stderr)
    );
    let link = String::from_utf8(send_out.stdout)
        .unwrap()
        .trim()
        .to_owned();
    assert!(link.starts_with("https://totaldrop.app/l#"), "got: {link}");
    let stderr = String::from_utf8_lossy(&send_out.stderr);
    let token = stderr
        .lines()
        .find_map(|l| l.split("keep this token: ").nth(1))
        .expect("delete token on stderr")
        .trim()
        .to_owned();

    // 2. Tampering with the key in the #fragment fails closed (authentication error).
    let parsed = OfflineLink::parse(&link).unwrap();
    let mut bad_key = *parsed.key();
    bad_key[0] ^= 0x01;
    let bad_link = OfflineLink::new(parsed.container_id(), bad_key).to_https_url();
    let err = fetch_link(&StoreReceiveOptions::new(&url), &bad_link, &Stop::new())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Protocol("message failed authentication")
    ));

    // 3. Run real `totaldrop receive <link> -o <dst> -y` binary!
    let dst = Scratch::new("cli-dst");
    let recv_out = Command::new(env!("CARGO_BIN_EXE_totaldrop"))
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
        .args(["--store", &url, "receive", &link, "-y", "-o"])
        .arg(&dst.0)
        .output()
        .unwrap();
    assert!(
        recv_out.status.success(),
        "receive failed: {}",
        String::from_utf8_lossy(&recv_out.stderr)
    );
    assert_eq!(
        std::fs::read(dst.0.join("secret.txt")).unwrap(),
        b"cli offline payload"
    );

    // 4. Run real `totaldrop report <link> --category spam` binary (key stripped locally!).
    let rep_out = Command::new(env!("CARGO_BIN_EXE_totaldrop"))
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
        .args(["--store", &url, "report", &link, "--category", "spam"])
        .output()
        .unwrap();
    assert!(
        rep_out.status.success(),
        "report failed: {}",
        String::from_utf8_lossy(&rep_out.stderr)
    );

    // 5. Run real `totaldrop revoke <link> --token <token>` binary!
    let rev_out = Command::new(env!("CARGO_BIN_EXE_totaldrop"))
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
        .args(["--store", &url, "revoke", &link, "--token", &token])
        .output()
        .unwrap();
    assert!(
        rev_out.status.success(),
        "revoke failed: {}",
        String::from_utf8_lossy(&rev_out.stderr)
    );

    // 6. Receiving after revocation fails with exit 1 ("not found").
    let recv_after = Command::new(env!("CARGO_BIN_EXE_totaldrop"))
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
        .args(["--store", &url, "receive", &link, "-y", "-o"])
        .arg(&dst.0)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!recv_after.status.success());

    // 7. Regression (#745 review): a delete token starting with '-' (0xF8..0xFB
    //    in base64url, ~1.5% of random tokens) MUST be accepted by `revoke --token`.
    let dash_tok = DeleteToken::from_bytes([0xF8u8; 32]);
    let dash_token = totaldrop_proto::store::encode_token_b64url(dash_tok.as_bytes());
    assert!(
        dash_token.starts_with('-'),
        "expected '-' prefix, got {dash_token}"
    );
    let (st, chal_bytes) = raw_http_request(&url, "GET", CHALLENGE_PATH, &[], b"").await;
    assert_eq!(st, 200);
    let chal = PowChallenge::decode(&chal_bytes).unwrap();
    let dash_counter = (0..2_000_000u64)
        .find(|&c| {
            let d = totaldrop_core::store::pow_hash(
                &chal.nonce,
                chal.difficulty_bits,
                chal.expires_at,
                &chal.mac,
                c,
            );
            leading_zero_bits(&d) >= u32::from(chal.difficulty_bits)
        })
        .expect("pow solved");
    let alloc = StoreAllocRequest {
        pow: PowSolution {
            nonce: chal.nonce,
            difficulty_bits: chal.difficulty_bits,
            expires_at: chal.expires_at,
            mac: chal.mac,
            counter: dash_counter,
        },
        ttl_secs: MIN_TTL_SECS,
        delete_token_hash: dash_tok.hash(),
        declared_bytes: 0,
        manifest_bytes: 32,
    };
    let (st, alloc_bytes) = raw_http_request(
        &url,
        "POST",
        ALLOC_PATH,
        &[("Content-Type", "application/cbor")],
        &alloc.encode(),
    )
    .await;
    assert_eq!(st, 201);
    let dash_id = totaldrop_proto::store::StoreAllocResponse::decode(&alloc_bytes)
        .unwrap()
        .container_id;
    let dash_rev = Command::new(env!("CARGO_BIN_EXE_totaldrop"))
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
        .args([
            "--store",
            &url,
            "revoke",
            &dash_id.to_b64url(),
            "--token",
            &dash_token,
        ])
        .output()
        .unwrap();
    assert!(
        dash_rev.status.success(),
        "revoke with '-'-prefixed token failed: {}",
        String::from_utf8_lossy(&dash_rev.stderr)
    );

    // 8. Invalid --expires exits 2 before touching the network.
    let bad_exp = Command::new(env!("CARGO_BIN_EXE_totaldrop"))
        .env("LC_ALL", "en_US.UTF-8")
        .env("LANG", "en_US.UTF-8")
        .args(["send", "--link", "--expires", "30m", "--text", "hi"])
        .output()
        .unwrap();
    assert_eq!(bad_exp.status.code(), Some(2));

    // Keep encode_b64url imported cleanly.
    assert_eq!(encode_b64url(parsed.container_id().as_bytes()).len(), 22);

    if let Some((_, task)) = guard {
        task.abort();
    }
}
