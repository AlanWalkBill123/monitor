//! Enhanced fork (custom.13): the AI listener's own runtime and accept loop.
//!
//! The AI port may be reachable from any network the operator chooses, so
//! everything a client can hold before it authenticates is bounded here, on
//! this listener only. The main listener keeps upstream's `serve` unchanged.
//!
//! - **Its own runtime**, [`WORKERS`] worker threads at a lower scheduling
//!   priority ([`NICE`]): a flood of AI requests, refused or served, competes
//!   for at most those threads, and loses to the hub's own threads (agent
//!   reports, inspections, notifications) whenever the CPU is contended,
//!   however few cores the host has. The query layer and the database are
//!   shared, which is why concurrent queries are capped separately
//!   (`IN_FLIGHT` in `mod.rs`).
//! - **[`MAX_CONNECTIONS`] connections at once.** Past it a new connection is
//!   closed at accept, before a byte is read; the counter shows on 外部接入.
//! - **Request heads**: [`HEAD_TIMEOUT`] to send one, whether the first or
//!   the next on a kept-alive connection (hyper's header read timeout), at
//!   most [`MAX_HEAD`] bytes and [`MAX_HEADERS`] fields (431 past either).
//! - **Bodies**: [`super::BODY_MAX`] for MCP, none for REST (GET only), and
//!   the reading counts against the request's `TIMEOUT` in [`super::gate`].
//! - **Responses** to a client that stops reading: the kernel aborts the
//!   connection after `STALL` (TCP_USER_TIMEOUT), as on the main listener.
//! - **Whole connections** end after [`LIFETIME`], gracefully between
//!   requests. MCP here is stateless JSON, so no request streams that long.
//! - HTTP/1.1 only: the hub is built without HTTP/2, so stream concurrency
//!   does not arise; an HTTP/2 preface is a malformed request (custom/AI.md,
//!   "公网暴露评审").

use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use tracing::warn;

use super::Cidr;
use crate::Shared;

pub const MAX_CONNECTIONS: usize = 256;
pub const HEAD_TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_HEAD: usize = 16 * 1024;
pub const MAX_HEADERS: usize = 64;
/// hyper's read buffer; at least its minimum of 8 KiB, and above
/// [`MAX_HEAD`] so the head limit is the one that answers 431.
const READ_BUF: usize = 64 * 1024;
pub const LIFETIME: Duration = Duration::from_secs(300);
/// After [`LIFETIME`], how long a request in progress may still finish.
const LIFETIME_GRACE: Duration = Duration::from_secs(20);
pub const WORKERS: usize = 2;
/// Added to the hub's own nice value for every thread of the AI runtime.
pub const NICE: i32 = 10;

/// Starts the AI listener on a thread of its own with its own runtime, so a
/// failure to build that runtime, a bind failure or a flood on the AI port
/// stays there. Never fails the hub.
pub fn spawn(app: Shared, addr: SocketAddr, peers: Vec<Cidr>) {
    let started = std::thread::Builder::new().name("ai-listener".into()).spawn(move || {
        lower_priority();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(WORKERS)
            .max_blocking_threads(WORKERS * 2)
            .thread_name("ai-worker")
            .on_thread_start(lower_priority)
            .enable_all()
            .build();
        match rt {
            Ok(rt) => rt.block_on(super::run_listener(app, addr, peers)),
            Err(e) => listener_failed(&app, &format!("the AI runtime could not start: {e}")),
        }
    });
    if let Err(e) = started {
        warn!("the AI listener thread could not start: {e}; monitoring is unaffected");
    }
}

fn listener_failed(app: &Shared, why: &str) {
    warn!("{why}; monitoring is unaffected");
    let mut l = app.ai.listener.lock().unwrap_or_else(|e| e.into_inner());
    l.bound = false;
    l.error = why.to_owned();
    l.since = chrono::Utc::now().timestamp();
}

/// Lowers the calling thread's priority by [`NICE`]. On Linux a nice value
/// belongs to a thread, and lowering one's own needs no privilege. Best
/// effort: where it fails the runtime still serves, only without the
/// preference.
fn lower_priority() {
    use rustix::process::{getpriority_process, setpriority_process};
    let tid = rustix::thread::gettid();
    if let Ok(now) = getpriority_process(Some(tid)) {
        let _ = setpriority_process(Some(tid), now.saturating_add(NICE).min(19));
    }
}

/// Whether `peer` may be served: always, unless `--ai-allow-peer` named
/// ranges and none contains it.
pub fn admitted(peers: &[Cidr], peer: &SocketAddr) -> bool {
    peers.is_empty() || peers.iter().any(|c| c.contains(peer.ip()))
}

/// The accept loop. Returns only if the listener's socket fails for good,
/// which it does not: accept errors are waited out as on the main listener.
pub async fn serve(app: Shared, listener: tokio::net::TcpListener, router: Router, peers: Vec<Cidr>) {
    use axum::extract::ConnectInfo;
    use hyper::body::Incoming;
    use hyper_util::rt::{TokioIo, TokioTimer};
    use hyper_util::service::TowerToHyperService;
    use tower::ServiceExt;

    let mut http1 = hyper::server::conn::http1::Builder::new();
    http1
        .timer(TokioTimer::new())
        .header_read_timeout(HEAD_TIMEOUT)
        .max_buf_size(READ_BUF)
        .max_header_size(MAX_HEAD)
        .max_headers(MAX_HEADERS);
    let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
    let accepts = crate::recurring::Recurring::new("accepting an AI connection");
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(accepted) => {
                accepts.succeeded();
                accepted
            }
            Err(e) => {
                crate::accept_failed(&accepts, e).await;
                continue;
            }
        };
        if !admitted(&peers, &peer) {
            app.ai.refused_peers.fetch_add(1, Ordering::Relaxed);
            drop(stream);
            continue;
        }
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            app.ai.refused_full.fetch_add(1, Ordering::Relaxed);
            drop(stream);
            continue;
        };
        app.ai.open.store(MAX_CONNECTIONS - slots.available_permits(), Ordering::Relaxed);
        let _ = rustix::net::sockopt::set_tcp_user_timeout(&stream, crate::STALL.as_millis() as u32);
        let service = router.clone().map_request(move |mut req: axum::http::Request<Incoming>| {
            req.extensions_mut().insert(ConnectInfo(peer));
            req
        });
        let conn = http1.serve_connection(TokioIo::new(stream), TowerToHyperService::new(service));
        let (held, gauge) = (app.clone(), slots.clone());
        tokio::spawn(async move {
            let mut conn = std::pin::pin!(conn);
            if tokio::time::timeout(LIFETIME, conn.as_mut()).await.is_err() {
                conn.as_mut().graceful_shutdown();
                let _ = tokio::time::timeout(LIFETIME_GRACE, conn).await;
            }
            drop(slot);
            held.ai.open.store(MAX_CONNECTIONS - gauge.available_permits(), Ordering::Relaxed);
        });
    }
}
