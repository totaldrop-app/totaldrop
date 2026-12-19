// SPDX-FileCopyrightText: 2026 The TotalDrop Contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
//! End-to-end tests: a real rendezvous server and two real clients on this
//! machine, talking over WebSocket and QUIC exactly as they would over the
//! internet.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use totaldrop_core::rendezvous::{self, Mailbox};
use totaldrop_core::{
    Error, IncomingOffer, PathOptions, PreparedSend, ReceiveOptions, SendOptions, no_events,
};
use totaldrop_proto::wire::Mood;

/// The server under test: the Rust server in-process, or another
/// implementation (for example the Cloudflare Worker under `wrangler dev`)
/// when `TOTALDROP_TEST_SERVER` names one.
async fn server() -> String {
    if let Ok(url) = std::env::var("TOTALDROP_TEST_SERVER") {
        return url;
    }
    let (addr, _server, _task) =
        totaldrop_rendezvous::spawn("127.0.0.1:0".parse().unwrap(), Default::default())
            .await
            .unwrap();
    format!("ws://{addr}")
}

/// Per-client limits low enough to cross in a test: four connections at
/// once, then one more every five seconds. CI starts a second Worker with the
/// same values (`.github/workflows/server.yml`).
const TEST_RATE_BURST: u32 = 4;
const TEST_RATE_INTERVAL: Duration = Duration::from_secs(5);

/// A server with the test limits: the Rust server in-process, or another
/// implementation when `TOTALDROP_TEST_SERVER_LIMITED` names one. The
/// shared suite opens many codes from one address, so it runs against a
/// server with a higher limit.
async fn limited_server() -> String {
    if let Ok(url) = std::env::var("TOTALDROP_TEST_SERVER_LIMITED") {
        return url;
    }
    let config = totaldrop_rendezvous::Config {
        rate_burst: TEST_RATE_BURST,
        rate_interval: TEST_RATE_INTERVAL,
        ..Default::default()
    };
    let (addr, _server, _task) =
        totaldrop_rendezvous::spawn("127.0.0.1:0".parse().unwrap(), config)
            .await
            .unwrap();
    format!("ws://{addr}")
}

/// Most tests run without a relay, on loopback only.
fn no_relay() -> PathOptions {
    PathOptions {
        relay: String::new(),
        stun: String::new(),
        relay_only: false,
        gateway: totaldrop_core::portmap::Gateway::Off,
        ..PathOptions::default()
    }
}

/// The relay under test: the Rust relay in-process (which also answers
/// STUN), or another implementation (for example the Cloudflare Worker under
/// `wrangler dev`) when `TOTALDROP_TEST_RELAY` names one. The relay is
/// returned when it is the in-process one, to read its counter.
async fn relay() -> (String, String, Option<totaldrop_relay::Relay>) {
    if let Ok(url) = std::env::var("TOTALDROP_TEST_RELAY") {
        return (url, String::new(), None);
    }
    let (url, stun, relay, _task) = totaldrop_relay::spawn_local(Default::default())
        .await
        .unwrap();
    (url, stun, Some(relay))
}

/// Small per-pair relay limits for reconnect enforcement tests (#190); the
/// second relay Worker in `.github/workflows/server.yml` gets the same values.
const TEST_RELAY_BYTES: u64 = 2_000;
const TEST_RELAY_TIME: Duration = Duration::from_millis(6_000);

async fn limited_relay() -> String {
    if let Ok(url) = std::env::var("TOTALDROP_TEST_RELAY_LIMITED") {
        return url;
    }
    let config = totaldrop_relay::Config {
        session_bytes: TEST_RELAY_BYTES,
        session_time: TEST_RELAY_TIME,
        ..Default::default()
    };
    let (url, _stun, _relay, _task) = totaldrop_relay::spawn_local(config).await.unwrap();
    url
}

fn scratch(name: &str) -> PathBuf {
    let mut rnd = [0u8; 6];
    getrandom::fill(&mut rnd).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "totaldrop-e2e-{name}-{}",
        rnd.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn pseudo_random(len: usize, seed: u8) -> Vec<u8> {
    let mut x = u32::from(seed).wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

fn same_tree(a: &Path, b: &Path) {
    let mut left: Vec<_> = walk(a)
        .into_iter()
        .map(|p| p.strip_prefix(a).unwrap().to_path_buf())
        .collect();
    let mut right: Vec<_> = walk(b)
        .into_iter()
        .map(|p| p.strip_prefix(b).unwrap().to_path_buf())
        .collect();
    left.sort();
    right.sort();
    assert_eq!(left, right, "different file lists");
    for rel in left {
        let (x, y) = (a.join(&rel), b.join(&rel));
        if x.is_file() {
            assert_eq!(
                std::fs::read(&x).unwrap(),
                std::fs::read(&y).unwrap(),
                "{rel:?} differs"
            );
        }
    }
}

fn walk(p: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(p).unwrap() {
        let path = e.unwrap().path();
        out.push(path.clone());
        if path.is_dir() {
            out.extend(walk(&path));
        }
    }
    out
}

async fn transfer(
    server: &str,
    paths: Vec<PathBuf>,
    dest: &Path,
) -> (totaldrop_core::SendReport, totaldrop_core::ReceiveReport) {
    let prepared = PreparedSend::new(
        &SendOptions {
            server: server.to_owned(),
            words: 2,
            paths: no_relay(),
        },
        paths,
    )
    .await
    .unwrap();
    let code = prepared.code().to_string();
    let sender = tokio::spawn(prepared.run(no_events()));
    let offer = IncomingOffer::connect(
        &ReceiveOptions {
            server: server.to_owned(),
            paths: no_relay(),
        },
        &code,
    )
    .await
    .unwrap();
    let received = offer.accept(dest, no_events()).await.unwrap();
    let sent = sender.await.unwrap().unwrap();
    (sent, received)
}

#[tokio::test(flavor = "multi_thread")]
async fn folder_with_large_empty_and_nested_files_arrives_intact() {
    let server = server().await;
    let src = scratch("src");
    let dest = scratch("dest");
    let album = src.join("album");
    std::fs::create_dir_all(album.join("nested/deeper")).unwrap();
    // 2.5 MiB: three chunks, the last one partial.
    std::fs::write(album.join("big.bin"), pseudo_random(5 * 512 * 1024, 1)).unwrap();
    // Exactly one chunk.
    std::fs::write(album.join("one-chunk.bin"), pseudo_random(1 << 20, 2)).unwrap();
    std::fs::write(album.join("empty.txt"), b"").unwrap();
    std::fs::write(album.join("nested/deeper/şarkı ü.txt"), "merhaba dünya").unwrap();
    std::fs::create_dir_all(album.join("empty-folder")).unwrap();

    let (sent, received) = transfer(&server, vec![album.clone()], &dest).await;
    assert_eq!(sent.files_ok, 4);
    assert_eq!(sent.files_failed, 0);
    assert_eq!(received.files_ok, 4);
    same_tree(&src, &dest);

    // Modification times travel with the files.
    let a = std::fs::metadata(album.join("big.bin"))
        .unwrap()
        .modified()
        .unwrap();
    let b = std::fs::metadata(dest.join("album/big.bin"))
        .unwrap()
        .modified()
        .unwrap();
    let diff = a.duration_since(b).unwrap_or_else(|e| e.duration());
    assert!(diff < Duration::from_secs(1));

    // No temporary files are left behind.
    assert!(
        walk(&dest)
            .iter()
            .all(|p| !p.to_string_lossy().contains(".totaldrop-"))
    );
    std::fs::remove_dir_all(src).unwrap();
    std::fs::remove_dir_all(dest).unwrap();
}

/// A text goes through the real servers and arrives as a text, with
/// nothing on disk (#313).
#[tokio::test(flavor = "multi_thread")]
async fn a_text_arrives_as_a_text() {
    let server = server().await;
    let dest = scratch("dest");
    let words = "Bağlantı: https://totaldrop.app\n\tikinci satır";
    let prepared = PreparedSend::text(
        &SendOptions {
            server: server.clone(),
            words: 2,
            paths: no_relay(),
        },
        words,
        "text.txt",
    )
    .await
    .unwrap();
    assert_eq!(prepared.totals(), (1, words.len() as u64));
    let code = prepared.code().to_string();
    let sender = tokio::spawn(prepared.run(no_events()));
    let offer = IncomingOffer::connect(
        &ReceiveOptions {
            server,
            paths: no_relay(),
        },
        &code,
    )
    .await
    .unwrap();
    assert!(offer.summary().text);
    let received = offer.accept_text().await.unwrap();
    let sent = sender.await.unwrap().unwrap();
    assert_eq!((sent.files_ok, received.files_ok), (1, 1));
    assert_eq!(received.text.as_deref(), Some(words));
    // Received in memory: nothing was written anywhere.
    assert!(walk(&dest).is_empty(), "{:?}", walk(&dest));
    std::fs::remove_dir_all(dest).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_files_are_never_overwritten() {
    let server = server().await;
    let src = scratch("src");
    let dest = scratch("dest");
    std::fs::write(src.join("note.txt"), "new").unwrap();
    std::fs::write(dest.join("note.txt"), "old").unwrap();
    let (_, received) = transfer(&server, vec![src.join("note.txt")], &dest).await;
    assert_eq!(
        std::fs::read_to_string(dest.join("note.txt")).unwrap(),
        "old"
    );
    assert_eq!(
        std::fs::read_to_string(dest.join("note (2).txt")).unwrap(),
        "new"
    );
    assert_eq!(received.placed, vec![dest.join("note (2).txt")]);
    std::fs::remove_dir_all(src).unwrap();
    std::fs::remove_dir_all(dest).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_code_fails_on_both_sides_and_burns_the_nameplate() {
    let server = server().await;
    let src = scratch("src");
    std::fs::write(src.join("secret.txt"), "top secret").unwrap();
    let prepared = PreparedSend::new(
        &SendOptions {
            server: server.clone(),
            words: 2,
            paths: no_relay(),
        },
        vec![src.join("secret.txt")],
    )
    .await
    .unwrap();
    let real = prepared.code().clone();
    let sender = tokio::spawn(prepared.run(no_events()));

    // An attacker who knows the nameplate guesses the words.
    let mut guess = real.canonical();
    let last = guess.rsplit('-').next().unwrap().parse::<u16>().unwrap();
    let wrong = (last + 1) % 2048;
    guess = format!("{}-{wrong}", guess.rsplit_once('-').unwrap().0);
    let opts = ReceiveOptions {
        server: server.clone(),
        paths: no_relay(),
    };
    let attacker = IncomingOffer::connect(&opts, &guess).await;
    assert!(matches!(attacker, Err(Error::WrongCode)), "{attacker:?}");
    let sent = sender.await.unwrap();
    assert!(matches!(sent, Err(Error::WrongCode)), "{sent:?}");

    // The real receiver cannot get in any more: one guess per code.
    let late = IncomingOffer::connect(&opts, &real.to_string()).await;
    assert!(matches!(late, Err(Error::Rendezvous(_))), "{late:?}");
    std::fs::remove_dir_all(src).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn declined_offer_is_reported_to_the_sender() {
    let server = server().await;
    let src = scratch("src");
    std::fs::write(src.join("a.txt"), "a").unwrap();
    let prepared = PreparedSend::new(
        &SendOptions {
            server: server.clone(),
            words: 3,
            paths: no_relay(),
        },
        vec![src.join("a.txt")],
    )
    .await
    .unwrap();
    let code = prepared.code().to_string();
    assert_eq!(code.split('-').count(), 4, "three words plus the nameplate");
    let sender = tokio::spawn(prepared.run(no_events()));
    let offer = IncomingOffer::connect(
        &ReceiveOptions {
            server,
            paths: no_relay(),
        },
        &code,
    )
    .await
    .unwrap();
    assert_eq!(offer.summary().files, 1);
    assert_eq!(offer.words().len(), 4);
    offer.decline().await.unwrap();
    let sent = sender.await.unwrap();
    assert!(
        matches!(
            sent,
            Err(Error::Rejected(
                totaldrop_proto::wire::RejectReason::Declined
            ))
        ),
        "{sent:?}"
    );
    std::fs::remove_dir_all(src).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn server_refuses_a_third_claim() {
    let server = server().await;
    let alloc = rendezvous::allocate(&server).await.unwrap();
    let n = alloc.nameplate;
    let a = Mailbox::claim(&server, n, Some(&alloc)).await.unwrap();
    let b = Mailbox::claim(&server, n, None).await.unwrap();
    assert_eq!(a.id, b.id);
    let c = Mailbox::claim(&server, n, None).await;
    assert!(matches!(c, Err(Error::Rendezvous(r)) if r == "nameplate full"));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_allocator_can_claim_first() {
    let server = server().await;
    let alloc = rendezvous::allocate(&server).await.unwrap();
    // Someone who only knows the number cannot take the first seat.
    assert!(matches!(
        Mailbox::claim(&server, alloc.nameplate, None).await,
        Err(Error::Rendezvous(_))
    ));
    // Nor someone with a token for another nameplate (#428).
    let other = rendezvous::allocate(&server).await.unwrap();
    assert_ne!(other.nameplate, alloc.nameplate);
    assert!(matches!(
        Mailbox::claim(&server, alloc.nameplate, Some(&other)).await,
        Err(Error::Rendezvous(_))
    ));
    // And nothing can be claimed that was never allocated.
    assert!(matches!(
        Mailbox::claim(&server, 4242, None).await,
        Err(Error::Rendezvous(_))
    ));
    Mailbox::claim(&server, alloc.nameplate, Some(&alloc))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn scary_close_retires_the_nameplate() {
    let server = server().await;
    let alloc = rendezvous::allocate(&server).await.unwrap();
    let n = alloc.nameplate;
    let mut a = Mailbox::claim(&server, n, Some(&alloc)).await.unwrap();
    let mut b = Mailbox::claim(&server, n, None).await.unwrap();
    a.add("pake", vec![1; 32]).await.unwrap();
    b.add("pake", vec![2; 32]).await.unwrap();
    assert_eq!(a.expect("pake").await.unwrap(), vec![2; 32]);
    assert_eq!(b.expect("pake").await.unwrap(), vec![1; 32]);
    a.close(Mood::Scary).await;
    assert!(matches!(b.expect("confirm").await, Err(Error::WrongCode)));
    b.close(Mood::Lonely).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let next = rendezvous::allocate(&server).await.unwrap();
    assert_ne!(next.nameplate, n, "a retired nameplate must not be reused");
}

/// Many codes back to back, as a user retrying or a busy server sees them
/// (issue #119): every allocation opens its mailbox, whether the previous
/// sender left with CLOSE or just went away.
#[tokio::test(flavor = "multi_thread")]
async fn codes_back_to_back_all_open() {
    let server = server().await;
    for i in 0..24 {
        let alloc = rendezvous::allocate(&server).await.unwrap();
        let n = alloc.nameplate;
        let mailbox = Mailbox::claim(&server, n, Some(&alloc))
            .await
            .unwrap_or_else(|e| panic!("code {i} (nameplate {n}) did not open: {e}"));
        if i % 2 == 0 {
            // The only side leaves explicitly, so the mailbox ends while it
            // handles that message.
            mailbox.close(Mood::Lonely).await;
        } else {
            // The sender is killed: the socket just goes away.
            drop(mailbox);
        }
    }
}

/// A code whose number was never handed out is reported as not in use, so
/// the apps can say so, rather than as a server failure.
#[tokio::test(flavor = "multi_thread")]
async fn a_never_allocated_nameplate_is_not_in_use() {
    let server = server().await;
    // Far above any number a server hands out.
    let err = Mailbox::claim(&server, 4_000_000_000, None)
        .await
        .unwrap_err();
    assert!(err.is_code_not_in_use(), "{err}");
}

/// Both sides close `scary` after a wrong code; the attack-wave counter goes
/// up once, not twice.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_code_counts_once() {
    let (addr, server, _task) =
        totaldrop_rendezvous::spawn("127.0.0.1:0".parse().unwrap(), Default::default())
            .await
            .unwrap();
    let url = format!("ws://{addr}");
    let alloc = rendezvous::allocate(&url).await.unwrap();
    let n = alloc.nameplate;
    let mut a = Mailbox::claim(&url, n, Some(&alloc)).await.unwrap();
    let mut b = Mailbox::claim(&url, n, None).await.unwrap();
    a.add("pake", vec![1; 32]).await.unwrap();
    b.add("pake", vec![2; 32]).await.unwrap();
    a.expect("pake").await.unwrap();
    b.expect("pake").await.unwrap();
    a.close(Mood::Scary).await;
    b.close(Mood::Scary).await;
    // Wait until both closes were handled, then check the count stays one.
    let start = std::time::Instant::now();
    while server.scary_count().await == 0 && start.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(server.scary_count().await, 1);
}

fn too_many<T>(r: Result<T, Error>) -> bool {
    matches!(r, Err(e) if e.is_rate_limited())
}

/// Fails with what came back when it was not the refusal: a refusal that
/// arrives as another error is not the same failure as a connection that
/// was let in (#442).
#[track_caller]
fn assert_too_many<T: std::fmt::Debug>(r: Result<T, Error>) {
    let shown = format!("{r:?}");
    assert!(too_many(r), "expected \"too many requests\", got {shown}");
}

/// Threat model T9: a client that opens connections faster than its rate,
/// allocations and mailboxes alike, is told so in words and gets one more
/// connection back each interval. The burst below is `TEST_RATE_BURST`
/// connections.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_over_its_rate_is_refused_until_it_waits() {
    let server = limited_server().await;
    // A web page's WebSockets are refused before they are counted (#450):
    // more of them than the burst still leave the whole burst.
    for _ in 0..=TEST_RATE_BURST {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut req = format!("{server}/v0/allocate")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("Origin", "https://example.com".parse().unwrap());
        assert!(matches!(
            tokio_tungstenite::connect_async(req).await,
            Err(tokio_tungstenite::tungstenite::Error::Http(r)) if r.status() == 403
        ));
    }
    // The whole burst: one allocation, the sender's mailbox, one malformed
    // /v0/allocate connection (#677), and a code nobody uses. Each counts,
    // whatever its answer.
    let alloc = rendezvous::allocate(&server).await.unwrap();
    let _sender = Mailbox::claim(&server, alloc.nameplate, Some(&alloc))
        .await
        .unwrap();
    {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        use totaldrop_proto::wire::ServerMessage;

        let (mut ws, _) = tokio_tungstenite::connect_async(format!("{server}/v0/allocate"))
            .await
            .unwrap();
        ws.send(Message::Binary(b"not-cbor".to_vec().into()))
            .await
            .unwrap();
        let reply = match ws.next().await {
            Some(Ok(Message::Binary(b))) => ServerMessage::decode(&b).unwrap(),
            other => panic!("expected malformed error on /v0/allocate, got {other:?}"),
        };
        assert_eq!(
            reply,
            ServerMessage::Error {
                reason: "malformed message".into()
            }
        );
    }
    let unused = Mailbox::claim(&server, 4_000_000_000, None)
        .await
        .unwrap_err();
    assert!(unused.is_code_not_in_use(), "{unused}");
    // Past it, both kinds of connection are refused with a reason, and the
    // refusals do not count.
    assert_too_many(rendezvous::allocate(&server).await);
    assert_too_many(Mailbox::claim(&server, alloc.nameplate, None).await);
    assert_too_many(rendezvous::allocate(&server).await);
    // One interval later there is room for one more, and only one.
    tokio::time::sleep(TEST_RATE_INTERVAL + Duration::from_millis(300)).await;
    Mailbox::claim(&server, alloc.nameplate, None)
        .await
        .unwrap();
    assert_too_many(rendezvous::allocate(&server).await);
}

/// #677: both rendezvous servers reject frames larger than
/// `MAX_MAILBOX_BODY + 1024` bytes before CBOR decoding on both endpoints.
#[tokio::test(flavor = "multi_thread")]
async fn oversized_rendezvous_frames_are_refused() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use totaldrop_proto::wire::{MAX_MAILBOX_BODY, ServerMessage};

    let server = server().await;
    let alloc = rendezvous::allocate(&server).await.unwrap();
    let oversized = vec![0u8; MAX_MAILBOX_BODY + 1025];

    for url in [
        format!("{server}/v0/allocate"),
        format!("{server}/v0/mailbox/{}", alloc.nameplate),
    ] {
        let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
        let send_res = ws.send(Message::Binary(oversized.clone().into())).await;
        if send_res.is_ok() {
            match ws.next().await {
                // Worker sends a readable error before closing; Rust's
                // tungstenite layer closes with a WebSocket size error.
                Some(Ok(Message::Binary(b))) => {
                    assert_eq!(
                        ServerMessage::decode(&b).unwrap(),
                        ServerMessage::Error {
                            reason: "malformed message".into()
                        },
                        "{url}"
                    );
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {}
                other => panic!("{url}: oversized frame was not refused: {other:?}"),
            }
        }
    }
}

/// #442: every refused connection reads the refusal. The client sends its
/// first message right after the handshake; a server that closes the
/// socket with that message unread resets the connection, and Windows
/// then drops the refusal the client had not read yet.
#[tokio::test(flavor = "multi_thread")]
async fn every_refusal_reaches_the_client() {
    let config = totaldrop_rendezvous::Config {
        rate_burst: 1,
        rate_interval: Duration::from_secs(600),
        ..Default::default()
    };
    let (addr, _server, _task) =
        totaldrop_rendezvous::spawn("127.0.0.1:0".parse().unwrap(), config)
            .await
            .unwrap();
    let url = format!("ws://{addr}");
    rendezvous::allocate(&url).await.unwrap();
    const TRIES: usize = 1000;
    let mut other = Vec::new();
    for _ in 0..TRIES {
        let r = rendezvous::allocate(&url).await;
        let shown = format!("{r:?}");
        if !too_many(r) {
            other.push(shown);
        }
    }
    let count = other.len();
    other.sort();
    other.dedup();
    assert!(
        other.is_empty(),
        "{count} of {TRIES} not refused in words: {other:?}"
    );
}

/// #447: every server-initiated close after the handshake (an `on_message`
/// error while pipelined `add`s are still arriving, or the sweeper's
/// `"mailbox expired"` while frames are in flight) drains unread frames so
/// the TCP close is a clean FIN rather than a reset (`ConnectionReset`, or on
/// Windows `WSAECONNABORTED` dropping the reason before it is read).
#[tokio::test(flavor = "multi_thread")]
async fn server_closes_deliver_their_reason_over_pipelined_writes() {
    use futures_util::{SinkExt, StreamExt};
    use std::net::SocketAddr;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_tungstenite::tungstenite::Message;
    use totaldrop_proto::wire::{ClientMessage, ServerMessage};

    async fn connect_raw(
        addr: SocketAddr,
        path: &str,
    ) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
        let tcp = tokio::net::TcpStream::connect(addr).await.unwrap();
        tcp.set_nodelay(true).unwrap();
        let (ws, _) = tokio_tungstenite::client_async(format!("ws://{addr}{path}"), tcp)
            .await
            .unwrap();
        ws
    }

    async fn allocate_raw(addr: SocketAddr) -> (u32, [u8; 16]) {
        let mut ws = connect_raw(addr, "/v0/allocate").await;
        ws.send(Message::Binary(ClientMessage::Allocate.encode().into()))
            .await
            .unwrap();
        while let Some(Ok(frame)) = ws.next().await {
            if let Message::Binary(b) = frame
                && let ServerMessage::Allocated { nameplate, token } =
                    ServerMessage::decode(&b).unwrap()
            {
                let _ = ws.close(None).await;
                let _ = ws.flush().await;
                return (nameplate, token);
            }
        }
        panic!("missing Allocated reply");
    }

    // 1. `on_message` error ("too many messages") on its own server (default
    //    15-minute `unclaimed_ttl`, so expiry cannot race) while ~192 KiB of
    //    pipelined `add`s sit unread past tungstenite's 128 KiB
    //    `read_buffer_size`, leaving >60 KiB in the kernel TCP receive buffer.
    let (addr1, _server1, _task1) = totaldrop_rendezvous::spawn(
        "127.0.0.1:0".parse().unwrap(),
        totaldrop_rendezvous::Config {
            max_messages_per_side: 2,
            rate_burst: 10_000,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    for round in 0..20 {
        let (nameplate, token) = allocate_raw(addr1).await;
        let mut ws = connect_raw(addr1, &format!("/v0/mailbox/{nameplate}")).await;
        let claim = ClientMessage::Claim {
            nameplate,
            token: Some(token),
        };
        ws.feed(Message::Binary(claim.encode().into()))
            .await
            .unwrap();
        for i in 0..48u8 {
            let add = ClientMessage::Add {
                phase: format!("p{i}"),
                body: vec![i; 4096],
            };
            ws.feed(Message::Binary(add.encode().into())).await.unwrap();
        }
        ws.flush().await.unwrap();

        let mut reason = None;
        let mut saw_close = false;
        while let Some(item) = ws.next().await {
            let frame =
                item.unwrap_or_else(|e| panic!("round {round}: read failed before close: {e}"));
            match frame {
                Message::Binary(b) => {
                    if let ServerMessage::Error { reason: r } = ServerMessage::decode(&b).unwrap() {
                        reason = Some(r);
                    }
                }
                Message::Close(_) => {
                    saw_close = true;
                    ws.flush().await.unwrap_or_else(|e| {
                        panic!("round {round}: server reset TCP on Close reply: {e}")
                    });
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(
            reason.as_deref(),
            Some("too many messages"),
            "round {round}"
        );
        assert!(saw_close, "round {round}: missing WebSocket Close frame");
        let mut tcp = ws.into_inner();
        tcp.shutdown()
            .await
            .unwrap_or_else(|e| panic!("round {round}: shutdown failed: {e}"));
        let mut eof = [0u8; 1];
        assert_eq!(
            tcp.read(&mut eof)
                .await
                .unwrap_or_else(|e| panic!("round {round}: server reset TCP instead of FIN: {e}")),
            0,
            "round {round}"
        );
    }

    // 2. Sweeper-initiated close ("mailbox expired") on a dedicated server
    //    with a 600 ms `unclaimed_ttl` (generous headroom for loaded Windows
    //    CI runners), awaiting `Claimed` first and running 15 rounds
    //    concurrently while valid RFC 6455 (<=125-byte) ping bursts are in
    //    flight across the expiry boundary.
    let (addr2, _server2, _task2) = totaldrop_rendezvous::spawn(
        "127.0.0.1:0".parse().unwrap(),
        totaldrop_rendezvous::Config {
            unclaimed_ttl: Duration::from_millis(600),
            sweep_interval: Duration::from_millis(20),
            rate_burst: 10_000,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let mut expiry_set = tokio::task::JoinSet::new();
    for round in 0..15 {
        expiry_set.spawn(async move {
            let (nameplate, token) = allocate_raw(addr2).await;
            let mut ws = connect_raw(addr2, &format!("/v0/mailbox/{nameplate}")).await;
            let claim = ClientMessage::Claim {
                nameplate,
                token: Some(token),
            };
            ws.send(Message::Binary(claim.encode().into()))
                .await
                .unwrap();
            loop {
                match ws.next().await.expect("missing Claimed reply").unwrap() {
                    Message::Binary(b)
                        if matches!(
                            ServerMessage::decode(&b).unwrap(),
                            ServerMessage::Claimed { .. }
                        ) =>
                    {
                        break;
                    }
                    Message::Ping(_) | Message::Pong(_) => {}
                    other => panic!("expiry round {round}: expected Claimed, got {other:?}"),
                }
            }

            let mut tick = tokio::time::interval(Duration::from_millis(10));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut reason = None;
            let mut saw_close = false;
            loop {
                tokio::select! {
                    biased;
                    item = ws.next() => {
                        let Some(item) = item else { break };
                        let frame = item.unwrap_or_else(|e| {
                            panic!("expiry round {round}: read failed before close: {e}")
                        });
                        match frame {
                            Message::Binary(b) => {
                                if let ServerMessage::Error { reason: r } =
                                    ServerMessage::decode(&b).unwrap()
                                {
                                    reason = Some(r);
                                }
                            }
                            Message::Close(_) => {
                                saw_close = true;
                                ws.flush().await.unwrap_or_else(|e| {
                                    panic!(
                                        "expiry round {round}: server reset TCP on Close reply: {e}"
                                    )
                                });
                                break;
                            }
                            _ => {}
                        }
                    }
                    _ = tick.tick() => {
                        for _ in 0..48 {
                            if ws.feed(Message::Ping(vec![0u8; 64].into())).await.is_err() {
                                break;
                            }
                        }
                        let _ = ws.flush().await;
                    }
                }
            }
            assert_eq!(
                reason.as_deref(),
                Some("mailbox expired"),
                "expiry round {round}"
            );
            assert!(
                saw_close,
                "expiry round {round}: missing WebSocket Close frame"
            );
            let mut tcp = ws.into_inner();
            tcp.shutdown()
                .await
                .unwrap_or_else(|e| panic!("expiry round {round}: shutdown failed: {e}"));
            let mut eof = [0u8; 1];
            assert_eq!(
                tcp.read(&mut eof).await.unwrap_or_else(|e| {
                    panic!("expiry round {round}: server reset TCP instead of FIN: {e}")
                }),
                0,
                "expiry round {round}"
            );
        });
    }
    while let Some(res) = expiry_set.join_next().await {
        res.unwrap();
    }

    // 3. Server close with no final error frame (`claim_timeout` right after
    //    a `Ping`) flushes any pending `Pong` before `Close`, never emitting
    //    a trailing `Pong` after `Close` (`ReceivedAfterClosing`).
    let (addr3, _server3, _task3) = totaldrop_rendezvous::spawn(
        "127.0.0.1:0".parse().unwrap(),
        totaldrop_rendezvous::Config {
            claim_timeout: Duration::from_millis(200),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let mut ws = connect_raw(addr3, "/v0/mailbox/7").await;
    ws.send(Message::Ping(vec![7u8; 16].into())).await.unwrap();
    let mut saw_close = false;
    while let Some(item) = ws.next().await {
        let frame = item.unwrap_or_else(|e| panic!("post-ping close failed: {e}"));
        if matches!(frame, Message::Close(_)) {
            saw_close = true;
            ws.flush().await.unwrap();
        }
    }
    assert!(saw_close, "missing Close frame on claim_timeout");
}

/// A claimed connection keeps waiting past the claim deadline: senders
/// wait for their receiver much longer than ten seconds.
#[tokio::test(flavor = "multi_thread")]
async fn a_claimed_connection_outlives_the_claim_deadline() {
    let config = totaldrop_rendezvous::Config {
        claim_timeout: Duration::from_millis(300),
        ..Default::default()
    };
    let (addr, _server, _task) =
        totaldrop_rendezvous::spawn("127.0.0.1:0".parse().unwrap(), config)
            .await
            .unwrap();
    let url = format!("ws://{addr}");
    let alloc = rendezvous::allocate(&url).await.unwrap();
    let mut a = Mailbox::claim(&url, alloc.nameplate, Some(&alloc))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    let mut b = Mailbox::claim(&url, alloc.nameplate, None).await.unwrap();
    a.add("pake", vec![1; 32]).await.unwrap();
    assert_eq!(b.expect("pake").await.unwrap(), vec![1; 32]);
}

/// A connection that never claims is closed at the claim deadline, pings or
/// not.
#[tokio::test(flavor = "multi_thread")]
async fn an_unclaimed_connection_is_closed() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let config = totaldrop_rendezvous::Config {
        claim_timeout: Duration::from_millis(400),
        ..Default::default()
    };
    let (addr, _server, _task) =
        totaldrop_rendezvous::spawn("127.0.0.1:0".parse().unwrap(), config)
            .await
            .unwrap();
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v0/mailbox/7"))
        .await
        .unwrap();
    let start = std::time::Instant::now();
    let mut closed = false;
    while start.elapsed() < Duration::from_secs(3) {
        if ws.send(Message::Ping(Vec::new().into())).await.is_err() {
            closed = true;
            break;
        }
        if let Ok(None | Some(Err(_)) | Some(Ok(Message::Close(_)))) =
            tokio::time::timeout(Duration::from_millis(100), ws.next()).await
        {
            closed = true;
            break;
        }
    }
    assert!(closed);
    assert!(start.elapsed() < Duration::from_secs(2));
}

#[tokio::test(flavor = "multi_thread")]
async fn expired_nameplates_cannot_be_claimed() {
    let config = totaldrop_rendezvous::Config {
        unclaimed_ttl: Duration::from_millis(300),
        sweep_interval: Duration::from_millis(100),
        ..Default::default()
    };
    let (addr, _server, _task) =
        totaldrop_rendezvous::spawn("127.0.0.1:0".parse().unwrap(), config)
            .await
            .unwrap();
    let url = format!("ws://{addr}");
    let stale = rendezvous::allocate(&url).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert!(
        Mailbox::claim(&url, stale.nameplate, Some(&stale))
            .await
            .is_err()
    );
}

/// #450: the servers refuse a WebSocket that a web page opens. Browsers
/// always send `Origin`; the apps, the command line and the deploy probe
/// never do. A page could otherwise open connections from its visitors'
/// browsers and spend their per-client limits.
#[tokio::test(flavor = "multi_thread")]
async fn a_websocket_from_a_web_page_is_refused() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let server = server().await;
    let (relay, _, _keep) = relay().await;
    let pair = format!("{}-{}", "1".repeat(64), "2".repeat(64));
    let urls = [
        format!("{server}/v0/allocate"),
        format!("{server}/v0/mailbox/7"),
        format!("{}/{pair}", relay.trim_end_matches('/')),
    ];
    for url in &urls {
        let mut req = url.as_str().into_client_request().unwrap();
        req.headers_mut()
            .insert("Origin", "https://example.com".parse().unwrap());
        match tokio_tungstenite::connect_async(req).await {
            Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
                assert_eq!(resp.status(), 403, "{url}");
            }
            other => panic!("{url}: a browser's WebSocket was not refused: {other:?}"),
        }
        // The same request without `Origin` is let through.
        let req = url.as_str().into_client_request().unwrap();
        assert!(
            tokio_tungstenite::connect_async(req).await.is_ok(),
            "{url}: refused without Origin"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_websocket_to_another_host_is_refused() {
    let r = rendezvous::allocate("ws://example.com").await;
    assert!(matches!(r, Err(Error::Rendezvous(_))));
}

async fn transfer_with(
    server: &str,
    send_paths: PathOptions,
    recv_paths: PathOptions,
    files: Vec<PathBuf>,
    dest: &Path,
) -> (totaldrop_core::SendReport, totaldrop_core::ReceiveReport) {
    let prepared = PreparedSend::new(
        &SendOptions {
            server: server.to_owned(),
            words: 2,
            paths: send_paths,
        },
        files,
    )
    .await
    .unwrap();
    let code = prepared.code().to_string();
    let sender = tokio::spawn(prepared.run(no_events()));
    let offer = IncomingOffer::connect(
        &ReceiveOptions {
            server: server.to_owned(),
            paths: recv_paths,
        },
        &code,
    )
    .await
    .unwrap();
    let received = offer.accept(dest, no_events()).await.unwrap();
    let sent = sender.await.unwrap().unwrap();
    (sent, received)
}

#[tokio::test(flavor = "multi_thread")]
async fn relay_only_transfer_goes_through_the_relay() {
    let _heavy = shared_relay_heavy_lock().await;
    let server = server().await;
    let (relay_url, stun, relay) = relay().await;
    let src = scratch("src");
    let dest = scratch("dest");
    std::fs::write(src.join("film.bin"), pseudo_random(3 << 20, 7)).unwrap();
    let _ = stun;
    let only = PathOptions {
        relay: relay_url,
        stun: String::new(),
        relay_only: true,
        gateway: totaldrop_core::portmap::Gateway::Off,
        ..PathOptions::default()
    };
    // The receiver uses the sender's relay because it is also its own.
    let (sent, received) = transfer_with(
        &server,
        only.clone(),
        only,
        vec![src.join("film.bin")],
        &dest,
    )
    .await;
    assert_eq!((sent.files_ok, received.files_ok), (1, 1));
    same_tree(&src, &dest);
    if let Some(relay) = relay {
        assert!(
            relay.forwarded_bytes() > 3 << 20,
            "{}",
            relay.forwarded_bytes()
        );
    }
    std::fs::remove_dir_all(src).unwrap();
    std::fs::remove_dir_all(dest).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_direct_path_wins_over_the_relay() {
    let server = server().await;
    let (relay_url, stun, relay) = relay().await;
    let src = scratch("src");
    let dest = scratch("dest");
    std::fs::write(src.join("photo.bin"), pseudo_random(2 << 20, 8)).unwrap();
    let both = PathOptions {
        relay: relay_url,
        stun,
        relay_only: false,
        gateway: totaldrop_core::portmap::Gateway::Off,
        ..PathOptions::default()
    };
    let (sent, received) = transfer_with(
        &server,
        both.clone(),
        both,
        vec![src.join("photo.bin")],
        &dest,
    )
    .await;
    assert_eq!((sent.files_ok, received.files_ok), (1, 1));
    same_tree(&src, &dest);
    // The direct path won before RELAY_DELAY, so neither device ever
    // contacted the relay (#63): not a single connection, not a byte.
    if let Some(relay) = relay {
        assert_eq!(relay.connections_accepted(), 0);
        assert_eq!(relay.forwarded_bytes(), 0);
    }
    std::fs::remove_dir_all(src).unwrap();
    std::fs::remove_dir_all(dest).unwrap();
}

/// A receiver in privacy mode never contacts a relay only the sender chose,
/// and says why at once (#68).
#[tokio::test(flavor = "multi_thread")]
async fn receiver_never_contacts_a_relay_only_the_sender_chose() {
    let server = server().await;
    let (senders_url, _, senders, _senders_task) = totaldrop_relay::spawn_local(Default::default())
        .await
        .unwrap();
    let (receivers_url, _, receivers, _receivers_task) =
        totaldrop_relay::spawn_local(Default::default())
            .await
            .unwrap();
    let src = scratch("src");
    std::fs::write(src.join("note.txt"), b"hello").unwrap();
    let prepared = PreparedSend::new(
        &SendOptions {
            server: server.clone(),
            words: 2,
            paths: PathOptions {
                relay: senders_url,
                stun: String::new(),
                relay_only: true,
                gateway: totaldrop_core::portmap::Gateway::Off,
                ..PathOptions::default()
            },
        },
        vec![src.join("note.txt")],
    )
    .await
    .unwrap();
    let code = prepared.code().to_string();
    let sender = tokio::spawn(prepared.run(no_events()));
    let started = std::time::Instant::now();
    let offer = IncomingOffer::connect(
        &ReceiveOptions {
            server,
            paths: PathOptions {
                relay: receivers_url,
                stun: String::new(),
                relay_only: true,
                gateway: totaldrop_core::portmap::Gateway::Off,
                ..PathOptions::default()
            },
        },
        &code,
    )
    .await;
    assert!(matches!(offer, Err(Error::Connect(_))));
    assert!(started.elapsed() < Duration::from_secs(10));
    // The sender sees the mismatch in the receiver's HINTS and stops too.
    assert!(sender.await.unwrap().is_err());
    // Neither side's relay heard of the transfer.
    assert_eq!(senders.connections_accepted(), 0);
    assert_eq!(receivers.connections_accepted(), 0);
    std::fs::remove_dir_all(src).unwrap();
}

/// Progress events that count the bytes moved and, if `slow`, take a little
/// time per chunk so a stop lands mid-transfer.
fn counting(
    moved: std::sync::Arc<std::sync::atomic::AtomicU64>,
    slow: bool,
) -> totaldrop_core::Events {
    std::sync::Arc::new(move |e| {
        if let totaldrop_core::Event::Progress { done, .. } = e {
            moved.store(done, std::sync::atomic::Ordering::SeqCst);
            if slow {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    })
}

/// Stop `stop` from its own task, as a person pressing Stop would, once
/// `moved` reaches `after` bytes.
fn stop_when(
    stop: totaldrop_core::Stop,
    moved: std::sync::Arc<std::sync::atomic::AtomicU64>,
    after: u64,
) {
    tokio::spawn(async move {
        while moved.load(std::sync::atomic::Ordering::SeqCst) < after {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.stop();
    });
}

/// Nothing this transfer started is left in `dest`: no partial files and no
/// folders it created.
fn left_nothing(dest: &Path) {
    let names: Vec<_> = std::fs::read_dir(dest).unwrap().collect();
    assert!(names.is_empty(), "left behind: {:?}", walk(dest));
}

/// Only files that arrived whole are left in `dest`, each identical to its
/// source under `src`, and no folder is empty: placed files stay when either
/// side stops (protocol notes, item 18), partial files and empty folders do
/// not.
fn left_only_whole_files(dest: &Path, src: &Path) {
    for path in walk(dest) {
        let rel = path.strip_prefix(dest).unwrap();
        if path.is_dir() {
            assert!(
                std::fs::read_dir(&path).unwrap().next().is_some(),
                "empty folder left behind: {rel:?}"
            );
        } else {
            let original =
                std::fs::read(src.join(rel)).unwrap_or_else(|_| panic!("left behind: {rel:?}"));
            assert!(
                std::fs::read(&path).unwrap() == original,
                "partial file left behind: {rel:?}"
            );
        }
    }
}

/// A folder of `files` files of `size` bytes each, in a subfolder.
fn folder(src: &Path, files: usize, size: usize) -> PathBuf {
    let dir = src.join("album");
    std::fs::create_dir_all(dir.join("raw")).unwrap();
    for i in 0..files {
        let seed = u8::try_from(i % 251).unwrap();
        std::fs::write(
            dir.join("raw").join(format!("{i:03}.bin")),
            pseudo_random(size, seed),
        )
        .unwrap();
    }
    dir
}

async fn prepared(server: &str, what: PathBuf) -> PreparedSend {
    PreparedSend::new(
        &SendOptions {
            server: server.to_owned(),
            words: 2,
            paths: no_relay(),
        },
        vec![what],
    )
    .await
    .unwrap()
}

async fn offer(server: String, code: &str) -> IncomingOffer {
    IncomingOffer::connect(
        &ReceiveOptions {
            server,
            paths: no_relay(),
        },
        code,
    )
    .await
    .unwrap()
}

/// The receiver stops mid-transfer: the sender is told, and nothing is
/// left in the destination.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn receiver_stops_mid_transfer() {
    let server = server().await;
    let (src, dest) = (scratch("src"), scratch("dest"));
    let p = prepared(&server, folder(&src, 2, 32 << 20)).await;
    let code = p.code().to_string();
    // Streams that sit idle on a read when the stop comes, as they would
    // behind a slow network, are covered by
    // transfer::tests::receiver_stops_while_waiting_for_data: the sender's
    // progress no longer runs per chunk, so it cannot slow the sender.
    let sender = tokio::spawn(p.run(counting(Default::default(), false)));
    let o = offer(server, &code).await;
    let (stop, moved) = (totaldrop_core::Stop::new(), std::sync::Arc::default());
    stop_when(stop.clone(), std::sync::Arc::clone(&moved), 4 << 20);
    let r = o.accept_with(&dest, counting(moved, false), &stop).await;
    assert!(matches!(r, Err(Error::Stopped)), "{r:?}");
    let s = tokio::time::timeout(Duration::from_secs(10), sender)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
        "{s:?}"
    );
    left_nothing(&dest);
    std::fs::remove_dir_all(src).unwrap();
    std::fs::remove_dir_all(dest).unwrap();
}

/// The sender stops in the middle of a folder of many files: it stops at
/// once, not after the files still waiting for a stream. The slow receiver
/// blocks worker threads, so this test sets how many there are.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn sender_stops_mid_folder() {
    let server = server().await;
    let (src, dest) = (scratch("src"), scratch("dest"));
    let total: u64 = 24 * (2 << 20);
    let p = prepared(&server, folder(&src, 24, 2 << 20)).await;
    let code = p.code().to_string();
    let (stop, moved) = (totaldrop_core::Stop::new(), std::sync::Arc::default());
    stop_when(stop.clone(), std::sync::Arc::clone(&moved), 4 << 20);
    let sender = tokio::spawn(p.run_with(counting(std::sync::Arc::clone(&moved), false), stop));
    let o = offer(server, &code).await;
    // The receiver is the slow side here.
    let r = o.accept(&dest, counting(Default::default(), true)).await;
    assert!(
        matches!(r, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
        "{r:?}"
    );
    let s = sender.await.unwrap();
    assert!(matches!(s, Err(Error::Stopped)), "{s:?}");
    let sent = moved.load(std::sync::atomic::Ordering::SeqCst);
    assert!(
        sent < total / 2,
        "sent {sent} of {total} bytes after the stop"
    );
    // The stop resets every stream still sending, which drops data not yet
    // sent or read (#193). A file the receiver had whole and verified
    // before it heard the cancel may stay. This test cannot tell those
    // apart; transfer::tests::stop_cuts_a_file_still_on_the_way covers
    // the reset itself.
    left_only_whole_files(&dest, &src);
    std::fs::remove_dir_all(src).unwrap();
    std::fs::remove_dir_all(dest).unwrap();
}

/// The receiver leaves while the offer is shown: the sender hears that it
/// stopped, not a connection error.
#[tokio::test(flavor = "multi_thread")]
async fn receiver_stops_at_the_offer() {
    let server = server().await;
    let src = scratch("src");
    std::fs::write(src.join("a.txt"), b"a").unwrap();
    let p = prepared(&server, src.join("a.txt")).await;
    let code = p.code().to_string();
    let sender = tokio::spawn(p.run(no_events()));
    let o = offer(server, &code).await;
    assert!(matches!(o.stop().await, Error::Stopped));
    let s = tokio::time::timeout(Duration::from_secs(10), sender)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
        "{s:?}"
    );
    std::fs::remove_dir_all(src).unwrap();
}

/// Stopping before anyone connected just leaves, at once; so does a
/// receiver stopped while it connects. The runtime has a single thread, so
/// the event loop runs only when this test yields (see below).
#[tokio::test]
async fn stop_while_waiting_and_while_connecting() {
    let server = server().await;
    let src = scratch("src");
    std::fs::write(src.join("a.txt"), b"a").unwrap();
    let p = prepared(&server, src.join("a.txt")).await;
    let code = p.code().to_string();
    let stop = totaldrop_core::Stop::new();
    let sender = tokio::spawn(p.run_with(no_events(), stop.clone()));
    tokio::time::sleep(Duration::from_millis(200)).await;
    stop.stop();
    let s = tokio::time::timeout(Duration::from_secs(1), sender)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(s, Err(Error::Stopped)), "{s:?}");

    // A receiver stopped while it is connecting to that (now gone) sender.
    // The server notices the sender's disconnect on its own time, so its
    // mailbox may still be there: a receiver left running could claim it,
    // read the sender's PAKE message and end in WrongCode, which is right
    // for a peer that left after the exchange began (#126). The stop is
    // therefore ordered before any reply can come back. One poll starts the
    // connection, which cannot get past opening the TCP connection: on this
    // single-threaded runtime no I/O is driven until the test yields. The
    // stop then lands, and the timeout's first poll, still without a yield,
    // lets connect_with see it, before claiming the mailbox or reading a
    // message could even begin.
    let stop = totaldrop_core::Stop::new();
    let opts = ReceiveOptions {
        server,
        paths: no_relay(),
    };
    let mut connecting = std::pin::pin!(IncomingOffer::connect_with(&opts, &code, &stop));
    let first =
        std::future::poll_fn(|cx| std::task::Poll::Ready(connecting.as_mut().poll(cx))).await;
    assert!(first.is_pending(), "{first:?}");
    stop.stop();
    let r = tokio::time::timeout(Duration::from_secs(1), connecting)
        .await
        .unwrap();
    assert!(matches!(r, Err(Error::Stopped)), "{r:?}");
    std::fs::remove_dir_all(src).unwrap();
}

// --- Relay sign-in on both relays (#190) ---

type RelayWs =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Connect to the pair of `own` and `peer` on `relay` and sign in with
/// `own`; `None` when the relay refuses.
async fn relay_sign_in(
    relay: &str,
    own: &totaldrop_core::transport::EndpointKey,
    peer: &[u8; 32],
) -> Option<RelayWs> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use totaldrop_proto::relay as wire;
    let url = format!("{relay}/{}", wire::pair_name(&own.public(), peer));
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.ok()?;
    let challenge = match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
        Ok(Some(Ok(Message::Binary(b)))) => wire::parse_challenge(&b)?,
        _ => return None,
    };
    let signature = own.sign(&wire::signed_bytes(&challenge)).ok()?;
    ws.send(Message::Binary(
        wire::hello(&own.public(), &signature).into(),
    ))
    .await
    .ok()?;
    match tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
        Ok(Some(Ok(Message::Binary(b)))) if wire::is_ok(&b) => Some(ws),
        _ => None,
    }
}

/// Send one datagram to `to` and check that `at` gets it from `from`.
async fn relay_passes(ws: &mut RelayWs, at: &mut RelayWs, from: [u8; 32], to: [u8; 32]) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use totaldrop_proto::relay as wire;
    ws.send(Message::Binary(wire::frame(&to, b"datagram").into()))
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now()
        .checked_add(Duration::from_secs(5))
        .unwrap();
    loop {
        match tokio::time::timeout_at(deadline, at.next()).await {
            Ok(Some(Ok(Message::Binary(b)))) => {
                let (key, datagrams) = wire::parse_frame(&b).unwrap();
                assert_eq!(key, from);
                assert_eq!(datagrams, vec![&b"datagram"[..]]);
                return;
            }
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
            other => panic!("no datagram: {other:?}"),
        }
    }
}

/// Whether the relay ends `ws` within `wait`.
async fn relay_closes(ws: &mut RelayWs, wait: Duration) -> bool {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    let deadline = tokio::time::Instant::now().checked_add(wait).unwrap();
    loop {
        match tokio::time::timeout_at(deadline, ws.next()).await {
            Err(_) => return false,
            Ok(None | Some(Err(_)) | Some(Ok(Message::Close(_)))) => return true,
            Ok(Some(Ok(_))) => continue,
        }
    }
}

/// A side whose WebSocket died without the relay noticing (a Wi-Fi switch,
/// NAT rebinding) signs in again with its key. Before, both relays refused
/// it until they dropped the old socket themselves, and QUIC's 30 s idle
/// timeout ended the transfer first (#190, #185).
#[tokio::test(flavor = "multi_thread")]
async fn a_new_sign_in_replaces_the_old_socket_of_its_key() {
    use totaldrop_core::transport::EndpointKey;
    let (relay, _stun, _r) = relay().await;
    let (a, b) = (
        EndpointKey::generate().unwrap(),
        EndpointKey::generate().unwrap(),
    );
    let mut old_a = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    let mut b_ws = relay_sign_in(&relay, &b, &a.public()).await.unwrap();
    // The old socket is still open; the relay cannot tell it is dead.
    let mut new_a = relay_sign_in(&relay, &a, &b.public())
        .await
        .expect("the key's holder may sign in again");
    assert!(
        relay_closes(&mut old_a, Duration::from_secs(5)).await,
        "the replaced socket is closed"
    );
    // Its close reaches the relay too, and takes nobody with it.
    let _ = old_a.close(None).await;
    drop(old_a);
    // The other side stays, and both directions reach the new socket.
    relay_passes(&mut b_ws, &mut new_a, b.public(), a.public()).await;
    relay_passes(&mut new_a, &mut b_ws, a.public(), b.public()).await;
    assert!(!relay_closes(&mut b_ws, Duration::from_secs(1)).await);
    assert!(!relay_closes(&mut new_a, Duration::from_secs(1)).await);
    relay_passes(&mut b_ws, &mut new_a, b.public(), a.public()).await;
}

/// When a signed-in side leaves, the transfer is over: the relay ends the
/// other side too, on both relays (#190).
#[tokio::test(flavor = "multi_thread")]
async fn the_relay_ends_the_pair_when_one_side_leaves() {
    use totaldrop_core::transport::EndpointKey;
    let (relay, _stun, _r) = relay().await;
    let (a, b) = (
        EndpointKey::generate().unwrap(),
        EndpointKey::generate().unwrap(),
    );
    let mut a_ws = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    let mut b_ws = relay_sign_in(&relay, &b, &a.public()).await.unwrap();
    relay_passes(&mut a_ws, &mut b_ws, a.public(), b.public()).await;
    a_ws.close(None).await.unwrap();
    assert!(relay_closes(&mut b_ws, Duration::from_secs(5)).await);
}

/// Cutting one side's relay WebSocket mid-transfer while its upstream half to
/// the relay stays open (as on a Wi-Fi switch or NAT rebinding where the
/// relay notices nothing): the cut side signs in again, the relay replaces
/// and closes the dead upstream socket while keeping the peer's socket, and
/// QUIC finishes the file intact (#190).
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn cutting_one_relay_socket_mid_transfer_still_finishes() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use tokio::io::AsyncReadExt as _;

    let _heavy = shared_relay_heavy_lock().await;
    let server = server().await;
    let (relay_url, _stun, _relay) = relay().await;
    let (upstream, relay_path) = match relay_url.strip_prefix("ws://") {
        Some(rest) => match rest.split_once('/') {
            Some((addr, path)) => (addr.to_owned(), format!("/{path}")),
            None => (rest.to_owned(), String::new()),
        },
        None => {
            let (u, _, _r, _t) = totaldrop_relay::spawn_local(Default::default())
                .await
                .unwrap();
            let rest = u.strip_prefix("ws://").unwrap();
            let (addr, path) = rest.split_once('/').unwrap();
            (addr.to_owned(), format!("/{path}"))
        }
    };

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_url = format!("ws://{}{relay_path}", listener.local_addr().unwrap());
    let accepted = Arc::new(AtomicUsize::new(0));
    let severed = Arc::new(AtomicBool::new(false));
    let replaced_closed = Arc::new(AtomicBool::new(false));
    let cut = Arc::new(tokio::sync::Notify::new());

    let proxy = {
        let accepted = Arc::clone(&accepted);
        let severed = Arc::clone(&severed);
        let replaced_closed = Arc::clone(&replaced_closed);
        let cut = Arc::clone(&cut);
        tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let n = accepted.fetch_add(1, Ordering::SeqCst);
                let upstream = upstream.clone();
                let severed = Arc::clone(&severed);
                let replaced_closed = Arc::clone(&replaced_closed);
                let cut = Arc::clone(&cut);
                tokio::spawn(async move {
                    let Ok(mut up) = tokio::net::TcpStream::connect(&upstream).await else {
                        return;
                    };
                    let _ = client.set_nodelay(true);
                    let _ = up.set_nodelay(true);
                    if n == 0 {
                        tokio::select! {
                            _ = tokio::io::copy_bidirectional(&mut client, &mut up) => {}
                            () = cut.notified() => {
                                severed.store(true, Ordering::SeqCst);
                                // Drop only the client side: to the relay, the
                                // old socket is still open until replaced.
                                // Rust closes TCP after its close frame;
                                // Workers sends Close(1000, "replaced") and
                                // waits in CLOSING for the client's reply.
                                drop(client);
                                const WS_REPLACED: &[u8] = b"\x88\x0a\x03\xe8replaced";
                                let mut tail = Vec::new();
                                let mut drain = [0u8; 4096];
                                loop {
                                    match up.read(&mut drain).await {
                                        Ok(0) | Err(_) => {
                                            replaced_closed.store(true, Ordering::SeqCst);
                                            break;
                                        }
                                        Ok(k) => {
                                            if let Some(chunk) = drain.get(..k) {
                                                tail.extend_from_slice(chunk);
                                            }
                                            if tail.windows(WS_REPLACED.len()).any(|w| w == WS_REPLACED) {
                                                replaced_closed.store(true, Ordering::SeqCst);
                                                break;
                                            }
                                            if tail.len() > WS_REPLACED.len() {
                                                let keep_from = tail.len().saturating_sub(WS_REPLACED.len());
                                                tail.drain(..keep_from);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut up).await;
                    }
                });
            }
        })
    };

    let (src, dest) = (scratch("src"), scratch("dest"));
    std::fs::write(src.join("film.bin"), pseudo_random(16 << 20, 11)).unwrap();
    let only = PathOptions {
        relay: proxy_url,
        stun: String::new(),
        relay_only: true,
        gateway: totaldrop_core::portmap::Gateway::Off,
        network_change: None,
    };
    let prepared = PreparedSend::new(
        &SendOptions {
            server: server.clone(),
            words: 2,
            paths: only.clone(),
        },
        vec![src.join("film.bin")],
    )
    .await
    .unwrap();
    let code = prepared.code().to_string();
    let sender = tokio::spawn(prepared.run(no_events()));
    let offer = IncomingOffer::connect(
        &ReceiveOptions {
            server,
            paths: only,
        },
        &code,
    )
    .await
    .unwrap();

    let moved = Arc::new(AtomicU64::new(0));
    {
        let moved = Arc::clone(&moved);
        let cut = Arc::clone(&cut);
        tokio::spawn(async move {
            while moved.load(Ordering::SeqCst) < 3 << 20 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            cut.notify_one();
        });
    }

    let received = offer.accept(&dest, counting(moved, true)).await.unwrap();
    let sent = sender.await.unwrap().unwrap();
    assert_eq!((sent.files_ok, received.files_ok), (1, 1));
    same_tree(&src, &dest);
    assert!(severed.load(Ordering::SeqCst), "socket was never cut");
    let wait_started = tokio::time::Instant::now();
    while !replaced_closed.load(Ordering::SeqCst) && wait_started.elapsed() < Duration::from_secs(5)
    {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        replaced_closed.load(Ordering::SeqCst),
        "the relay did not close the replaced upstream socket"
    );
    assert!(
        accepted.load(Ordering::SeqCst) >= 3,
        "expected a reconnect through the proxy"
    );

    proxy.abort();
    std::fs::remove_dir_all(src).unwrap();
    std::fs::remove_dir_all(dest).unwrap();
}

/// Serialize tests that share the single-threaded local `relay-limited`
/// Worker under CI so concurrent Durable Object upgrades do not contend
/// against a pair's `SESSION_TIME_MS` window (#819).
async fn limited_relay_lock() -> tokio::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

/// Serialize multi-MiB transfers and buffer-flood tests when sharing the
/// single-threaded local `relay` Worker (`TOTALDROP_TEST_RELAY`), so
/// concurrent 40-144 MiB floods do not starve wall-clock latency checks
/// (#911). Returns `None` for isolated in-process Rust relays so default
/// `cargo test` runs stay fully parallel.
async fn shared_relay_heavy_lock() -> Option<tokio::sync::MutexGuard<'static, ()>> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    if !relay_probes() {
        return None;
    }
    Some(
        LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
            .lock()
            .await,
    )
}

/// Reconnecting on the same pair does not reset a key's byte limit on either
/// relay, while the other key keeps its own independent allowance (#190).
#[tokio::test(flavor = "multi_thread")]
async fn reconnecting_on_a_pair_does_not_reset_its_byte_limit() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use totaldrop_core::transport::EndpointKey;
    use totaldrop_proto::relay as wire;

    async fn recv_datagram(ws: &mut RelayWs, wait: Duration) -> bool {
        let deadline = tokio::time::Instant::now().checked_add(wait).unwrap();
        loop {
            match tokio::time::timeout_at(deadline, ws.next()).await {
                Ok(Some(Ok(Message::Binary(b)))) => {
                    if wire::is_probe(&b) {
                        continue;
                    }
                    return wire::parse_frame(&b).is_some();
                }
                Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
                _ => return false,
            }
        }
    }

    let _limited = limited_relay_lock().await;
    let relay = limited_relay().await;
    let (a, b) = (
        EndpointKey::generate().unwrap(),
        EndpointKey::generate().unwrap(),
    );

    let mut a_ws = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    let mut b_ws = relay_sign_in(&relay, &b, &a.public()).await.unwrap();
    a_ws.send(Message::Binary(
        wire::frame(&b.public(), &[1u8; 1_400]).into(),
    ))
    .await
    .unwrap();
    assert!(recv_datagram(&mut b_ws, Duration::from_secs(2)).await);
    a_ws.close(None).await.unwrap();
    assert!(relay_closes(&mut b_ws, Duration::from_secs(2)).await);

    // Reconnect both sides on the same pair: Key B still has its own 2 KB
    // allowance, while Key A crosses 2 KB and ends the pair.
    let mut a_ws = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    let mut b_ws = relay_sign_in(&relay, &b, &a.public()).await.unwrap();
    b_ws.send(Message::Binary(
        wire::frame(&a.public(), &[2u8; 1_400]).into(),
    ))
    .await
    .unwrap();
    assert!(recv_datagram(&mut a_ws, Duration::from_secs(2)).await);

    let _ = a_ws
        .send(Message::Binary(
            wire::frame(&b.public(), &[3u8; 1_000]).into(),
        ))
        .await;
    assert!(
        !recv_datagram(&mut b_ws, Duration::from_millis(250)).await,
        "frame past the per-key byte limit must not be forwarded"
    );
    assert!(relay_closes(&mut a_ws, Duration::from_secs(2)).await);
    assert!(relay_closes(&mut b_ws, Duration::from_secs(2)).await);
    assert!(
        relay_sign_in(&relay, &a, &b.public()).await.is_none(),
        "further sign-ins must be refused once the pair's byte limit is spent"
    );
}

/// Reconnecting on the same pair keeps the pair's original session deadline
/// rather than starting a fresh `session_time` window (#190).
#[tokio::test(flavor = "multi_thread")]
async fn reconnecting_on_a_pair_does_not_reset_its_time_limit() {
    use totaldrop_core::transport::EndpointKey;

    let _limited = limited_relay_lock().await;
    let relay = limited_relay().await;
    let (a, b) = (
        EndpointKey::generate().unwrap(),
        EndpointKey::generate().unwrap(),
    );

    let mut a_ws = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    tokio::time::sleep(TEST_RELAY_TIME / 2).await;
    a_ws.close(None).await.unwrap();

    // Reconnect halfway through TEST_RELAY_TIME (6,000 ms): must close near
    // the original 6,000 ms mark, well before 3,000 + 6,000 ms.
    let mut a_ws2 = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    assert!(
        relay_closes(&mut a_ws2, TEST_RELAY_TIME * 3 / 4).await,
        "reconnected socket outlived the pair's original session deadline"
    );
}

/// Holding `MAX_WAITING` unsigned WebSockets on a pair causes 409 for a third
/// unsigned client, invalid `X-TotalDrop-Auth` returns 403 without evicting
/// them, and real `totaldrop-core` links (which send valid `X-TotalDrop-Auth`)
/// still connect and forward datagrams both ways on both relays (#78).
#[tokio::test(flavor = "multi_thread")]
async fn unsigned_slot_holders_cannot_block_preauthenticated_peers() {
    use futures_util::StreamExt;
    use std::sync::Arc;
    use tokio::sync::mpsc;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    use tokio_tungstenite::tungstenite::http::StatusCode;
    use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};
    use tokio_tungstenite::tungstenite::{Error as WsError, Message};
    use totaldrop_core::path::RelayPipes;
    use totaldrop_core::relay::{Gate, spawn as spawn_relay_link};
    use totaldrop_core::transport::EndpointKey;
    use totaldrop_proto::relay as wire;

    let (relay, _stun, _r) = relay().await;
    let (a, b) = (
        Arc::new(EndpointKey::generate().unwrap()),
        Arc::new(EndpointKey::generate().unwrap()),
    );
    let pair = wire::pair_name(&a.public(), &b.public());
    let url = format!("{relay}/{pair}");

    // Two unsigned squatters fill MAX_WAITING = 2 and wait without answering TDR0.
    let (mut hold1, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let (mut hold2, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    for hold in [&mut hold1, &mut hold2] {
        let frame = tokio::time::timeout(Duration::from_secs(5), hold.next())
            .await
            .expect("expected challenge for unsigned waiter")
            .unwrap()
            .unwrap();
        assert!(matches!(frame, Message::Binary(b) if wire::parse_challenge(&b).is_some()));
    }

    // Third unsigned WebSocket gets 409 Conflict.
    match tokio_tungstenite::connect_async(&url).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status(), StatusCode::CONFLICT),
        other => panic!("expected 409 Conflict for 3rd unsigned client, got {other:?}"),
    }

    // Invalid X-TotalDrop-Auth gets 403 Forbidden and leaves both waiters open.
    let mut bad_req = url.as_str().into_client_request().unwrap();
    bad_req.headers_mut().insert(
        HeaderName::from_bytes(wire::AUTH_HEADER.as_bytes()).unwrap(),
        HeaderValue::from_static("not-a-valid-auth-header"),
    );
    match tokio_tungstenite::connect_async(bad_req).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status(), StatusCode::FORBIDDEN),
        other => panic!("expected 403 Forbidden for bad X-TotalDrop-Auth, got {other:?}"),
    }
    assert!(!relay_closes(&mut hold1, Duration::from_millis(150)).await);
    assert!(!relay_closes(&mut hold2, Duration::from_millis(150)).await);

    // Real totaldrop-core relay links authenticate on Upgrade and exchange datagrams.
    let (a_out_tx, a_out_rx) = mpsc::channel(16);
    let (a_in_tx, mut a_in_rx) = mpsc::channel(16);
    let (b_out_tx, b_out_rx) = mpsc::channel(16);
    let (b_in_tx, mut b_in_rx) = mpsc::channel(16);
    let gate_a = Gate::default();
    let gate_b = Gate::default();
    gate_a.open();
    gate_b.open();
    let _link_a = spawn_relay_link(
        relay.clone(),
        Arc::clone(&a),
        b.public(),
        RelayPipes {
            outgoing: a_out_rx,
            incoming: a_in_tx,
        },
        gate_a,
    );
    let _link_b = spawn_relay_link(
        relay,
        Arc::clone(&b),
        a.public(),
        RelayPipes {
            outgoing: b_out_rx,
            incoming: b_in_tx,
        },
        gate_b,
    );

    async fn deliver(
        tx: &mpsc::Sender<Vec<u8>>,
        rx: &mut mpsc::Receiver<Vec<u8>>,
        msg: &'static [u8],
    ) {
        let deadline = tokio::time::Instant::now()
            .checked_add(Duration::from_secs(10))
            .unwrap();
        loop {
            let _ = tx.try_send(msg.to_vec());
            match tokio::time::timeout(Duration::from_millis(50), rx.recv()).await {
                Ok(Some(got)) if got == msg => return,
                Ok(Some(_)) => continue,
                Ok(None) => panic!("relay link pipe closed unexpectedly"),
                Err(_) => assert!(
                    tokio::time::Instant::now() < deadline,
                    "timed out exchanging datagram through pre-authenticated relay links"
                ),
            }
        }
    }

    deliver(&a_out_tx, &mut b_in_rx, b"hello-from-a").await;
    deliver(&b_out_tx, &mut a_in_rx, b"hello-from-b").await;
    drop(hold1);
    drop(hold2);
}

/// When a pair's shared session time expires, both signed-in peers close
/// together with `(1008, "session over")` even when the second peer signed in
/// later (#78).
#[tokio::test(flavor = "multi_thread")]
async fn session_over_closes_both_signed_in_peers_together() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    use totaldrop_core::transport::EndpointKey;

    async fn next_close_frame(ws: &mut RelayWs, wait: Duration) -> Option<CloseFrame> {
        let deadline = tokio::time::Instant::now().checked_add(wait).unwrap();
        loop {
            match tokio::time::timeout_at(deadline, ws.next()).await {
                Ok(Some(Ok(Message::Close(frame)))) => return frame,
                Ok(Some(Ok(_))) => continue,
                _ => return None,
            }
        }
    }

    let _limited = limited_relay_lock().await;
    let relay = limited_relay().await;
    let (a, b) = (
        EndpointKey::generate().unwrap(),
        EndpointKey::generate().unwrap(),
    );

    let mut a_ws = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    tokio::time::sleep(TEST_RELAY_TIME / 3).await;
    let mut b_ws = relay_sign_in(&relay, &b, &a.public()).await.unwrap();
    relay_passes(&mut a_ws, &mut b_ws, a.public(), b.public()).await;

    // Two-thirds of TEST_RELAY_TIME remain on the pair window; both must close
    // with (1008, "session over") well before B's own TEST_RELAY_TIME.
    let (a_frame, b_frame) = tokio::join!(
        next_close_frame(&mut a_ws, TEST_RELAY_TIME * 5 / 6),
        next_close_frame(&mut b_ws, TEST_RELAY_TIME * 5 / 6),
    );
    let a_frame = a_frame.expect("first peer did not receive CloseFrame at pair deadline");
    let b_frame =
        b_frame.expect("second peer did not receive CloseFrame together at pair deadline");
    assert_eq!(a_frame.code, CloseCode::Policy);
    assert_eq!(a_frame.reason.as_str(), "session over");
    assert_eq!(b_frame.code, CloseCode::Policy);
    assert_eq!(b_frame.reason.as_str(), "session over");
}

/// Both relays enforce matching per-pair socket ceilings: `MAX_SOCKETS_PER_KEY`
/// (16), `MAX_SOCKETS` (32), and `MAX_TOTAL_SOCKETS` (64), returning HTTP 409
/// without closing a live waiter (#78).
#[tokio::test(flavor = "multi_thread")]
async fn relay_enforces_per_key_and_total_socket_ceilings() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    use tokio_tungstenite::tungstenite::http::StatusCode;
    use tokio_tungstenite::tungstenite::http::header::{HeaderName, HeaderValue};
    use tokio_tungstenite::tungstenite::{Error as WsError, Message};
    use totaldrop_core::transport::EndpointKey;
    use totaldrop_proto::relay as wire;

    const MAX_SOCKETS_PER_KEY: usize = 16;
    const MAX_SOCKETS: usize = 32;

    fn auth_req(
        url: &str,
        pair: &str,
        key: &EndpointKey,
    ) -> tokio_tungstenite::tungstenite::http::Request<()> {
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let sig = key
            .sign(&wire::connect_signed_bytes(pair, now_secs))
            .unwrap();
        let header = wire::format_auth_header(&key.public(), now_secs, &sig);
        let mut req = url.into_client_request().unwrap();
        req.headers_mut().insert(
            HeaderName::from_bytes(wire::AUTH_HEADER.as_bytes()).unwrap(),
            HeaderValue::from_str(&header).unwrap(),
        );
        req
    }

    let (relay, _stun, _r) = relay().await;
    let (a, b) = (
        EndpointKey::generate().unwrap(),
        EndpointKey::generate().unwrap(),
    );
    let pair = wire::pair_name(&a.public(), &b.public());
    let url = format!("{relay}/{pair}");

    async fn send_bad_hello_and_wait_server_close(ws: &mut RelayWs, bad: Vec<u8>) {
        use tokio::io::AsyncReadExt as _;
        ws.send(Message::Binary(bad.into())).await.unwrap();
        // Read raw TCP bytes so we observe the server's Close frame (proving
        // `waiting_guard` was dropped) without sending a client Close reply.
        let mut buf = [0u8; 64];
        let mut read = 0usize;
        while read < 2 {
            let n = tokio::time::timeout(
                Duration::from_secs(5),
                ws.get_mut().read(buf.get_mut(read..).unwrap()),
            )
            .await
            .expect("expected server Close frame bytes")
            .unwrap();
            assert!(n > 0, "unexpected EOF waiting for server Close frame");
            read = read.saturating_add(n);
        }
        assert_eq!(
            buf[0],
            0x88,
            "expected WS Close frame (0x88), got {:02x?}",
            buf.get(..read).unwrap()
        );
    }

    let mut held = Vec::new();

    // 32 unsigned sockets left open in CLOSING (malformed hello, no Close reply).
    for _ in 0..MAX_SOCKETS {
        let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("expected challenge")
            .unwrap()
            .unwrap();
        send_bad_hello_and_wait_server_close(&mut ws, vec![1, 2, 3]).await;
        held.push(ws);
    }

    // Additional unsigned connect gets 409 Conflict.
    match tokio_tungstenite::connect_async(&url).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status(), StatusCode::CONFLICT),
        other => panic!("expected 409 Conflict for unsigned connect at MAX_SOCKETS, got {other:?}"),
    }

    // 15 lingering pre-auth sockets + 1 live pre-auth waiter for key A (= 16).
    for _ in 0..(MAX_SOCKETS_PER_KEY - 1) {
        let (mut ws, _) = tokio_tungstenite::connect_async(auth_req(&url, &pair, &a))
            .await
            .unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("expected challenge")
            .unwrap()
            .unwrap();
        send_bad_hello_and_wait_server_close(&mut ws, vec![0]).await;
        held.push(ws);
    }
    let (mut wa_wait, _) = tokio_tungstenite::connect_async(auth_req(&url, &pair, &a))
        .await
        .unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(5), wa_wait.next())
        .await
        .expect("expected challenge")
        .unwrap()
        .unwrap();

    // 17th pre-auth socket for key A gets 409 without closing wa_wait.
    match tokio_tungstenite::connect_async(auth_req(&url, &pair, &a)).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status(), StatusCode::CONFLICT),
        other => panic!("expected 409 Conflict for key A above MAX_SOCKETS_PER_KEY, got {other:?}"),
    }
    assert!(!relay_closes(&mut wa_wait, Duration::from_millis(120)).await);
    held.push(wa_wait);

    // Key B still gets all 16 slots -> 64 total.
    for _ in 0..MAX_SOCKETS_PER_KEY {
        let (mut ws, _) = tokio_tungstenite::connect_async(auth_req(&url, &pair, &b))
            .await
            .unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("expected challenge")
            .unwrap()
            .unwrap();
        send_bad_hello_and_wait_server_close(&mut ws, vec![0]).await;
        held.push(ws);
    }

    // At MAX_TOTAL_SOCKETS (64), key B also gets 409.
    match tokio_tungstenite::connect_async(auth_req(&url, &pair, &b)).await {
        Err(WsError::Http(resp)) => assert_eq!(resp.status(), StatusCode::CONFLICT),
        other => panic!("expected 409 Conflict at MAX_TOTAL_SOCKETS, got {other:?}"),
    }

    drop(held);
}

// --- Cloudflare relay buffer bound (#190) ---

/// Send `total` bytes of datagram messages from `from` to `to` on `ws`
/// while `at` reads: returns the datagram bytes `at` got and how many
/// probes it saw. `at` answers each probe when `answer` is set. Like QUIC,
/// `at` reports through the relay what it got, each MiB, and the sender
/// keeps at most 16 MiB (QUIC's connection window) beyond the last report.
/// It ends once `at` has everything, or got nothing for `idle`.
async fn relay_flood(
    ws: &mut RelayWs,
    at: &mut RelayWs,
    (from, to): ([u8; 32], [u8; 32]),
    total: usize,
    answer: bool,
    idle: Duration,
) -> (usize, usize) {
    use futures_util::{SinkExt, StreamExt};
    use std::cell::Cell;
    use tokio_tungstenite::tungstenite::Message;
    use totaldrop_proto::relay as wire;
    const MIB: usize = 1024 * 1024;
    let mut batch = wire::Batch::new(&to);
    while batch.push(&[7u8; 1200]) {}
    let message = batch.finish();
    let per: usize = wire::parse_frame(&message)
        .unwrap()
        .1
        .iter()
        .map(|d| d.len())
        .sum();
    let (got, probes, done) = (Cell::new(0usize), Cell::new(0usize), Cell::new(false));
    let reported = Cell::new(0usize);
    let (mut at_sink, mut at_stream) = at.split();
    let (mut sink, mut stream) = ws.split();
    let receiver = async {
        let mut told = 0usize;
        loop {
            if got.get() >= total {
                break;
            }
            match tokio::time::timeout(idle, at_stream.next()).await {
                Ok(Some(Ok(Message::Binary(b)))) if wire::is_probe(&b) => {
                    probes.set(probes.get().checked_add(1).unwrap());
                    if answer {
                        at_sink.send(Message::Binary(b)).await.unwrap();
                    }
                }
                Ok(Some(Ok(Message::Binary(b)))) => {
                    let n: usize = wire::parse_frame(&b)
                        .unwrap()
                        .1
                        .iter()
                        .map(|d| d.len())
                        .sum();
                    got.set(got.get().checked_add(n).unwrap());
                    if got.get().saturating_sub(told) >= MIB {
                        told = got.get();
                        let report = u64::try_from(told).unwrap().to_be_bytes();
                        let m = wire::frame(&from, &report);
                        at_sink.send(Message::Binary(m.into())).await.unwrap();
                    }
                }
                Ok(Some(Ok(_))) => {}
                _ => break,
            }
        }
        done.set(true);
    };
    let reports = async {
        while !done.get() {
            if let Ok(Some(Ok(Message::Binary(b)))) =
                tokio::time::timeout(Duration::from_millis(100), stream.next()).await
                && let Some((_, d)) = wire::parse_frame(&b)
                && let Some(n) = d.first().and_then(|r| <[u8; 8]>::try_from(*r).ok())
            {
                reported.set(usize::try_from(u64::from_be_bytes(n)).unwrap());
            }
        }
    };
    let sender = async {
        let mut sent = 0usize;
        while sent < total && !done.get() {
            if sent.saturating_sub(reported.get()) >= 16 * MIB {
                tokio::time::sleep(Duration::from_millis(5)).await;
                continue;
            }
            sink.send(Message::Binary(message.clone().into()))
                .await
                .unwrap();
            sent = sent.checked_add(per).unwrap();
        }
    };
    tokio::join!(receiver, reports, sender);
    (got.get(), probes.get())
}

/// Whether the relay under test is a Worker, which bounds its buffer with
/// probes; the self-hosted relay bounds its queue itself and sends none.
fn relay_probes() -> bool {
    std::env::var("TOTALDROP_TEST_RELAY").is_ok()
}

/// The Cloudflare relay cannot see its send buffer, so it bounds it with
/// probes: a receiver that never answers gets at most 32 MiB, then the
/// relay drops what is meant for it, like a lossy network. Before, it kept
/// everything in memory (512 MiB in a local test) for a receiver that did
/// not read (#190).
#[tokio::test(flavor = "multi_thread")]
async fn the_cloudflare_relay_drops_for_a_receiver_that_never_answers() {
    use totaldrop_core::transport::EndpointKey;
    if !relay_probes() {
        return;
    }
    let _heavy = shared_relay_heavy_lock().await;
    let (relay, _stun, _r) = relay().await;
    let (a, b) = (
        EndpointKey::generate().unwrap(),
        EndpointKey::generate().unwrap(),
    );
    let mut a_ws = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    let mut b_ws = relay_sign_in(&relay, &b, &a.public()).await.unwrap();
    let keys = (a.public(), b.public());
    let idle = Duration::from_secs(3);
    let (got, probes) = relay_flood(&mut a_ws, &mut b_ws, keys, 48 << 20, false, idle).await;
    assert!(probes > 0, "the relay sent no probes");
    assert!(
        got <= 32 << 20,
        "{got} bytes reached a receiver that never answered"
    );
    assert!(got >= 16 << 20, "only {got} bytes reached the receiver");
}

/// Signing in again does not get round the bound: what a replaced socket
/// was given and never answered for still counts for its key, at most
/// 64 MiB over all its sockets, until that socket is gone (#190).
#[tokio::test(flavor = "multi_thread")]
async fn signing_in_again_does_not_get_round_the_bound() {
    use totaldrop_core::transport::EndpointKey;
    if !relay_probes() {
        return;
    }
    let _heavy = shared_relay_heavy_lock().await;
    let (relay, _stun, _r) = relay().await;
    let (a, b) = (
        EndpointKey::generate().unwrap(),
        EndpointKey::generate().unwrap(),
    );
    let mut a_ws = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    let keys = (a.public(), b.public());
    let idle = Duration::from_secs(3);
    // Each replaced socket stays open on the client and is never read again.
    let mut kept = Vec::new();
    let mut got = Vec::new();
    for _ in 0..3 {
        let mut b_ws = relay_sign_in(&relay, &b, &a.public()).await.unwrap();
        got.push(
            relay_flood(&mut a_ws, &mut b_ws, keys, 48 << 20, false, idle)
                .await
                .0,
        );
        kept.push(b_ws);
    }
    assert!(got[0] >= 16 << 20, "{got:?}");
    assert!(got[0].saturating_add(got[1]) <= 64 << 20, "{got:?}");
    assert!(got[2] <= 4 << 20, "the third socket got {} bytes", got[2]);
}

/// A receiver that answers its probes gets everything (#190).
#[tokio::test(flavor = "multi_thread")]
async fn the_relay_passes_everything_to_a_receiver_that_answers() {
    use totaldrop_core::transport::EndpointKey;
    let _heavy = shared_relay_heavy_lock().await;
    let (relay, _stun, _r) = relay().await;
    let (a, b) = (
        EndpointKey::generate().unwrap(),
        EndpointKey::generate().unwrap(),
    );
    let mut a_ws = relay_sign_in(&relay, &a, &b.public()).await.unwrap();
    let mut b_ws = relay_sign_in(&relay, &b, &a.public()).await.unwrap();
    let total = 40 << 20;
    let keys = (a.public(), b.public());
    let idle = Duration::from_secs(15);
    let (got, probes) = relay_flood(&mut a_ws, &mut b_ws, keys, total, true, idle).await;
    assert!(got >= total, "only {got} of {total} bytes arrived");
    assert_eq!(probes > 0, relay_probes(), "{probes} probes");
}

/// Forward a `ws://127.0.0.1:<port>/...` relay URL through a local TCP proxy
/// that adds pure propagation delay `one_way` to every chunk in each
/// direction, giving QUIC a realistic WAN RTT (`4 * one_way` end-to-end when
/// both sides connect through it) so `3 * PTO` exceeds Linux's 1.5 s
/// window-close budget (`quit::STOPPING`).
async fn delayed_ws_url(ws_url: &str, one_way: Duration) -> String {
    let rest = ws_url.strip_prefix("ws://").unwrap();
    let (host_port, path) = rest.split_once('/').unwrap();
    let upstream: std::net::SocketAddr = host_port.parse().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let local = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            tokio::spawn(async move {
                let Ok(server) = tokio::net::TcpStream::connect(upstream).await else {
                    return;
                };
                let _ = client.set_nodelay(true);
                let _ = server.set_nodelay(true);
                let (cr, cw) = client.into_split();
                let (sr, sw) = server.into_split();
                let pipe = |mut r: tokio::net::tcp::OwnedReadHalf,
                            mut w: tokio::net::tcp::OwnedWriteHalf| async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    // Bound in-flight bytes per hop (32 * 16 KiB = 512 KiB) so
                    // TCP backpressure limits bulk queue depth like a real WAN
                    // link instead of burying `Control::Cancel` behind tens of
                    // megabytes of buffered frames (#654).
                    let (tx, mut rx) =
                        tokio::sync::mpsc::channel::<(tokio::time::Instant, Vec<u8>)>(32);
                    let reader = async move {
                        let mut buf = vec![0u8; 16 * 1024];
                        while let Ok(n) = r.read(&mut buf).await {
                            if n == 0 {
                                break;
                            }
                            let due = tokio::time::Instant::now().checked_add(one_way).unwrap();
                            if tx.send((due, buf[..n].to_vec())).await.is_err() {
                                break;
                            }
                        }
                    };
                    let writer = async move {
                        let mut next = rx.recv().await;
                        while let Some((due, mut chunk)) = next {
                            if tokio::time::Instant::now() < due {
                                tokio::time::sleep_until(due).await;
                            }
                            // Coalesce chunks whose propagation delay has
                            // already elapsed so coarse OS timers (e.g.
                            // Windows's 15.6 ms tick) do not multiply wakeups.
                            let now = tokio::time::Instant::now();
                            next = None;
                            while let Ok((d, c)) = rx.try_recv() {
                                if d <= now {
                                    chunk.extend_from_slice(&c);
                                } else {
                                    next = Some((d, c));
                                    break;
                                }
                            }
                            if w.write_all(&chunk).await.is_err() {
                                return;
                            }
                            if next.is_none() {
                                next = rx.recv().await;
                            }
                        }
                        let _ = w.shutdown().await;
                    };
                    let _ = tokio::join!(reader, writer);
                };
                let _ = tokio::join!(pipe(cr, sw), pipe(sr, cw));
            });
        }
    });
    format!("ws://{local}/{path}")
}

/// #359: stopping a real `PreparedSend::run_with` or `IncomingOffer::accept_with`
/// over a high-RTT relay (~320 ms RTT, where QUIC's `3 * PTO` exceeds 1.5 s)
/// finishes within Linux's 1.5 s window-close budget once the peer closes.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn stopped_relay_transfer_ends_within_window_close_budget() {
    let _heavy = shared_relay_heavy_lock().await;
    // Native in-process Rust relay enforces the strict 1.5 s window-close
    // budget (`quit::STOPPING`, guarding against passive `3 * PTO` drains).
    // Local single-threaded `wrangler dev` (`workerd`) gets 500 ms of V8/IPC
    // scheduling slack while still failing strictly below `STOP_NOTICE`
    // (2.0 s) and `STOP_NOTICE + STOP_CLOSE_WAIT` (2.35 s) (#359, #911).
    let close_budget = if relay_probes() {
        Duration::from_millis(2000)
    } else {
        Duration::from_millis(1500)
    };
    let server = server().await;
    let (raw_relay, _stun, _relay) = relay().await;
    let relay_url = delayed_ws_url(&raw_relay, Duration::from_millis(80)).await;
    let paths = PathOptions {
        relay: relay_url,
        stun: String::new(),
        relay_only: true,
        gateway: totaldrop_core::portmap::Gateway::Off,
        ..PathOptions::default()
    };

    for sender_stops in [true, false] {
        let (src, dest) = (scratch("src"), scratch("dest"));
        let p = PreparedSend::new(
            &SendOptions {
                server: server.clone(),
                words: 2,
                paths: paths.clone(),
            },
            vec![folder(&src, 6, 3 << 20)],
        )
        .await
        .unwrap();
        let code = p.code().to_string();
        let stop = totaldrop_core::Stop::new();
        let moved = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let stopped_at = std::sync::Arc::new(std::sync::OnceLock::new());
        {
            let stop = stop.clone();
            let moved = std::sync::Arc::clone(&moved);
            let stopped_at = std::sync::Arc::clone(&stopped_at);
            tokio::spawn(async move {
                while moved.load(std::sync::atomic::Ordering::SeqCst) < (1 << 20) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let _ = stopped_at.set(std::time::Instant::now());
                stop.stop();
            });
        }

        if sender_stops {
            let sender = tokio::spawn(p.run_with(no_events(), stop));
            let o = IncomingOffer::connect(
                &ReceiveOptions {
                    server: server.clone(),
                    paths: paths.clone(),
                },
                &code,
            )
            .await
            .unwrap();
            let dest_recv = dest.clone();
            let recv =
                tokio::spawn(async move { o.accept(&dest_recv, counting(moved, false)).await });
            let s = sender.await.unwrap();
            let elapsed = stopped_at
                .get()
                .expect("the transfer moved 1 MiB before stopping")
                .elapsed();
            assert!(matches!(s, Err(Error::Stopped)), "{s:?}");
            assert!(
                elapsed < close_budget,
                "PreparedSend::run_with took {elapsed:?} after stop (exceeds {close_budget:?} budget)"
            );
            let r = tokio::time::timeout(Duration::from_secs(10), recv)
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(r, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
                "{r:?}"
            );
        } else {
            let sender = tokio::spawn(p.run(no_events()));
            let o = IncomingOffer::connect(
                &ReceiveOptions {
                    server: server.clone(),
                    paths: paths.clone(),
                },
                &code,
            )
            .await
            .unwrap();
            let r = o.accept_with(&dest, counting(moved, false), &stop).await;
            let elapsed = stopped_at
                .get()
                .expect("the transfer moved 1 MiB before stopping")
                .elapsed();
            assert!(matches!(r, Err(Error::Stopped)), "{r:?}");
            assert!(
                elapsed < close_budget,
                "IncomingOffer::accept_with took {elapsed:?} after stop (exceeds {close_budget:?} budget)"
            );
            let s = tokio::time::timeout(Duration::from_secs(10), sender)
                .await
                .unwrap()
                .unwrap();
            assert!(
                matches!(s, Err(Error::Cancelled(ref reason)) if reason == "stopped"),
                "{s:?}"
            );
            left_nothing(&dest);
        }
        std::fs::remove_dir_all(src).unwrap();
        std::fs::remove_dir_all(dest).unwrap();
    }
}

/// ADR 0027: `estimated_wire_bytes` must conservatively cover real per-datagram
/// relay+QUIC framing (~6.5%), ACKs, and handshake overhead so any file passing
/// the pre-flight check completes over a relay capped at that budget, while a
/// file too close to the cap (e.g. ~92% raw size) is caught upfront.
#[tokio::test(flavor = "multi_thread")]
async fn near_cap_transfer_over_capped_relay_matches_wire_estimate() {
    let cap: u64 = 4 * 1024 * 1024;
    // 3.50 MB raw -> ~3.92 MB estimated (< 4 MiB cap): must complete cleanly.
    let fits_size: usize = 3_500_000;
    let est_fits = totaldrop_proto::estimated_wire_bytes([fits_size as u64]).unwrap();
    assert!(
        est_fits <= cap,
        "expected {fits_size} B estimate ({est_fits}) <= {cap}"
    );
    // 3.85 MB raw (~92% of 4 MiB cap): would have passed a 20 B/MiB estimate
    // and died mid-transfer once relay+QUIC framing is counted; must be > cap.
    let too_close: u64 = 3_850_000;
    let est_too_close = totaldrop_proto::estimated_wire_bytes([too_close]).unwrap();
    assert!(
        est_too_close > cap,
        "expected {too_close} B estimate ({est_too_close}) > {cap}"
    );

    let server = server().await;
    let (relay_url, stun, _relay, _task) = totaldrop_relay::spawn_local(totaldrop_relay::Config {
        session_bytes: cap,
        ..Default::default()
    })
    .await
    .unwrap();
    let paths = PathOptions {
        relay: relay_url,
        stun,
        relay_only: true,
        gateway: totaldrop_core::portmap::Gateway::Off,
        network_change: None,
    };

    let src = scratch("near-cap-src");
    let dest = scratch("near-cap-dest");
    let file = src.join("near-cap.bin");
    let payload: Vec<u8> = (0..fits_size).map(|i| (i % 251) as u8).collect();
    std::fs::write(&file, &payload).unwrap();

    let prepared = PreparedSend::new(
        &SendOptions {
            server: server.clone(),
            words: 2,
            paths: paths.clone(),
        },
        vec![file],
    )
    .await
    .unwrap();
    let code = prepared.code().to_string();

    let sender = tokio::spawn(prepared.run(no_events()));
    let offer = IncomingOffer::connect(&ReceiveOptions { server, paths }, &code)
        .await
        .unwrap();
    let received = offer.accept(&dest, no_events()).await.unwrap();
    let sent = sender.await.unwrap().unwrap();

    assert_eq!((sent.files_ok, received.files_ok), (1, 1));
    assert_eq!(std::fs::read(dest.join("near-cap.bin")).unwrap(), payload);
    std::fs::remove_dir_all(src).unwrap();
    std::fs::remove_dir_all(dest).unwrap();
}
