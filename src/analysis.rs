//! Enhanced fork: resource analysis (资源分析). Statistics over the history the
//! hub already keeps, for judging whether a VPS is used, has room or is under
//! pressure. See `custom/ANALYSIS.md`.
//!
//! Nothing new is collected or stored: the rows are `metric` (one per minute,
//! kept at most `DETAIL_DAYS`) and `metric_hour` (one per hour, kept for the
//! retention window), read on the read-only connection. Each request picks one
//! resolution for every node, so nodes compare like with like:
//! - 24 h: minute rows. A minute's CPU is the mean of its reports; its peak is
//!   the highest single report (`cpu_max`).
//! - 7, 30 and 90 days: hours, each the mean of the minute rows it holds,
//!   weighted by how many it holds. Its peak is the highest report in the hour.
//!
//! Percentiles are taken over those units, weighted by the minutes behind each,
//! and are named for them (分钟均值 P95, 小时均值 P95). Nothing averages a
//! percentile. A missing row is missing, never zero: coverage is the minutes
//! observed over the minutes in the requested window. The verdicts drawn from
//! these figures are made in the panel (`lib/analysis.ts`), with the asset
//! records and costs it already holds.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Datelike, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;

use crate::api::{answer, fail, Admin};
use crate::db::{Reading, DETAIL_DAYS};
use crate::zone::Zone;
use crate::Shared;

/// The ranges offered, in days, with the resolution each is read at.
const RANGES: [(&str, i64, bool); 4] =
    [("24h", 1, false), ("7d", 7, true), ("30d", 30, true), ("90d", 90, true)];

/// Analysis requests running at once. Each reads every node's window; a second
/// pair waiting behind two would only queue the reader the charts also use.
pub(crate) static GATE: Semaphore = Semaphore::const_new(2);

/// The setting holding thresholds and exclusions, edited on the page. Outside
/// the settings API, which neither returns nor accepts it.
pub const CONFIG_KEY: &str = "analysis_config";

#[derive(Deserialize)]
pub struct Range {
    #[serde(default)]
    range: Option<String>,
}

/// Window, resolution and what limits them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub days: i64,
    pub hourly: bool,
    pub since: i64,
    pub now: i64,
    /// How far back history is kept at this resolution, in days.
    pub kept_days: i64,
}

impl Window {
    pub(crate) fn new(range: Option<&str>, now: i64, retention: i64) -> Option<Self> {
        let (_, days, hourly) = RANGES.iter().copied().find(|(name, ..)| range.unwrap_or("30d") == *name)?;
        let kept_days = if hourly { retention } else { retention.min(DETAIL_DAYS) };
        // Whole units, so the first hour counted is a whole hour.
        let unit = if hourly { 3_600 } else { 60 };
        let since = (now - days * 86_400).div_euclid(unit) * unit;
        Some(Window { days, hourly, since, now, kept_days })
    }

    /// Minutes in the requested window: what coverage is measured against.
    fn minutes(&self) -> f64 {
        ((self.now - self.since) / 60) as f64
    }
}

/// A weighted percentile: the smallest value at which `q` of the weight lies
/// at or below it. `None` for no weight.
pub fn percentile(values: &mut [(f64, f64)], q: f64) -> Option<f64> {
    let total: f64 = values.iter().map(|v| v.1).sum();
    if total <= 0.0 {
        return None;
    }
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let target = total * q;
    let mut seen = 0.0;
    for (value, weight) in values.iter() {
        seen += weight;
        if seen >= target - 1e-9 {
            return Some(*value);
        }
    }
    values.last().map(|v| v.0)
}

/// One node's figures over the window.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Stats {
    /// Minutes with a row; coverage is this over the window's minutes.
    pub observed_minutes: i64,
    pub coverage: f64,
    pub first: Option<i64>,
    pub last: Option<i64>,
    pub cpu_avg: Option<f64>,
    pub cpu_p95: Option<f64>,
    /// Highest single report: a real peak, not a mean.
    pub cpu_peak: Option<f64>,
    /// Percent of `mem_total` as it is now. None without a capacity.
    pub mem_avg: Option<f64>,
    pub mem_p95: Option<f64>,
    /// Highest mean of a unit (minute or hour). The agent reports no memory
    /// peak, so nothing higher is known.
    pub mem_max_mean: Option<f64>,
    pub disk_used: Option<i64>,
    /// Least-squares slope of disk use, bytes per day, over at least 2 days.
    pub disk_growth_per_day: Option<f64>,
    pub rx_avg: Option<f64>,
    pub tx_avg: Option<f64>,
    pub rx_peak: Option<i64>,
    pub tx_peak: Option<i64>,
    /// Bytes received and sent within the observed minutes: mean rate × time.
    /// Time without rows is not in it.
    pub rx_bytes: Option<f64>,
    pub tx_bytes: Option<f64>,
    /// A reading above the capacity the node reports now: the machine was
    /// resized, so percentages over the window are not comparable.
    pub capacity_changed: bool,
}

/// Running sums for one node, fed its rows oldest first.
#[derive(Default)]
pub(crate) struct Tally {
    weight: f64,
    cpu: f64,
    mem: f64,
    rx: f64,
    tx: f64,
    cpu_values: Vec<(f64, f64)>,
    mem_values: Vec<(f64, f64)>,
    cpu_peak: f64,
    mem_max: f64,
    rx_peak: i64,
    tx_peak: i64,
    first: Option<i64>,
    last: Option<i64>,
    disk_last: Option<i64>,
    // Weighted sums for the disk regression, in days from the first row.
    disk: [f64; 5],
    over: bool,
}

impl Tally {
    pub(crate) fn add(&mut self, r: &Reading, mem_total: i64, disk_total: i64) {
        let w = r.minutes.max(0) as f64;
        if w == 0.0 {
            return;
        }
        self.weight += w;
        self.cpu += r.cpu * w;
        self.cpu_values.push((r.cpu, w));
        self.cpu_peak = self.cpu_peak.max(r.cpu_max.max(r.cpu));
        if mem_total > 0 {
            let pct = r.mem_used as f64 / mem_total as f64 * 100.0;
            self.mem += pct * w;
            self.mem_values.push((pct, w));
            self.mem_max = self.mem_max.max(pct);
            self.over |= r.mem_used as f64 > mem_total as f64 * 1.02;
        }
        if disk_total > 0 {
            self.over |= r.disk_used as f64 > disk_total as f64 * 1.02;
        }
        self.rx += r.net_rx as f64 * w;
        self.tx += r.net_tx as f64 * w;
        self.rx_peak = self.rx_peak.max(r.net_rx_max.max(r.net_rx));
        self.tx_peak = self.tx_peak.max(r.net_tx_max.max(r.net_tx));
        let first = *self.first.get_or_insert(r.ts);
        self.last = Some(r.ts);
        self.disk_last = Some(r.disk_used);
        let x = (r.ts - first) as f64 / 86_400.0;
        let y = r.disk_used as f64;
        for (slot, v) in self.disk.iter_mut().zip([w, w * x, w * y, w * x * x, w * x * y]) {
            *slot += v;
        }
    }

    pub(crate) fn finish(mut self, window: &Window, mem_total: i64) -> Stats {
        if self.weight == 0.0 {
            return Stats::default();
        }
        let w = self.weight;
        let [sw, sx, sy, sxx, sxy] = self.disk;
        let span_days = (self.last.unwrap_or(0) - self.first.unwrap_or(0)) as f64 / 86_400.0;
        let denominator = sw * sxx - sx * sx;
        let growth = (span_days >= 2.0 && denominator > 0.0).then(|| (sw * sxy - sx * sy) / denominator);
        let has_mem = mem_total > 0;
        Stats {
            observed_minutes: w as i64,
            coverage: (w / window.minutes()).min(1.0),
            first: self.first,
            last: self.last,
            cpu_avg: Some(self.cpu / w),
            cpu_p95: percentile(&mut self.cpu_values, 0.95),
            cpu_peak: Some(self.cpu_peak),
            mem_avg: has_mem.then(|| self.mem / w),
            mem_p95: if has_mem { percentile(&mut self.mem_values, 0.95) } else { None },
            mem_max_mean: has_mem.then_some(self.mem_max),
            disk_used: self.disk_last,
            disk_growth_per_day: growth,
            rx_avg: Some(self.rx / w),
            tx_avg: Some(self.tx / w),
            rx_peak: Some(self.rx_peak),
            tx_peak: Some(self.tx_peak),
            rx_bytes: Some(self.rx * 60.0),
            tx_bytes: Some(self.tx * 60.0),
            capacity_changed: self.over,
        }
    }
}

/// Weekday × hour in the hub's zone, Monday first: the weighted mean of every
/// unit starting in that hour, and the minutes behind it.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Heatmap {
    pub minutes: Vec<Vec<i64>>,
    pub cpu: Vec<Vec<Option<f64>>>,
    pub mem: Vec<Vec<Option<f64>>>,
    /// Bytes per second, received plus sent.
    pub net: Vec<Vec<Option<f64>>>,
    /// Hourly rows in a zone whose offset is not whole hours straddle two
    /// local hours; each is counted in the hour it starts in.
    pub approximate: bool,
}

#[derive(Default)]
pub(crate) struct Cells {
    w: [[f64; 24]; 7],
    cpu: [[f64; 24]; 7],
    mem: [[f64; 24]; 7],
    net: [[f64; 24]; 7],
    approximate: bool,
}

impl Cells {
    pub(crate) fn add(&mut self, r: &Reading, zone: &Zone, hourly: bool, mem_total: i64) {
        let Some(at) = DateTime::<Utc>::from_timestamp(r.ts, 0) else { return };
        let local = zone.local(at);
        if hourly && local.offset().local_minus_utc() % 3_600 != 0 {
            self.approximate = true;
        }
        let (d, h) = (local.weekday().num_days_from_monday() as usize, local.hour() as usize);
        let w = r.minutes.max(0) as f64;
        self.w[d][h] += w;
        self.cpu[d][h] += r.cpu * w;
        if mem_total > 0 {
            self.mem[d][h] += r.mem_used as f64 / mem_total as f64 * 100.0 * w;
        }
        self.net[d][h] += (r.net_rx + r.net_tx) as f64 * w;
    }

    pub(crate) fn finish(self, mem_total: i64) -> Heatmap {
        let mean = |sums: &[[f64; 24]; 7], ok: bool| -> Vec<Vec<Option<f64>>> {
            (0..7)
                .map(|d| {
                    (0..24).map(|h| (ok && self.w[d][h] > 0.0).then(|| sums[d][h] / self.w[d][h])).collect()
                })
                .collect()
        };
        Heatmap {
            minutes: self.w.iter().map(|row| row.iter().map(|w| *w as i64).collect()).collect(),
            cpu: mean(&self.cpu, true),
            mem: mean(&self.mem, mem_total > 0),
            net: mean(&self.net, true),
            approximate: self.approximate,
        }
    }
}

fn window_json(w: &Window, retention: i64) -> serde_json::Value {
    json!({
        "days": w.days, "since": w.since, "now": w.now,
        "resolution": if w.hourly { "hour" } else { "minute" },
        "kept_days": w.kept_days, "retention_days": retention,
        "beyond_retention": w.days > w.kept_days,
    })
}

/// `GET /api/analysis?range=24h|7d|30d|90d`: every node's figures.
pub async fn list(_: Admin, State(app): State<Shared>, Query(q): Query<Range>) -> Response {
    let retention = app.db.retention_days();
    let Some(window) = Window::new(q.range.as_deref(), Utc::now().timestamp(), retention) else {
        return answer(StatusCode::BAD_REQUEST, "时间范围只能是 24h、7d、30d 或 90d");
    };
    let Ok(_permit) = GATE.try_acquire() else {
        return answer(StatusCode::SERVICE_UNAVAILABLE, "分析请求太多，稍后再试");
    };
    let built = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let created: std::collections::HashMap<i64, i64> = app.db.node_created()?.into_iter().collect();
        let mut out = serde_json::Map::new();
        for n in app.db.nodes()? {
            let mut tally = Tally::default();
            app.db.analysis_rows(n.id, window.since, window.hourly, |r| {
                tally.add(&r, n.mem_total, n.disk_total)
            })?;
            let stats = tally.finish(&window, n.mem_total);
            out.insert(
                n.id.to_string(),
                json!({ "stats": stats, "created_at": created.get(&n.id), "cpu_cores": n.cpu_cores,
                        "mem_total": n.mem_total, "disk_total": n.disk_total }),
            );
        }
        Ok(json!({ "window": window_json(&window, retention), "nodes": out }))
    })
    .await;
    match built {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => fail(e),
        Err(e) => fail(anyhow::Error::from(e)),
    }
}

/// `GET /api/analysis/{id}?range=`: one node's figures and its heatmap.
pub async fn one(
    _: Admin,
    State(app): State<Shared>,
    Path(id): Path<i64>,
    Query(q): Query<Range>,
) -> Response {
    let retention = app.db.retention_days();
    let Some(window) = Window::new(q.range.as_deref(), Utc::now().timestamp(), retention) else {
        return answer(StatusCode::BAD_REQUEST, "时间范围只能是 24h、7d、30d 或 90d");
    };
    let node = match app.db.node(id) {
        Ok(Some(n)) => n,
        Ok(None) => return answer(StatusCode::NOT_FOUND, "节点不存在，可能已被删除"),
        Err(e) => return fail(e),
    };
    let Ok(_permit) = GATE.try_acquire() else {
        return answer(StatusCode::SERVICE_UNAVAILABLE, "分析请求太多，稍后再试");
    };
    let zone = app.db.hub_zone();
    let built = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let mut tally = Tally::default();
        let mut cells = Cells::default();
        app.db.analysis_rows(id, window.since, window.hourly, |r| {
            tally.add(&r, node.mem_total, node.disk_total);
            cells.add(&r, &zone, window.hourly, node.mem_total);
        })?;
        let offset = zone.offset(Utc::now()).local_minus_utc();
        Ok(json!({
            "window": window_json(&window, retention),
            "stats": tally.finish(&window, node.mem_total),
            "heatmap": cells.finish(node.mem_total),
            "zone": { "name": app.db.get("timezone").unwrap_or_default(), "offset": offset },
        }))
    })
    .await;
    match built {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => fail(e),
        Err(e) => fail(anyhow::Error::from(e)),
    }
}

/// Thresholds and exclusions. Percentages are of the whole machine; network
/// is bytes per second, received plus sent.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub min_coverage: f64,
    pub low_cpu_p95: f64,
    pub low_cpu_avg: f64,
    pub low_mem_p95: f64,
    pub low_net_avg: f64,
    pub tight_cpu_p95: f64,
    pub tight_mem_p95: f64,
    pub tight_disk: f64,
    pub roomy_cpu_p95: f64,
    pub roomy_mem_p95: f64,
    /// Nodes never proposed for renewal review.
    #[serde(default)]
    pub exclude: Vec<i64>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            min_coverage: 70.0,
            low_cpu_p95: 10.0,
            low_cpu_avg: 5.0,
            low_mem_p95: 40.0,
            low_net_avg: 10_240.0,
            tight_cpu_p95: 80.0,
            tight_mem_p95: 85.0,
            tight_disk: 90.0,
            roomy_cpu_p95: 40.0,
            roomy_mem_p95: 60.0,
            exclude: Vec::new(),
        }
    }
}

impl Config {
    fn validate(mut self) -> Result<Self, String> {
        let pct = [
            ("最低数据覆盖率", self.min_coverage),
            ("低利用率 CPU P95", self.low_cpu_p95),
            ("低利用率 CPU 平均", self.low_cpu_avg),
            ("低利用率内存 P95", self.low_mem_p95),
            ("资源偏紧 CPU P95", self.tight_cpu_p95),
            ("资源偏紧内存 P95", self.tight_mem_p95),
            ("资源偏紧磁盘", self.tight_disk),
            ("余量充足 CPU P95", self.roomy_cpu_p95),
            ("余量充足内存 P95", self.roomy_mem_p95),
        ];
        for (name, v) in pct {
            if !(v.is_finite() && (0.0..=100.0).contains(&v)) {
                return Err(format!("{name}要在 0–100 之间"));
            }
        }
        if !(self.low_net_avg.is_finite() && (0.0..=1e10).contains(&self.low_net_avg)) {
            return Err("低利用率网络阈值不合法".into());
        }
        if self.low_cpu_p95 >= self.tight_cpu_p95 || self.low_mem_p95 >= self.tight_mem_p95 {
            return Err("低利用率阈值要低于资源偏紧阈值".into());
        }
        self.exclude.sort_unstable();
        self.exclude.dedup();
        if self.exclude.len() > 2_000 {
            return Err("排除的节点太多".into());
        }
        Ok(self)
    }
}

pub(crate) fn config(app: &crate::App) -> Config {
    app.db.get(CONFIG_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// `GET /api/analysis/config`.
pub async fn get_config(_: Admin, State(app): State<Shared>) -> Response {
    Json(json!({ "config": config(&app), "defaults": Config::default() })).into_response()
}

/// `PUT /api/analysis/config`.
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

    fn row(ts: i64, minutes: i64, cpu: f64, cpu_max: f64, mem: i64, net: i64) -> Reading {
        Reading {
            ts,
            minutes,
            cpu,
            cpu_max,
            mem_used: mem,
            disk_used: 50,
            net_rx: net,
            net_tx: net / 2,
            net_rx_max: net * 3,
            net_tx_max: net,
        }
    }

    #[test]
    fn weighted_percentiles_are_taken_over_the_units_never_averaged() {
        let mut v: Vec<(f64, f64)> = (1..=100).map(|i| (i as f64, 1.0)).collect();
        assert_eq!(percentile(&mut v, 0.95), Some(95.0));
        assert_eq!(percentile(&mut [], 0.95), None);
        // An hour of 60 minutes weighs 60 times an hour holding one.
        let mut hours = vec![(10.0, 60.0), (90.0, 1.0)];
        assert_eq!(percentile(&mut hours, 0.95), Some(10.0), "a one-minute hour cannot carry the P95");
        let mut busy = vec![(10.0, 1.0), (90.0, 60.0)];
        assert_eq!(percentile(&mut busy, 0.95), Some(90.0));
    }

    #[test]
    fn coverage_is_against_the_requested_window_and_gaps_are_not_zero() {
        let now = 30 * 86_400;
        let w = Window::new(Some("30d"), now, 30).unwrap();
        assert!(w.hourly);
        let mut t = Tally::default();
        // Five days of full hours at 20% CPU, then nothing: a new node.
        for h in 0..(5 * 24) {
            t.add(&row(now - 5 * 86_400 + h * 3_600, 60, 20.0, 70.0, 512, 1_000), 1_024, 1_000);
        }
        let s = t.finish(&w, 1_024);
        assert!((s.coverage - 5.0 / 30.0).abs() < 0.01, "{}", s.coverage);
        assert_eq!(s.cpu_avg, Some(20.0), "the missing 25 days are not averaged in as 0");
        assert_eq!(s.cpu_peak, Some(70.0), "the stored peak, not the hourly mean");
        assert_eq!(s.mem_avg, Some(50.0));
        assert_eq!(s.mem_max_mean, Some(50.0));
        assert_eq!(s.observed_minutes, 5 * 24 * 60);
        assert_eq!(s.rx_bytes, Some(1_000.0 * 5.0 * 86_400.0), "rate × observed time");
        assert_eq!(s.rx_peak, Some(3_000));
        // Nothing at all.
        assert_eq!(Tally::default().finish(&w, 1_024), Stats::default());
    }

    #[test]
    fn hours_are_weighted_by_the_minutes_they_hold() {
        let w = Window::new(Some("7d"), 7 * 86_400, 30).unwrap();
        let mut t = Tally::default();
        t.add(&row(0, 60, 10.0, 10.0, 0, 0), 0, 0);
        t.add(&row(3_600, 6, 100.0, 100.0, 0, 0), 0, 0);
        let s = t.finish(&w, 0);
        assert!((s.cpu_avg.unwrap() - (600.0 + 600.0) / 66.0).abs() < 1e-9);
        assert_eq!((s.mem_avg, s.mem_p95), (None, None), "no capacity, no percentage");
    }

    #[test]
    fn a_resized_machine_is_flagged() {
        let w = Window::new(Some("24h"), 86_400, 30).unwrap();
        assert!(!w.hourly, "24 h reads minute rows");
        let mut t = Tally::default();
        t.add(&row(0, 1, 1.0, 1.0, 2_000, 0), 1_024, 1_000);
        assert!(t.finish(&w, 1_024).capacity_changed);
    }

    #[test]
    fn disk_growth_needs_two_days_and_is_a_slope() {
        let w = Window::new(Some("30d"), 30 * 86_400, 30).unwrap();
        let mut t = Tally::default();
        for d in 0..10 {
            let mut r = row(d * 86_400, 60, 1.0, 1.0, 0, 0);
            r.disk_used = 1_000 + d * 100;
            t.add(&r, 0, 1_000_000);
        }
        let s = t.finish(&w, 0);
        assert!((s.disk_growth_per_day.unwrap() - 100.0).abs() < 1e-6);
        assert_eq!(s.disk_used, Some(1_900));
        let mut short = Tally::default();
        short.add(&row(0, 60, 1.0, 1.0, 0, 0), 0, 0);
        short.add(&row(86_400, 60, 1.0, 1.0, 0, 0), 0, 0);
        assert_eq!(short.finish(&w, 0).disk_growth_per_day, None);
    }

    #[test]
    fn ranges_are_bounded_and_beyond_retention_is_reported() {
        assert!(Window::new(Some("365d"), 0, 30).is_none());
        assert!(Window::new(Some("1h; DROP"), 0, 30).is_none());
        assert_eq!(Window::new(None, 100 * 86_400, 30).unwrap().days, 30, "30 days by default");
        let w = Window::new(Some("90d"), 100 * 86_400, 30).unwrap();
        assert_eq!((w.days, w.kept_days), (90, 30));
        assert_eq!(Window::new(Some("24h"), 100 * 86_400, 30).unwrap().kept_days, DETAIL_DAYS);
        assert_eq!(Window::new(Some("24h"), 100 * 86_400, 3).unwrap().kept_days, 3);
    }

    #[test]
    fn the_heatmap_is_in_the_hub_zone_and_keeps_gaps_empty() {
        // 2027-03-01 is a Monday. 16:00 UTC is 00:00 Tuesday in Shanghai.
        let monday = DateTime::parse_from_rfc3339("2027-03-01T16:00:00Z").unwrap().timestamp();
        let shanghai = Zone::hub(Some("Asia/Shanghai"));
        let mut c = Cells::default();
        c.add(&row(monday, 60, 40.0, 40.0, 512, 100), &shanghai, true, 1_024);
        let h = c.finish(1_024);
        assert_eq!(h.cpu[1][0], Some(40.0), "Tuesday 00:00 local");
        assert_eq!(h.mem[1][0], Some(50.0));
        assert_eq!(h.net[1][0], Some(150.0));
        assert_eq!(h.minutes[1][0], 60);
        assert_eq!(h.cpu[0][16], None, "not Monday 16:00 UTC");
        assert_eq!(h.cpu[2][5], None, "no observations: empty, not 0");
        assert!(!h.approximate);
        // A half-hour zone with hourly rows is marked approximate.
        let mut india = Cells::default();
        india.add(&row(monday, 60, 1.0, 1.0, 0, 0), &Zone::hub(Some("Asia/Kolkata")), true, 0);
        let h = india.finish(0);
        assert!(h.approximate);
        assert!(h.mem.iter().flatten().all(Option::is_none), "no capacity: no memory cells");
    }

    #[test]
    fn settings_are_bounded() {
        assert!(Config::default().validate().is_ok());
        assert!(Config { low_cpu_p95: 101.0, ..Config::default() }.validate().is_err());
        assert!(Config { low_cpu_p95: 90.0, ..Config::default() }.validate().is_err(), "low above tight");
        assert!(Config { low_net_avg: f64::NAN, ..Config::default() }.validate().is_err());
        let c = Config { exclude: vec![3, 1, 3], ..Config::default() }.validate().unwrap();
        assert_eq!(c.exclude, [1, 3]);
        assert!(serde_json::from_str::<Config>(r#"{"min_coverage":1,"x":2}"#).is_err());
    }

    /// Through the router on a real database: both tiers read as one series
    /// of hours, admin only, nothing in the public frames.
    #[tokio::test]
    async fn analysis_through_the_router() {
        use crate::auth::{sha256, COOKIE};
        use crate::db::{Db, Node};
        use axum::http::{header, Request};
        use std::sync::Arc;
        use tower::ServiceExt;

        let dir = std::env::temp_dir().join(format!("monitor-analysis-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = Arc::new(crate::App::for_test(Db::open(dir.join("live.db").to_str().unwrap()).unwrap()));
        let id =
            app.db.create_node(&Node { name: "hk".into(), ..Default::default() }, &"a".repeat(64)).unwrap();
        let empty =
            app.db.create_node(&Node { name: "new".into(), ..Default::default() }, &"b".repeat(64)).unwrap();
        let now = Utc::now().timestamp();
        let hour = |h: i64| (now / 3_600 - h) * 3_600;
        app.db.touch_seen(id, now, &json!({"mem_total": 1_000, "disk_total": 10_000})).unwrap();
        // Three hours ago and two hours ago, a minute row every minute; the
        // older hour folded into the hourly tier, the newer still minute rows.
        for h in [3, 2] {
            for m in 0..60 {
                let cpu = if h == 3 { 10.0 } else { 30.0 };
                let row = json!({"cpu": cpu, "cpu_max": cpu + 50.0, "mem_used": 500, "disk_used": 4_000,
                                 "net_rx": 100, "net_tx": 50, "net_rx_max": 900, "net_tx_max": 400});
                app.db.insert_metric(id, hour(h) + m * 60, &row).unwrap();
            }
        }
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
        for (m, p) in [
            ("GET", "/api/analysis".to_string()),
            ("GET", format!("/api/analysis/{id}")),
            ("GET", "/api/analysis/config".into()),
            ("PUT", "/api/analysis/config".into()),
        ] {
            assert_eq!(send(m, &p, "{}", false).await.0, StatusCode::UNAUTHORIZED, "{m} {p}");
        }
        let (status, body) = send("GET", "/api/analysis?range=7d", "", true).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["window"]["resolution"], "hour");
        let s = &v["nodes"][id.to_string()]["stats"];
        assert_eq!(s["observed_minutes"], 120, "the folded hour and the minute rows, once each");
        assert_eq!(s["cpu_avg"], 20.0);
        assert_eq!(s["cpu_peak"], 80.0, "the stored peak");
        assert_eq!(s["mem_avg"], 50.0);
        assert_eq!(s["rx_peak"], 900);
        assert_eq!(
            v["nodes"][empty.to_string()]["stats"]["cpu_avg"],
            serde_json::Value::Null,
            "no history: none"
        );
        assert_eq!(v["nodes"][empty.to_string()]["stats"]["coverage"], 0.0);
        let (_, body) = send("GET", "/api/analysis?range=24h", "", true).await;
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["window"]["resolution"], "minute");
        assert_eq!(v["nodes"][id.to_string()]["stats"]["observed_minutes"], 120);
        assert_eq!(send("GET", "/api/analysis?range=1y", "", true).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(send("GET", "/api/analysis/9999", "", true).await.0, StatusCode::NOT_FOUND);
        let (status, body) = send("GET", &format!("/api/analysis/{id}?range=30d"), "", true).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let cells: i64 = v["heatmap"]["minutes"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|d| d.as_array().unwrap())
            .map(|m| m.as_i64().unwrap())
            .sum();
        assert_eq!(cells, 120);
        // Settings round-trip and refusal; never through the settings API.
        let mut c = serde_json::to_value(Config::default()).unwrap();
        c["exclude"] = json!([id]);
        assert_eq!(send("PUT", "/api/analysis/config", &c.to_string(), true).await.0, StatusCode::OK);
        c["low_cpu_p95"] = json!(500);
        assert_eq!(
            send("PUT", "/api/analysis/config", &c.to_string(), true).await.0,
            StatusCode::BAD_REQUEST
        );
        let (_, body) = send("GET", "/api/analysis/config", "", true).await;
        assert!(body.contains(&format!("\"exclude\":[{id}]")));
        assert_eq!(
            send("PUT", "/api/settings", r#"{"analysis_config":"{}"}"#, true).await.0,
            StatusCode::BAD_REQUEST
        );
        for (path, admin) in [("/api/nodes", false), ("/api/nodes", true), ("/api/settings", true)] {
            let (_, body) = send("GET", path, "", admin).await;
            for leak in ["analysis_config", "cpu_p95", "low_cpu", "\"exclude\""] {
                assert!(!body.contains(leak), "{path} carries {leak}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
