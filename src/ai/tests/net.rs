//! Enhanced fork (custom.13): the AI listener's own accept loop over real
//! sockets (`src/ai/serve.rs`): what a client can hold or send before it
//! authenticates. Gate G-P evidence (custom/AI.md, "公网暴露评审").

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Once};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::super::serve::{HEAD_TIMEOUT, MAX_CONNECTIONS, MAX_PER_PEER};
use super::super::Cidr;
use super::*;

/// Panics anywhere in this process whose location is not a test file. A
/// panic in a connection task is caught by tokio in a test build (unwind)
/// and would go unseen; the release build aborts on it.
static PANICS: AtomicUsize = AtomicUsize::new(0);
static WHERE: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn watch_panics() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let at = info.location().map(|l| l.file().to_owned()).unwrap_or_default();
            if !at.contains("/tests") && !at.ends_with("tests.rs") {
                PANICS.fetch_add(1, Ordering::SeqCst);
                WHERE.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{at}: {info}"));
            }
            before(info);
        }));
    });
}

fn no_panics() {
    assert_eq!(PANICS.load(Ordering::SeqCst), 0, "{:?}", WHERE.lock().unwrap());
}

/// The AI accept loop on a loopback port of its own.
async fn start(app: &Shared, peers: Vec<Cidr>) -> u16 {
    watch_panics();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(super::super::serve::serve(app.clone(), l, super::super::router(app.clone()), peers));
    port
}

/// Sends `bytes` on a new connection and reads until the server closes it
/// (or 20 s pass).
pub async fn raw(port: u16, bytes: &[u8]) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(bytes).await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(20), s.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

/// How long until the server closes `s`, reading whatever it sends.
async fn closed_after(mut s: TcpStream, limit: Duration) -> Option<Duration> {
    let t = Instant::now();
    let mut buf = [0u8; 4096];
    loop {
        match tokio::time::timeout(limit.saturating_sub(t.elapsed()), s.read(&mut buf)).await {
            Ok(Ok(0)) | Ok(Err(_)) => return Some(t.elapsed()),
            Ok(Ok(_)) => continue,
            Err(_) => return None,
        }
    }
}

const PROBE: &[u8] = b"GET /api/ai/v1/ HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";

/// A connection from `src` (any 127.0.0.0/8 address on Linux loopback).
async fn connect_from(src: [u8; 4], port: u16) -> TcpStream {
    let sock = tokio::net::TcpSocket::new_v4().unwrap();
    sock.bind(std::net::SocketAddr::from((src, 0))).unwrap();
    sock.connect(std::net::SocketAddr::from(([127, 0, 0, 1], port))).await.unwrap()
}

async fn wait_open(app: &Shared, n: usize) {
    for _ in 0..200 {
        if app.ai.open.load(Ordering::Relaxed) == n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(app.ai.open.load(Ordering::Relaxed), n);
}

async fn probe_from(src: [u8; 4], port: u16) -> String {
    let mut s = connect_from(src, port).await;
    let _ = s.write_all(PROBE).await;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut out)).await;
    String::from_utf8_lossy(&out).into_owned()
}

/// One address can hold at most MAX_PER_PEER connections: past that its new
/// connections are closed at accept while another address is served.
#[tokio::test]
async fn one_address_cannot_hold_more_than_its_share() {
    let h = hub();
    let port = start(&h.app, vec![]).await;
    let mut held = Vec::new();
    for _ in 0..MAX_PER_PEER {
        held.push(connect_from([127, 0, 3, 1], port).await);
    }
    wait_open(&h.app, MAX_PER_PEER as usize).await;
    let t = Instant::now();
    assert_eq!(probe_from([127, 0, 3, 1], port).await, "");
    assert!(t.elapsed() < Duration::from_secs(2));
    assert!(probe_from([127, 0, 3, 2], port).await.starts_with("HTTP/1.1 401"), "another address");
    drop(held.pop());
    wait_open(&h.app, MAX_PER_PEER as usize - 1).await;
    assert!(probe_from([127, 0, 3, 1], port).await.starts_with("HTTP/1.1 401"), "a slot freed");
    no_panics();
}

/// Past MAX_CONNECTIONS in all a new connection is closed at accept, before
/// a byte is read, and counted; once one closes, the next is served. The
/// main listener is not involved.
#[tokio::test]
async fn connections_past_the_cap_are_closed_at_accept() {
    crate::raise_open_files();
    let h = hub();
    let port = start(&h.app, vec![]).await;
    let mut held = Vec::new();
    for i in 0..MAX_CONNECTIONS {
        let src = [127, 0, 4, 1 + (i / MAX_PER_PEER as usize) as u8];
        held.push(connect_from(src, port).await);
    }
    wait_open(&h.app, MAX_CONNECTIONS).await;
    let t = Instant::now();
    let reply = probe_from([127, 0, 4, 200], port).await;
    assert!(reply.is_empty() && t.elapsed() < Duration::from_secs(2), "{reply:?}");
    assert_eq!(h.app.ai.refused_full.load(Ordering::Relaxed), 1);
    drop(held.pop());
    wait_open(&h.app, MAX_CONNECTIONS - 1).await;
    assert!(probe_from([127, 0, 4, 200], port).await.starts_with("HTTP/1.1 401"));
    no_panics();
}

/// A connection that sends nothing, half a request head, or idles after a
/// request on a kept-alive connection is closed after HEAD_TIMEOUT; a head
/// trickled a byte at a time does not extend it.
#[tokio::test]
async fn idle_and_slow_clients_are_closed_after_the_head_timeout() {
    let h = hub();
    let port = start(&h.app, vec![]).await;
    let limit = HEAD_TIMEOUT + Duration::from_secs(5);
    let silent = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut half = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    half.write_all(b"GET /api/ai/v1/ HTTP/1.1\r\nHost: 127.0.0.1\r\n").await.unwrap();
    let mut kept = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    kept.write_all(b"GET /api/ai/v1/ HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").await.unwrap();
    let trickle = tokio::spawn(async move {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let t = Instant::now();
        for b in
            b"GET /api/ai/v1/ HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Pad: ".iter().chain([b'a'; 64].iter()).cycle()
        {
            if s.write_all(&[*b]).await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            if t.elapsed() > Duration::from_secs(40) {
                return None;
            }
        }
        Some(t.elapsed())
    });
    let (a, b, c) =
        tokio::join!(closed_after(silent, limit), closed_after(half, limit), closed_after(kept, limit));
    for (what, d) in [("silent", a), ("half a head", b), ("idle keep-alive", c)] {
        let d = d.unwrap_or_else(|| panic!("{what}: still open after {limit:?}"));
        assert!(d >= HEAD_TIMEOUT - Duration::from_secs(1), "{what}: {d:?}");
    }
    let t = trickle.await.unwrap().expect("a trickled head is cut off");
    assert!(t < HEAD_TIMEOUT + Duration::from_secs(3), "{t:?}");
    assert_eq!(h.app.ai.open.load(Ordering::Relaxed), 0);
    no_panics();
}

/// Oversized heads are refused with 431 before routing or authentication;
/// an HTTP/2 preface (the hub has no HTTP/2) is a malformed request; the
/// listener serves on.
#[tokio::test]
async fn oversized_heads_and_http2_are_refused() {
    let h = hub();
    let port = start(&h.app, vec![]).await;
    let big = format!("GET /api/ai/v1/ HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Big: {}\r\n\r\n", "a".repeat(20_000));
    assert!(raw(port, big.as_bytes()).await.starts_with("HTTP/1.1 431"));
    let many: String = (0..80).map(|i| format!("X-{i}: v\r\n")).collect();
    let many = format!("GET /api/ai/v1/ HTTP/1.1\r\nHost: 127.0.0.1\r\n{many}\r\n");
    assert!(raw(port, many.as_bytes()).await.starts_with("HTTP/1.1 431"));
    let h2 = raw(port, b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n\x00\x00\x12\x04\x00\x00\x00\x00\x00").await;
    assert!(h2.is_empty() || h2.starts_with("HTTP/1.1 400") || h2.starts_with("HTTP/1.1 505"), "{h2:?}");
    assert!(raw(port, PROBE).await.starts_with("HTTP/1.1 401"));
    no_panics();
}

/// With --ai-allow-peer, a peer outside the ranges is closed without an
/// answer and counted; forwarding headers change nothing.
#[tokio::test]
async fn a_source_restriction_closes_other_peers_without_an_answer() {
    let h = hub();
    let port = start(&h.app, vec![Cidr::parse("192.0.2.0/24").unwrap()]).await;
    let spoofed = b"GET /api/ai/v1/ HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Forwarded-For: 192.0.2.7\r\nForwarded: for=192.0.2.7\r\nX-Real-IP: 192.0.2.7\r\n\r\n";
    assert_eq!(raw(port, spoofed).await, "");
    assert_eq!(h.app.ai.refused_peers.load(Ordering::Relaxed), 1);
    let open = start(&h.app, vec![Cidr::parse("127.0.0.0/8").unwrap()]).await;
    assert!(raw(open, PROBE).await.starts_with("HTTP/1.1 401"));
}

/// Forwarding headers neither change the address in the access log nor move
/// the unknown-token lockout to another address: behind a proxy, the proxy
/// is the peer.
#[tokio::test]
async fn forwarding_headers_never_change_the_peer() {
    let h = hub();
    let port = start(&h.app, vec![]).await;
    for _ in 0..super::super::LOCK_AFTER {
        let r = format!(
            "GET /api/ai/v1/ HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nX-Forwarded-For: 198.51.100.1\r\nForwarded: for=198.51.100.1\r\nConnection: close\r\n\r\n",
            grant::new_secret()
        );
        raw(port, r.as_bytes()).await;
    }
    assert!(h.app.ai.throttle.locked("127.0.0.1".parse().unwrap()));
    assert!(!h.app.ai.throttle.locked("198.51.100.1".parse().unwrap()));
    super::super::audit::flush(&h.app);
    let log = super::super::audit::recent(&h.app, 100, None, Some(true));
    assert!(!log.is_empty() && log.iter().all(|e| e.ip == "127.0.0.1"), "{log:?}");
    // A valid credential through the locked "proxy" address is still served.
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let ok = format!("GET /api/ai/v1/ HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {s}\r\nConnection: close\r\n\r\n");
    assert!(raw(port, ok.as_bytes()).await.starts_with("HTTP/1.1 200"));
}

/// Seeded malformed HTTP over real sockets: random bytes, truncated and
/// corrupted request lines and heads, bad chunked bodies, conflicting
/// lengths, absurd sizes. No panic anywhere, no 500, and the listener serves
/// afterwards. 600 connections in CI; `AI_FUZZ_ITERS` for more.
#[tokio::test]
async fn malformed_http_never_panics_and_the_listener_survives() {
    use rand::{Rng, SeedableRng};
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let port = start(&h.app, vec![]).await;
    let iters: u64 =
        std::env::var("AI_FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).map_or(600, |n: u64| n / 4);
    let valid = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {s}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\nContent-Length: 46\r\n\r\n{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}}"
    )
    .into_bytes();
    let pieces: [&[u8]; 14] = [
        b"\r\n",
        b"\n",
        b"\0",
        b" ",
        b"Transfer-Encoding: chunked\r\n",
        b"Content-Length: 18446744073709551615\r\n",
        b"Content-Length: -1\r\n",
        b"Content-Length: 5\r\nContent-Length: 6\r\n",
        b"Host: \r\n",
        b"Expect: 100-continue\r\n",
        b"Connection: upgrade\r\nUpgrade: websocket\r\n",
        b"ffffffffffffffff\r\n",
        b"0\r\n\r\n",
        b"\xff\xfe",
    ];
    let mut rng = rand::rngs::StdRng::seed_from_u64(13);
    let mut cases = Vec::new();
    for _ in 0..iters {
        let mut b = valid.clone();
        match rng.random_range(0..5) {
            0 => b = (0..rng.random_range(1..600)).map(|_| rng.random()).collect(),
            1 => b.truncate(rng.random_range(0..b.len())),
            2 => {
                for _ in 0..rng.random_range(1..8) {
                    let at = rng.random_range(0..b.len());
                    if let Some(x) = b.get_mut(at) {
                        *x = rng.random();
                    }
                }
            }
            3 => {
                let at = rng.random_range(0..b.len());
                let p = pieces[rng.random_range(0..pieces.len())];
                b.splice(at..at, p.iter().copied());
            }
            _ => {
                let at = b.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(0) + 2;
                for _ in 0..rng.random_range(1..4) {
                    let p = pieces[rng.random_range(0..pieces.len())];
                    b.splice(at..at, p.iter().copied());
                }
            }
        }
        cases.push(b);
    }
    let mut set = tokio::task::JoinSet::new();
    let mut internal = 0;
    for chunk in cases.chunks(32) {
        for b in chunk {
            let b = b.clone();
            set.spawn(async move {
                let Ok(mut c) = TcpStream::connect(("127.0.0.1", port)).await else {
                    return (String::new(), String::new());
                };
                let _ = c.write_all(&b).await;
                let _ = c.shutdown().await;
                let mut out = Vec::new();
                let _ = tokio::time::timeout(Duration::from_secs(3), c.read_to_end(&mut out)).await;
                (String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&b).into_owned())
            });
        }
        while let Some(r) = set.join_next().await {
            let (reply, sent) = r.unwrap();
            if reply.starts_with("HTTP/1.1 500") {
                internal += 1;
                eprintln!("500 for {sent:?}\n  -> {reply:?}");
            }
        }
        h.app.ai.throttle.clear("127.0.0.1".parse().unwrap());
        h.app.ai.limits.clear();
    }
    assert_eq!(internal, 0);
    no_panics();
    eprintln!("malformed HTTP: {} connections, no 500, no panic", cases.len());
    let ok = raw(port, &valid).await;
    assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
}
