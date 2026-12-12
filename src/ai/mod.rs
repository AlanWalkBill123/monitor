//! Enhanced fork (Phase 12): 外部接入, Monitor AI Connect. custom/AI.md.
//!
//! A second, optional listener (`--ai-listen`) with its own minimal router:
//! read-only REST under `/api/ai/v1/`, its OpenAPI document, and remote MCP
//! at `/mcp`, all over one query layer ([`query`]) that takes a [`Grant`] on
//! every call. Nothing of the main router is mounted here: no panel, no
//! admin or sign-in API, no agent, install, backup or settings route.
//!
//! Network exposure is the operator's choice (custom/AI.md, "部署方式"): the
//! hub binds whatever `--ai-listen` names and assumes no VPN, firewall or
//! proxy. Its own protections hold wherever the port is reachable from.
//!
//! Each request passes, in order:
//! 1. [`serve`]: the connection cap, the request-head limits and timeouts,
//!    and, only when `--ai-allow-peer` names ranges, the peer check on the
//!    TCP peer address (never a header): a peer outside them gets no HTTP
//!    answer at all;
//! 2. [`outer`]: Host and Origin checks, tokens in the query string refused,
//!    the global switch, the body ceiling;
//! 3. routing: an unknown path is 404 before any authentication;
//! 4. [`gate`]: the pre-authentication throttle, the bearer token, a
//!    credential from before custom.13 held to its old network boundary
//!    until confirmed ([`legacy_admits`]), the protocol, the rate limits,
//!    the in-flight ceiling and the timeout, then the access log.
//!
//! Authorization by scope and node happens in the handlers, through `query`.
//! A forwarded header (`X-Forwarded-For`, `Forwarded`, `X-Real-IP`) is never
//! read: behind a reverse proxy the peer is the proxy.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::string_slice,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented
    )
)]

pub mod admin;
pub mod audit;
pub mod grant;
pub mod mcp;
pub mod query;
pub mod rest;
pub mod serve;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{info, warn};

use crate::{App, Shared};

pub const CONFIG_KEY: &str = "ai_config";
/// Requests on the AI listener in flight at once, all credentials together.
const IN_FLIGHT: usize = 8;
/// History queries (resource, network, export) in flight at once: their own
/// gate, never `analysis::GATE` or the charts' slots. A query waits up to
/// [`HISTORY_WAIT`] for it, so an assistant's parallel calls run one after
/// another rather than failing.
pub static HISTORY_GATE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
const TIMEOUT: Duration = Duration::from_secs(15);
pub const HISTORY_WAIT: Duration = Duration::from_secs(5);
pub const BODY_MAX: usize = 64 * 1024;
/// The listener is retried this often after a failed bind.
const REBIND: Duration = Duration::from_secs(60);

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Notify {
    /// A revoked, expired, voided or rotated-out credential presented.
    pub dead_token: bool,
    /// An address locked out after repeated unknown tokens.
    pub lockout: bool,
    /// Switched on or off; every credential voided.
    pub switch: bool,
}

impl Default for Notify {
    fn default() -> Self {
        Notify { dead_token: true, lockout: false, switch: true }
    }
}

/// `ai_config`. Edited on 外部接入; outside the settings API.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Config {
    /// The global switch: off answers 503 to everything on the AI listener.
    pub enabled: bool,
    /// Host names (with or without port) accepted besides IP literals.
    pub allowed_hosts: Vec<String>,
    /// The base URL clients use, for the connection recipes only.
    pub base_url: String,
    pub global_per_min: u32,
    pub history_per_min: u32,
    pub audit_days: i64,
    pub notify: Notify,
    /// Legacy (custom.12): proxy addresses whose requests had the `public`
    /// reach. Never settable (always empty unless edited by hand), kept so a
    /// rollback finds the field and read only by [`legacy_admits`].
    pub public_peers: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: false,
            allowed_hosts: Vec::new(),
            base_url: String::new(),
            global_per_min: 300,
            history_per_min: 10,
            audit_days: 30,
            notify: Notify::default(),
            public_peers: Vec::new(),
        }
    }
}

/// `ai_config` as last loaded. Every request reads it twice, so it is held
/// in memory: reading the setting would take the database connection's lock,
/// which agent reports and inspections wait on, once per request, refused
/// requests included.
pub fn config(app: &App) -> Config {
    app.ai.config.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Reads `ai_config` from the database into the cache; after every write of
/// it, a restore, and at startup.
pub fn reload_config(app: &App) {
    let c: Config = app.db.get(CONFIG_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    *app.ai.config.write().unwrap_or_else(|e| e.into_inner()) = c;
}

/// An address range, `a.b.c.d/n` or `x::/n`; a bare address is a /32 or
/// /128. IPv4-mapped IPv6 peers are compared as IPv4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    net: IpAddr,
    len: u8,
}

impl Cidr {
    pub fn parse(s: &str) -> Option<Cidr> {
        let (a, l) = match s.trim().split_once('/') {
            Some((a, l)) => (a, Some(l)),
            None => (s.trim(), None),
        };
        let net: IpAddr = a.parse().ok()?;
        let max = if net.is_ipv4() { 32 } else { 128 };
        let len = match l {
            Some(l) => l.parse::<u8>().ok().filter(|l| *l <= max)?,
            None => max,
        };
        Some(Cidr { net: canonical(net), len })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.net, canonical(ip)) {
            (IpAddr::V4(n), IpAddr::V4(a)) => {
                let mask = if self.len == 0 { 0 } else { u32::MAX << (32 - u32::from(self.len)) };
                u32::from(n) & mask == u32::from(a) & mask
            }
            (IpAddr::V6(n), IpAddr::V6(a)) => {
                let mask = if self.len == 0 { 0 } else { u128::MAX << (128 - u32::from(self.len)) };
                u128::from(n) & mask == u128::from(a) & mask
            }
            _ => false,
        }
    }
}

impl std::fmt::Display for Cidr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.net, self.len)
    }
}

pub fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    }
}

/// A token bucket: `per_min` a minute, up to `burst` at once.
#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    at: Instant,
}

#[derive(Default)]
pub struct Limits {
    buckets: Mutex<HashMap<String, Bucket>>,
}

impl Limits {
    #[cfg(test)]
    pub fn clear(&self) {
        self.buckets.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Takes one token from `key`'s bucket, or answers how many seconds until
    /// one is available.
    pub fn take(&self, key: &str, per_min: u32, burst: u32, now: Instant) -> Result<(), u64> {
        let per_sec = f64::from(per_min.max(1)) / 60.0;
        let cap = f64::from(burst.max(1));
        let mut map = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 1_000 {
            map.retain(|_, b| now.duration_since(b.at) < Duration::from_secs(600));
        }
        let b = map.entry(key.to_owned()).or_insert(Bucket { tokens: cap, at: now });
        b.tokens = (b.tokens + now.duration_since(b.at).as_secs_f64() * per_sec).min(cap);
        b.at = now;
        if b.tokens >= 1.0 {
            b.tokens -= 1.0;
            Ok(())
        } else {
            Err(((1.0 - b.tokens) / per_sec).ceil().max(1.0) as u64)
        }
    }
}

/// Unknown tokens per address: [`LOCK_AFTER`] within [`LOCK_WINDOW`] lock
/// the address out of further unknown tokens for [`LOCK_FOR`]. Not the
/// panel's sign-in throttle, whose five attempts suit a password: a token is
/// 256 bits and cannot be guessed, so this only bounds the noise. IPv6 by
/// /64, as there.
pub const LOCK_AFTER: u32 = 20;
const LOCK_WINDOW: Duration = Duration::from_secs(600);
const LOCK_FOR: Duration = Duration::from_secs(900);

/// Unknown tokens counted, since when, and the lockout's end.
type Count = (u32, Instant, Option<Instant>);

#[derive(Default)]
pub struct Throttle {
    seen: Mutex<(HashMap<IpAddr, Count>, Option<Instant>)>,
}

impl Throttle {
    fn key(ip: IpAddr) -> IpAddr {
        match canonical(ip) {
            IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) & (!0u128 << 64)).into()),
            v4 => v4,
        }
    }

    pub fn locked(&self, ip: IpAddr) -> bool {
        let map = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        map.0.get(&Self::key(ip)).and_then(|e| e.2).is_some_and(|until| Instant::now() < until)
    }

    /// Counts one unknown token; true when this one locks the address.
    pub fn fail(&self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let mut guard = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        let (map, pruned) = &mut *guard;
        // Pruning walks every entry: at most once a second, not per refusal,
        // so a flood from many addresses costs a lookup each.
        if pruned.is_none_or(|p| now.duration_since(p) >= Duration::from_secs(1)) {
            map.retain(|_, (_, first, until)| {
                now.duration_since(*first) < LOCK_WINDOW || until.is_some_and(|u| now < u)
            });
            *pruned = Some(now);
        }
        if map.len() > 10_000 && !map.contains_key(&Self::key(ip)) {
            return false;
        }
        let e = map.entry(Self::key(ip)).or_insert((0, now, None));
        if e.2.is_some_and(|u| now >= u) || now.duration_since(e.1) >= LOCK_WINDOW {
            *e = (0, now, None);
        }
        e.0 += 1;
        if e.0 >= LOCK_AFTER && e.2.is_none() {
            e.2 = Some(now + LOCK_FOR);
            return true;
        }
        false
    }

    #[cfg(test)]
    pub fn clear(&self, ip: IpAddr) {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).0.remove(&Self::key(ip));
    }
}

/// The listener as the panel shows it.
#[derive(Serialize, Debug, Clone, Default)]
pub struct Listener {
    /// The `--ai-listen` value; empty when the flag is absent.
    pub configured: String,
    pub bound: bool,
    pub error: String,
    pub since: i64,
    pub allow_peers: Vec<String>,
    /// `--ai-listen` is a wildcard address (`0.0.0.0`, `[::]`).
    pub wildcard: bool,
}

impl Listener {
    /// `none`: every peer that reaches the port may try to authenticate;
    /// `ranges`: only `allow_peers`.
    pub fn source_restriction(&self) -> &'static str {
        if self.allow_peers.is_empty() {
            "none"
        } else {
            "ranges"
        }
    }

    /// Whether custom.12 would have refused to start this listener: a
    /// wildcard without `--ai-allow-peer`. Credentials issued before
    /// custom.13 are not served on it until confirmed ([`legacy_admits`]).
    pub fn wider_than_custom12(&self) -> bool {
        !self.configured.is_empty() && self.wildcard && self.allow_peers.is_empty()
    }
}

pub struct AiState {
    pub creds: RwLock<grant::Cache>,
    /// Serialises credential changes (src/ai/grant.rs `change`).
    pub mutate: Mutex<()>,
    pub enabled: AtomicBool,
    pub listener: Mutex<Listener>,
    /// Connections closed at accept for an outside peer.
    pub refused_peers: AtomicU64,
    /// Connections closed at accept because [`serve::MAX_CONNECTIONS`] were
    /// open.
    pub refused_full: AtomicU64,
    /// Connections open now.
    pub open: AtomicUsize,
    /// `ai_config`, see [`config`].
    pub config: RwLock<Config>,
    pub limits: Limits,
    pub throttle: Throttle,
    pub in_flight: tokio::sync::Semaphore,
    pub audit: Mutex<audit::Audit>,
    pub notices: Mutex<audit::Notices>,
    pub cache: query::ResultCache,
}

impl Default for AiState {
    fn default() -> Self {
        AiState {
            creds: RwLock::default(),
            mutate: Mutex::default(),
            enabled: AtomicBool::new(false),
            listener: Mutex::default(),
            refused_peers: AtomicU64::new(0),
            refused_full: AtomicU64::new(0),
            open: AtomicUsize::new(0),
            config: RwLock::default(),
            limits: Limits::default(),
            throttle: Throttle::default(),
            in_flight: tokio::sync::Semaphore::new(IN_FLIGHT),
            audit: Mutex::default(),
            notices: Mutex::default(),
            cache: query::ResultCache::default(),
        }
    }
}

/// At startup, before anything serves: the state check (which may void every
/// credential), the switch and the counters. Never fatal.
pub fn startup(app: &App, invalidate_all: bool) {
    reload_config(app);
    grant::startup(app, invalidate_all);
    app.ai.enabled.store(config(app).enabled, Ordering::SeqCst);
    audit::load_stats(app);
}

/// Writes the access log once a minute.
pub async fn flush_loop(app: Shared) {
    let mut tick = tokio::time::interval(Duration::from_secs(60));
    tick.tick().await;
    loop {
        tick.tick().await;
        let app = app.clone();
        let _ = tokio::task::spawn_blocking(move || audit::flush(&app)).await;
    }
}

/// Binds `addr` and serves the AI router on it, retrying every minute after a
/// failed bind. Never returns an error: the main listener and monitoring do
/// not depend on it. Any address is accepted, a wildcard included, with or
/// without `--ai-allow-peer`: who can reach the port is the operator's
/// decision, and the effective state is logged and shown on 外部接入.
pub async fn run_listener(app: Shared, addr: SocketAddr, peers: Vec<Cidr>) {
    {
        let mut l = app.ai.listener.lock().unwrap_or_else(|e| e.into_inner());
        l.configured = addr.to_string();
        l.allow_peers = peers.iter().map(ToString::to_string).collect();
        l.wildcard = addr.ip().is_unspecified();
    }
    let restriction = if peers.is_empty() {
        "none: any network that reaches this port can attempt authentication".to_owned()
    } else {
        format!("TCP peers in {}", peers.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "))
    };
    loop {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                info!("AI listener on {addr}; source restriction: {restriction} (external access: custom/AI.md)");
                {
                    let mut l = app.ai.listener.lock().unwrap_or_else(|e| e.into_inner());
                    l.bound = true;
                    l.error.clear();
                    l.since = chrono::Utc::now().timestamp();
                }
                serve::serve(app.clone(), listener, router(app.clone()), peers).await;
                audit::flush(&app);
                return;
            }
            Err(e) => {
                warn!("the AI listener could not bind {addr}: {e}; retrying in a minute, monitoring is unaffected");
                let mut l = app.ai.listener.lock().unwrap_or_else(|e| e.into_inner());
                l.bound = false;
                l.error = e.to_string();
                l.since = chrono::Utc::now().timestamp();
            }
        }
        tokio::time::sleep(REBIND).await;
    }
}

/// The AI router. Nothing from `main::router` is merged, nested or reused.
pub fn router(app: Shared) -> Router {
    Router::new()
        .route("/api/ai/v1/", get(rest::whoami))
        .route("/api/ai/v1/overview", get(rest::overview))
        .route("/api/ai/v1/nodes", get(rest::nodes))
        .route("/api/ai/v1/nodes/{id}", get(rest::node))
        .route("/api/ai/v1/resources", get(rest::resources))
        .route("/api/ai/v1/nodes/{id}/resources", get(rest::node_resources))
        .route("/api/ai/v1/network/targets", get(rest::network_targets))
        .route("/api/ai/v1/network", get(rest::network))
        .route("/api/ai/v1/nodes/{id}/network", get(rest::node_network))
        .route("/api/ai/v1/exposure", get(rest::exposure))
        .route("/api/ai/v1/nodes/{id}/exposure", get(rest::node_exposure))
        .route("/api/ai/v1/exposure/changes", get(rest::exposure_changes))
        .route("/api/ai/v1/services", get(rest::services))
        .route("/api/ai/v1/assets", get(rest::assets))
        .route("/api/ai/v1/inspection", get(rest::inspection))
        .route("/api/ai/v1/versions", get(rest::versions))
        .route("/api/ai/v1/export", get(rest::export))
        .route("/openapi.json", get(rest::openapi))
        // GET only: no body is read, and none may be sent.
        .route_layer(tower_http::limit::RequestBodyLimitLayer::new(BODY_MAX))
        // The body is read whole first ([`whole_body`]), after
        // authentication and inside the request timeout; `rmcp` keeps its own
        // ceiling too.
        .route_service(
            "/mcp",
            tower::Layer::layer(&middleware::from_fn(whole_body), mcp::service(app.clone())),
        )
        .route_layer(middleware::from_fn_with_state(app.clone(), gate))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(app.clone(), outer))
        .with_state(app)
}

/// Every route path above, for the OpenAPI equality test and the separation
/// tests.
#[cfg(test)]
pub const ROUTES: [&str; 19] = [
    "/api/ai/v1/",
    "/api/ai/v1/overview",
    "/api/ai/v1/nodes",
    "/api/ai/v1/nodes/{id}",
    "/api/ai/v1/resources",
    "/api/ai/v1/nodes/{id}/resources",
    "/api/ai/v1/network/targets",
    "/api/ai/v1/network",
    "/api/ai/v1/nodes/{id}/network",
    "/api/ai/v1/exposure",
    "/api/ai/v1/nodes/{id}/exposure",
    "/api/ai/v1/exposure/changes",
    "/api/ai/v1/services",
    "/api/ai/v1/assets",
    "/api/ai/v1/inspection",
    "/api/ai/v1/versions",
    "/api/ai/v1/export",
    "/openapi.json",
    "/mcp",
];

/// The one error shape. Messages are fixed strings.
pub fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": { "code": code, "message": message } }))).into_response()
}

async fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "not_found", "no such resource")
}

/// Query parameters that would put a credential in a URL, and so in logs.
const SECRET_PARAMS: [&str; 6] = ["token", "access_token", "key", "api_key", "apikey", "bearer"];

fn host_allowed(host: &str, cfg: &Config) -> bool {
    let bare = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => {
            host.rsplit_once(':')
                .map_or(host, |(h, p)| if p.bytes().all(|b| b.is_ascii_digit()) { h } else { host })
        }
    };
    // An IP literal cannot be rebound: DNS rebinding needs a name.
    bare.parse::<IpAddr>().is_ok()
        || cfg.allowed_hosts.iter().any(|a| a.eq_ignore_ascii_case(host) || a.eq_ignore_ascii_case(bare))
}

/// Host and Origin, secret query parameters, the global switch, and the
/// response headers every reply carries.
async fn outer(State(app): State<Shared>, req: Request, next: Next) -> Response {
    let refused = |status, code, msg, reason: &str| {
        log_refusal(&app, &req, status, reason);
        error(status, code, msg)
    };
    let cfg = config(&app);
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let mut resp = if !host_allowed(host, &cfg) {
        refused(StatusCode::FORBIDDEN, "forbidden", "host not allowed", "host")
    } else if req.headers().contains_key(header::ORIGIN) {
        // No browser origin is allowed: assistants and scripts send none.
        refused(StatusCode::FORBIDDEN, "forbidden", "browser origins are not allowed", "origin")
    } else if req.uri().query().is_some_and(|q| {
        q.split('&').any(|kv| {
            let k = kv.split('=').next().unwrap_or("");
            SECRET_PARAMS.iter().any(|s| k.eq_ignore_ascii_case(s))
        })
    }) {
        refused(
            StatusCode::BAD_REQUEST,
            "bad_request",
            "credentials are accepted only in the Authorization header",
            "bad_request",
        )
    } else if !app.ai.enabled.load(Ordering::SeqCst) {
        let mut r = refused(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "external access is switched off",
            "disabled",
        );
        r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("300"));
        r
    } else {
        next.run(req).await
    };
    let h = resp.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.remove(header::SET_COOKIE);
    resp
}

fn peer(req: &Request) -> IpAddr {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), |c| canonical(c.0.ip()))
}

/// custom.12's network rule, applied only to a credential issued before
/// custom.13 and not yet confirmed. custom.12 served it only:
/// - on a listener it would start: not a wildcard without
///   `--ai-allow-peer` (that one refused to start), and
/// - when the request's reach was one the credential held: `public` from a
///   `public_peers` address (never settable, so in practice never), else
///   `private`.
///
/// Anything else would widen what the credential could reach, which needs
/// the administrator's confirmation (外部接入 → 确认) or a new credential.
pub fn legacy_admits(ip: IpAddr, cfg: &Config, listener: &Listener, reach: &[String]) -> bool {
    if listener.wider_than_custom12() {
        return false;
    }
    let public = cfg.public_peers.iter().filter_map(|c| Cidr::parse(c)).any(|c| c.contains(ip));
    let wanted = if public { "public" } else { "private" };
    reach.iter().any(|r| r == wanted)
}

/// The token in `Authorization: Bearer <token>`. A bare `mai_…` value with
/// no scheme is accepted too: xAI's remote MCP `authorization` field sets
/// the header to a value it is given, without saying whether it adds the
/// scheme (custom/AI.md, "Grok 与 xAI"). Nothing else is: no other scheme,
/// no cookie, no query parameter, no other header.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    match v.split_once(' ') {
        Some((scheme, token)) => scheme.eq_ignore_ascii_case("bearer").then(|| token.trim()),
        // Compatibility for clients that send the credential without a
        // scheme (xAI's remote-MCP `authorization` field does not document
        // one). Only the exact Monitor token format is taken; the value then
        // goes through the same authentication and authorization as a
        // `Bearer` one. `Bearer` stays the documented form.
        None => grant::well_formed(v).then_some(v),
    }
}

fn log_refusal(app: &App, req: &Request, status: StatusCode, reason: &str) {
    audit::record(
        app,
        audit::Event {
            at: chrono::Utc::now().timestamp(),
            proto: proto_of(req.uri().path()).into(),
            op: req.uri().path().chars().take(80).collect(),
            status: status.as_u16(),
            reason: reason.into(),
            ip: peer(req).to_string(),
            ..Default::default()
        },
    );
}

fn proto_of(path: &str) -> &'static str {
    if path == "/mcp" {
        "mcp"
    } else {
        "api"
    }
}

/// Filled by the handler for the access log: the tool, the arguments and how
/// many nodes it returned.
#[derive(Default, Debug, Clone)]
pub struct Note {
    pub op: String,
    pub args: String,
    pub nodes: u32,
    pub reason: String,
}

pub type NoteSlot = std::sync::Arc<Mutex<Note>>;

pub fn note(slot: &NoteSlot, f: impl FnOnce(&mut Note)) {
    f(&mut slot.lock().unwrap_or_else(|e| e.into_inner()));
}

fn unauthorized() -> Response {
    let mut r = error(StatusCode::UNAUTHORIZED, "unauthorized", "a valid bearer token is required");
    r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer realm=\"monitor-ai\""));
    r
}

fn too_many(retry: u64) -> Response {
    let mut r = error(StatusCode::TOO_MANY_REQUESTS, "rate_limited", "too many requests");
    if let Ok(v) = HeaderValue::from_str(&retry.to_string()) {
        r.headers_mut().insert(header::RETRY_AFTER, v);
    }
    r
}

/// Authentication, the legacy network boundary, protocol, rate limits, the
/// in-flight ceiling and the timeout; then the access log.
async fn gate(State(app): State<Shared>, mut req: Request, next: Next) -> Response {
    let started = Instant::now();
    let ip = peer(&req);
    let cfg = config(&app);
    let path = req.uri().path().to_owned();
    let proto = proto_of(&path);
    let mut event = audit::Event {
        at: chrono::Utc::now().timestamp(),
        proto: proto.into(),
        op: req
            .extensions()
            .get::<axum::extract::MatchedPath>()
            .map_or(path.clone(), |m| m.as_str().to_owned()),
        ip: ip.to_string(),
        ..Default::default()
    };
    let finish = |app: &App, mut event: audit::Event, resp: Response, reason: &str| {
        event.status = resp.status().as_u16();
        event.reason = reason.into();
        event.ms = started.elapsed().as_millis() as u64;
        audit::record(app, event);
        resp
    };
    let now = chrono::Utc::now().timestamp();
    let token = bearer(req.headers()).unwrap_or("").to_owned();
    let checked = app.ai.creds.read().unwrap_or_else(|e| e.into_inner()).authenticate(&token, now);
    let grant = match checked {
        Ok(g) => g,
        // A locked-out address is answered without counting or notifying
        // again. The lockout holds back unknown tokens only: a valid one from
        // the same address is served, so a stale client or an attacker
        // behind a shared address (NAT, a reverse proxy) cannot
        // lock the other assistants out.
        Err(grant::Refusal::Unknown) if app.ai.throttle.locked(ip) => {
            return finish(&app, event, too_many(900), "lockout");
        }
        Err(grant::Refusal::Unknown) => {
            if app.ai.throttle.fail(ip) {
                audit::security(
                    &app,
                    "lockout",
                    "",
                    &ip.to_string(),
                    &format!("地址 {ip} 多次使用无效凭据，已暂时封禁 15 分钟。"),
                );
            }
            return finish(&app, event, unauthorized(), "unknown_token");
        }
        // An identified credential, so not a guess: no lockout, a notice.
        Err(grant::Refusal::Dead { cred, name, status }) => {
            event.cred = cred.clone();
            event.name = name.clone();
            let what = match status {
                "revoked" => "已撤销",
                "expired" => "已过期",
                "rotated" => "已轮换的旧密钥",
                _ => "已作废",
            };
            audit::security(
                &app,
                "dead_token",
                &cred,
                "",
                &format!("凭据「{name}」（{what}）仍被使用，来自 {ip}。"),
            );
            return finish(&app, event, unauthorized(), status);
        }
    };
    event.cred = grant.cred.clone();
    event.name = grant.name.clone();
    if let Some(reach) = &grant.legacy_reach {
        let listener = app.ai.listener.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if !legacy_admits(ip, &cfg, &listener, reach) {
            return finish(
                &app,
                event,
                error(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "this credential was issued under the earlier network model; an administrator must confirm it",
                ),
                "legacy_network",
            );
        }
    }
    if !grant.protocols.iter().any(|p| p == proto) {
        return finish(
            &app,
            event,
            error(StatusCode::FORBIDDEN, "forbidden", "this credential does not allow this protocol"),
            "protocol",
        );
    }
    let t = Instant::now();
    // Bursts of a third of a minute's allowance, at least 20 (50 for all).
    // The credential's own bucket first: a client past its own rate is
    // refused without spending the global allowance the other assistants
    // share (custom.13; custom.12 charged the global bucket first).
    let rate = grant.rate.clamp(1, 600);
    if let Err(retry) = app.ai.limits.take(&grant.cred, rate, (rate / 3).clamp(20, 200), t) {
        return finish(&app, event, too_many(retry), "rate");
    }
    let global = cfg.global_per_min.clamp(1, 3_000);
    if let Err(retry) = app.ai.limits.take("*global", global, (global / 3).clamp(50, 1_000), t) {
        return finish(&app, event, too_many(retry), "rate");
    }
    let Ok(_permit) = app.ai.in_flight.try_acquire() else {
        let mut r = error(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "busy, retry shortly");
        r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("2"));
        return finish(&app, event, r, "busy");
    };
    let slot: NoteSlot = std::sync::Arc::default();
    req.extensions_mut().insert(grant);
    req.extensions_mut().insert(slot.clone());
    let resp = match tokio::time::timeout(TIMEOUT, next.run(req)).await {
        Ok(r) => r,
        Err(_) => {
            let mut r = error(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "the query took too long");
            r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("30"));
            return finish(&app, event, r, "timeout");
        }
    };
    let n = slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !n.op.is_empty() {
        event.op = n.op;
    }
    event.args = n.args;
    event.nodes = n.nodes;
    event.bytes = axum::body::HttpBody::size_hint(resp.body()).exact().unwrap_or(0);
    let reason = if !n.reason.is_empty() {
        n.reason
    } else if resp.status().is_success() {
        String::new()
    } else {
        "error".into()
    };
    finish(&app, event, resp, &reason)
}

/// Reads an MCP request body whole, at most [`BODY_MAX`], before the SDK
/// sees it: 413 past the limit, 400 when the client stops sending or the
/// framing is broken (a client fault, never a 500, and no SDK error text in
/// the answer). Runs inside [`gate`], so only an authenticated request has
/// its body read, and within its `TIMEOUT`.
async fn whole_body(req: Request, next: Next) -> Response {
    use http_body_util::{BodyExt, LengthLimitError, Limited};
    let (parts, body) = req.into_parts();
    match Limited::new(body, BODY_MAX).collect().await {
        Ok(c) => next.run(Request::from_parts(parts, Body::from(c.to_bytes()))).await,
        Err(e) if e.downcast_ref::<LengthLimitError>().is_some() => {
            error(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "the request body is too large")
        }
        Err(_) => error(StatusCode::BAD_REQUEST, "bad_request", "the request body could not be read"),
    }
}

/// A JSON reply under a size ceiling: above it, `too_large` asks for a
/// narrower query.
pub fn bounded(value: &serde_json::Value, max: usize) -> Response {
    match serde_json::to_vec(value) {
        Ok(body) if body.len() <= max => {
            ([(header::CONTENT_TYPE, "application/json")], Body::from(body)).into_response()
        }
        Ok(_) => error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            "the answer is too large; narrow it with node_id, range or a cursor",
        ),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "the answer could not be encoded"),
    }
}

#[cfg(test)]
mod tests;
