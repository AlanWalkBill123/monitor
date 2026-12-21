//! Enhanced fork (Phase 11): 暴露面监控, the listening TCP and bound UDP
//! endpoints that opted-in agents report, held against an expected baseline.
//! Design, semantics and limits: `custom/EXPOSURE.md`.
//!
//! What the hub knows is what a node's agent saw locally: a socket bound to
//! an address. That is never proof of public reachability (a firewall, a
//! provider's security group or NAT may block it), and a missing socket is
//! never proof that a service is unreachable (Docker's DNAT, a reverse proxy).
//! The page and every message say 本机监听, never 公网开放.
//!
//! Trust: an agent is untrusted input bound to its authenticated node. Every
//! message is parsed into fixed types, bounded, checked for order and age,
//! and can only describe its own node. Collection is switched on by the
//! node's administrator, never from here: the hub learns from the hello
//! whether it is on, and sends nothing but a request to resend a snapshot.
//!
//! Accuracy rules:
//! - A change counts only after two independent collections agree: distinct
//!   (run, seq), at least [`INDEPENDENT`] seconds apart. A resent or replayed
//!   message never counts twice. Ephemeral-range UDP needs four.
//! - Only a complete (`ok`) collection of the same network namespace can
//!   establish that something disappeared. Partial, failed, denied,
//!   unsupported, unknown-scope, stale, disabled and offline never do.
//! - The first complete collection becomes the baseline for review, with no
//!   notification. Later changes never enter the baseline by themselves.
//!
//! Storage: one `setting` row per node (`exposure:node:<id>`, current view,
//! confirmation state and baseline), change rows `exposure:log:<ts>-<node>-<n>`
//! (90 days, at most [`MAX_LOG`]), the configuration, and an outbox of
//! changes awaiting notification. No schema change.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::{info, warn};

use crate::api::{answer, fail, Admin};
use crate::inspect::{budget, enqueue, status_of, Budget, DeliveryRecord, Retry, RetryOutcome, RETRY_AFTER};
use crate::notify::{deliver_to, Note};
use crate::{App, Shared};

pub const NODE_PREFIX: &str = "exposure:node:";
pub const LOG_PREFIX: &str = "exposure:log:";
pub const CONFIG_KEY: &str = "exposure_config";
/// Enhanced fork (exposure UX v2): display preferences, kept out of
/// `exposure_config`, which custom-v1.6.1.1 parses with `deny_unknown_fields`.
pub const VIEW_KEY: &str = "exposure_view";
const OUTBOX_KEY: &str = "exposure_outbox";

/// The protocol version understood, announced in `capabilities`.
pub const VERSION: u64 = 1;
pub const MAX_ENDPOINTS: usize = 1024;
const MAX_BASELINE: usize = 1024;
/// History rows kept at most, whatever the retention.
const MAX_LOG: usize = 20_000;
const MAX_OUTBOX: usize = 500;
/// Seconds between two collections for the second to count as independent.
/// The agent collects every 15 minutes and never twice within 5.
pub const INDEPENDENT: i64 = 240;
/// A collection timestamp this far ahead of the hub is refused.
const FUTURE: i64 = 120;
/// Or this far behind it: a message held back that long is no longer news.
const PAST: i64 = 3_600;
/// No collection for this long while online reads as stale: three missed
/// collections and some slack.
pub const STALE_AFTER: i64 = 3 * 900 + 300;
const NEED: u32 = 2;
const NEED_EPHEMERAL: u32 = 4;
const NEED_GONE: u32 = 2;

// ---- configuration ----

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Notifications at all. Off by default; changes are recorded either way.
    pub enabled: bool,
    /// A new non-loopback TCP listener outside the baseline.
    pub new_tcp: bool,
    /// A new persistent non-loopback UDP binding outside the baseline.
    pub new_udp: bool,
    /// A binding that moved to a broader address (loopback → wildcard, …).
    pub broadened: bool,
    /// Any endpoint that disappeared. Off: disappearance is recorded only.
    pub gone: bool,
    /// An endpoint marked required in the baseline that disappeared.
    pub required_gone: bool,
    /// No second notice for the same endpoint and kind within this many hours.
    pub cooldown_hours: u32,
    pub retention_days: u32,
    /// Channel ids (`inspect::CHANNELS`) the notices go to. Kept here rather
    /// than in `inspect_config`, which custom.7 parses with
    /// `deny_unknown_fields`: a rollback must keep reading it.
    pub channels: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: false,
            new_tcp: true,
            new_udp: true,
            broadened: true,
            gone: false,
            required_gone: false,
            cooldown_hours: 24,
            retention_days: 90,
            channels: crate::inspect::CHANNELS.map(String::from).to_vec(),
        }
    }
}

impl Config {
    fn check(&self) -> Result<(), String> {
        if !(1..=720).contains(&self.cooldown_hours) {
            return Err("冷却时间为 1 到 720 小时".into());
        }
        if !(7..=365).contains(&self.retention_days) {
            return Err("变化记录保留 7 到 365 天".into());
        }
        if self.channels.iter().any(|c| !crate::inspect::CHANNELS.contains(&c.as_str())) {
            return Err("未知的通知渠道".into());
        }
        Ok(())
    }
}

pub fn config(app: &App) -> Config {
    app.db.get(CONFIG_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// How the panel presents what was observed (exposure UX v2). Display only:
/// none of it changes what is stored, confirmed, counted, compared with the
/// baseline or notified, and the AI layer ignores it. Every switch defaults
/// on; there is deliberately no "trust unknown endpoints" and no "ignore high
/// ports".
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct ViewPrefs {
    /// Fold ordinary loopback endpoints away (never one in the baseline's
    /// required list, never a confirmed unexpected non-loopback one).
    pub hide_loopback: bool,
    pub collapse_link_local: bool,
    /// Show compatible IPv4 and IPv6 observations as one expandable row.
    pub merge_families: bool,
    /// Show the port-based service suggestions.
    pub identify_services: bool,
    /// Offer the suggestions as baseline notes (applied only on request,
    /// never over an existing note unless asked).
    pub suggest_notes: bool,
    pub aggregate_history: bool,
    /// Fold baseline endpoints that are absent and not required.
    pub collapse_absent: bool,
}

impl Default for ViewPrefs {
    fn default() -> Self {
        ViewPrefs {
            hide_loopback: true,
            collapse_link_local: true,
            merge_families: true,
            identify_services: true,
            suggest_notes: true,
            aggregate_history: true,
            collapse_absent: true,
        }
    }
}

pub fn view_prefs(app: &App) -> ViewPrefs {
    app.db.get(VIEW_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

// ---- addresses ----

/// Where an address can be reached from, coarsely, by rank: a binding that
/// moves up this scale is reachable from more places than before.
pub fn class(ip: IpAddr) -> &'static str {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            if v4.is_unspecified() {
                "wildcard"
            } else if v4.is_loopback() {
                "loopback"
            } else if v4.is_link_local() {
                "link_local"
            } else if o[0] == 100 && (64..128).contains(&o[1]) {
                "overlay"
            } else if v4.is_private() {
                "private"
            } else if v4.is_multicast() || v4.is_broadcast() || o[0] == 0 || o[0] >= 240 {
                "other"
            } else {
                "public"
            }
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            if v6.is_unspecified() {
                "wildcard"
            } else if v6.is_loopback() {
                "loopback"
            } else if s[0] & 0xffc0 == 0xfe80 {
                "link_local"
            } else if s[0] & 0xfe00 == 0xfc00 {
                "private"
            } else if s[0] & 0xe000 == 0x2000 {
                "public"
            } else {
                "other"
            }
        }
    }
}

fn rank(class: &str) -> u8 {
    match class {
        "loopback" => 0,
        "link_local" => 1,
        "private" | "overlay" | "other" => 2,
        "public" => 3,
        "wildcard" => 4,
        _ => 2,
    }
}

/// `t|0.0.0.0|22`: protocol, canonical address, port.
pub fn key(proto: &str, addr: IpAddr, port: u16) -> String {
    format!("{proto}|{addr}|{port}")
}

/// A key as the panel sends one back, checked and made canonical.
fn parse_key(k: &str) -> Option<(String, IpAddr, u16)> {
    let mut it = k.split('|');
    let proto = it.next()?;
    let addr: IpAddr = it.next()?.parse().ok()?;
    let port: u16 = it.next()?.parse().ok()?;
    if it.next().is_some() || !matches!(proto, "t" | "u") || port == 0 {
        return None;
    }
    Some((proto.to_owned(), addr, port))
}

// ---- what an agent sends ----

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Endpoint {
    /// `t` or `u`.
    pub p: String,
    pub a: String,
    pub port: u16,
    /// Sockets sharing it.
    pub n: u32,
    /// A UDP port in the ephemeral range.
    #[serde(default)]
    pub eph: bool,
}

impl Endpoint {
    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.p, self.a, self.port)
    }

    pub(crate) fn ip(&self) -> IpAddr {
        self.a.parse().unwrap_or(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))
    }
}

/// The statuses an agent may report; anything else is refused.
const STATUSES: [&str; 6] = ["ok", "partial", "denied", "unsupported", "failed", "scope_unknown"];
const SOURCES: [&str; 4] = ["tcp", "tcp6", "udp", "udp6"];
const SOURCE_STATES: [&str; 9] =
    ["ok", "absent", "missing", "denied", "error", "truncated", "malformed", "slow", "unknown"];

#[derive(Deserialize)]
struct Wire {
    v: u64,
    run: String,
    seq: u64,
    at: i64,
    status: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    check: String,
    #[serde(default)]
    sources: Vec<(String, String)>,
    #[serde(default)]
    truncated: bool,
    #[serde(default)]
    rows: u64,
    #[serde(default)]
    eph: Option<(u32, u32)>,
    #[serde(default)]
    cost_us: u64,
    digest: String,
    #[serde(default)]
    endpoints: Option<Vec<WireEndpoint>>,
}

/// `[proto, address, port, sockets, ephemeral]`, as the agent sends it.
type WireEndpoint = (String, String, u32, u32, u8);

/// One validated collection.
#[derive(Debug, Clone, PartialEq)]
pub struct Obs {
    pub full: bool,
    pub run: String,
    pub seq: u64,
    pub at: i64,
    pub status: String,
    pub reason: String,
    pub scope: String,
    pub check: String,
    pub sources: Vec<(String, String)>,
    pub truncated: bool,
    pub rows: u64,
    pub eph: (u16, u16),
    pub cost_us: u64,
    pub digest: String,
    pub endpoints: Vec<Endpoint>,
}

/// Printable ASCII, bounded: what an identifier or reason may hold.
fn plain(s: &str, max: usize) -> Option<String> {
    (s.len() <= max && s.bytes().all(|b| (0x20..0x7f).contains(&b))).then(|| s.to_owned())
}

/// Parses `exposure.snapshot` (`full`) or `exposure.fresh`. The message names
/// what is wrong with it, never its content.
pub fn parse(params: &str, full: bool) -> Result<Obs, &'static str> {
    if params.len() > 70 * 1024 {
        return Err("oversized exposure message");
    }
    let w: Wire = serde_json::from_str(params).map_err(|_| "malformed exposure message")?;
    if w.v != VERSION {
        return Err("unsupported exposure protocol version");
    }
    let run = plain(&w.run, 32)
        .filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    let run = run.ok_or("bad exposure run id")?;
    if w.seq == 0 {
        return Err("bad exposure sequence number");
    }
    if !STATUSES.contains(&w.status.as_str()) {
        return Err("unknown exposure status");
    }
    if !(w.digest.len() == 64 && w.digest.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err("bad exposure digest");
    }
    let reason = plain(&w.reason, 300).ok_or("bad exposure reason")?;
    let scope = plain(&w.scope, 64).ok_or("bad exposure scope")?;
    if !matches!(w.check.as_str(), "ok" | "failed" | "n/a" | "") {
        return Err("bad exposure self-check");
    }
    if w.sources.len() > SOURCES.len()
        || w.sources
            .iter()
            .any(|(n, s)| !SOURCES.contains(&n.as_str()) || !SOURCE_STATES.contains(&s.as_str()))
    {
        return Err("bad exposure sources");
    }
    let eph = match w.eph {
        Some((lo, hi)) if lo <= hi && hi <= 65535 => (lo as u16, hi as u16),
        Some(_) => return Err("bad ephemeral range"),
        None => (49152, 65535),
    };
    let mut endpoints = Vec::new();
    if full {
        let list = w.endpoints.ok_or("snapshot without endpoints")?;
        if list.len() > MAX_ENDPOINTS {
            return Err("more than 1024 endpoints");
        }
        let mut seen = BTreeSet::new();
        for (p, a, port, n, eph_flag) in list {
            if !matches!(p.as_str(), "t" | "u") || port == 0 || port > 65535 || n == 0 || eph_flag > 1 {
                return Err("bad endpoint");
            }
            if a.len() > 45 {
                return Err("bad endpoint address");
            }
            let ip: IpAddr = a.parse().map_err(|_| "bad endpoint address")?;
            let port = port as u16;
            // The ephemeral flag is the hub's own reading of the range the
            // agent declared, applied to UDP only.
            let ephemeral = p == "u" && (eph.0..=eph.1).contains(&port);
            let e = Endpoint { p, a: ip.to_string(), port, n: n.min(65_535), eph: ephemeral };
            if !seen.insert(e.key()) {
                return Err("duplicate endpoint");
            }
            endpoints.push(e);
        }
    } else if w.endpoints.is_some() {
        return Err("fresh message carries endpoints");
    }
    Ok(Obs {
        full,
        run,
        seq: w.seq,
        at: w.at,
        status: w.status,
        reason,
        scope,
        check: w.check,
        sources: w.sources,
        truncated: w.truncated,
        rows: w.rows,
        eph,
        cost_us: w.cost_us,
        digest: w.digest.to_ascii_lowercase(),
        endpoints,
    })
}

// ---- per-node state ----

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Track {
    pub first: i64,
    pub last: i64,
    pub streak: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Expect {
    pub note: String,
    pub required: bool,
    pub since: i64,
    /// `initial` (the first complete collection) or `admin`.
    pub by: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct NodeState {
    // From the hello.
    pub supported: bool,
    pub enabled: bool,
    pub edition: String,
    pub hello_at: i64,
    // The last accepted collection.
    pub run: String,
    pub seq: u64,
    pub at: i64,
    pub received: i64,
    pub status: String,
    pub reason: String,
    pub scope: String,
    pub check: String,
    pub sources: Vec<(String, String)>,
    pub truncated: bool,
    pub rows: u64,
    pub cost_us: u64,
    pub eph: (u16, u16),
    pub digest: String,
    pub endpoints: Vec<Endpoint>,
    // Confirmation.
    pub collections: u64,
    pub last_counted: i64,
    pub counted_run: String,
    pub counted_seq: u64,
    pub initialized: bool,
    /// Confirmed present, by key.
    pub confirmed: BTreeMap<String, Track>,
    /// Seen, not yet confirmed.
    pub pending: BTreeMap<String, Track>,
    /// Confirmed, absent from this many complete collections in a row.
    pub missing: BTreeMap<String, u32>,
    // The baseline, changed only by an administrator (or the initial review).
    pub baseline: BTreeMap<String, Expect>,
    pub reviewed: bool,
    /// When each `kind|key` was last notified, for the cooldown.
    pub notified: BTreeMap<String, i64>,
}

/// One recorded change.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Change {
    pub at: i64,
    pub node: i64,
    /// initial | new | new_loopback | broadened | rebound | gone | returned |
    /// scope_changed | enabled | disabled | accepted | removed | required |
    /// not_required
    pub kind: String,
    pub key: String,
    pub proto: String,
    pub addr: String,
    pub port: u16,
    pub class: String,
    pub eph: bool,
    /// In the baseline when it happened.
    pub expected: bool,
    pub required: bool,
    /// Addresses the same port was bound to before (rebound, broadened).
    pub before: Vec<String>,
    pub detail: String,
    /// The collection that confirmed it.
    pub seq: u64,
    /// When it was first seen (appearances), and in how many independent
    /// collections in a row it was seen, or not seen (disappearances).
    pub first: i64,
    pub seen: u32,
    /// pending (to notify) | record (not notified by policy) | off
    /// (notifications off) | suppressed (cooldown) | sent | partial |
    /// failed | uncertain | retrying | no_channel
    pub delivery: String,
    pub deliveries: Vec<DeliveryRecord>,
}

impl Change {
    fn of(kind: &str, e: &Endpoint, at: i64, node: i64, st: &NodeState) -> Change {
        let k = e.key();
        let b = st.baseline.get(&k);
        Change {
            at,
            node,
            kind: kind.into(),
            proto: e.p.clone(),
            addr: e.a.clone(),
            port: e.port,
            class: class(e.ip()).into(),
            eph: e.eph,
            expected: b.is_some(),
            required: b.is_some_and(|b| b.required),
            key: k,
            ..Change::default()
        }
    }

    fn of_key(kind: &str, k: &str, at: i64, node: i64, st: &NodeState) -> Change {
        let (p, a, port) = split_key(k);
        Change::of(kind, &Endpoint { p, a: a.to_string(), port, n: 1, eph: false }, at, node, st)
    }
}

/// A stored key's parts; keys are written canonical, so the fallback is
/// never reached in practice.
pub(crate) fn split_key(k: &str) -> (String, IpAddr, u16) {
    parse_key(k).unwrap_or(("t".into(), IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), 0))
}

/// What one message did.
#[derive(Debug, Default)]
pub struct Outcome {
    pub changes: Vec<Change>,
    /// The hub lacks the snapshot a `fresh` refers to.
    pub resync: bool,
    /// Counted as an independent collection.
    pub counted: bool,
    /// Ignored: a replay, out of order, or outside the accepted clock window.
    pub ignored: Option<&'static str>,
}

/// Applies one validated message to a node's state. Pure: `now` is the
/// hub's clock at arrival.
pub fn apply(st: &mut NodeState, obs: Obs, node: i64, now: i64) -> Outcome {
    let mut out = Outcome::default();
    if obs.at > now + FUTURE || obs.at < now - PAST {
        out.ignored = Some("collection time outside the accepted window");
        return out;
    }
    // Order. The same run must move forward; a new run (a restarted agent)
    // must not be older than what is held.
    let same_run = obs.run == st.run;
    if same_run && obs.seq < st.seq {
        out.ignored = Some("older than the collection held");
        return out;
    }
    if same_run && obs.seq == st.seq {
        // The same collection again: a snapshot resent on a reconnect or on
        // request. It may restore a view the hub lost, never count twice.
        if obs.full && obs.digest != st.digest {
            view(st, &obs, now);
        }
        out.ignored = Some("already received");
        return out;
    }
    if !same_run && obs.at < st.at {
        out.ignored = Some("a restarted agent's collection older than the one held");
        return out;
    }
    let mut obs = obs;
    if !obs.full {
        // Unchanged since the last snapshot of this connection: valid only if
        // the hub holds that snapshot.
        if obs.digest != st.digest || st.digest.is_empty() {
            out.resync = true;
            return out;
        }
        obs.endpoints = st.endpoints.clone();
    }
    // A namespace change: a different view, never "everything closed".
    let rescoped = !st.scope.is_empty() && !obs.scope.is_empty() && obs.scope != st.scope && st.initialized;
    view(st, &obs, now);
    if rescoped {
        let mut c = Change { at: obs.at, node, kind: "scope_changed".into(), ..Change::default() };
        c.detail = "network namespace changed; tracking restarts from the next complete collection".into();
        c.delivery = "record".into();
        out.changes.push(c);
        st.initialized = false;
        st.pending.clear();
        st.missing.clear();
    }
    let counts = matches!(obs.status.as_str(), "ok" | "partial");
    let independent = st.counted_run != obs.run || obs.seq > st.counted_seq;
    if !counts || !independent || (st.last_counted > 0 && obs.at - st.last_counted < INDEPENDENT) {
        return out;
    }
    out.counted = true;
    st.collections += 1;
    st.last_counted = obs.at;
    st.counted_run = obs.run.clone();
    st.counted_seq = obs.seq;
    let complete = obs.status == "ok";
    let present: BTreeMap<String, &Endpoint> = obs.endpoints.iter().map(|e| (e.key(), e)).collect();

    if !st.initialized {
        if !complete {
            return out;
        }
        st.initialized = true;
        st.confirmed =
            present.keys().map(|k| (k.clone(), Track { first: obs.at, last: obs.at, streak: 1 })).collect();
        st.pending.clear();
        st.missing.clear();
        let mut c = Change { at: obs.at, node, kind: "initial".into(), seq: obs.seq, ..Change::default() };
        if st.baseline.is_empty() {
            st.baseline = present
                .keys()
                .map(|k| (k.clone(), Expect { since: obs.at, by: "initial".into(), ..Expect::default() }))
                .collect();
            st.reviewed = false;
            c.detail = format!(
                "first complete collection: {} endpoints recorded as the baseline to review",
                present.len()
            );
        } else {
            c.detail = format!("tracking (re)started with {} endpoints; the baseline is kept", present.len());
        }
        c.delivery = "record".into();
        out.changes.push(c);
        return out;
    }

    // Disappearance, from complete collections only.
    let before: BTreeMap<String, Track> = st.confirmed.clone();
    if complete {
        let gone: Vec<String> = st.confirmed.keys().filter(|k| !present.contains_key(*k)).cloned().collect();
        for k in &gone {
            let n = st.missing.entry(k.clone()).or_insert(0);
            *n += 1;
            if *n >= NEED_GONE {
                st.missing.remove(k);
                st.confirmed.remove(k);
                let mut c = Change::of_key("gone", k, obs.at, node, st);
                c.seq = obs.seq;
                c.seen = NEED_GONE;
                c.detail = format!("absent from {NEED_GONE} complete collections in a row");
                out.changes.push(c);
            }
        }
        st.missing.retain(|k, _| !present.contains_key(k) && st.confirmed.contains_key(k));
        // What was seen last time and is not now starts again.
        st.pending.retain(|k, _| present.contains_key(k));
    }
    for (k, e) in &present {
        if let Some(t) = st.confirmed.get_mut(k) {
            t.last = obs.at;
            t.streak += 1;
            st.missing.remove(k);
            continue;
        }
        let t = st.pending.entry(k.clone()).or_insert(Track { first: obs.at, last: 0, streak: 0 });
        t.streak += 1;
        t.last = obs.at;
        let need = if e.eph { NEED_EPHEMERAL } else { NEED };
        if t.streak < need {
            continue;
        }
        let t = st.pending.remove(k).unwrap_or_default();
        st.confirmed.insert(k.clone(), t.clone());
        // The same protocol and port bound elsewhere before this collection.
        let olds: Vec<String> = before
            .keys()
            .filter(|o| *o != k)
            .filter_map(|o| parse_key(o))
            .filter(|(p, _, port)| *p == e.p && *port == e.port)
            .map(|(_, a, _)| a.to_string())
            .collect();
        let cls = class(e.ip());
        // Enhanced fork (exposure UX v2): the scale only compares addresses
        // of one family. An IPv6 binding beside an IPv4 one (0.0.0.0:443,
        // then [::]:443) is a new exposure on another network, and a binding
        // added while the earlier one of its family is still there (a second
        // private interface's NetBIOS) is an addition, not a move: both are
        // judged like any new endpoint. `rebound` (recorded only) is left for
        // a binding that replaced one of its family, no longer present in this
        // collection, of the same class (LAN to LAN, overlay to overlay) or
        // the wildcard (a narrowing: already covered). A move to a wider
        // class is `broadened`; any other move (overlay to LAN, public to
        // LAN) reaches another network and is judged as new.
        let same_family: Vec<IpAddr> = olds
            .iter()
            .filter_map(|a| a.parse::<IpAddr>().ok())
            .filter(|a| a.is_ipv4() == e.ip().is_ipv4())
            .collect();
        let kept = same_family.iter().any(|a| present.contains_key(&key(&e.p, *a, e.port)));
        let kind = if !same_family.is_empty()
            && rank(cls) > same_family.iter().map(|a| rank(class(*a))).max().unwrap_or(0)
        {
            "broadened"
        } else if !kept
            && same_family.iter().any(|a| {
                let was = class(*a);
                was == cls || was == "wildcard"
            })
        {
            "rebound"
        } else if cls == "loopback" {
            "new_loopback"
        } else if st.baseline.contains_key(k) {
            "returned"
        } else {
            "new"
        };
        let mut c = Change::of(kind, e, obs.at, node, st);
        c.before = olds;
        c.seq = obs.seq;
        c.first = t.first;
        c.seen = t.streak;
        c.detail = format!("seen in {} independent collections since {}", t.streak, t.first);
        out.changes.push(c);
    }
    out
}

/// The view: what the latest message says, whatever it counts for.
fn view(st: &mut NodeState, obs: &Obs, now: i64) {
    st.run = obs.run.clone();
    st.seq = obs.seq;
    st.at = obs.at;
    st.received = now;
    st.status = obs.status.clone();
    st.reason = obs.reason.clone();
    st.scope = obs.scope.clone();
    st.check = obs.check.clone();
    st.sources = obs.sources.clone();
    st.truncated = obs.truncated;
    st.rows = obs.rows;
    st.cost_us = obs.cost_us;
    st.eph = obs.eph;
    if obs.full {
        st.digest = obs.digest.clone();
        st.endpoints = obs.endpoints.clone();
    }
}

/// Decides, per configuration and cooldown, whether a change is notified.
fn decide(c: &mut Change, cfg: &Config, notified: &mut BTreeMap<String, i64>) {
    if !c.delivery.is_empty() {
        return;
    }
    let loopback = c.class == "loopback";
    let wanted = match c.kind.as_str() {
        "new" if c.expected => false,
        "new" => !loopback && if c.proto == "t" { cfg.new_tcp } else { cfg.new_udp },
        "broadened" => !c.expected && cfg.broadened,
        "gone" => (cfg.gone && !loopback) || (c.required && cfg.required_gone),
        _ => false,
    };
    if !wanted {
        c.delivery = "record".into();
        return;
    }
    if !cfg.enabled {
        c.delivery = "off".into();
        return;
    }
    let mark = format!("{}|{}|{}", c.node, c.kind, c.key);
    if notified.get(&mark).is_some_and(|t| c.at - t < i64::from(cfg.cooldown_hours) * 3_600) {
        c.delivery = "suppressed".into();
        return;
    }
    notified.insert(mark, c.at);
    c.delivery = "pending".into();
}

// ---- storage ----

pub(crate) fn load(raw: Option<&String>) -> NodeState {
    raw.and_then(|r| serde_json::from_str(r).ok()).unwrap_or_default()
}

fn store(st: &NodeState) -> String {
    serde_json::to_string(st).expect("exposure state serializes")
}

static LOG_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Writes change rows, and queues the ones to notify.
fn record(app: &App, changes: &[Change]) -> anyhow::Result<()> {
    if changes.is_empty() {
        return Ok(());
    }
    let mut outbox = Vec::new();
    for c in changes {
        let n = LOG_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 1_000_000;
        let k = format!("{LOG_PREFIX}{:012}-{}-{n:06}", c.at.max(0), c.node);
        app.db.set(&k, &serde_json::to_string(c).expect("a change serializes"))?;
        if c.delivery == "pending" {
            outbox.push(k);
        }
    }
    if !outbox.is_empty() {
        let mut list: Vec<String> =
            app.db.get(OUTBOX_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
        list.extend(outbox);
        if list.len() > MAX_OUTBOX {
            let over = list.len() - MAX_OUTBOX;
            warn!("exposure notification queue is full; the {over} oldest stay recorded but are not sent");
            list.drain(..over);
        }
        app.db.set(OUTBOX_KEY, &serde_json::to_string(&list).expect("keys serialize"))?;
    }
    Ok(())
}

/// The hello's part: whether this agent can collect, and whether its
/// administrator switched collection on. A change is recorded.
pub fn hello(app: &App, node: i64, facts: &Value) {
    let supported = facts
        .get("features")
        .and_then(Value::as_array)
        .is_some_and(|f| f.iter().any(|x| x.as_str() == Some("exposure.v1")));
    let enabled = supported && facts.get("exposure").and_then(Value::as_str) == Some("on");
    let edition = facts
        .get("edition")
        .and_then(Value::as_str)
        .and_then(|e| plain(e, 32))
        .filter(|e| e.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .unwrap_or_default();
    let now = Utc::now().timestamp();
    let result = app.db.edit_node_records(node, &[NODE_PREFIX], |rows| {
        let mut st = load(rows[0].as_ref());
        if st.supported == supported && st.enabled == enabled && st.edition == edition && rows[0].is_some() {
            return Vec::new();
        }
        let mut changes = Vec::new();
        // Enhanced fork (Phase 11.1): the node's agent replaced by an edition
        // without collection (the official agent), or back. Recorded like a
        // switch off or on; what was seen and the baseline are kept, and
        // nothing is taken as closed, since nothing more is collected.
        if rows[0].is_some() && st.supported != supported && (st.enabled || enabled) {
            let (kind, detail) = if supported {
                ("enabled", "the node runs an agent with exposure collection again; collection switched on there")
            } else {
                (
                    "disabled",
                    "the node now runs an agent without exposure collection; what was seen is kept, nothing is taken as closed",
                )
            };
            changes.push(Change {
                at: now,
                node,
                kind: kind.into(),
                detail: detail.into(),
                delivery: "record".into(),
                ..Change::default()
            });
        }
        if st.supported && supported && st.enabled != enabled {
            let kind = if enabled { "enabled" } else { "disabled" };
            let detail = if enabled {
                "collection switched on by the node's administrator"
            } else {
                "collection switched off on the node; what was seen is kept, nothing is taken as closed"
            };
            changes.push(Change {
                at: now,
                node,
                kind: kind.into(),
                detail: detail.into(),
                delivery: "record".into(),
                ..Change::default()
            });
        }
        st.supported = supported;
        st.enabled = enabled;
        st.edition = edition;
        st.hello_at = now;
        rows[0] = Some(store(&st));
        changes
    });
    match result {
        Ok(Some(changes)) => {
            if let Err(e) = record(app, &changes) {
                warn!("node {node}: recording an exposure change failed: {e:#}");
            }
        }
        Ok(None) => {}
        Err(e) => warn!("node {node}: storing its exposure capability failed: {e:#}"),
    }
}

/// An `exposure.snapshot` (`full`) or `exposure.fresh` from `node`. Returns
/// whether the agent should be asked for a full snapshot.
pub fn receive(app: &App, node: i64, params: &str, full: bool, now: i64) -> anyhow::Result<bool> {
    let obs = parse(params, full).map_err(anyhow::Error::msg)?;
    let cfg = config(app);
    let outcome = app.db.edit_node_records(node, &[NODE_PREFIX], |rows| {
        let mut st = load(rows[0].as_ref());
        let mut out = apply(&mut st, obs, node, now);
        st.notified.retain(|_, t| now - *t < i64::from(cfg.cooldown_hours) * 3_600);
        for c in &mut out.changes {
            decide(c, &cfg, &mut st.notified);
        }
        rows[0] = Some(store(&st));
        out
    })?;
    let Some(out) = outcome else { return Ok(false) };
    if let Some(why) = out.ignored {
        tracing::debug!("node {node}: exposure message ignored: {why}");
    }
    record(app, &out.changes)?;
    if !out.changes.is_empty() {
        info!("node {node}: {} exposure changes", out.changes.len());
    }
    Ok(out.resync)
}

/// The frame asking an agent for a full snapshot.
pub fn resync_message() -> String {
    json!({"method": "exposure.resync", "params": {"v": VERSION}}).to_string()
}

// ---- notifications ----

fn clock(app: &App, t: i64) -> String {
    let zone = app.db.hub_zone();
    zone.local(DateTime::<Utc>::from_timestamp(t, 0).unwrap_or_default()).format("%m-%d %H:%M").to_string()
}

fn proto_name(p: &str) -> &'static str {
    if p == "t" {
        "TCP"
    } else {
        "UDP"
    }
}

fn class_name(c: &str) -> &'static str {
    match c {
        "wildcard" => "所有地址",
        "loopback" => "仅本机",
        "link_local" => "链路本地",
        "private" => "内网地址",
        "overlay" => "组网地址",
        "public" => "公网地址",
        _ => "其他地址",
    }
}

fn endpoint_text(c: &Change) -> String {
    let addr = if c.addr.contains(':') { format!("[{}]", c.addr) } else { c.addr.clone() };
    format!("{} {addr}:{}（{}）", proto_name(&c.proto), c.port, class_name(&c.class))
}

/// One line per change, as the message and the panel describe it.
pub fn describe(c: &Change) -> String {
    match c.kind.as_str() {
        "new" => format!("新监听 {}，不在预期基线中", endpoint_text(c)),
        "returned" => format!("基线内端点重新出现 {}", endpoint_text(c)),
        "new_loopback" => format!("新的仅本机监听 {}", endpoint_text(c)),
        "broadened" => format!("绑定范围扩大 {}，此前为 {}", endpoint_text(c), c.before.join("、")),
        "rebound" => format!("绑定地址变化 {}，此前为 {}", endpoint_text(c), c.before.join("、")),
        "gone" if c.required => format!("必需端点消失 {}", endpoint_text(c)),
        "gone" => format!("端点消失 {}", endpoint_text(c)),
        "initial" => "首次完整采集，已记为待审核基线".into(),
        "scope_changed" => "网络命名空间变化，重新开始跟踪".into(),
        "enabled" => "节点管理员开启了采集".into(),
        "disabled" => "节点管理员关闭了采集；已有记录保留，不视为端口关闭".into(),
        "accepted" => format!("管理员接受为预期 {}", endpoint_text(c)),
        "removed" => format!("管理员移出基线 {}", endpoint_text(c)),
        "required" => format!("管理员标记为必需 {}", endpoint_text(c)),
        "not_required" => format!("管理员取消必需 {}", endpoint_text(c)),
        other => other.to_owned(),
    }
}

/// The note for one channel: every change, grouped by node, cut to fit.
fn note_for(app: &App, changes: &[(String, Change)], names: &BTreeMap<i64, String>, b: Budget) -> Note {
    let mut lines = Vec::new();
    let mut by_node: BTreeMap<i64, Vec<&Change>> = BTreeMap::new();
    for (_, c) in changes {
        by_node.entry(c.node).or_default().push(c);
    }
    for (node, list) in &by_node {
        let name = names.get(node).cloned().unwrap_or_else(|| format!("节点 {node}"));
        lines.push(format!("【{name}】"));
        for c in list {
            lines.push(format!("• {}", describe(c)));
            lines.push(if c.kind == "gone" {
                format!("  {} 连续第 {} 次完整采集未看到", clock(app, c.at), c.seen)
            } else if c.first > 0 && c.first < c.at {
                format!(
                    "  首次看到 {}，{} 第 {} 次独立采集确认",
                    clock(app, c.first),
                    clock(app, c.at),
                    c.seen
                )
            } else {
                format!("  {} 经 {} 次独立采集确认", clock(app, c.at), c.seen.max(2))
            });
        }
    }
    lines.push(String::new());
    lines.push("说明：以上是节点本机的监听观测，不代表公网可达；未监听也不代表无法访问。请在面板「暴露面监控」确认，或接受为预期端点。".into());
    let mut text = String::new();
    let room = match b {
        Budget::Bytes(n) | Budget::Utf16(n) => n.saturating_sub(60),
    };
    let size = |s: &str| match b {
        Budget::Bytes(_) => s.len(),
        Budget::Utf16(_) => s.encode_utf16().count(),
    };
    for (i, l) in lines.iter().enumerate() {
        if size(&text) + size(l) + 1 > room {
            text.push_str(&format!("……另有 {} 行，见面板「暴露面监控」", lines.len() - i));
            break;
        }
        text.push_str(l);
        text.push('\n');
    }
    Note {
        event: "exposure",
        node: String::new(),
        title: format!("🔎 暴露面变化 {} 项", changes.len()),
        message: text.trim_end().to_owned(),
        ..Default::default()
    }
}

/// Sends what the outbox holds, one message per selected channel, with the
/// one automatic retry of Phase 10 for a definite failure.
async fn send_outbox(app: &App) {
    let keys: Vec<String> =
        app.db.get(OUTBOX_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    if keys.is_empty() {
        return;
    }
    // Taken off first, so a crash while sending loses a notice rather than
    // repeating it.
    if let Err(e) = app.db.set(OUTBOX_KEY, "[]") {
        warn!("clearing the exposure outbox failed: {e:#}");
        return;
    }
    let mut changes: Vec<(String, Change)> = keys
        .into_iter()
        .filter_map(|k| Some((k.clone(), serde_json::from_str::<Change>(&app.db.get(&k)?).ok()?)))
        .filter(|(_, c)| c.delivery == "pending")
        .collect();
    if changes.is_empty() {
        return;
    }
    let names: BTreeMap<i64, String> =
        app.db.nodes().map(|n| n.into_iter().map(|n| (n.id, n.name)).collect()).unwrap_or_default();
    let routes = crate::inspect::config(app);
    let mut notes = Vec::new();
    for id in &config(app).channels {
        notes.push((id.clone(), note_for(app, &changes, &names, budget(id))));
    }
    let mut records: Vec<DeliveryRecord> = if notes.is_empty() {
        Vec::new()
    } else {
        deliver_to(app, &notes).await.into_iter().map(Into::into).collect()
    };
    let now = Utc::now().timestamp();
    let mut queue = Vec::new();
    for d in records.iter_mut().filter(|d| !d.ok && d.definite && routes.retry) {
        d.retry_at = Some(now + RETRY_AFTER);
        let note = &notes.iter().find(|(id, _)| *id == d.id).expect("sent").1;
        queue.push(Retry {
            due: now + RETRY_AFTER,
            channel: d.id.clone(),
            routes: vec!["exposure".into()],
            report: None,
            events: changes.iter().map(|(k, _)| k.clone()).collect(),
            event: "exposure".into(),
            title: note.title.clone(),
            message: note.message.clone(),
        });
    }
    for (k, c) in &mut changes {
        c.deliveries = records.clone();
        c.delivery = status_of(&c.deliveries).into();
        if let Err(e) = app.db.set(k, &serde_json::to_string(c).expect("a change serializes")) {
            warn!("recording an exposure delivery failed: {e:#}");
        }
    }
    enqueue(app, queue);
    info!("exposure: {} changes notified", changes.len());
}

/// Records the Phase 10 retry's outcome on an exposure change row.
pub fn settle(app: &App, key: &str, channel: &str, outcome: &RetryOutcome) {
    let Some(mut c) = app.db.get(key).and_then(|v| serde_json::from_str::<Change>(&v).ok()) else { return };
    crate::inspect::settle(&mut c.deliveries, channel, outcome);
    c.delivery = status_of(&c.deliveries).into();
    if let Err(e) = app.db.set(key, &serde_json::to_string(&c).expect("a change serializes")) {
        warn!("recording an exposure retry failed: {e:#}");
    }
}

/// Drops history past its retention or beyond [`MAX_LOG`], and rows of
/// deleted nodes.
fn prune(app: &App) {
    let cfg = config(app);
    let now = Utc::now().timestamp();
    let Ok(rows) = app.db.prefixed(LOG_PREFIX) else { return };
    let live: BTreeSet<i64> =
        app.db.nodes().map(|n| n.into_iter().map(|n| n.id).collect()).unwrap_or_default();
    let n = rows.len();
    let mut drop = Vec::new();
    for (i, (k, _)) in rows.into_iter().enumerate() {
        let mut parts = k[LOG_PREFIX.len()..].split('-');
        let ts: i64 = parts.next().and_then(|t| t.parse().ok()).unwrap_or(0);
        let node: i64 = parts.next().and_then(|t| t.parse().ok()).unwrap_or(0);
        if now - ts > i64::from(cfg.retention_days) * 86_400 || i + MAX_LOG < n || !live.contains(&node) {
            drop.push(k);
        }
    }
    if !drop.is_empty() {
        if let Err(e) = app.db.forget_keys(&drop) {
            warn!("pruning exposure history failed: {e:#}");
        }
    }
    if let Err(e) = app.db.sweep_node_records(NODE_PREFIX) {
        warn!("sweeping exposure records failed: {e:#}");
    }
}

/// Every minute: notifications due; every hour: pruning.
pub async fn run(app: Shared) {
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
    let mut n = 0u64;
    loop {
        tick.tick().await;
        send_outbox(&app).await;
        if n.is_multiple_of(60) {
            tokio::task::block_in_place(|| prune(&app));
        }
        n += 1;
    }
}

// ---- the panel ----

/// The state the panel shows for a node, derived at read time.
pub fn state_of(st: &NodeState, online: bool, now: i64) -> &'static str {
    if !st.supported {
        "unsupported"
    } else if !st.enabled {
        "disabled"
    } else if !online {
        "offline"
    } else if st.received == 0 {
        "waiting"
    } else if now - st.at > STALE_AFTER {
        "stale"
    } else {
        match st.status.as_str() {
            "ok" => "ok",
            "partial" => "partial",
            "denied" => "denied",
            "unsupported" => "collector_unsupported",
            "scope_unknown" => "scope_unknown",
            _ => "failed",
        }
    }
}

fn online_set(app: &App) -> BTreeSet<i64> {
    app.agents.read().unwrap_or_else(|e| e.into_inner()).keys().copied().collect()
}

/// The IP family of a canonical address: the socket's family as observed,
/// never a statement about which protocol reaches it (an IPv6 wildcard
/// socket may accept IPv4 too, depending on the system).
pub fn family(ip: IpAddr) -> &'static str {
    if ip.is_ipv4() {
        "ipv4"
    } else {
        "ipv6"
    }
}

/// A confirmed endpoint outside the baseline, not loopback: what needs a look.
fn unexpected(st: &NodeState, e: &Endpoint) -> bool {
    let k = e.key();
    !st.baseline.contains_key(&k) && st.confirmed.contains_key(&k) && class(e.ip()) != "loopback"
}

pub(crate) fn summary(st: &NodeState) -> Value {
    let current: BTreeSet<String> = st.endpoints.iter().map(Endpoint::key).collect();
    // `unexpected` keeps its custom.8 meaning (ephemeral-range UDP left out)
    // for the AI layer and scripts; `unexpected_ephemeral` adds the
    // ephemeral-range UDP bindings that stayed through four collections, and
    // `attention` is the two together, which the panel shows (exposure UX v2).
    let unexpected_n = st.endpoints.iter().filter(|e| !e.eph && unexpected(st, e)).count();
    let unexpected_eph = st.endpoints.iter().filter(|e| e.eph && unexpected(st, e)).count();
    let missing_required = st.baseline.iter().filter(|(k, b)| b.required && !current.contains(*k)).count();
    json!({
        "current": st.endpoints.len(),
        "unexpected": unexpected_n,
        "unexpected_ephemeral": unexpected_eph,
        "attention": unexpected_n + unexpected_eph,
        "pending": st.pending.len(),
        "missing": st.missing.len(),
        "baseline": st.baseline.len(),
        "missing_required": missing_required,
    })
}

/// `GET /api/exposure`: every node's collector state and counts.
pub async fn overview(_: Admin, State(app): State<Shared>) -> Response {
    let nodes = match app.db.nodes() {
        Ok(n) => n,
        Err(e) => return fail(e),
    };
    let rows: BTreeMap<i64, NodeState> = match app.db.node_records(NODE_PREFIX) {
        Ok(r) => r.into_iter().map(|(id, raw)| (id, load(Some(&raw)))).collect(),
        Err(e) => return fail(e),
    };
    let online = online_set(&app);
    let now = Utc::now().timestamp();
    let list: Vec<Value> = nodes
        .iter()
        .map(|n| {
            let st = rows.get(&n.id).cloned().unwrap_or_default();
            json!({
                "id": n.id,
                "name": n.name,
                "group": n.group,
                "os": n.os,
                "agent_version": n.agent_version,
                "online": online.contains(&n.id),
                "known": rows.contains_key(&n.id),
                "edition": st.edition,
                "supported": st.supported,
                "enabled": st.enabled,
                "state": state_of(&st, online.contains(&n.id), now),
                "at": st.at,
                "received": st.received,
                "status": st.status,
                "reason": st.reason,
                "reviewed": st.reviewed,
                "initialized": st.initialized,
                "counts": summary(&st),
            })
        })
        .collect();
    Json(json!({ "nodes": list, "config": config(&app), "view": view_prefs(&app), "now": now, "stale_after": STALE_AFTER }))
        .into_response()
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    #[serde(default)]
    node: Option<i64>,
    #[serde(default)]
    limit: Option<usize>,
}

fn history(app: &App, node: Option<i64>, limit: usize) -> anyhow::Result<Vec<Value>> {
    let rows = app.db.prefixed(LOG_PREFIX)?;
    let mut out = Vec::new();
    for (k, raw) in rows.into_iter().rev() {
        if let Some(id) = node {
            if !k[LOG_PREFIX.len()..].split('-').nth(1).is_some_and(|n| n == id.to_string()) {
                continue;
            }
        }
        let Ok(c) = serde_json::from_str::<Change>(&raw) else { continue };
        out.push(json!({ "key": k, "change": c, "text": describe(&c) }));
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

/// `GET /api/exposure/history?node=&limit=`: newest first.
pub async fn history_route(_: Admin, State(app): State<Shared>, Query(q): Query<HistoryQuery>) -> Response {
    match history(&app, q.node, q.limit.unwrap_or(200).clamp(1, 1000)) {
        Ok(list) => Json(json!({ "history": list })).into_response(),
        Err(e) => fail(e),
    }
}

/// `GET /api/exposure/{id}`: one node's view, baseline and history.
pub async fn node(_: Admin, State(app): State<Shared>, Path(id): Path<i64>) -> Response {
    let n = match app.db.node(id) {
        Ok(Some(n)) => n,
        Ok(None) => return answer(StatusCode::NOT_FOUND, "节点不存在，可能已被删除"),
        Err(e) => return fail(e),
    };
    let st = match app.db.lookup(&format!("{NODE_PREFIX}{id}")) {
        Ok(raw) => load(raw.as_ref()),
        Err(e) => return fail(e),
    };
    let online = online_set(&app).contains(&id);
    let now = Utc::now().timestamp();
    let need = |e: &Endpoint| if e.eph { NEED_EPHEMERAL } else { NEED };
    let sys = ident::System::of(&n.os);
    let endpoints: Vec<Value> = st
        .endpoints
        .iter()
        .map(|e| {
            let k = e.key();
            let b = st.baseline.get(&k);
            json!({
                "key": k, "proto": e.p, "addr": e.a, "port": e.port, "sockets": e.n, "eph": e.eph,
                "class": class(e.ip()), "family": family(e.ip()),
                "service": ident::identify(sys, &e.p, e.ip(), e.port),
                "expected": b.is_some(), "required": b.is_some_and(|b| b.required),
                "confirmed": st.confirmed.contains_key(&k),
                "streak": st.pending.get(&k).map_or(0, |t| t.streak), "need": need(e),
            })
        })
        .collect();
    let current: BTreeSet<String> = st.endpoints.iter().map(Endpoint::key).collect();
    let baseline: Vec<Value> = st
        .baseline
        .iter()
        .map(|(k, b)| {
            let (p, a, port) = split_key(k);
            json!({
                "key": k, "proto": p, "addr": a.to_string(), "port": port, "class": class(a),
                "family": family(a), "service": ident::identify(sys, &p, a, port),
                "note": b.note, "required": b.required, "since": b.since, "by": b.by,
                "present": current.contains(k), "confirmed": st.confirmed.contains_key(k),
                "missing": st.missing.get(k).copied().unwrap_or(0),
            })
        })
        .collect();
    let hist = match history(&app, Some(id), 300) {
        Ok(h) => h,
        Err(e) => return fail(e),
    };
    Json(json!({
        "node": { "id": n.id, "name": n.name, "os": n.os, "kernel": n.kernel, "agent_version": n.agent_version, "online": online },
        "state": state_of(&st, online, now),
        "collector": {
            "edition": st.edition, "supported": st.supported, "enabled": st.enabled,
            "run": st.run, "seq": st.seq, "at": st.at, "received": st.received, "status": st.status,
            "reason": st.reason, "scope": st.scope, "check": st.check, "sources": st.sources,
            "truncated": st.truncated, "rows": st.rows, "cost_us": st.cost_us, "eph": st.eph,
            "collections": st.collections, "initialized": st.initialized,
        },
        "reviewed": st.reviewed,
        "rev": revision(&st),
        "counts": summary(&st),
        "endpoints": endpoints,
        "baseline": baseline,
        "pending_gone": st.missing,
        "history": hist,
        "now": now,
        "stale_after": STALE_AFTER,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct BaselineEdit {
    /// Endpoint keys to accept as expected.
    pub add: Vec<String>,
    /// Keys to take out of the baseline.
    pub remove: Vec<String>,
    /// Keys to mark required (true) or not (false).
    pub required: BTreeMap<String, bool>,
    /// Keys and their notes.
    pub notes: BTreeMap<String, String>,
    /// Marks the initial baseline as reviewed.
    pub reviewed: Option<bool>,
    /// Enhanced fork (exposure UX v2): the baseline revision the edit was
    /// made against (`rev` of `GET /api/exposure/{id}`). When given and the
    /// baseline changed since, nothing is applied (409): a batch chosen on a
    /// stale page never lands half on a different baseline.
    pub if_rev: Option<String>,
}

/// A short digest of the baseline and its review mark: what a batch edit
/// was chosen against.
pub fn revision(st: &NodeState) -> String {
    use sha2::{Digest, Sha256};
    let text = serde_json::to_string(&(&st.baseline, st.reviewed)).expect("a baseline serializes");
    hex::encode(&Sha256::digest(text.as_bytes())[..8])
}

/// Applies an administrator's baseline edit; returns the changes to record.
pub fn edit_baseline(
    st: &mut NodeState,
    e: &BaselineEdit,
    node: i64,
    now: i64,
) -> Result<Vec<Change>, String> {
    let canon = |k: &str| parse_key(k).map(|(p, a, port)| key(&p, a, port)).ok_or("端点格式不对".to_owned());
    if e.add.len() + e.remove.len() + e.required.len() + e.notes.len() > 2 * MAX_BASELINE {
        return Err("一次修改的端点太多".into());
    }
    let mut out = Vec::new();
    for k in &e.add {
        let k = canon(k)?;
        if !st.baseline.contains_key(&k) {
            if st.baseline.len() >= MAX_BASELINE {
                return Err(format!("基线最多 {MAX_BASELINE} 个端点"));
            }
            st.baseline.insert(k.clone(), Expect { since: now, by: "admin".into(), ..Expect::default() });
            out.push(Change::of_key("accepted", &k, now, node, st));
        }
    }
    for k in &e.remove {
        let k = canon(k)?;
        if st.baseline.remove(&k).is_some() {
            out.push(Change::of_key("removed", &k, now, node, st));
        }
    }
    for (k, req) in &e.required {
        let k = canon(k)?;
        let Some(b) = st.baseline.get_mut(&k) else {
            return Err("只能把基线内的端点标为必需".into());
        };
        if b.required != *req {
            b.required = *req;
            out.push(Change::of_key(if *req { "required" } else { "not_required" }, &k, now, node, st));
        }
    }
    for (k, note) in &e.notes {
        let k = canon(k)?;
        let mut note = note.clone();
        crate::assets::text(&mut note, 60, false, "端点备注")?;
        // A note for an endpoint that is not (or no longer) in the baseline
        // refuses the whole edit instead of being dropped silently.
        let Some(b) = st.baseline.get_mut(&k) else {
            return Err("只能给基线内的端点写备注".into());
        };
        b.note = note;
    }
    if let Some(r) = e.reviewed {
        st.reviewed = r;
    }
    for c in &mut out {
        c.delivery = "record".into();
    }
    Ok(out)
}

/// `POST /api/exposure/{id}/baseline`.
pub async fn baseline(
    _: Admin,
    State(app): State<Shared>,
    Path(id): Path<i64>,
    body: Result<Json<BaselineEdit>, JsonRejection>,
) -> Response {
    let Ok(Json(edit)) = body else { return answer(StatusCode::BAD_REQUEST, "基线修改格式不对") };
    let now = Utc::now().timestamp();
    let result = app.db.edit_node_records(id, &[NODE_PREFIX], |rows| {
        let mut st = load(rows[0].as_ref());
        if edit.if_rev.as_ref().is_some_and(|r| *r != revision(&st)) {
            return Err((
                StatusCode::CONFLICT,
                "基线已在别处修改，本次没有应用任何更改；请刷新后重新选择".to_owned(),
            ));
        }
        let r = edit_baseline(&mut st, &edit, id, now).map_err(|m| (StatusCode::BAD_REQUEST, m));
        if r.is_ok() {
            rows[0] = Some(store(&st));
        }
        r.map(|c| (c, revision(&st)))
    });
    match result {
        Ok(Some(Ok((changes, rev)))) => {
            if let Err(e) = record(&app, &changes) {
                return fail(e);
            }
            let mut applied: BTreeMap<&str, usize> = BTreeMap::new();
            for c in &changes {
                *applied.entry(c.kind.as_str()).or_default() += 1;
            }
            Json(json!({ "ok": true, "changes": changes.len(), "applied": applied, "notes": edit.notes.len(), "rev": rev }))
                .into_response()
        }
        Ok(Some(Err((status, message)))) => answer(status, message),
        Ok(None) => answer(StatusCode::NOT_FOUND, "节点不存在，可能已被删除"),
        Err(e) => fail(e),
    }
}

/// `PUT /api/exposure/config`.
pub async fn put_config(
    _: Admin,
    State(app): State<Shared>,
    body: Result<Json<Config>, JsonRejection>,
) -> Response {
    let Ok(Json(c)) = body else { return answer(StatusCode::BAD_REQUEST, "设置格式不对") };
    if let Err(message) = c.check() {
        return answer(StatusCode::BAD_REQUEST, message);
    }
    match app.db.set(CONFIG_KEY, &serde_json::to_string(&c).expect("config serializes")) {
        Ok(()) => Json(json!({ "ok": true, "config": c })).into_response(),
        Err(e) => fail(e),
    }
}

#[derive(Deserialize)]
pub struct TimelineQuery {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    /// Fold repetitive changes (default: the `aggregate_history` preference).
    #[serde(default)]
    fold: Option<bool>,
}

/// `GET /api/exposure/{id}/timeline?cursor=&limit=&fold=`: one page of the
/// node's history, newest first, folded for reading (exposure UX v2).
pub async fn timeline_route(
    _: Admin,
    State(app): State<Shared>,
    Path(id): Path<i64>,
    Query(q): Query<TimelineQuery>,
) -> Response {
    let fold = q.fold.unwrap_or_else(|| view_prefs(&app).aggregate_history);
    match timeline::read(&app, id, q.cursor.as_deref(), q.limit.unwrap_or(300), fold) {
        Ok(v) => Json(v).into_response(),
        Err(e) => fail(e),
    }
}

/// `PUT /api/exposure/view`: the display preferences.
pub async fn put_view(
    _: Admin,
    State(app): State<Shared>,
    body: Result<Json<ViewPrefs>, JsonRejection>,
) -> Response {
    let Ok(Json(v)) = body else { return answer(StatusCode::BAD_REQUEST, "设置格式不对") };
    match app.db.set(VIEW_KEY, &serde_json::to_string(&v).expect("prefs serialize")) {
        Ok(()) => Json(json!({ "ok": true, "view": v })).into_response(),
        Err(e) => fail(e),
    }
}

pub mod ident;
pub mod timeline;

#[cfg(test)]
mod tests;
