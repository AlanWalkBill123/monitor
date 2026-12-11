//! Enhanced fork: network analysis (网络分析). Statistics over the TCP probe
//! results the hub already keeps, per probe target and node. See
//! `custom/NETWORK.md`.
//!
//! What a result is [agent `tcp_ping`]: the time to complete a TCP handshake
//! with the first of up to three resolved addresses that answers within 900 ms,
//! in ms, name resolution not included; -1 when none answers in time or the
//! name does not resolve; nothing at all when resolution alone overruns
//! 900 ms. Stored as:
//! - `ping_record`: every result, kept at most `DETAIL_DAYS`;
//! - `ping_hour`: per hour, exact `answered` and `lost` counts, the median of
//!   the answers and their minimum and maximum. No mean and no other
//!   percentile survive the fold.
//!
//! So each range is read at one resolution for every node: single results for
//! 24 h and 7 d (exact P50, mean, P95), hours for 30 and 90 d (exact counts,
//! extremes; the P50 is the answer-weighted median of hourly medians, an
//! approximation, and P95 and mean are unavailable). Failure rates are
//! recorded failures over recorded attempts at every resolution. Nothing here
//! sends a probe, changes one, or stores a second copy of the results.

use std::collections::{BTreeMap, HashMap};

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Datelike, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::api::{answer, fail, Admin};
use crate::db::{ProbeHour, DETAIL_DAYS};
use crate::zone::Zone;
use crate::{App, Shared};

/// Ranges in days, and whether each reads single results or hours.
const RANGES: [(&str, i64, bool); 4] =
    [("24h", 1, false), ("7d", 7, false), ("30d", 30, true), ("90d", 90, true)];

pub const CONFIG_KEY: &str = "network_config";
/// When each probe's target or interval last changed, as this build saw it.
pub const LOG_KEY: &str = "network_probe_log";
const LOG_PER_TASK: usize = 20;

#[derive(Deserialize)]
pub struct Query1 {
    #[serde(default)]
    task: Option<i64>,
    #[serde(default)]
    range: Option<String>,
}

// ---- configuration ----

/// The peak window and the thresholds the panel's verdicts use. The window is
/// whole hours in the hub's zone, `[peak_start, peak_end)`; a start after the
/// end crosses midnight.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub peak_start: u8,
    pub peak_end: u8,
    pub min_coverage: f64,
    pub min_samples: i64,
    pub min_period_samples: i64,
    pub fail_rate: f64,
    pub fail_min: i64,
    pub spread_ms: f64,
    pub spread_ratio: f64,
    pub degrade_ms: f64,
    pub degrade_ratio: f64,
    pub degrade_fail_pp: f64,
    pub shared_min_nodes: i64,
    /// A single result at least this many ms above the P50, and at least
    /// double it, is a spike.
    #[serde(default = "spike_ms")]
    pub spike_ms: f64,
    /// Spikes in at least this percentage of answers make the latency volatile.
    #[serde(default = "spike_share")]
    pub spike_share: f64,
}

fn spike_ms() -> f64 {
    50.0
}

fn spike_share() -> f64 {
    1.0
}

impl Default for Config {
    fn default() -> Self {
        Config {
            peak_start: 19,
            peak_end: 23,
            min_coverage: 60.0,
            min_samples: 100,
            min_period_samples: 30,
            fail_rate: 2.0,
            fail_min: 5,
            spread_ms: 20.0,
            spread_ratio: 50.0,
            degrade_ms: 15.0,
            degrade_ratio: 20.0,
            degrade_fail_pp: 2.0,
            shared_min_nodes: 3,
            spike_ms: spike_ms(),
            spike_share: spike_share(),
        }
    }
}

impl Config {
    fn validate(self) -> Result<Self, String> {
        if self.peak_start > 23 || self.peak_end > 24 || self.peak_start == self.peak_end % 24 {
            return Err("高峰时段的开始和结束要在 0–24 点之间，且不能相同".into());
        }
        for (name, v, max) in [
            ("最低覆盖率", self.min_coverage, 100.0),
            ("失败率阈值", self.fail_rate, 100.0),
            ("波动比例", self.spread_ratio, 1_000.0),
            ("劣化比例", self.degrade_ratio, 1_000.0),
            ("失败率增加", self.degrade_fail_pp, 100.0),
            ("波动毫秒", self.spread_ms, 10_000.0),
            ("劣化毫秒", self.degrade_ms, 10_000.0),
            ("尖峰毫秒", self.spike_ms, 10_000.0),
            ("尖峰比例", self.spike_share, 100.0),
        ] {
            if !(v.is_finite() && (0.0..=max).contains(&v)) {
                return Err(format!("{name}超出范围"));
            }
        }
        for (name, v) in [
            ("最少样本数", self.min_samples),
            ("时段最少样本数", self.min_period_samples),
            ("最少失败次数", self.fail_min),
            ("共同劣化节点数", self.shared_min_nodes),
        ] {
            if !(1..=1_000_000).contains(&v) {
                return Err(format!("{name}要在 1–1000000 之间"));
            }
        }
        Ok(self)
    }

    /// Whether local hour `h` is in the peak window.
    pub fn peak(&self, h: u32) -> bool {
        let (s, e) = (u32::from(self.peak_start), u32::from(self.peak_end) % 24);
        if s < e {
            (s..e).contains(&h)
        } else {
            h >= s || h < e
        }
    }
}

pub(crate) fn config(app: &App) -> Config {
    app.db.get(CONFIG_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

// ---- target identity and changes ----

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Change {
    pub at: i64,
    pub target: String,
    pub interval: i64,
    /// Found rather than saved through this build: the probe no longer matched
    /// its last entry, as after an edit made while rolled back to a build that
    /// keeps no log. Its time is when the mismatch was noticed, so results
    /// before it, which may belong to either target, are left out.
    #[serde(default)]
    pub detected: bool,
}

fn log(app: &App) -> BTreeMap<String, Vec<Change>> {
    app.db.get(LOG_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// The target and interval of probe `id` before a save, for [`saved`].
pub fn before_save(app: &App, id: i64) -> Option<(String, i64)> {
    if id <= 0 {
        return None;
    }
    app.db.ping_tasks().ok()?.into_iter().find(|t| t.id == id).map(|t| (t.target, t.interval))
}

/// Called once probe `id` is saved: a new probe, or one whose target or
/// interval changed, starts a new series from now. Results before that belong
/// to a different measurement and are left out of the analysis. Best effort:
/// a failure here never fails the save.
pub fn saved(app: &App, id: i64, before: Option<(String, i64)>, target: &str, interval: i64) {
    if before.as_ref().is_some_and(|(t, i)| t == target && *i == interval) {
        return;
    }
    let mut all = log(app);
    let entries = all.entry(id.to_string()).or_default();
    entries.push(Change { at: Utc::now().timestamp(), target: target.to_owned(), interval, detected: false });
    let len = entries.len();
    if len > LOG_PER_TASK {
        entries.drain(..len - LOG_PER_TASK);
    }
    // Drop entries of probes that no longer exist.
    if let Ok(tasks) = app.db.ping_tasks() {
        all.retain(|k, _| tasks.iter().any(|t| t.id.to_string() == *k));
    }
    if let Err(e) = app.db.set(LOG_KEY, &serde_json::to_string(&all).expect("a log serializes")) {
        tracing::warn!("recording a probe change failed: {e:#}");
    }
}

/// What a target string says about the address family: an IP literal fixes
/// it; a name may resolve to either, and differently on each node.
pub fn family(target: &str) -> &'static str {
    let host = match target.strip_prefix('[') {
        Some(rest) => return if rest.contains("]:") { "v6" } else { "name" },
        None => target.rsplit_once(':').map_or(target, |(h, _)| h),
    };
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        "v4"
    } else {
        "name"
    }
}

// ---- statistics ----

/// One slice's figures. Fields unavailable at the slice's resolution are None.
#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NetStats {
    pub attempts: i64,
    pub answered: i64,
    pub failed: i64,
    /// failed ÷ attempts, percent.
    pub fail_rate: Option<f64>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// Single results: the median. Hours: the answer-weighted median of the
    /// hourly medians, an approximation (`p50_exact` false).
    pub p50: Option<f64>,
    pub p50_exact: bool,
    /// Single results only.
    pub mean: Option<f64>,
    pub p95: Option<f64>,
    /// P95 − P50, single results only.
    pub spread: Option<f64>,
    /// Single results only: answers at least `spike_ms` above the P50 and at
    /// least double it. Intermittent slow connections too rare to move the P95.
    pub spikes: Option<i64>,
    /// Hours only: P95 of the hourly medians, weighted by answers. Not a P95
    /// of connections; how much the typical latency moved from hour to hour.
    pub hourly_p95: Option<f64>,
    /// Attempts the probe's interval implies over the slice's time.
    pub expected: Option<f64>,
    /// attempts ÷ expected, percent, capped at 100.
    pub coverage: Option<f64>,
    /// Minutes the node reported metrics in the slice: online time.
    pub online_minutes: i64,
    pub slice_minutes: i64,
    pub first: Option<i64>,
    pub last: Option<i64>,
}

/// The ordinary median, middle two averaged, as the latency chart takes it.
fn median(sorted: &[i64]) -> Option<f64> {
    let n = sorted.len();
    (n > 0).then(|| (sorted[(n - 1) / 2] + sorted[n / 2]) as f64 / 2.0)
}

/// Nearest-rank percentile of sorted values.
fn rank(sorted: &[i64], q: f64) -> Option<f64> {
    let n = sorted.len();
    (n > 0).then(|| sorted[((q * n as f64).ceil() as usize).clamp(1, n) - 1] as f64)
}

/// The answer-weighted q-quantile of hourly medians.
fn weighted(medians: &mut [(i64, i64)], q: f64) -> Option<f64> {
    let total: i64 = medians.iter().map(|m| m.1).sum();
    if total == 0 {
        return None;
    }
    medians.sort_unstable();
    let target = (q * total as f64).ceil().max(1.0) as i64;
    let mut seen = 0;
    medians
        .iter()
        .find(|m| {
            seen += m.1;
            seen >= target
        })
        .map(|m| m.0 as f64)
}

/// Accumulates one slice.
#[derive(Default)]
pub struct Slice {
    answers: Vec<i64>,
    medians: Vec<(i64, i64)>,
    failed: i64,
    min: Option<i64>,
    max: Option<i64>,
    first: Option<i64>,
    last: Option<i64>,
    hourly: bool,
}

impl Slice {
    fn seen(&mut self, ts: i64) {
        self.first = Some(self.first.map_or(ts, |f| f.min(ts)));
        self.last = Some(self.last.map_or(ts, |l| l.max(ts)));
    }

    pub fn result(&mut self, ts: i64, latency: i64) {
        self.seen(ts);
        if latency < 0 {
            self.failed += 1;
            return;
        }
        self.answers.push(latency);
        self.min = Some(self.min.map_or(latency, |m| m.min(latency)));
        self.max = Some(self.max.map_or(latency, |m| m.max(latency)));
    }

    pub fn hour(&mut self, h: &ProbeHour) {
        self.hourly = true;
        if h.answered + h.lost == 0 {
            return;
        }
        self.seen(h.ts);
        self.failed += h.lost;
        if let Some(m) = h.median {
            self.medians.push((m, h.answered));
        }
        if let Some(lo) = h.lo {
            self.min = Some(self.min.map_or(lo, |m| m.min(lo)));
        }
        if let Some(hi) = h.hi {
            self.max = Some(self.max.map_or(hi, |m| m.max(hi)));
        }
    }

    pub fn finish(self, interval: i64, slice_seconds: i64, online_minutes: i64) -> NetStats {
        self.finish_with(interval, slice_seconds, online_minutes, spike_ms())
    }

    pub fn finish_with(
        mut self,
        interval: i64,
        slice_seconds: i64,
        online_minutes: i64,
        spike: f64,
    ) -> NetStats {
        let answered =
            if self.hourly { self.medians.iter().map(|m| m.1).sum() } else { self.answers.len() as i64 };
        let attempts = answered + self.failed;
        let expected = (interval > 0 && slice_seconds > 0).then(|| slice_seconds as f64 / interval as f64);
        let mut s = NetStats {
            attempts,
            answered,
            failed: self.failed,
            fail_rate: (attempts > 0).then(|| self.failed as f64 / attempts as f64 * 100.0),
            min: self.min,
            max: self.max,
            expected,
            coverage: expected.filter(|e| *e > 0.0).map(|e| (attempts as f64 / e * 100.0).min(100.0)),
            online_minutes,
            slice_minutes: slice_seconds / 60,
            first: self.first,
            last: self.last,
            ..Default::default()
        };
        if self.hourly {
            s.p50 = weighted(&mut self.medians, 0.5);
            s.hourly_p95 = weighted(&mut self.medians, 0.95);
        } else {
            self.answers.sort_unstable();
            s.p50 = median(&self.answers);
            s.p50_exact = true;
            s.p95 = rank(&self.answers, 0.95);
            s.mean = (answered > 0).then(|| self.answers.iter().sum::<i64>() as f64 / answered as f64);
            s.spread = s.p95.zip(s.p50).map(|(a, b)| a - b);
            s.spikes = s.p50.map(|p50| {
                let at = (p50 + spike.max(p50)).ceil() as i64;
                (self.answers.len() - self.answers.partition_point(|&x| x < at)) as i64
            });
        }
        s
    }
}

/// A unit's local hour, and whether that hour is exact for this unit: an
/// hourly row in a zone whose offset is not whole hours straddles two.
fn local(zone: &Zone, ts: i64, hourly: bool) -> Option<(usize, u32, bool)> {
    let at = DateTime::<Utc>::from_timestamp(ts, 0)?;
    let l = zone.local(at);
    let approx = hourly && l.offset().local_minus_utc() % 3_600 != 0;
    Some((l.weekday().num_days_from_monday() as usize, l.hour(), approx))
}

/// Seconds of `[from, to)` in the peak window or out of it, hour by hour in
/// the hub's zone; each hour counted by where it starts.
fn split_seconds(zone: &Zone, c: &Config, from: i64, to: i64) -> (i64, i64) {
    let (mut peak, mut off) = (0, 0);
    let mut t = from;
    while t < to {
        let next = ((t.div_euclid(3_600)) + 1) * 3_600;
        let span = next.min(to) - t;
        match local(zone, t, false) {
            Some((_, h, _)) if c.peak(h) => peak += span,
            _ => off += span,
        }
        t = next;
    }
    (peak, off)
}

/// Online minutes per hour from the node's metric history, in `[from, to)`.
fn online(app: &App, node: i64, from: i64) -> anyhow::Result<HashMap<i64, i64>> {
    let mut out = HashMap::new();
    app.db.analysis_rows(node, from.div_euclid(3_600) * 3_600, true, |r| {
        *out.entry(r.ts).or_insert(0) += r.minutes;
    })?;
    Ok(out)
}

fn online_in(
    hours: &HashMap<i64, i64>,
    zone: &Zone,
    c: &Config,
    from: i64,
    to: i64,
    which: Option<bool>,
) -> i64 {
    hours
        .iter()
        .filter(|(ts, _)| **ts + 3_600 > from && **ts < to)
        .filter(|(ts, _)| {
            which.is_none_or(|peak| local(zone, **ts, false).is_some_and(|(_, h, _)| c.peak(h) == peak))
        })
        .map(|(_, m)| *m)
        .sum()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub days: i64,
    pub hourly: bool,
    pub since: i64,
    pub now: i64,
    pub kept_days: i64,
}

impl Window {
    pub fn new(range: Option<&str>, now: i64, retention: i64) -> Option<Self> {
        let (_, days, hourly) = RANGES.iter().copied().find(|(n, ..)| range.unwrap_or("7d") == *n)?;
        let kept_days = if hourly { retention } else { retention.min(DETAIL_DAYS) };
        let unit = if hourly { 3_600 } else { 60 };
        Some(Window { days, hourly, since: (now - days * 86_400).div_euclid(unit) * unit, now, kept_days })
    }
}

/// Everything computed for one node and one probe.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NodeResult {
    pub all: NetStats,
    pub peak: NetStats,
    pub off: NetStats,
    /// The comparison: this window and the one before it, both at
    /// `cmp_hourly` resolution.
    pub cmp_hourly: bool,
    pub cmp_available: bool,
    pub recent: NetStats,
    pub previous: NetStats,
    pub recent_peak: NetStats,
    pub previous_peak: NetStats,
    /// Results before this are a different target or interval and are left out.
    pub series_since: Option<i64>,
    /// Some hourly row was split by a half-hour zone offset.
    pub approximate: bool,
    /// Local dates on which this node's own peak P50 exceeded its off-peak P50
    /// by both degradation thresholds, for telling whether several nodes'
    /// degradation actually coincided.
    pub peak_days: Vec<String>,
    /// Local dates of this window whose P50 exceeded the previous window's by
    /// both thresholds, at the comparison's resolution.
    pub decline_days: Vec<String>,
}

/// The heatmap of one node and probe: weekday × local hour.
#[derive(Debug, Default, Serialize)]
pub struct Heat {
    pub attempts: Vec<Vec<i64>>,
    pub p50: Vec<Vec<Option<f64>>>,
    /// Single results only.
    pub spread: Vec<Vec<Option<f64>>>,
    pub fail_rate: Vec<Vec<Option<f64>>>,
    pub approximate: bool,
}

/// Reads one node and probe and computes every slice, and the heatmap when
/// asked. `series` is the time the current target and interval took effect.
#[allow(clippy::too_many_arguments)]
pub fn analyse(
    app: &App,
    node: i64,
    task: i64,
    interval: i64,
    series: Option<i64>,
    w: &Window,
    zone: &Zone,
    c: &Config,
    heat: bool,
) -> anyhow::Result<(NodeResult, Option<Heat>)> {
    let from = series.map_or(w.since, |s| s.max(w.since));
    // Online time over this window and the one before it, for the comparison.
    let hours_online = online(app, node, w.now - 2 * w.days * 86_400)?;
    let mut r = NodeResult { series_since: series, ..Default::default() };
    let (mut all, mut peak, mut off) = (Slice::default(), Slice::default(), Slice::default());
    // Only the per-node view draws the heatmap; the table skips the cells.
    let mut cells: Vec<Vec<Slice>> =
        if heat { (0..7).map(|_| (0..24).map(|_| Slice::default()).collect()).collect() } else { Vec::new() };
    let mut approx = false;
    // Per local date, peak and off-peak, for `peak_days`.
    let mut days: BTreeMap<String, (Slice, Slice)> = BTreeMap::new();
    let date_of =
        |ts: i64| DateTime::<Utc>::from_timestamp(ts, 0).map(|at| zone.local(at).date_naive().to_string());
    if w.hourly {
        for h in app.db.probe_hours(node, task, from, w.now)? {
            let Some((d, hr, a)) = local(zone, h.ts, true) else { continue };
            approx |= a;
            all.hour(&h);
            if c.peak(hr) {
                peak.hour(&h)
            } else {
                off.hour(&h)
            }
            if let Some(day) = date_of(h.ts) {
                let d = days.entry(day).or_default();
                if c.peak(hr) {
                    d.0.hour(&h)
                } else {
                    d.1.hour(&h)
                }
            }
            if heat {
                cells[d][hr as usize].hour(&h);
            }
        }
    } else {
        app.db.probe_rows(node, task, from, w.now, |ts, latency| {
            let Some((d, hr, _)) = local(zone, ts, false) else { return };
            all.result(ts, latency);
            if c.peak(hr) {
                peak.result(ts, latency)
            } else {
                off.result(ts, latency)
            }
            if let Some(day) = date_of(ts) {
                let d = days.entry(day).or_default();
                if c.peak(hr) {
                    d.0.result(ts, latency)
                } else {
                    d.1.result(ts, latency)
                }
            }
            if heat {
                cells[d][hr as usize].result(ts, latency);
            }
        })?;
    }
    let (ps, os) = split_seconds(zone, c, from, w.now);
    let worse = |now: Option<f64>, before: Option<f64>| match (now, before) {
        (Some(n), Some(b)) => n - b >= c.degrade_ms && (b <= 0.0 || (n - b) / b * 100.0 >= c.degrade_ratio),
        _ => false,
    };
    // A day counts only with enough rounds in both of its periods.
    r.peak_days = days
        .into_iter()
        .filter_map(|(day, (p, o))| {
            let (p, o) = (p.finish(interval, 0, 0), o.finish(interval, 0, 0));
            (p.attempts >= 10 && o.attempts >= 10 && worse(p.p50, o.p50)).then_some(day)
        })
        .collect();
    let spike = c.spike_ms;
    r.all =
        all.finish_with(interval, w.now - from, online_in(&hours_online, zone, c, from, w.now, None), spike);
    r.peak =
        peak.finish_with(interval, ps, online_in(&hours_online, zone, c, from, w.now, Some(true)), spike);
    r.off = off.finish_with(interval, os, online_in(&hours_online, zone, c, from, w.now, Some(false)), spike);

    // The comparison: the window against the one before it, at one
    // resolution for both. Single results for 24 h (both days are within the
    // week they are kept), hours otherwise.
    let span = w.days * 86_400;
    let (prev_from, mid) = (w.now - 2 * span, w.now - span);
    let cmp_hourly = w.days > 1;
    r.cmp_hourly = cmp_hourly;
    let kept = if cmp_hourly { app.db.retention_days() } else { app.db.retention_days().min(DETAIL_DAYS) };
    r.cmp_available = 2 * w.days <= kept && series.is_none_or(|s| s <= prev_from);
    if r.cmp_available {
        let (mut rec, mut prev, mut rec_p, mut prev_p) =
            (Slice::default(), Slice::default(), Slice::default(), Slice::default());
        let mut rec_days: BTreeMap<String, Slice> = BTreeMap::new();
        let mut place = |ts: i64, f: &mut dyn FnMut(&mut Slice)| {
            let pk = local(zone, ts, cmp_hourly).is_some_and(|(_, h, _)| c.peak(h));
            if ts >= mid {
                f(&mut rec);
                if pk {
                    f(&mut rec_p);
                }
                if let Some(day) = date_of(ts) {
                    f(rec_days.entry(day).or_default());
                }
            } else {
                f(&mut prev);
                if pk {
                    f(&mut prev_p);
                }
            }
        };
        if cmp_hourly {
            for h in app.db.probe_hours(node, task, prev_from.div_euclid(3_600) * 3_600, w.now)? {
                place(h.ts, &mut |s| s.hour(&h));
            }
        } else {
            app.db.probe_rows(node, task, prev_from, w.now, |ts, l| place(ts, &mut |s| s.result(ts, l)))?;
        }
        let (rp, _) = split_seconds(zone, c, mid, w.now);
        let (pp, _) = split_seconds(zone, c, prev_from, mid);
        r.recent = rec.finish(interval, span, online_in(&hours_online, zone, c, mid, w.now, None));
        r.previous = prev.finish(interval, span, online_in(&hours_online, zone, c, prev_from, mid, None));
        r.recent_peak = rec_p.finish(interval, rp, online_in(&hours_online, zone, c, mid, w.now, Some(true)));
        r.previous_peak =
            prev_p.finish(interval, pp, online_in(&hours_online, zone, c, prev_from, mid, Some(true)));
        r.decline_days = rec_days
            .into_iter()
            .filter_map(|(day, d)| {
                let d = d.finish(interval, 0, 0);
                (d.attempts >= 10 && worse(d.p50, r.previous.p50)).then_some(day)
            })
            .collect();
    }
    r.approximate = approx;
    let heat = heat.then(|| {
        let mut h = Heat { approximate: approx, ..Default::default() };
        for row in cells {
            let (mut a, mut p, mut sp, mut f) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for cell in row {
                let s = cell.finish(interval, 0, 0);
                a.push(s.attempts);
                p.push(s.p50);
                sp.push(s.spread);
                f.push(s.fail_rate);
            }
            h.attempts.push(a);
            h.p50.push(p);
            h.spread.push(sp);
            h.fail_rate.push(f);
        }
        h
    });
    Ok((r, heat))
}

fn window_json(w: &Window, retention: i64) -> serde_json::Value {
    json!({
        "days": w.days, "since": w.since, "now": w.now, "resolution": if w.hourly { "hour" } else { "result" },
        "kept_days": w.kept_days, "retention_days": retention, "beyond_retention": w.days > w.kept_days,
    })
}

fn series_since(log: &BTreeMap<String, Vec<Change>>, task: i64) -> Option<i64> {
    log.get(&task.to_string()).and_then(|v| v.last()).map(|c| c.at)
}

/// Enhanced fork, for the inspection reports and alerts: when each probe's
/// current series began, after reconciling the log.
pub(crate) fn series_log(app: &App, tasks: &[crate::db::PingTask]) -> std::collections::HashMap<i64, i64> {
    reconcile(app, tasks).iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.last()?.at))).collect()
}

/// Enhanced fork (Phase 12), for the AI query layer, which writes nothing:
/// [`series_log`] without recording a detected change. A probe whose target
/// or interval differs from its last logged entry has a series of unknown
/// start, given as `now`, so nothing from before the edit is counted.
pub(crate) fn series_view(app: &App, tasks: &[crate::db::PingTask], now: i64) -> HashMap<i64, i64> {
    let all = log(app);
    tasks
        .iter()
        .filter_map(|t| {
            let last = all.get(&t.id.to_string())?.last()?;
            Some((t.id, if last.target != t.target || last.interval != t.interval { now } else { last.at }))
        })
        .collect()
}

/// Brings the log in line with the probes as they are: a probe whose target or
/// interval differs from its last entry was edited by a build that keeps no
/// log, at a time unknown, and gets an entry now. A probe never logged is left
/// alone: its history before this build is all there is, and is disclosed as
/// untraceable.
fn reconcile(app: &App, tasks: &[crate::db::PingTask]) -> BTreeMap<String, Vec<Change>> {
    let mut all = log(app);
    let mut changed = false;
    for t in tasks {
        if let Some(v) = all.get_mut(&t.id.to_string()) {
            if v.last().is_some_and(|c| c.target != t.target || c.interval != t.interval) {
                v.push(Change {
                    at: Utc::now().timestamp(),
                    target: t.target.clone(),
                    interval: t.interval,
                    detected: true,
                });
                changed = true;
            }
        }
    }
    if changed {
        if let Err(e) = app.db.set(LOG_KEY, &serde_json::to_string(&all).expect("a log serializes")) {
            tracing::warn!("recording a detected probe change failed: {e:#}");
        }
    }
    all
}

/// `GET /api/network/targets`: every probe, its assignments, what its target
/// says about the address family, and its recorded changes.
pub async fn targets(_: Admin, State(app): State<Shared>) -> Response {
    let (tasks, log) = match app.db.ping_tasks() {
        Ok(t) => {
            let log = reconcile(&app, &t);
            (t, log)
        }
        Err(e) => return fail(e),
    };
    let out: Vec<_> = tasks
        .iter()
        .map(|t| {
            json!({
                "id": t.id, "name": t.name, "target": t.target, "interval": t.interval, "nodes": t.nodes,
                "family": family(&t.target), "changes": log.get(&t.id.to_string()).cloned().unwrap_or_default(),
            })
        })
        .collect();
    Json(json!({ "targets": out, "config": config(&app), "defaults": Config::default() })).into_response()
}

fn task_of(app: &App, id: Option<i64>) -> Result<crate::db::PingTask, Box<Response>> {
    let Some(id) = id else {
        return Err(Box::new(answer(StatusCode::BAD_REQUEST, "请选择一个探测目标")));
    };
    match app.db.ping_tasks() {
        Ok(tasks) => tasks
            .into_iter()
            .find(|t| t.id == id)
            .ok_or_else(|| Box::new(answer(StatusCode::NOT_FOUND, "探测目标不存在，可能已被删除"))),
        Err(e) => Err(Box::new(fail(e))),
    }
}

/// `GET /api/network?task=&range=`: every node assigned to the probe.
pub async fn list(_: Admin, State(app): State<Shared>, Query(q): Query<Query1>) -> Response {
    let retention = app.db.retention_days();
    let Some(w) = Window::new(q.range.as_deref(), Utc::now().timestamp(), retention) else {
        return answer(StatusCode::BAD_REQUEST, "时间范围只能是 24h、7d、30d 或 90d");
    };
    let task = match task_of(&app, q.task) {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let Ok(_permit) = crate::analysis::GATE.try_acquire() else {
        return answer(StatusCode::SERVICE_UNAVAILABLE, "分析请求太多，稍后再试");
    };
    let (zone, c, series) = (
        app.db.hub_zone(),
        config(&app),
        series_since(&reconcile(&app, std::slice::from_ref(&task)), task.id),
    );
    let built = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let mut out = serde_json::Map::new();
        for node in &task.nodes {
            let (r, _) = analyse(&app, *node, task.id, task.interval, series, &w, &zone, &c, false)?;
            out.insert(node.to_string(), serde_json::to_value(r)?);
        }
        Ok(json!({ "window": window_json(&w, retention), "task": task.id, "interval": task.interval,
                   "series_since": series, "nodes": out }))
    })
    .await;
    match built {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => fail(e),
        Err(e) => fail(anyhow::Error::from(e)),
    }
}

/// `GET /api/network/{node}?task=&range=`: one node and probe, with its heatmap.
pub async fn one(
    _: Admin,
    State(app): State<Shared>,
    Path(node): Path<i64>,
    Query(q): Query<Query1>,
) -> Response {
    let retention = app.db.retention_days();
    let Some(w) = Window::new(q.range.as_deref(), Utc::now().timestamp(), retention) else {
        return answer(StatusCode::BAD_REQUEST, "时间范围只能是 24h、7d、30d 或 90d");
    };
    let task = match task_of(&app, q.task) {
        Ok(t) => t,
        Err(r) => return *r,
    };
    if !task.nodes.contains(&node) {
        return answer(StatusCode::NOT_FOUND, "这个节点没有分配到该探测目标");
    }
    let Ok(_permit) = crate::analysis::GATE.try_acquire() else {
        return answer(StatusCode::SERVICE_UNAVAILABLE, "分析请求太多，稍后再试");
    };
    let (zone, c, series) = (
        app.db.hub_zone(),
        config(&app),
        series_since(&reconcile(&app, std::slice::from_ref(&task)), task.id),
    );
    let built = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let (r, heat) = analyse(&app, node, task.id, task.interval, series, &w, &zone, &c, true)?;
        let offset = zone.offset(Utc::now()).local_minus_utc();
        Ok(json!({ "window": window_json(&w, retention), "result": r, "heatmap": heat,
                   "zone": { "name": app.db.get("timezone").unwrap_or_default(), "offset": offset } }))
    })
    .await;
    match built {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => fail(e),
        Err(e) => fail(anyhow::Error::from(e)),
    }
}

/// `PUT /api/network/config`.
pub async fn put_config(
    _: Admin,
    State(app): State<Shared>,
    body: Result<Json<Config>, JsonRejection>,
) -> Response {
    let Ok(Json(sent)) = body else { return answer(StatusCode::BAD_REQUEST, "设置格式不对") };
    let c = match sent.validate() {
        Ok(c) => c,
        Err(m) => return answer(StatusCode::BAD_REQUEST, m),
    };
    match app.db.set(CONFIG_KEY, &serde_json::to_string(&c).expect("config serializes")) {
        Ok(()) => Json(json!({ "ok": true, "config": c })).into_response(),
        Err(e) => fail(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_results_give_exact_percentiles_and_failures_stay_out_of_them() {
        let mut s = Slice::default();
        for (i, l) in (1..=100).enumerate() {
            s.result(i as i64, l);
        }
        for i in 0..10 {
            s.result(200 + i, -1);
        }
        let n = s.finish(60, 6_600, 110);
        assert_eq!((n.attempts, n.answered, n.failed), (110, 100, 10));
        assert!((n.fail_rate.unwrap() - 10.0 / 110.0 * 100.0).abs() < 1e-9, "failed ÷ attempts");
        assert_eq!((n.min, n.max), (Some(1), Some(100)));
        assert_eq!(n.p50, Some(50.5), "the middle two averaged");
        assert_eq!(n.p95, Some(95.0), "nearest rank, failures excluded");
        assert_eq!(n.mean, Some(50.5));
        assert_eq!(n.spread, Some(44.5));
        assert!(n.p50_exact && n.hourly_p95.is_none());
        assert_eq!(n.expected, Some(110.0));
        assert_eq!(n.coverage, Some(100.0));
        // Nothing recorded: no rate, no latency, never 0.
        let empty = Slice::default().finish(60, 3_600, 0);
        assert_eq!((empty.fail_rate, empty.p50, empty.coverage), (None, None, Some(0.0)));
    }

    #[test]
    fn rare_spikes_are_counted_even_when_the_p95_does_not_move() {
        let mut s = Slice::default();
        for i in 0..1_000 {
            // 2% of answers at 300 ms: far below the 5% the P95 would notice.
            s.result(i, if i % 50 == 0 { 300 } else { 40 });
        }
        let n = s.finish_with(60, 60_000, 1_000, 50.0);
        assert_eq!((n.p50, n.p95, n.spread), (Some(40.0), Some(40.0), Some(0.0)));
        assert_eq!(n.spikes, Some(20), "at least P50 + max(50 ms, P50)");
        let mut far = Slice::default();
        for i in 0..100 {
            far.result(i, if i % 10 == 0 { 300 } else { 200 });
        }
        assert_eq!(
            far.finish_with(60, 6_000, 100, 50.0).spikes,
            Some(0),
            "300 ms is not double a 200 ms P50"
        );
    }

    #[test]
    fn hours_keep_exact_counts_and_extremes_but_no_connection_percentile() {
        let mut s = Slice::default();
        let h = |ts, answered, lost, median, lo, hi| ProbeHour { ts, answered, lost, median, lo, hi };
        s.hour(&h(0, 50, 10, Some(20), Some(10), Some(300)));
        s.hour(&h(3_600, 10, 0, Some(100), Some(90), Some(120)));
        s.hour(&h(7_200, 0, 60, None, None, None));
        s.hour(&h(10_800, 0, 0, None, None, None));
        let n = s.finish(60, 4 * 3_600, 240);
        assert_eq!(
            (n.attempts, n.answered, n.failed),
            (130, 60, 70),
            "the all-lost hour counts; the empty one does not"
        );
        assert_eq!((n.min, n.max), (Some(10), Some(300)));
        assert_eq!(n.p50, Some(20.0), "answer-weighted median of hourly medians");
        assert!(!n.p50_exact);
        assert_eq!((n.p95, n.mean, n.spread), (None, None, None), "not available from hours");
        assert_eq!(n.hourly_p95, Some(100.0));
    }

    #[test]
    fn the_peak_window_crosses_midnight_and_counts_local_hours() {
        let c = Config { peak_start: 22, peak_end: 2, ..Config::default() };
        let hours: Vec<u32> = (0..24).filter(|h| c.peak(*h)).collect();
        assert_eq!(hours, [0, 1, 22, 23]);
        let d = Config::default();
        assert_eq!((0..24).filter(|h| d.peak(*h)).collect::<Vec<_>>(), [19, 20, 21, 22]);
        let to_midnight = Config { peak_start: 20, peak_end: 24, ..Config::default() };
        assert_eq!((0..24).filter(|h| to_midnight.peak(*h)).collect::<Vec<_>>(), [20, 21, 22, 23]);
        assert!(Config { peak_start: 5, peak_end: 5, ..Config::default() }.validate().is_err());
        assert!(Config { peak_start: 24, ..Config::default() }.validate().is_err());
        // In Shanghai, 11:00 UTC is 19:00: the first peak hour of the day.
        let z = Zone::hub(Some("Asia/Shanghai"));
        let day = DateTime::parse_from_rfc3339("2027-03-01T00:00:00Z").unwrap().timestamp();
        let (peak, off) = split_seconds(&z, &d, day, day + 86_400);
        assert_eq!((peak, off), (4 * 3_600, 20 * 3_600));
        assert_eq!(local(&z, day + 11 * 3_600, false).unwrap().1, 19);
        assert!(local(&Zone::hub(Some("Asia/Kolkata")), day, true).unwrap().2, "half-hour zone, hourly row");
        assert!(!local(&Zone::hub(Some("Asia/Kolkata")), day, false).unwrap().2, "single results are exact");
    }

    #[test]
    fn a_daylight_saving_change_moves_the_local_hour() {
        // New York: 23:00 UTC is 19:00 in summer (UTC-4) and 18:00 in winter (UTC-5).
        let z = Zone::hub(Some("America/New_York"));
        let c = Config::default();
        let summer = DateTime::parse_from_rfc3339("2027-07-01T23:00:00Z").unwrap().timestamp();
        let winter = DateTime::parse_from_rfc3339("2027-01-04T23:00:00Z").unwrap().timestamp();
        assert!(c.peak(local(&z, summer, false).unwrap().1));
        assert!(!c.peak(local(&z, winter, false).unwrap().1));
    }

    #[test]
    fn target_families() {
        assert_eq!(family("1.1.1.1:443"), "v4");
        assert_eq!(family("[2606:4700::1111]:443"), "v6");
        assert_eq!(family("example.com:443"), "name", "a name may resolve either way, differently per node");
        assert_eq!(family("10.0.0.1"), "v4");
    }

    #[test]
    fn ranges_and_resolutions() {
        let w = Window::new(None, 100 * 86_400, 30).unwrap();
        assert_eq!((w.days, w.hourly), (7, false), "7 days of single results by default");
        assert!(!Window::new(Some("24h"), 0, 30).unwrap().hourly);
        assert!(Window::new(Some("30d"), 0, 30).unwrap().hourly);
        assert_eq!(Window::new(Some("7d"), 0, 3).unwrap().kept_days, 3);
        assert!(Window::new(Some("1y"), 0, 30).is_none());
    }

    /// Through the router on a real database: single results, a folded hour,
    /// failures, a target change, admin only, nothing public.
    #[tokio::test]
    async fn network_analysis_through_the_router() {
        use crate::auth::{sha256, COOKIE};
        use crate::db::{Db, Node, PingTask};
        use axum::http::{header, Request};
        use std::sync::Arc;
        use tower::ServiceExt;

        let dir = std::env::temp_dir().join(format!("monitor-network-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = Arc::new(crate::App::for_test(Db::open(dir.join("live.db").to_str().unwrap()).unwrap()));
        let a =
            app.db.create_node(&Node { name: "a".into(), ..Default::default() }, &"a".repeat(64)).unwrap();
        let b =
            app.db.create_node(&Node { name: "b".into(), ..Default::default() }, &"b".repeat(64)).unwrap();
        let task = app
            .db
            .save_ping_task(&PingTask {
                name: "cf".into(),
                target: "1.1.1.1:443".into(),
                interval: 60,
                nodes: vec![a],
                ..Default::default()
            })
            .unwrap();
        let now = Utc::now().timestamp();
        let hour = |h: i64| (now / 3_600 - h) * 3_600;
        // Node a: an hour three hours ago (to be folded) and one two hours ago
        // (single results): 60 rounds each, 6 failures in the older hour.
        let mut results = Vec::new();
        for (h, base) in [(3, 20), (2, 40)] {
            for m in 0..60 {
                let latency = if h == 3 && m < 6 { -1 } else { base + m % 10 };
                results.push((task, hour(h) + m * 60, latency));
            }
            for m in 0..60 {
                app.db.insert_metric(a, hour(h) + m * 60, &json!({"cpu": 1.0})).unwrap();
            }
        }
        app.db.insert_pings(a, &results).unwrap();
        app.db.commit_batch();
        app.db.set(crate::db::ROLLED, &hour(3).to_string()).unwrap();
        app.db.roll_up(hour(2) + 3_600 + 3_700, 30).unwrap();
        assert_eq!(app.db.get(crate::db::ROLLED), Some(hour(2).to_string()), "one hour folded");
        app.db.create_session(&sha256("s3cret-session"), now + 3_600).unwrap();
        let routes = crate::router(app.clone());
        let send = |method: &str, path: &str, body: &str, admin: bool| {
            let mut request = Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, "application/json")
                .header("sec-fetch-site", "same-origin")
                .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 1))));
            if admin {
                request = request.header(header::COOKIE, format!("{COOKIE}=s3cret-session"));
            }
            let served =
                routes.clone().oneshot(request.body(axum::body::Body::from(body.to_owned())).unwrap());
            async move {
                let r = served.await.unwrap();
                let status = r.status();
                let body = axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap();
                (status, String::from_utf8_lossy(&body).into_owned())
            }
        };
        let v = |b: &str| serde_json::from_str::<serde_json::Value>(b).unwrap();
        for (m, p) in [
            ("GET", format!("/api/network?task={task}")),
            ("GET", format!("/api/network/{a}?task={task}")),
            ("GET", "/api/network/targets".into()),
            ("PUT", "/api/network/config".into()),
        ] {
            assert_eq!(send(m, &p, "{}", false).await.0, StatusCode::UNAUTHORIZED, "{m} {p}");
        }
        // 7 days: single results, both hours, failures out of the percentiles.
        let (status, body) = send("GET", &format!("/api/network?task={task}&range=7d"), "", true).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let r = &v(&body)["nodes"][a.to_string()]["all"];
        assert_eq!((r["attempts"].clone(), r["failed"].clone()), (json!(120), json!(6)));
        assert_eq!(r["fail_rate"], 5.0);
        assert_eq!(r["min"], 20);
        assert_eq!(r["p50_exact"], true);
        assert_eq!(r["online_minutes"], 120);
        let node = &v(&body)["nodes"][a.to_string()];
        assert!(node["peak_days"].is_array() && node["decline_days"].is_array());
        assert_eq!(r["spikes"], 0);
        assert!(v(&body)["nodes"].get(b.to_string()).is_none(), "not assigned: not listed");
        // 30 days: hours, the folded one and the single results grouped the same way.
        let (_, body) = send("GET", &format!("/api/network?task={task}&range=30d"), "", true).await;
        let r = &v(&body)["nodes"][a.to_string()]["all"];
        assert_eq!(
            (r["attempts"].clone(), r["failed"].clone(), r["p50_exact"].clone()),
            (json!(120), json!(6), json!(false))
        );
        assert_eq!(
            (r["p95"].clone(), r["mean"].clone()),
            (json!(null), json!(null)),
            "not available from hours"
        );
        // One node with its heatmap; an unassigned node is refused.
        let (status, body) = send("GET", &format!("/api/network/{a}?task={task}&range=7d"), "", true).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let cells: i64 = v(&body)["heatmap"]["attempts"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|d| d.as_array().unwrap())
            .map(|x| x.as_i64().unwrap())
            .sum();
        assert_eq!(cells, 120);
        assert_eq!(
            send("GET", &format!("/api/network/{b}?task={task}"), "", true).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(send("GET", "/api/network?task=999", "", true).await.0, StatusCode::NOT_FOUND);
        assert_eq!(send("GET", "/api/network", "", true).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(
            send("GET", &format!("/api/network?task={task}&range=1y"), "", true).await.0,
            StatusCode::BAD_REQUEST
        );
        // Changing the target through the panel's route starts a new series.
        let edit = json!({"id": task, "name": "cf", "target": "1.0.0.1:443", "interval": 60, "nodes": [a]})
            .to_string();
        assert_eq!(send("POST", "/api/ping-tasks", &edit, true).await.0, StatusCode::OK);
        let (_, body) = send("GET", "/api/network/targets", "", true).await;
        let t = &v(&body)["targets"][0];
        assert_eq!(
            (t["family"].clone(), t["changes"][0]["target"].clone()),
            (json!("v4"), json!("1.0.0.1:443"))
        );
        let (_, body) = send("GET", &format!("/api/network?task={task}&range=7d"), "", true).await;
        assert_eq!(
            v(&body)["nodes"][a.to_string()]["all"]["attempts"],
            0,
            "the old target's results are a different series"
        );
        assert_eq!(v(&body)["nodes"][a.to_string()]["cmp_available"], false);
        // Saving without a change records nothing.
        assert_eq!(send("POST", "/api/ping-tasks", &edit, true).await.0, StatusCode::OK);
        let (_, body) = send("GET", "/api/network/targets", "", true).await;
        assert_eq!(v(&body)["targets"][0]["changes"].as_array().unwrap().len(), 1);
        // Settings, bounded and never through the settings API.
        let mut c = serde_json::to_value(Config::default()).unwrap();
        c["peak_start"] = json!(22);
        c["peak_end"] = json!(2);
        assert_eq!(send("PUT", "/api/network/config", &c.to_string(), true).await.0, StatusCode::OK);
        c["peak_end"] = json!(22);
        assert_eq!(send("PUT", "/api/network/config", &c.to_string(), true).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(
            send("PUT", "/api/settings", r#"{"network_config":"{}"}"#, true).await.0,
            StatusCode::BAD_REQUEST
        );
        for (path, admin) in [("/api/nodes", false), ("/api/nodes", true), ("/api/settings", true)] {
            let (_, body) = send("GET", path, "", admin).await;
            for leak in ["network_config", "network_probe_log", "peak_start", "fail_rate"] {
                assert!(!body.contains(leak), "{path} carries {leak}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
