//! Enhanced fork (Phase 12): the AI access log, per-credential counters and
//! security notices.
//!
//! Requests are recorded in memory and written once a minute, one
//! transaction, to day rows `ai:audit:YYYYMMDD` (at most [`DAY_MAX`] events
//! each, the rest counted). No header, token or free text is recorded: the
//! arguments are the enumerated fields only.
//!
//! Security notices go through the existing notification channels, and are
//! bounded twice (custom/AI.md, "安全通知"):
//! - **deduplicated**: one notice per kind and credential (or address) per
//!   [`DEDUP_SECS`]; repeats inside the window are counted, and the count
//!   rides on the next notice that is sent;
//! - **rate-limited**: at most [`NOTICES_PER_HOUR`] notices per rolling
//!   hour across every kind, the rest counted the same way.
//!
//! A flood of revoked-token requests therefore sends one notice, then one
//! summary when the window ends, never a notice per request.

use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::notify::{self, Note};
use crate::App;

pub const AUDIT_PREFIX: &str = "ai:audit:";
pub const STATS_KEY: &str = "ai:stats";
/// Events kept in memory for the panel and awaiting the flush.
const RING: usize = 2_000;
/// Events stored per day row.
pub const DAY_MAX: usize = 2_000;
pub const DEDUP_SECS: i64 = 6 * 3_600;
pub const NOTICES_PER_HOUR: usize = 6;

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Event {
    pub at: i64,
    /// Credential id, empty for an unknown token.
    pub cred: String,
    pub name: String,
    /// `api` | `mcp`
    pub proto: String,
    /// The route template or the tool name.
    pub op: String,
    /// Enumerated arguments only: `range=7d node=3`.
    pub args: String,
    pub nodes: u32,
    pub status: u16,
    /// Why it was refused: `unknown_token` | `revoked` | `expired` | `void` |
    /// `rotated` | `scope` | `protocol` | `reach` | `rate` | `busy` |
    /// `timeout` | `disabled` | `lockout` | `bad_request` | `too_large` |
    /// `origin` | `host`; empty when served.
    pub reason: String,
    pub bytes: u64,
    pub ms: u64,
    /// The TCP peer, as the AI listener saw it.
    pub ip: String,
    /// How many identical refusals this line stands for (unknown tokens are
    /// aggregated per address and minute).
    pub count: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct CredStats {
    pub requests: u64,
    pub refused: u64,
    pub bytes: u64,
    pub last_at: i64,
    pub last_ip: String,
    pub last_op: String,
}

#[derive(Default)]
pub struct Audit {
    pub ring: VecDeque<Event>,
    unflushed: Vec<Event>,
    /// Unknown-token, lockout and rate refusals by (`reason|address|credential|name`, minute).
    unknown: BTreeMap<(String, i64), u32>,
    pub stats: BTreeMap<String, CredStats>,
    stats_dirty: bool,
    /// Today's served and refused, for the panel's header.
    pub today: (String, u64, u64, u64),
}

impl Audit {
    pub fn record(&mut self, e: Event, day: &str) {
        if self.today.0 != day {
            self.today = (day.to_owned(), 0, 0, 0);
        }
        if e.reason.is_empty() {
            self.today.1 += 1;
        } else if e.reason == "rate" {
            self.today.3 += 1;
        } else {
            self.today.2 += 1;
        }
        if !e.cred.is_empty() {
            let s = self.stats.entry(e.cred.clone()).or_default();
            if e.reason.is_empty() {
                s.requests += 1;
                s.bytes += e.bytes;
                s.last_at = e.at;
                s.last_ip = e.ip.clone();
                s.last_op = e.op.clone();
            } else {
                s.refused += 1;
            }
            self.stats_dirty = true;
        }
        // Floods are folded into one line per address (and credential) and
        // minute, so a client hammering past its limit cannot fill the log.
        if matches!(e.reason.as_str(), "unknown_token" | "lockout" | "rate") {
            *self
                .unknown
                .entry((format!("{}|{}|{}|{}", e.reason, e.ip, e.cred, e.name), e.at / 60))
                .or_default() += 1;
            return;
        }
        self.push(e);
    }

    fn push(&mut self, e: Event) {
        if self.ring.len() >= RING {
            self.ring.pop_front();
        }
        self.ring.push_back(e.clone());
        if self.unflushed.len() < RING * 4 {
            self.unflushed.push(e);
        }
    }

    /// Folds the unknown-token counts of minutes before `now`'s into one line
    /// each.
    fn fold_unknown(&mut self, now: i64) {
        let done: Vec<(String, i64)> = self.unknown.keys().filter(|(_, m)| *m < now / 60).cloned().collect();
        for k in done {
            if let Some(n) = self.unknown.remove(&k) {
                let mut parts = k.0.splitn(4, '|');
                let mut next = || parts.next().unwrap_or("").to_owned();
                let (reason, ip, cred, name) = (next(), next(), next(), next());
                self.push(Event {
                    at: k.1 * 60,
                    cred,
                    name,
                    op: "*".into(),
                    status: if reason == "unknown_token" { 401 } else { 429 },
                    reason,
                    ip,
                    count: n,
                    ..Default::default()
                });
            }
        }
    }
}

pub fn day_of(app: &App, at: i64) -> String {
    let t = chrono::DateTime::<chrono::Utc>::from_timestamp(at, 0).unwrap_or_default();
    app.db.hub_zone().local(t).format("%Y%m%d").to_string()
}

pub fn record(app: &App, e: Event) {
    let day = day_of(app, e.at);
    app.ai.audit.lock().unwrap_or_else(|p| p.into_inner()).record(e, &day);
}

/// Writes what accumulated, in one transaction; then drops day rows past the
/// retention. Called once a minute and at shutdown.
pub fn flush(app: &App) {
    let now = chrono::Utc::now().timestamp();
    let (events, stats) = {
        let mut a = app.ai.audit.lock().unwrap_or_else(|p| p.into_inner());
        a.fold_unknown(now + 60);
        let events = std::mem::take(&mut a.unflushed);
        let stats = a.stats_dirty.then(|| a.stats.clone());
        a.stats_dirty = false;
        (events, stats)
    };
    if events.is_empty() && stats.is_none() {
        return;
    }
    let mut by_day: BTreeMap<String, Vec<Event>> = BTreeMap::new();
    for e in events {
        by_day.entry(day_of(app, e.at)).or_default().push(e);
    }
    let mut writes = Vec::new();
    for (day, mut list) in by_day {
        let key = format!("{AUDIT_PREFIX}{day}");
        let mut row: DayRow =
            app.db.get(&key).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
        let room = DAY_MAX.saturating_sub(row.events.len());
        if list.len() > room {
            row.dropped += (list.len() - room) as u64;
            list.truncate(room);
        }
        row.events.extend(list);
        if let Ok(v) = serde_json::to_string(&row) {
            writes.push((key, Some(v)));
        }
    }
    if let Some(s) = stats {
        if let Ok(v) = serde_json::to_string(&s) {
            writes.push((STATS_KEY.to_owned(), Some(v)));
        }
    }
    let keep = super::config(app).audit_days.clamp(1, 90);
    let oldest = day_of(app, now - keep * 86_400);
    if let Ok(rows) = app.db.prefixed(AUDIT_PREFIX) {
        for (k, _) in rows {
            if k.strip_prefix(AUDIT_PREFIX).is_some_and(|day| day < oldest.as_str()) {
                writes.push((k, None));
            }
        }
    }
    if let Err(e) = app.db.put_settings(&writes) {
        warn!("writing the AI access log failed: {e:#}");
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct DayRow {
    pub events: Vec<Event>,
    pub dropped: u64,
}

pub fn load_stats(app: &App) {
    let stats: BTreeMap<String, CredStats> =
        app.db.get(STATS_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    app.ai.audit.lock().unwrap_or_else(|p| p.into_inner()).stats = stats;
}

/// The newest events, from memory and the stored days, newest first.
pub fn recent(app: &App, limit: usize, cred: Option<&str>, refused: Option<bool>) -> Vec<Event> {
    let keep =
        |e: &Event| cred.is_none_or(|c| e.cred == c) && refused.is_none_or(|r| r != e.reason.is_empty());
    let mut out: Vec<Event> = Vec::new();
    {
        let a = app.ai.audit.lock().unwrap_or_else(|p| p.into_inner());
        // The ring holds the newest; the unflushed ones are in it too.
        out.extend(a.ring.iter().rev().filter(|e| keep(e)).take(limit).cloned());
    }
    if out.len() < limit {
        let oldest_in_ring = out.last().map_or(i64::MAX, |e| e.at);
        if let Ok(rows) = app.db.prefixed(AUDIT_PREFIX) {
            'days: for (_, v) in rows.into_iter().rev() {
                let Ok(row) = serde_json::from_str::<DayRow>(&v) else { continue };
                for e in row.events.into_iter().rev() {
                    if e.at < oldest_in_ring && keep(&e) {
                        out.push(e);
                        if out.len() >= limit {
                            break 'days;
                        }
                    }
                }
            }
        }
    }
    out
}

// ---- security notices ----

/// Pure bookkeeping for deduplication and the hourly ceiling, testable
/// without a clock.
#[derive(Default, Debug)]
pub struct Notices {
    /// When each key last went out.
    last: HashMap<String, i64>,
    /// Repeats folded into the next notice, by key.
    folded: HashMap<String, u32>,
    /// When the notices of the past hour went out.
    sent: VecDeque<i64>,
    /// Notices held back by the ceiling since the last that went out.
    held: u32,
}

/// What to do with one security event.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    /// Send, mentioning this many folded repeats of the same key and this
    /// many other events held back by the ceiling.
    Send {
        repeats: u32,
        held: u32,
    },
    Folded,
    Held,
}

impl Notices {
    pub fn decide(&mut self, key: &str, now: i64) -> Verdict {
        if self.last.get(key).is_some_and(|t| now - t < DEDUP_SECS) {
            *self.folded.entry(key.to_owned()).or_default() += 1;
            return Verdict::Folded;
        }
        while self.sent.front().is_some_and(|t| now - t >= 3_600) {
            self.sent.pop_front();
        }
        if self.sent.len() >= NOTICES_PER_HOUR {
            self.held += 1;
            return Verdict::Held;
        }
        self.sent.push_back(now);
        self.last.insert(key.to_owned(), now);
        self.last.retain(|_, t| now - *t < DEDUP_SECS);
        let repeats = self.folded.remove(key).unwrap_or(0);
        let held = std::mem::take(&mut self.held);
        Verdict::Send { repeats, held }
    }
}

/// Records a security event in the access log and, when its kind is
/// switched on, sends a notice within the bounds above.
///
/// Kinds: `dead_token` (a revoked, expired, voided or rotated-out credential
/// presented), `lockout` (an address locked out after failed tokens),
/// `switch` (the integration switched on or off), `invalidated` (every
/// credential voided).
pub fn security(app: &App, kind: &str, cred: &str, subject: &str, text: &str) {
    let cfg = super::config(app);
    let on = match kind {
        "dead_token" => cfg.notify.dead_token,
        "lockout" => cfg.notify.lockout,
        "switch" | "invalidated" => cfg.notify.switch,
        _ => false,
    };
    if !on || !notify::configured(app) {
        return;
    }
    let now = chrono::Utc::now().timestamp();
    let key = format!("{kind}|{cred}|{subject}");
    let verdict = app.ai.notices.lock().unwrap_or_else(|p| p.into_inner()).decide(&key, now);
    let Verdict::Send { repeats, held } = verdict else { return };
    let mut message = text.to_owned();
    if repeats > 0 {
        message.push_str(&format!("\n此前 6 小时内同类事件另有 {repeats} 次，已合并。"));
    }
    if held > 0 {
        message
            .push_str(&format!("\n另有 {held} 条安全事件因每小时上限未单独通知，详见 外部接入 → 访问日志。"));
    }
    notify::send(
        app,
        Note {
            event: "ai_security", title: "🛡 外部接入安全事件".into(), message, ..Default::default()
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_of_one_key_fold_into_the_next_notice() {
        let mut n = Notices::default();
        assert_eq!(n.decide("dead|c1", 0), Verdict::Send { repeats: 0, held: 0 });
        for t in 1..1_000 {
            assert_eq!(n.decide("dead|c1", t), Verdict::Folded);
        }
        assert_eq!(n.decide("dead|c1", DEDUP_SECS), Verdict::Send { repeats: 999, held: 0 });
    }

    #[test]
    fn the_hourly_ceiling_holds_across_keys_and_reports_what_it_held() {
        let mut n = Notices::default();
        for i in 0..NOTICES_PER_HOUR {
            assert!(matches!(n.decide(&format!("k{i}"), i as i64), Verdict::Send { .. }));
        }
        for i in 0..50 {
            assert_eq!(n.decide(&format!("x{i}"), 100 + i), Verdict::Held);
        }
        assert_eq!(n.decide("late", 3_600), Verdict::Send { repeats: 0, held: 50 });
    }

    #[test]
    fn a_flood_of_dead_token_requests_sends_at_most_one_notice_per_window() {
        let mut n = Notices::default();
        let sent =
            (0..86_400).filter(|t| matches!(n.decide("dead_token|c1|", *t), Verdict::Send { .. })).count();
        assert_eq!(sent as i64, 86_400 / DEDUP_SECS);
    }

    #[test]
    fn unknown_tokens_are_aggregated_per_address_and_minute() {
        let mut a = Audit::default();
        for i in 0..500 {
            a.record(
                Event {
                    at: 60 + i % 60,
                    reason: "unknown_token".into(),
                    ip: "1.2.3.4".into(),
                    ..Default::default()
                },
                "d",
            );
        }
        assert!(a.ring.is_empty());
        a.fold_unknown(200);
        assert_eq!(a.ring.len(), 1);
        assert_eq!(a.ring[0].count, 500);
    }
}
