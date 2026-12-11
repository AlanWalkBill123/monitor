//! Enhanced fork: automated inspection (巡检). A daily and a weekly report and
//! sustained-anomaly alerts, built from what the earlier phases already
//! compute and sent through the notification channels the administrator
//! configured. See `custom/INSPECT.md`.
//!
//! Nothing here collects data, changes a node, probe or intention, or talks
//! to anyone but the configured channels. Everything is off until switched
//! on. Statistics come from `analysis` (resources), `network` (probes) and
//! `verdict` (the panel's rules); costs from `verdict::economics`.

use std::collections::BTreeMap;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Datelike, Duration as Days, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{info, warn};

use crate::analysis::{Tally, Window as AWindow};
use crate::api::{answer, fail, Admin};
use crate::db::Node;
use crate::notify::{deliver_to, Delivery, Note};
use crate::verdict::{self, Billing, Core, Rates, Utilization};
use crate::zone::Zone;
use crate::{App, Shared};

pub const CONFIG_KEY: &str = "inspect_config";
pub const STATE_KEY: &str = "inspect_state";
pub const ALERTS_KEY: &str = "inspect_alerts";
pub const REPORT_PREFIX: &str = "inspect:report:";
pub const LOG_PREFIX: &str = "inspect:alert:";
/// Deliveries that failed for certain, each retried once (`RETRY_AFTER`).
pub const RETRY_KEY: &str = "inspect_retry";
/// A webhook message is cut here, in bytes: WeCom's text limit is 2048 and
/// Discord's 2000 characters. The panel keeps the whole report.
const MESSAGE_BYTES: usize = 1_900;
/// A Telegram message is cut here, in UTF-16 code units, which is what the
/// Bot API's 4096 limit counts; the rest is left for the title and the
/// administrator's text template.
const TELEGRAM_UNITS: usize = 3_800;
/// The one automatic retry of a delivery that failed for certain.
pub(crate) const RETRY_AFTER: i64 = 900;
/// Pending retries kept at most; beyond it the oldest is dropped.
const MAX_RETRIES: usize = 50;
/// Scheduled builds of one report on one day, 15 minutes apart.
const BUILD_TRIES: u32 = 3;
/// The channels the inspection can select, as `notify::channel_ids` names them.
pub const CHANNELS: [&str; 2] = ["telegram", "webhook"];
/// Alerts named per message before the rest are counted (three times as
/// many for Telegram).
const LISTED: usize = 8;
/// Items a report section keeps before the rest are counted. The webhook's
/// text shortens them further; Telegram's longer limit usually takes them all.
const KEPT: usize = 20;
const MAX_LOG: usize = 5_000;
/// Alerts are evaluated every quarter hour, over the hour before.
const EVAL_EVERY: i64 = 900;
const EVAL_WINDOW: i64 = 3_600;

// ---- configuration ----

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Daily {
    pub enabled: bool,
    pub time: String,
    pub sections: Vec<String>,
    /// Send only when something needs attention.
    pub only_issues: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Weekly {
    pub enabled: bool,
    /// 1 Monday … 7 Sunday.
    pub weekday: u32,
    pub time: String,
    pub sections: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Alerts {
    pub enabled: bool,
    pub cpu: bool,
    pub mem: bool,
    pub disk: bool,
    pub net_fail: bool,
    pub net_latency: bool,
    pub net_spikes: bool,
    /// Consecutive breaching evaluations (15 min apart) before an alert.
    pub confirm: u32,
    /// Consecutive normal evaluations before recovery.
    pub recover: u32,
    /// No second alert for the same condition within this many hours.
    pub cooldown_hours: u32,
    pub recovery_notice: bool,
    /// Remind of an alert still active after this many hours; 0 is never.
    pub remind_hours: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Retention {
    pub daily_days: u32,
    pub weekly_weeks: u32,
    pub alert_days: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub daily: Daily,
    pub weekly: Weekly,
    pub alerts: Alerts,
    pub retention: Retention,
    /// Add a link to the panel's 巡检报告 when `--site` is set.
    pub links: bool,
    /// Which configured channels each kind of message goes to.
    #[serde(default)]
    pub channels: Routes,
    /// Retry a delivery that failed for certain once, 15 minutes later.
    #[serde(default = "yes")]
    pub retry: bool,
}

fn yes() -> bool {
    true
}

/// Channel ids (`CHANNELS`) per kind of message. A channel selected but not
/// configured is skipped; an empty list sends that kind nowhere.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Routes {
    pub daily: Vec<String>,
    pub weekly: Vec<String>,
    pub alerts: Vec<String>,
    pub recovery: Vec<String>,
}

impl Default for Routes {
    /// Every channel, as the existing notifications use.
    fn default() -> Self {
        let all: Vec<String> = CHANNELS.map(String::from).to_vec();
        Routes { daily: all.clone(), weekly: all.clone(), alerts: all.clone(), recovery: all }
    }
}

impl Routes {
    pub fn of(&self, kind: &str) -> &[String] {
        match kind {
            "daily" => &self.daily,
            "weekly" => &self.weekly,
            "recovery" => &self.recovery,
            _ => &self.alerts,
        }
    }
}

pub const DAILY_SECTIONS: [&str; 5] = ["status", "resource", "network", "obligations", "finance"];
pub const WEEKLY_SECTIONS: [&str; 4] = ["finance", "resource", "network", "actions"];

impl Default for Config {
    fn default() -> Self {
        Config {
            daily: Daily {
                enabled: false,
                time: "09:00".into(),
                sections: DAILY_SECTIONS.iter().map(|s| s.to_string()).collect(),
                only_issues: true,
            },
            weekly: Weekly {
                enabled: false,
                weekday: 1,
                time: "09:00".into(),
                sections: WEEKLY_SECTIONS.iter().map(|s| s.to_string()).collect(),
            },
            alerts: Alerts {
                enabled: false,
                cpu: true,
                mem: true,
                disk: true,
                net_fail: true,
                net_latency: true,
                net_spikes: true,
                confirm: 3,
                recover: 2,
                cooldown_hours: 6,
                recovery_notice: true,
                remind_hours: 24,
            },
            retention: Retention { daily_days: 30, weekly_weeks: 12, alert_days: 90 },
            links: true,
            channels: Routes::default(),
            retry: true,
        }
    }
}

fn time_of(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

impl Config {
    fn validate(mut self) -> Result<Self, String> {
        if time_of(&self.daily.time).is_none() || time_of(&self.weekly.time).is_none() {
            return Err("发送时间要写成 HH:MM，例如 09:00".into());
        }
        if !(1..=7).contains(&self.weekly.weekday) {
            return Err("每周报告的星期要在 1（周一）到 7（周日）之间".into());
        }
        self.daily.sections.retain(|s| DAILY_SECTIONS.contains(&s.as_str()));
        self.weekly.sections.retain(|s| WEEKLY_SECTIONS.contains(&s.as_str()));
        self.daily.sections.dedup();
        self.weekly.sections.dedup();
        let r = &mut self.channels;
        for list in [&mut r.daily, &mut r.weekly, &mut r.alerts, &mut r.recovery] {
            if list.iter().any(|c| !CHANNELS.contains(&c.as_str())) {
                return Err("通知渠道只能选 telegram 或 webhook".into());
            }
            list.sort();
            list.dedup();
        }
        let a = &self.alerts;
        if !(1..=24).contains(&a.confirm) || !(1..=24).contains(&a.recover) {
            return Err("确认和恢复次数要在 1–24 之间".into());
        }
        if a.cooldown_hours > 168 || a.remind_hours > 720 {
            return Err("冷却最多 168 小时，提醒间隔最多 720 小时".into());
        }
        let r = &self.retention;
        if !(1..=365).contains(&r.daily_days)
            || !(1..=104).contains(&r.weekly_weeks)
            || !(1..=365).contains(&r.alert_days)
        {
            return Err("保留期：每日报告 1–365 天，每周报告 1–104 周，告警记录 1–365 天".into());
        }
        Ok(self)
    }
}

pub(crate) fn config(app: &App) -> Config {
    app.db.get(CONFIG_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// What has run, so a restart neither repeats nor skips a due report.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Sched {
    /// Local date of the last daily report sent by schedule.
    pub daily_last: Option<String>,
    /// Local date (the scheduled day) of the last weekly report.
    pub weekly_last: Option<String>,
    /// Start of the last quarter hour evaluated.
    pub eval_last: i64,
    /// Today's scheduled build attempts per kind, so a failed build is tried
    /// again (at most `BUILD_TRIES`) and a crash mid-build is not a loop.
    pub tries: BTreeMap<String, Try>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Try {
    /// The local date the attempts belong to.
    pub date: String,
    pub n: u32,
    /// Not before this (Unix seconds).
    pub next: i64,
}

fn sched(app: &App) -> Sched {
    app.db.get(STATE_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

fn save_sched(app: &App, s: &Sched) {
    if let Err(e) = app.db.set(STATE_KEY, &serde_json::to_string(s).expect("state serializes")) {
        warn!("recording the inspection schedule failed: {e:#}");
    }
}

// ---- reports ----

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Section {
    pub key: String,
    pub title: String,
    pub lines: Vec<String>,
    /// Lines that need attention.
    pub issues: usize,
    /// Upcoming or overdue obligations.
    pub obligations: usize,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Report {
    pub id: String,
    pub kind: String,
    /// schedule | manual | test
    pub trigger: String,
    pub generated_at: i64,
    pub from: i64,
    pub to: i64,
    pub zone: String,
    pub sections: Vec<Section>,
    pub title: String,
    /// The webhook's text (the shortest), as before.
    pub message: String,
    /// The text per channel id, each within that channel's limit.
    #[serde(default)]
    pub messages: BTreeMap<String, String>,
    /// not_sent | sent | partial | failed | uncertain | retrying | no_channel
    /// | quiet | build_failed
    pub status: String,
    pub delivery: Vec<DeliveryRecord>,
    /// Earlier sends of this snapshot, kept when it is sent again by hand.
    #[serde(default)]
    pub previous: Vec<Previous>,
    /// Why the build failed, for `build_failed`.
    #[serde(default)]
    pub error: String,
    pub took_ms: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Previous {
    pub at: i64,
    pub status: String,
    pub delivery: Vec<DeliveryRecord>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct DeliveryRecord {
    /// `telegram` | `webhook`
    pub id: String,
    pub channel: String,
    pub ok: bool,
    /// Failed for certain (refused, unreachable); false with `ok` false is
    /// uncertain (timed out: it may have arrived), which is not retried.
    pub definite: bool,
    pub attempts: u32,
    pub error: String,
    pub at: i64,
    /// The automatic retry, when one is scheduled.
    pub retry_at: Option<i64>,
    pub retry: Option<RetryOutcome>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct RetryOutcome {
    pub at: i64,
    pub ok: bool,
    pub definite: bool,
    pub error: String,
}

impl From<Delivery> for DeliveryRecord {
    fn from(d: Delivery) -> Self {
        DeliveryRecord {
            id: d.id.into(),
            channel: d.channel.into(),
            ok: d.ok,
            definite: d.definite,
            attempts: d.attempts,
            error: d.error,
            at: Utc::now().timestamp(),
            retry_at: None,
            retry: None,
        }
    }
}

impl DeliveryRecord {
    /// The latest outcome: the retry's when there was one.
    fn ok(&self) -> bool {
        self.retry.as_ref().map_or(self.ok, |r| r.ok)
    }

    fn uncertain(&self) -> bool {
        !self.ok() && !self.retry.as_ref().map_or(self.definite, |r| r.definite)
    }

    fn waiting(&self) -> bool {
        self.retry_at.is_some() && self.retry.is_none()
    }
}

pub(crate) fn status_of(d: &[DeliveryRecord]) -> &'static str {
    let ok = d.iter().filter(|x| x.ok()).count();
    if d.is_empty() {
        "no_channel"
    } else if ok == d.len() {
        "sent"
    } else if ok > 0 {
        "partial"
    } else if d.iter().any(DeliveryRecord::waiting) {
        "retrying"
    } else if d.iter().any(DeliveryRecord::uncertain) {
        "uncertain"
    } else {
        "failed"
    }
}

/// Everything a report reads, gathered once.
pub(crate) struct Fleet {
    pub(crate) nodes: Vec<Node>,
    pub(crate) cores: BTreeMap<i64, Core>,
    pub(crate) online: std::collections::HashSet<i64>,
    pub(crate) rates: Rates,
    pub(crate) zone: Zone,
    pub(crate) today: NaiveDate,
    pub(crate) rc: crate::analysis::Config,
    pub(crate) nc: crate::network::Config,
    pub(crate) books: BTreeMap<i64, crate::recovery::Book>,
}

pub(crate) fn fleet(
    app: &App,
    now: DateTime<Utc>,
    online: std::collections::HashSet<i64>,
) -> anyhow::Result<Fleet> {
    let zone = app.db.hub_zone();
    let today = zone.date(now);
    let nodes = app.db.nodes()?;
    let assets: BTreeMap<i64, crate::assets::Asset> = app
        .db
        .node_records(crate::assets::PREFIX)?
        .into_iter()
        .filter_map(|(id, raw)| Some((id, serde_json::from_str(&raw).ok()?)))
        .collect();
    let books = crate::recovery::books(app)?;
    let cores = nodes
        .iter()
        .map(|n| {
            let a = assets.get(&n.id).cloned().unwrap_or_default();
            let projects = books.get(&n.id).map(|b| b.projects.clone()).unwrap_or_default();
            (
                n.id,
                Core {
                    purposes: a.purposes,
                    important: a.important,
                    intent: a.intent,
                    free: a.free,
                    projects,
                },
            )
        })
        .collect();
    let fc = crate::finance::config(app);
    let cache: crate::finance::Cache =
        crate::finance::read(app, crate::finance::CACHE_KEY).unwrap_or_default();
    Ok(Fleet {
        nodes,
        cores,
        online,
        rates: Rates::from(&fc, &cache),
        zone,
        today,
        rc: crate::analysis::config(app),
        nc: crate::network::config(app),
        books,
    })
}

pub(crate) fn billing(n: &Node) -> Billing {
    Billing { price: n.price, currency: n.currency.clone(), billing_cycle: n.billing_cycle.clone() }
}

fn money(v: f64, c: &str) -> String {
    // No "-0.00" from a sum of rounding residues.
    let v = if v.abs() < 0.005 { 0.0 } else { v };
    let sym = match c {
        "CNY" => "¥",
        "USD" => "US$",
        "HKD" => "HK$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" => "JP¥",
        _ => "",
    };
    if sym.is_empty() {
        format!("{c} {v:.2}")
    } else {
        format!("{sym}{v:.2}")
    }
}

fn list(lines: &mut Vec<String>, items: Vec<String>, what: &str) {
    let n = items.len();
    lines.extend(items.into_iter().take(KEPT));
    if n > KEPT {
        lines.push(format!("……另外 {} {what}", n - KEPT));
    }
}

/// The local instant of `date` 00:00 in the hub's zone.
fn midnight(zone: &Zone, date: NaiveDate) -> i64 {
    zone.instant(date.and_hms_opt(0, 0, 0).expect("midnight")).timestamp()
}

/// Builds a report over `[from, to)`. `weekly` reads hours; daily reads
/// minute rows and single probe results, as Phases 8 and 9 do for 24 hours.
fn build(
    app: &App,
    kind: &str,
    from: i64,
    to: i64,
    sections: &[String],
    now: DateTime<Utc>,
) -> anyhow::Result<Report> {
    build_with(app, kind, from, to, sections, now, online_now(app))
}

fn build_with(
    app: &App,
    kind: &str,
    from: i64,
    to: i64,
    sections: &[String],
    now: DateTime<Utc>,
    online: std::collections::HashSet<i64>,
) -> anyhow::Result<Report> {
    let started = std::time::Instant::now();
    let f = fleet(app, now, online)?;
    let weekly = kind == "weekly";
    let days = (to - from + 3_599) / 86_400;
    let aw = AWindow { days: days.max(1), hourly: weekly, since: from, now: to, kept_days: 0 };
    let mut out = Vec::new();
    // History older than the retention window is gone: said rather than
    // presented as a complete period.
    let kept = app.db.retention_days();
    let beyond = (now.timestamp() - from > kept * 86_400)
        .then(|| format!("• 数据只保留 {kept} 天，本期开头已被清理，统计不完整"));

    // Resource statistics per node, once, for both the resource section and the actions.
    let mut res: Vec<(&Node, crate::analysis::Stats, verdict::Resource, verdict::Economics)> = Vec::new();
    for n in &f.nodes {
        let mut t = Tally::default();
        app.db.analysis_rows_until(n.id, from, to, weekly, |r| t.add(&r, n.mem_total, n.disk_total))?;
        let s = t.finish(&aw, n.mem_total);
        let core = &f.cores[&n.id];
        let e = verdict::economics(&billing(n), core, &f.rates);
        let v = verdict::resource(&s, n.disk_total, f.online.contains(&n.id), n.id, core, &e, &f.rc);
        res.push((n, s, v, e));
    }

    for key in sections {
        let mut sec = Section { key: key.clone(), ..Default::default() };
        match key.as_str() {
            "status" => {
                sec.title = "节点状态".into();
                let offline: Vec<&Node> = f.nodes.iter().filter(|n| !f.online.contains(&n.id)).collect();
                sec.lines.push(format!(
                    "当前：共 {} 台，在线 {}，离线 {}",
                    f.nodes.len(),
                    f.nodes.len() - offline.len(),
                    offline.len()
                ));
                if !offline.is_empty() {
                    sec.issues += offline.len();
                    list(
                        &mut sec.lines,
                        offline.iter().map(|n| format!("• 离线：{}", n.name)).collect(),
                        "台",
                    );
                }
                let gaps: Vec<String> = res
                    .iter()
                    .filter(|(n, s, ..)| f.online.contains(&n.id) && s.coverage < 0.9)
                    .map(|(n, s, ..)| {
                        format!("• {}：统计期内约 {:.0}% 时间没有数据", n.name, (1.0 - s.coverage) * 100.0)
                    })
                    .collect();
                if !gaps.is_empty() {
                    sec.issues += gaps.len();
                    list(&mut sec.lines, gaps, "台");
                }
            }
            "resource" => {
                sec.title = "资源".into();
                sec.lines.extend(beyond.clone());
                let partial: Vec<f64> =
                    res.iter().filter(|(_, s, ..)| s.coverage < 0.9).map(|(_, s, ..)| s.coverage).collect();
                if weekly && !partial.is_empty() {
                    sec.lines.push(format!(
                        "• {} 台节点本周数据不足 90%（最低 {:.0}%），结果只代表有数据的时段",
                        partial.len(),
                        partial.iter().copied().fold(1.0, f64::min) * 100.0
                    ));
                }
                let tight: Vec<String> = res
                    .iter()
                    .filter(|(_, _, v, _)| !v.pressure.is_empty())
                    .map(|(n, _, v, _)| format!("• {}：{}", n.name, v.pressure.join("，")))
                    .collect();
                sec.issues += tight.len();
                if weekly {
                    let count = |u: Utilization| res.iter().filter(|(_, _, v, _)| v.utilization == u).count();
                    sec.lines.push(format!(
                        "资源偏紧 {}，低利用率 {}，余量充足 {}，数据不足 {}（小时汇总，P95 为小时均值的 P95）",
                        count(Utilization::Tight),
                        count(Utilization::Low),
                        count(Utilization::Roomy),
                        count(Utilization::Insufficient)
                    ));
                    let protected: Vec<String> = res
                        .iter()
                        .filter_map(|(n, _, v, _)| v.protected.map(|p| format!("{}（{p}）", n.name)))
                        .collect();
                    if !protected.is_empty() {
                        sec.lines.push(format!("低利用率但受保护：{}", protected.join("、")));
                    }
                    let review: Vec<String> = res
                        .iter()
                        .filter(|(_, _, v, _)| v.review)
                        .map(|(n, _, v, _)| match v.net_saving {
                            Some(s) => {
                                format!("• 续费评估：{}，不续费每月约省 {}", n.name, money(s, &f.rates.base))
                            }
                            None => format!("• 续费评估：{}（金额缺汇率，未计算）", n.name),
                        })
                        .collect();
                    list(&mut sec.lines, review, "台");
                } else if tight.is_empty() {
                    sec.lines.push("没有资源压力（分钟均值 P95）".into());
                }
                list(&mut sec.lines, tight, "台");
                let short =
                    res.iter().filter(|(_, _, v, _)| v.utilization == Utilization::Insufficient).count();
                if short > 0 && !weekly {
                    sec.lines.push(format!("{short} 台数据不足，未判断"));
                }
            }
            "network" => {
                sec.title = "网络".into();
                net_section(app, &f, &mut sec, from, to, weekly)?;
                if let Some(b) = &beyond {
                    sec.lines.insert(0, b.clone());
                }
            }
            "obligations" => {
                sec.title = "待办".into();
                obligations(app, &f, &mut sec);
            }
            "finance" => {
                sec.title = "费用（按月折算）".into();
                finance_section(&f, &mut sec, from, to, weekly, &res);
            }
            "actions" => {
                sec.title = "建议关注".into();
                actions(&f, &mut sec, &res);
            }
            _ => continue,
        }
        out.push(sec);
    }

    let local = |t: i64| f.zone.local(DateTime::<Utc>::from_timestamp(t, 0).unwrap_or_default());
    let title = if weekly {
        format!("📊 每周运行报告 {}–{}", local(from).format("%m-%d"), local(to - 1).format("%m-%d"))
    } else {
        format!("📋 每日巡检 {}", local(from).format("%m-%d"))
    };
    let issues: usize = out.iter().map(|s| s.issues).sum();
    let obligations: usize = out.iter().map(|s| s.obligations).sum();
    let link = link(app);
    let messages: BTreeMap<String, String> = CHANNELS
        .iter()
        .map(|c| (c.to_string(), render(&out, issues, obligations, link.as_deref(), budget(c))))
        .collect();
    let message = messages["webhook"].clone();
    Ok(Report {
        id: String::new(),
        kind: kind.into(),
        trigger: String::new(),
        generated_at: now.timestamp(),
        from,
        to,
        zone: f.zone.describe(),
        sections: out,
        title,
        message,
        messages,
        status: "not_sent".into(),
        delivery: Vec::new(),
        previous: Vec::new(),
        error: String::new(),
        took_ms: started.elapsed().as_millis() as u64,
    })
}

/// A channel's length limit.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Budget {
    Bytes(usize),
    Utf16(usize),
}

impl Budget {
    fn size(self, text: &str) -> usize {
        match self {
            Budget::Bytes(_) => text.len(),
            Budget::Utf16(_) => text.encode_utf16().count(),
        }
    }

    fn limit(self) -> usize {
        match self {
            Budget::Bytes(n) | Budget::Utf16(n) => n,
        }
    }
}

/// Telegram counts UTF-16 units up to 4096; every other channel is held to
/// the webhook's bytes (WeCom 2048, Discord 2000 characters).
pub(crate) fn budget(channel: &str) -> Budget {
    if channel == "telegram" {
        Budget::Utf16(TELEGRAM_UNITS)
    } else {
        Budget::Bytes(MESSAGE_BYTES)
    }
}

fn link(app: &App) -> Option<String> {
    (config(app).links && !app.site.is_empty())
        .then(|| format!("{}/admin/inspect", app.site.trim_end_matches('/')))
}

/// The notification text: every section present, each shortened evenly
/// until the whole fits, so a long list cannot push the money section out.
/// Plain text for every channel: the hub's Telegram messages carry no parse
/// mode, and the WeCom bot shows no Markdown, so names are sent as they are
/// and nothing needs escaping beyond the webhook body's JSON. The panel
/// keeps every line.
fn render(out: &[Section], issues: usize, obligations: usize, link: Option<&str>, b: Budget) -> String {
    let compose = |most: usize| {
        let mut text = format!("需要关注 {issues} 项，待办 {obligations} 项\n");
        for s in out {
            text.push_str(&format!("\n【{}】\n", s.title));
            for l in s.lines.iter().take(most) {
                text.push_str(l);
                text.push('\n');
            }
            if s.lines.len() > most {
                text.push_str(&format!("……本节另有 {} 行\n", s.lines.len() - most));
            }
        }
        text
    };
    let longest = out.iter().map(|s| s.lines.len()).max().unwrap_or(0).max(2);
    for most in (2..=longest).rev() {
        let text = compose(most);
        if b.size(text.trim_end()) < room(link, b) {
            return clip(&text, link, b);
        }
    }
    clip(&compose(2), link, b)
}

fn tail(link: Option<&str>) -> String {
    link.map(|l| format!("\n完整报告：{l}")).unwrap_or_default()
}

/// What the text before the link may take: the limit less the link and
/// room for the cut notice.
fn room(link: Option<&str>, b: Budget) -> usize {
    b.limit().saturating_sub(b.size(&tail(link)) + 40)
}

/// The message within the budget, cut at a line, with the link last.
fn clip(text: &str, link: Option<&str>, b: Budget) -> String {
    let tail = tail(link);
    let room = room(link, b);
    let mut out = String::new();
    for line in text.trim_end().lines() {
        if b.size(&out) + b.size(line) + 1 > room {
            out.push_str("……内容过长，其余见面板「巡检报告」");
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    format!("{}{tail}", out.trim_end())
}

fn net_section(
    app: &App,
    f: &Fleet,
    sec: &mut Section,
    from: i64,
    to: i64,
    weekly: bool,
) -> anyhow::Result<()> {
    let tasks = app.db.ping_tasks()?;
    if tasks.iter().all(|t| t.nodes.is_empty()) {
        sec.lines.push("没有分配节点的探测目标".into());
        return Ok(());
    }
    // A day reads single results. A week reads hours: the report runs after
    // the week ends, when its first hours are already past the 7 days single
    // results are kept, and a week of hours is complete. Its P50 is the
    // hourly-median approximation and it has no connection P95 or spikes, as
    // 网络分析 shows 30 days. One resolution for the whole week and for the
    // week before.
    let w = crate::network::Window {
        days: if weekly { 7 } else { 1 },
        hourly: weekly,
        since: from,
        now: to,
        kept_days: 0,
    };
    let log = crate::network::series_log(app, &tasks);
    let names: BTreeMap<i64, &str> = f.nodes.iter().map(|n| (n.id, n.name.as_str())).collect();
    let mut problems = Vec::new();
    let (mut stable, mut limited, mut short, mut better, mut worse) = (0, 0, 0, Vec::new(), Vec::new());
    // Pairs whose recorded rounds fall short of the window: said, so a part
    // is not read as the whole period.
    let mut partial: Vec<f64> = Vec::new();
    for t in &tasks {
        let series = log.get(&t.id).copied();
        let mut flagged: Vec<(String, Vec<&str>, crate::network::NodeResult)> = Vec::new();
        for node in &t.nodes {
            let (r, _) =
                crate::network::analyse(app, *node, t.id, t.interval, series, &w, &f.zone, &f.nc, false)?;
            let flags = verdict::network(&r, &f.nc, t.interval);
            let name = names.get(node).copied().unwrap_or("?").to_owned();
            if let Some(c) = r.all.coverage.filter(|c| *c < 0.9) {
                partial.push(c);
            }
            if flags.contains(&"stable") {
                stable += 1;
            }
            if flags.contains(&"limited") {
                limited += 1;
            }
            if flags.contains(&"insufficient") {
                short += 1;
            }
            if weekly && r.cmp_available {
                if let (Some(now), Some(before)) = (r.recent.p50, r.previous.p50) {
                    if before - now >= f.nc.degrade_ms && now < before * (1.0 - f.nc.degrade_ratio / 100.0) {
                        better.push(format!("{name} → {}：P50 {before:.0}→{now:.0} ms", t.name));
                    }
                }
            }
            let mut what = Vec::new();
            if flags.contains(&"failures") {
                what.push(format!(
                    "TCP 连接失败 {:.1}%（{}/{}，不是丢包）",
                    r.all.fail_rate.unwrap_or(0.0),
                    r.all.failed,
                    r.all.attempts
                ));
            }
            if flags.contains(&"peak") {
                // The flag may come from the median, the tail or spikes:
                // name each that moved, not a median that did not.
                let ms = |v: Option<f64>| v.map_or("—".into(), |v| format!("{v:.0}"));
                let mut parts = Vec::new();
                if verdict::worse(r.peak.p50, r.off.p50, &f.nc) {
                    parts.push(format!("P50 {}→{} ms", ms(r.off.p50), ms(r.peak.p50)));
                }
                if r.peak.p50_exact && verdict::worse(r.peak.p95, r.off.p95, &f.nc) {
                    parts.push(format!("P95 {}→{} ms", ms(r.off.p95), ms(r.peak.p95)));
                }
                if let (Some(p), Some(o)) = (r.peak.fail_rate, r.off.fail_rate) {
                    if p - o >= f.nc.degrade_fail_pp && r.peak.failed >= f.nc.fail_min {
                        parts.push(format!("连接失败 {o:.1}%→{p:.1}%"));
                    }
                }
                what.push(format!("高峰劣化（闲时→高峰）{}", parts.join("，")));
            }
            if flags.contains(&"volatile") {
                what.push(match r.all.spikes.filter(|s| *s > 0) {
                    Some(s) => format!("延迟波动/间歇尖峰 {s} 次"),
                    None => "延迟波动较大".into(),
                });
            }
            if flags.contains(&"decline") {
                what.push(format!(
                    "比上一期变差 P50 {}→{} ms",
                    r.previous.p50.map_or("—".into(), |v| format!("{v:.0}")),
                    r.recent.p50.map_or("—".into(), |v| format!("{v:.0}"))
                ));
                if weekly {
                    worse.push(format!("{name} → {}", t.name));
                }
            }
            if !what.is_empty() {
                problems.push(format!("• {name} → {}：{}", t.name, what.join("；")));
                flagged.push((name, flags, r));
            }
        }
        // Shared observation: the same dates, as the panel requires.
        for (flag, days_of) in [("peak", 0), ("decline", 1)] {
            let mut count: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for (name, flags, r) in &flagged {
                if flags.contains(&flag) {
                    let days = if days_of == 0 { &r.peak_days } else { &r.decline_days };
                    for d in days {
                        count.entry(d.as_str()).or_default().push(name.as_str());
                    }
                }
            }
            let dates: Vec<&str> = count
                .iter()
                .filter(|(_, v)| v.len() as i64 >= f.nc.shared_min_nodes)
                .map(|(d, _)| *d)
                .collect();
            if dates.len() >= if weekly { 2 } else { 1 } {
                let when = if dates.len() > 3 {
                    format!("{} 天（{} 至 {}）", dates.len(), dates[0], dates[dates.len() - 1])
                } else {
                    dates.join("、")
                };
                let nodes: std::collections::BTreeSet<&str> =
                    dates.iter().flat_map(|d| count[d].iter().copied()).collect();
                sec.lines.push(format!(
                    "• 共同现象（{}）：{} 到 {} 在 {} 同时{}，仅为时间重合，不说明原因",
                    if flag == "peak" { "高峰劣化" } else { "变差" },
                    nodes.into_iter().collect::<Vec<_>>().join("、"),
                    t.name,
                    when,
                    if flag == "peak" { "高峰劣化" } else { "变差" }
                ));
            }
        }
    }
    sec.issues += problems.len();
    sec.lines.insert(
        0,
        format!(
            "{}：稳定 {stable}，证据有限 {limited}，数据不足 {short}，有问题 {}",
            if weekly {
                "小时汇总（P50≈，无单次连接 P95 和尖峰）"
            } else {
                "单次探测结果"
            },
            problems.len()
        ),
    );
    if !partial.is_empty() {
        let least = partial.iter().copied().fold(1.0, f64::min);
        sec.lines.insert(
            1,
            format!(
                "• {} 组节点×目标的探测记录不足本期的 90%（最低 {:.0}%），结果只代表有记录的时段",
                partial.len(),
                least * 100.0
            ),
        );
    }
    list(&mut sec.lines, problems, "项");
    if weekly {
        if !better.is_empty() {
            sec.lines.push(format!("比上周改善：{}", better.join("；")));
        }
        if !worse.is_empty() {
            sec.lines.push(format!("比上周变差：{}", worse.join("；")));
        }
    }
    Ok(())
}

fn obligations(app: &App, f: &Fleet, sec: &mut Section) {
    let days = app
        .db
        .get("notify_expiry")
        .and_then(|v| v.parse::<i64>().ok())
        .filter(|d| (0..=365).contains(d))
        .unwrap_or(7);
    let now = Utc::now();
    let mut renewals = Vec::new();
    for n in &f.nodes {
        let Some(date) = n.expires_at.as_deref().and_then(|d| d.parse::<NaiveDate>().ok()) else { continue };
        let left = (date - Zone::billing(&n.billing_timezone, &f.zone).date(now)).num_days();
        if left <= days && f.cores[&n.id].intent != crate::assets::Intent::Drop {
            renewals.push((
                left,
                format!(
                    "• 续费：{} {} {}",
                    n.name,
                    date,
                    if left < 0 {
                        format!("已过期 {} 天", -left)
                    } else if left == 0 {
                        "今天".into()
                    } else {
                        format!("还剩 {left} 天")
                    }
                ),
            ));
        }
    }
    renewals.sort();
    let lead = crate::recovery::lead_days(app);
    let mut collect = Vec::new();
    for (id, book) in &f.books {
        let name = f.nodes.iter().find(|n| n.id == *id).map_or("?", |n| n.name.as_str());
        for p in &book.projects {
            let Some((due, left, listed)) = crate::recovery::standing(p, f.today, lead) else { continue };
            if listed {
                let who = if p.counterparty.is_empty() {
                    String::new()
                } else {
                    format!("（{}）", p.counterparty)
                };
                collect.push((
                    left,
                    format!(
                        "• 收款：{name} · {}{who} {} {} {}",
                        p.name,
                        money(p.amount, &p.currency),
                        due,
                        if left < 0 {
                            format!("已逾期 {} 天", -left)
                        } else if left == 0 {
                            "今天".into()
                        } else {
                            format!("还剩 {left} 天")
                        }
                    ),
                ));
            }
        }
    }
    collect.sort();
    sec.obligations = renewals.len() + collect.len();
    sec.issues += renewals.iter().filter(|r| r.0 < 0).count() + collect.iter().filter(|c| c.0 < 0).count();
    if sec.obligations == 0 {
        sec.lines.push(format!("{days} 天内没有续费，近期没有收款"));
    }
    list(&mut sec.lines, renewals.into_iter().map(|r| r.1).collect(), "项");
    list(&mut sec.lines, collect.into_iter().map(|c| c.1).collect(), "项");
    sec.lines.push("（续费和收款提醒照常单独发送，这里只是汇总）".into());
}

fn finance_section(
    f: &Fleet,
    sec: &mut Section,
    from: i64,
    to: i64,
    weekly: bool,
    res: &[(&Node, crate::analysis::Stats, verdict::Resource, verdict::Economics)],
) {
    let nodes: Vec<(i64, Billing, Core)> =
        f.nodes.iter().map(|n| (n.id, billing(n), f.cores[&n.id].clone())).collect();
    let t = verdict::totals(&nodes, &f.rates);
    let b = &t.base;
    sec.lines.push(format!(
        "月均成本 {}，月均预期回血 {}，每月净支出 {}{}",
        money(t.cost, b),
        money(t.recovery, b),
        money(t.net, b),
        t.coverage.map(|c| format!("，覆盖率 {:.0}%", c * 100.0)).unwrap_or_default()
    ));
    if !t.missing.is_empty() {
        sec.lines.push(format!(
            "不完整：缺少 {} 汇率的金额未计入（不按 1:1 换算）",
            t.missing.iter().map(|(c, n)| format!("{c}（{n} 台）")).collect::<Vec<_>>().join("、")
        ));
    }
    if t.excluded > 0 {
        sec.lines.push(format!("{} 台成本未填、一次性或周期无法识别，未计入", t.excluded));
    }
    if !weekly {
        sec.lines.push("以上是按月折算的周期性金额，不是当天实际收支".into());
        return;
    }
    // Cash flow of the week: confirmed payments by the date received.
    let (from_d, to_d) = (date_at(&f.zone, from), date_at(&f.zone, to - 1));
    let mut received = 0.0;
    let mut received_n = 0;
    let mut received_missing = std::collections::BTreeSet::new();
    let mut outstanding = 0.0;
    let mut outstanding_n = 0;
    for book in f.books.values() {
        for p in &book.payments {
            let Ok(d) = p.paid_on.parse::<NaiveDate>() else { continue };
            if d >= from_d && d <= to_d {
                match f.rates.to_base(p.amount, &p.currency) {
                    Some(v) => {
                        received += v;
                        received_n += 1;
                    }
                    None => {
                        received_missing.insert(p.currency.clone());
                    }
                }
            }
        }
        for p in book.projects.iter().filter(|p| p.status == crate::recovery::Status::Active) {
            let periods = crate::recovery::overdue_periods(p, f.today);
            if periods > 0 {
                outstanding_n += periods;
                match f.rates.to_base(p.amount * f64::from(periods), &p.currency) {
                    Some(v) => outstanding += v,
                    None => {
                        received_missing.insert(p.currency.clone());
                    }
                }
            }
        }
    }
    sec.lines.push(format!(
        "本周实际确认收款 {}（{received_n} 笔）；逾期未收 {}（{outstanding_n} 期）",
        money(received, b),
        money(outstanding, b)
    ));
    // Renewals falling due in the next 30 days, each at its full cycle price.
    let horizon = f.today + Days::days(30);
    let mut upcoming = 0.0;
    let mut upcoming_n = 0;
    for n in &f.nodes {
        let Some(d) = n.expires_at.as_deref().and_then(|d| d.parse::<NaiveDate>().ok()) else { continue };
        if d >= f.today
            && d <= horizon
            && n.price > 0.0
            && f.cores[&n.id].intent != crate::assets::Intent::Drop
        {
            if let Some(v) = f.rates.to_base(n.price, &n.currency) {
                upcoming += v;
                upcoming_n += 1;
            }
        }
    }
    sec.lines.push(format!("未来 30 天续费支出 {}（{upcoming_n} 笔，整期价格）", money(upcoming, b)));
    let review: f64 = res.iter().filter_map(|(_, _, v, _)| v.net_saving).sum();
    let mut saving = Vec::new();
    if t.dropping > 0 {
        saving.push(format!("已标记到期不续 {} 台，每月 {}", t.dropping, money(t.savings, b)));
    }
    if review >= 0.005 {
        saving.push(format!("续费评估候选每月约 {}（与上一项不重复）", money(review, b)));
    }
    if !saving.is_empty() {
        sec.lines.push(format!("潜在节省：{}", saving.join("；")));
    }
    if !received_missing.is_empty() {
        sec.lines.push(format!(
            "缺少 {} 汇率的收款未计入",
            received_missing.into_iter().collect::<Vec<_>>().join("、")
        ));
    }
    sec.lines.push("没有保存历史财务快照，所以不做与上周的金额对比".into());
}

fn date_at(zone: &Zone, ts: i64) -> NaiveDate {
    zone.date(DateTime::<Utc>::from_timestamp(ts, 0).unwrap_or_default())
}

fn actions(
    f: &Fleet,
    sec: &mut Section,
    res: &[(&Node, crate::analysis::Stats, verdict::Resource, verdict::Economics)],
) {
    let mut items = Vec::new();
    for (id, book) in &f.books {
        let name = f.nodes.iter().find(|n| n.id == *id).map_or("?", |n| n.name.as_str());
        for p in book.projects.iter().filter(|p| p.status == crate::recovery::Status::Active) {
            if crate::recovery::overdue_periods(p, f.today) > 0 {
                items.push(format!("确认逾期收款：{name} · {}", p.name));
            }
        }
    }
    for (n, _, v, _) in res {
        if !v.pressure.is_empty() {
            items.push(format!("检查资源压力：{}（{}）", n.name, v.pressure.join("，")));
        }
    }
    for (n, _, v, e) in res {
        if v.review {
            items.push(format!(
                "评估低利用率付费节点：{}{}",
                n.name,
                e.net.map(|x| format!("（每月净支出 {}）", money(x, &f.rates.base))).unwrap_or_default()
            ));
        }
    }
    sec.issues = items.len();
    if items.is_empty() {
        sec.lines.push("暂无需要处理的事项".into());
    }
    let numbered: Vec<String> =
        items.into_iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect();
    list(&mut sec.lines, numbered, "项");
    sec.lines.push("（建议仅供参考，不会自动修改任何设置）".into());
}

// ---- storing and sending ----

fn store_report(app: &App, r: &mut Report) {
    if r.id.is_empty() {
        r.id = format!("{:012}-{}", r.generated_at, r.kind);
    }
    if let Err(e) = app
        .db
        .set(&format!("{REPORT_PREFIX}{}", r.id), &serde_json::to_string(r).expect("a report serializes"))
    {
        warn!("storing an inspection report failed: {e:#}");
    }
    prune(app);
}

/// Sends a report to the channels selected for its kind, each its own text
/// within its own limit. With `retry`, a channel that failed for certain is
/// queued for its one automatic retry; a test send and a manual resend are
/// not retried.
async fn send_report(app: &App, r: &mut Report, retry: bool) {
    if r.id.is_empty() {
        r.id = format!("{:012}-{}", r.generated_at, r.kind);
    }
    let c = config(app);
    let event = if r.kind == "weekly" { "report_weekly" } else { "report_daily" };
    let link = link(app);
    let issues: usize = r.sections.iter().map(|s| s.issues).sum();
    let obligations: usize = r.sections.iter().map(|s| s.obligations).sum();
    let mut notes = Vec::new();
    for id in c.channels.of(&r.kind) {
        let text = render(&r.sections, issues, obligations, link.as_deref(), budget(id));
        r.messages.insert(id.clone(), text.clone());
        notes.push((id.clone(), Note { event, title: r.title.clone(), message: text, ..Default::default() }));
    }
    r.delivery = deliver_to(app, &notes).await.into_iter().map(Into::into).collect();
    if retry && c.retry {
        let due = Utc::now().timestamp() + RETRY_AFTER;
        let mut queue = Vec::new();
        for d in r.delivery.iter_mut().filter(|d| !d.ok && d.definite) {
            d.retry_at = Some(due);
            let note = &notes.iter().find(|(id, _)| *id == d.id).expect("sent").1;
            queue.push(Retry {
                due,
                channel: d.id.clone(),
                routes: vec![r.kind.clone()],
                report: Some(r.id.clone()),
                events: Vec::new(),
                event: event.into(),
                title: note.title.clone(),
                message: note.message.clone(),
            });
        }
        enqueue(app, queue);
    }
    r.status = status_of(&r.delivery).into();
}

// ---- the one automatic retry ----

/// A delivery that failed for certain, to be tried once more. It carries the
/// text that failed, so the retry sends exactly that, and where to record
/// the outcome.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Retry {
    pub due: i64,
    pub channel: String,
    /// The kinds (`Routes::of`) the message was sent as: the retry goes out
    /// only while the channel is still selected for one of them.
    pub routes: Vec<String>,
    /// The report whose delivery record gets the outcome.
    pub report: Option<String>,
    /// Or the alert log rows that do.
    pub events: Vec<String>,
    pub event: String,
    pub title: String,
    pub message: String,
}

fn retries(app: &App) -> Vec<Retry> {
    app.db.get(RETRY_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

fn save_retries(app: &App, list: &[Retry]) {
    if let Err(e) = app.db.set(RETRY_KEY, &serde_json::to_string(list).expect("retries serialize")) {
        warn!("recording inspection retries failed: {e:#}");
    }
}

pub(crate) fn enqueue(app: &App, more: Vec<Retry>) {
    if more.is_empty() {
        return;
    }
    let mut list = retries(app);
    list.extend(more);
    if list.len() > MAX_RETRIES {
        let over = list.len() - MAX_RETRIES;
        warn!("inspection retry queue is full; dropped the {over} oldest");
        list.drain(..over);
    }
    save_retries(app, &list);
}

/// Records a retry's outcome on the delivery record it retried.
pub(crate) fn settle(records: &mut [DeliveryRecord], channel: &str, outcome: &RetryOutcome) {
    if let Some(d) = records.iter_mut().find(|d| d.id == channel && d.waiting()) {
        d.retry = Some(outcome.clone());
    }
}

/// Sends the retries that are due, each once. Each is taken off the queue
/// before it is sent, so a crash mid-send loses it rather than sending it a
/// third time.
async fn run_retries(app: &App, now: i64) {
    let mut list = retries(app);
    if !list.iter().any(|r| r.due <= now) {
        return;
    }
    let due: Vec<Retry> = list.iter().filter(|r| r.due <= now).cloned().collect();
    list.retain(|r| r.due > now);
    save_retries(app, &list);
    let c = config(app);
    let configured = crate::notify::channel_ids(app);
    for r in due {
        // Enhanced fork (Phase 11): 暴露面监控 chooses its channels in its own
        // settings, leaving inspect_config as custom.7 parses it.
        let selected = c.retry
            && r.routes.iter().any(|k| {
                if k == "exposure" {
                    crate::exposure::config(app).channels.contains(&r.channel)
                } else {
                    c.channels.of(k).contains(&r.channel)
                }
            });
        let outcome = if !selected {
            RetryOutcome {
                at: now,
                ok: false,
                definite: true,
                error: "未重试：该渠道已不再选用，或已关闭自动重试".into(),
            }
        } else if !configured.contains(&r.channel.as_str()) {
            RetryOutcome {
                at: now, ok: false, definite: true, error: "未重试：该渠道已删除".into()
            }
        } else {
            let event = match r.event.as_str() {
                "report_daily" => "report_daily",
                "report_weekly" => "report_weekly",
                "exposure" => "exposure",
                _ => "anomaly",
            };
            let note =
                Note { event, title: r.title.clone(), message: r.message.clone(), ..Default::default() };
            match deliver_to(app, &[(r.channel.clone(), note)]).await.pop() {
                Some(d) => RetryOutcome { at: now, ok: d.ok, definite: d.definite, error: d.error },
                None => {
                    RetryOutcome {
                        at: now, ok: false, definite: true, error: "未重试：该渠道已删除".into()
                    }
                }
            }
        };
        info!(
            "inspection retry via {}: {}",
            r.channel,
            if outcome.ok { "delivered" } else { &outcome.error }
        );
        if let Some(id) = &r.report {
            let key = format!("{REPORT_PREFIX}{id}");
            if let Some(mut rep) = app.db.get(&key).and_then(|v| serde_json::from_str::<Report>(&v).ok()) {
                settle(&mut rep.delivery, &r.channel, &outcome);
                rep.status = status_of(&rep.delivery).into();
                if let Err(e) = app.db.set(&key, &serde_json::to_string(&rep).expect("a report serializes")) {
                    warn!("recording a retry failed: {e:#}");
                }
            }
        }
        for key in &r.events {
            // Enhanced fork (Phase 11): 暴露面监控's rows have their own shape.
            if key.starts_with(crate::exposure::LOG_PREFIX) {
                crate::exposure::settle(app, key, &r.channel, &outcome);
                continue;
            }
            if let Some(mut e) = app.db.get(key).and_then(|v| serde_json::from_str::<Event>(&v).ok()) {
                settle(&mut e.deliveries, &r.channel, &outcome);
                e.delivery = status_of(&e.deliveries).into();
                if let Err(err) = app.db.set(key, &serde_json::to_string(&e).expect("an event serializes")) {
                    warn!("recording a retry failed: {err:#}");
                }
            }
        }
    }
}

/// Drops reports and alert records past their retention.
fn prune(app: &App) {
    let c = config(app).retention;
    let now = Utc::now().timestamp();
    let mut drop = Vec::new();
    if let Ok(rows) = app.db.prefixed(REPORT_PREFIX) {
        for (k, _) in rows {
            let id = &k[REPORT_PREFIX.len()..];
            let ts: i64 = id.split('-').next().and_then(|t| t.parse().ok()).unwrap_or(0);
            let keep =
                if id.ends_with("weekly") { i64::from(c.weekly_weeks) * 7 } else { i64::from(c.daily_days) }
                    * 86_400;
            if now - ts > keep {
                drop.push(k);
            }
        }
    }
    if let Ok(rows) = app.db.prefixed(LOG_PREFIX) {
        let n = rows.len();
        for (i, (k, _)) in rows.into_iter().enumerate() {
            let ts: i64 = k[LOG_PREFIX.len()..].split('-').next().and_then(|t| t.parse().ok()).unwrap_or(0);
            if now - ts > i64::from(c.alert_days) * 86_400 || i + MAX_LOG < n {
                drop.push(k);
            }
        }
    }
    if !drop.is_empty() {
        if let Err(e) = app.db.forget_keys(&drop) {
            warn!("pruning inspection history failed: {e:#}");
        }
    }
}

// ---- alerts ----

/// One condition's lifecycle. Absent from the map is normal.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct AlertState {
    /// pending | active
    pub state: String,
    pub streak: u32,
    pub ok_streak: u32,
    pub since: i64,
    pub notified: i64,
    pub value: String,
    pub node: i64,
    pub label: String,
    /// Evaluations with data since `since`, and how many of them breached.
    pub checks: u32,
    pub hits: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Alerts2 {
    pub open: BTreeMap<String, AlertState>,
    /// When each condition last recovered, for the cooldown.
    pub resolved: BTreeMap<String, i64>,
}

pub(crate) fn alerts_state(app: &App) -> Alerts2 {
    app.db.get(ALERTS_KEY).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// What one evaluation found for one condition.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    Breach(String),
    Normal,
    /// Not enough data, the node offline, the probe unassigned: no transition.
    Unknown,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct Event {
    pub at: i64,
    /// active | recovered | reminder | closed
    pub kind: String,
    pub id: String,
    pub label: String,
    pub value: String,
    /// The notification it went out in: sent | partial | failed | uncertain |
    /// retrying | no_channel | suppressed (cooldown) | off (recovery notices
    /// switched off)
    pub delivery: String,
    /// Per channel, with any retry.
    pub deliveries: Vec<DeliveryRecord>,
    /// First breaching evaluation, evaluations with data since, and breaches.
    pub since: i64,
    pub checks: u32,
    pub hits: u32,
}

/// Advances every condition by one evaluation. Returns the events to log and
/// notify, the open map updated in place. `now` and `readings` are the
/// evaluation; ids not read this time (a node or probe gone) are closed.
pub fn step(
    state: &mut Alerts2,
    readings: &BTreeMap<String, (i64, String, Reading)>,
    c: &Alerts,
    now: i64,
) -> Vec<Event> {
    let mut events = Vec::new();
    let cooldown = i64::from(c.cooldown_hours) * 3_600;
    state.resolved.retain(|_, t| now - *t < cooldown.max(3_600));
    for (id, (node, label, reading)) in readings {
        let entry = state.open.get(id).cloned();
        match (entry, reading) {
            (None, Reading::Breach(v)) => {
                let mut a = AlertState {
                    state: "pending".into(),
                    streak: 1,
                    since: now,
                    value: v.clone(),
                    node: *node,
                    label: label.clone(),
                    checks: 1,
                    hits: 1,
                    ..Default::default()
                };
                if c.confirm <= 1 {
                    a.state = "active".into();
                }
                state.open.insert(id.clone(), a);
            }
            (Some(mut a), Reading::Breach(v)) => {
                a.value = v.clone();
                // The id is stable; the label follows a renamed node or probe.
                a.label = label.clone();
                a.ok_streak = 0;
                a.checks += 1;
                a.hits += 1;
                if a.state == "pending" {
                    a.streak += 1;
                    if a.streak >= c.confirm {
                        a.state = "active".into();
                    }
                }
                state.open.insert(id.clone(), a);
            }
            (Some(mut a), Reading::Normal) => {
                a.label = label.clone();
                if a.state == "pending" {
                    state.open.remove(id);
                } else {
                    a.ok_streak += 1;
                    a.checks += 1;
                    if a.ok_streak >= c.recover {
                        state.open.remove(id);
                        state.resolved.insert(id.clone(), now);
                        events.push(Event {
                            at: now,
                            kind: "recovered".into(),
                            id: id.clone(),
                            label: a.label.clone(),
                            value: a.value.clone(),
                            since: a.since,
                            checks: a.checks,
                            hits: a.hits,
                            ..Default::default()
                        });
                    } else {
                        state.open.insert(id.clone(), a);
                    }
                }
            }
            (_, Reading::Unknown) | (None, Reading::Normal) => {}
        }
    }
    // Conditions no longer evaluated at all (node deleted, probe unassigned,
    // category switched off): closed without a recovery notice.
    let gone: Vec<String> = state.open.keys().filter(|k| !readings.contains_key(*k)).cloned().collect();
    for id in gone {
        let a = state.open.remove(&id).expect("listed");
        if a.state == "active" {
            events.push(Event {
                at: now,
                kind: "closed".into(),
                id,
                label: a.label,
                value: "停止评估".into(),
                delivery: "off".into(),
                since: a.since,
                checks: a.checks,
                hits: a.hits,
                ..Default::default()
            });
        }
    }
    // Newly active, and reminders.
    for (id, a) in state.open.iter_mut() {
        if a.state != "active" {
            continue;
        }
        if a.notified == 0 {
            let cooled = state.resolved.get(id).is_some_and(|t| now - *t < cooldown);
            a.notified = now;
            events.push(Event {
                at: now,
                kind: "active".into(),
                id: id.clone(),
                label: a.label.clone(),
                value: a.value.clone(),
                delivery: if cooled { "suppressed".into() } else { String::new() },
                since: a.since,
                checks: a.checks,
                hits: a.hits,
                ..Default::default()
            });
        } else if c.remind_hours > 0 && now - a.notified >= i64::from(c.remind_hours) * 3_600 {
            a.notified = now;
            events.push(Event {
                at: now,
                kind: "reminder".into(),
                id: id.clone(),
                label: a.label.clone(),
                value: a.value.clone(),
                since: a.since,
                checks: a.checks,
                hits: a.hits,
                ..Default::default()
            });
        }
    }
    events
}

fn online_now(app: &App) -> std::collections::HashSet<i64> {
    app.agents.read().unwrap_or_else(|e| e.into_inner()).keys().copied().collect()
}

/// Reads every enabled condition over the last hour.
fn readings(
    app: &App,
    now: i64,
    online: &std::collections::HashSet<i64>,
) -> anyhow::Result<BTreeMap<String, (i64, String, Reading)>> {
    let c = config(app).alerts;
    let rc = crate::analysis::config(app);
    let nc = crate::network::config(app);
    let mut out = BTreeMap::new();
    let from = now - EVAL_WINDOW;
    let w = AWindow { days: 1, hourly: false, since: from, now, kept_days: 0 };
    let nodes = app.db.nodes()?;
    for n in &nodes {
        let mut t = Tally::default();
        // Offline is unknown whatever the rows say: not read at all.
        if online.contains(&n.id) {
            app.db.analysis_rows_until(n.id, from, now, false, |r| t.add(&r, n.mem_total, n.disk_total))?;
        }
        let s = t.finish(&w, n.mem_total);
        let known = online.contains(&n.id) && s.coverage >= 0.5;
        let read = |breach: Option<String>| match (known, breach) {
            (false, _) => Reading::Unknown,
            (true, Some(v)) => Reading::Breach(v),
            (true, None) => Reading::Normal,
        };
        if c.cpu {
            // The mean beside the P95 tells a sustained load from bursts: a
            // P95 at the threshold needs only 3 of the hour's 60 minutes there.
            let b = s.cpu_p95.filter(|p| *p >= rc.tight_cpu_p95).map(|p| {
                format!("近 1 小时 CPU P95 {p:.0}%，均值 {:.0}%（分钟均值）", s.cpu_avg.unwrap_or(0.0))
            });
            out.insert(format!("res:{}:cpu", n.id), (n.id, format!("{} CPU 持续偏高", n.name), read(b)));
        }
        if c.mem && !s.capacity_changed {
            let b = s
                .mem_p95
                .filter(|p| *p >= rc.tight_mem_p95)
                .map(|p| format!("近 1 小时内存 P95 {p:.0}%，均值 {:.0}%", s.mem_avg.unwrap_or(0.0)));
            out.insert(format!("res:{}:mem", n.id), (n.id, format!("{} 内存持续偏高", n.name), read(b)));
        }
        if c.disk && n.disk_total > 0 {
            let b = s
                .disk_used
                .map(|d| d as f64 / n.disk_total as f64 * 100.0)
                .filter(|p| *p >= rc.tight_disk)
                .map(|p| format!("磁盘已用 {p:.0}%"));
            out.insert(format!("res:{}:disk", n.id), (n.id, format!("{} 磁盘空间不足", n.name), read(b)));
        }
    }
    if c.net_fail || c.net_latency || c.net_spikes {
        let names: BTreeMap<i64, &str> = nodes.iter().map(|n| (n.id, n.name.as_str())).collect();
        let tasks = app.db.ping_tasks()?;
        let log = crate::network::series_log(app, &tasks);
        for t in &tasks {
            let series = log.get(&t.id).copied();
            for node in &t.nodes {
                let (mut last, mut base) =
                    (crate::network::Slice::default(), crate::network::Slice::default());
                if online.contains(node) {
                    let start =
                        series.map_or(now - 86_400 - EVAL_WINDOW, |s| s.max(now - 86_400 - EVAL_WINDOW));
                    app.db.probe_rows(*node, t.id, start, now, |ts, l| {
                        if ts >= from {
                            last.result(ts, l)
                        } else {
                            base.result(ts, l)
                        }
                    })?;
                }
                let last = last.finish_with(t.interval, EVAL_WINDOW, 60, nc.spike_ms);
                let base = base.finish_with(t.interval, 86_400, 0, nc.spike_ms);
                let expected = EVAL_WINDOW as f64 / t.interval as f64;
                let known = online.contains(node)
                    && (last.attempts as f64) >= (expected * 0.5).max(10.0)
                    && series.is_none_or(|s| s <= from);
                let name = names.get(node).copied().unwrap_or("?");
                let read = |breach: Option<String>| match (known, breach) {
                    (false, _) => Reading::Unknown,
                    (true, Some(v)) => Reading::Breach(v),
                    (true, None) => Reading::Normal,
                };
                if c.net_fail {
                    let b = (last.fail_rate.is_some_and(|f| f >= nc.fail_rate) && last.failed >= nc.fail_min)
                        .then(|| {
                            format!(
                                "近 1 小时 TCP 连接失败 {}/{}（{:.1}%，不是丢包）",
                                last.failed,
                                last.attempts,
                                last.fail_rate.unwrap_or(0.0)
                            )
                        });
                    out.insert(
                        format!("net:{node}:{}:fail", t.id),
                        (*node, format!("{name} → {} 连接失败增多", t.name), read(b)),
                    );
                }
                if c.net_latency {
                    let enough_base = base.attempts as f64 >= (86_400.0 / t.interval as f64) * 0.3;
                    let b = match (last.p50, base.p50) {
                        (Some(n), Some(b))
                            if enough_base
                                && n - b >= nc.degrade_ms
                                && (n - b) / b.max(1.0) * 100.0 >= nc.degrade_ratio =>
                        {
                            Some(format!("近 1 小时 P50 {n:.0} ms，此前 24 小时 {b:.0} ms"))
                        }
                        _ => None,
                    };
                    let r = if enough_base { read(b) } else { Reading::Unknown };
                    out.insert(
                        format!("net:{node}:{}:latency", t.id),
                        (*node, format!("{name} → {} 延迟明显升高", t.name), r),
                    );
                }
                if c.net_spikes {
                    let share = match last.spikes {
                        Some(s) if last.answered > 0 => s as f64 / last.answered as f64 * 100.0,
                        _ => 0.0,
                    };
                    let b = (share >= nc.spike_share && last.spikes.unwrap_or(0) >= nc.fail_min).then(|| {
                        format!(
                            "近 1 小时 {} 次延迟尖峰（{share:.1}%），最大 {} ms",
                            last.spikes.unwrap_or(0),
                            last.max.unwrap_or(0)
                        )
                    });
                    out.insert(
                        format!("net:{node}:{}:spikes", t.id),
                        (*node, format!("{name} → {} 间歇性延迟尖峰", t.name), read(b)),
                    );
                }
            }
        }
    }
    Ok(out)
}

/// One message for the events of an evaluation that go to one channel,
/// grouped, within that channel's limit.
///
/// Evaluations look at the last hour every 15 minutes, so consecutive
/// windows overlap by 45 minutes: N breaching evaluations in a row mean the
/// condition kept recurring over about N/4 + 1 hours, not that it held every
/// minute. The text says so, gives the span, and for CPU and memory the mean
/// beside the P95.
fn alert_note(events: &[&Event], c: &Alerts, zone: &Zone, b: Budget) -> Option<Note> {
    if events.is_empty() {
        return None;
    }
    let clock = |t: i64, day: bool| {
        let at = zone.local(DateTime::<Utc>::from_timestamp(t, 0).unwrap_or_default());
        at.format(if day { "%m-%d %H:%M" } else { "%H:%M" }).to_string()
    };
    let listed = if matches!(b, Budget::Utf16(_)) { LISTED * 3 } else { LISTED };
    let group = |k: &str| events.iter().filter(|e| e.kind == k).collect::<Vec<_>>();
    let (active, reminders, recovered) = (group("active"), group("reminder"), group("recovered"));
    let mut lines = Vec::new();
    let mut part = |title: &str, list: &[&&Event]| {
        if list.is_empty() {
            return;
        }
        lines.push(format!("【{title}（{}）】", list.len()));
        for e in list.iter().take(listed) {
            let first = e.since - EVAL_WINDOW;
            match e.kind.as_str() {
                "active" => {
                    lines.push(format!("• {}：{}", e.label, e.value));
                    lines.push(format!(
                        "  {} 起连续 {} 次检查超出，覆盖约 {:.1} 小时",
                        clock(first, false),
                        e.hits,
                        (e.at - first) as f64 / 3_600.0
                    ));
                }
                "reminder" => {
                    lines.push(format!("• {}：{}", e.label, e.value));
                    lines.push(format!(
                        "  自 {} 起，有数据的 {} 次检查中 {} 次超出",
                        clock(first, true),
                        e.checks,
                        e.hits
                    ));
                }
                _ => lines.push(format!("• {}（此前 {}），连续 {} 次检查正常", e.label, e.value, c.recover)),
            }
        }
        if list.len() > listed {
            lines.push(format!("……另外 {} 项", list.len() - listed));
        }
    };
    part("新出现", &active);
    part("仍未恢复", &reminders);
    part("已恢复", &recovered);
    if !active.is_empty() || !reminders.is_empty() {
        lines.push(String::new());
        lines.push(
            "说明：每 15 分钟检查一次最近 1 小时，相邻检查的时段互相重叠。连续超出表示这段时间里反复出现，不代表每分钟都处于高位；P95 高而均值低是间歇高峰，两者都高才是持续高负载。"
                .into(),
        );
    }
    let title = match (active.len(), recovered.len(), reminders.len()) {
        (a, 0, 0) if a > 0 => format!("⚠️ {a} 项异常"),
        (0, 0, m) if m > 0 => format!("⏰ {m} 项异常仍未恢复"),
        (0, r, 0) => format!("✅ {r} 项异常已恢复"),
        (a, r, m) => format!("⚠️ 异常 {a} 项新出现，{m} 项未恢复，{r} 项已恢复"),
    };
    Some(Note {
        event: "anomaly",
        node: String::new(),
        title,
        message: clip(&lines.join("\n"), None, b),
        ..Default::default()
    })
}

async fn evaluate(
    app: &App,
    now: i64,
    online: &std::collections::HashSet<i64>,
) -> anyhow::Result<Vec<Event>> {
    let cfg = config(app);
    let c = cfg.alerts.clone();
    let read = readings(app, now, online)?;
    let mut state = alerts_state(app);
    let mut events = step(&mut state, &read, &c, now);
    // Persisted before anything is sent: a crash during delivery does not
    // notify twice, at the cost of possibly not at all (as upstream alerts).
    app.db.set(ALERTS_KEY, &serde_json::to_string(&state).expect("alerts serialize"))?;
    let keys: Vec<String> = (0..events.len()).map(|i| format!("{LOG_PREFIX}{now:012}-{i:04}")).collect();
    // Alerts and reminders go to the alert channels, recoveries to the
    // recovery channels; each channel gets one message with its share.
    let route = |e: &Event| if e.kind == "recovered" { "recovery" } else { "alerts" };
    let sendable = |e: &Event| e.delivery.is_empty() && (e.kind != "recovered" || c.recovery_notice);
    let zone = app.db.hub_zone();
    let mut notes = Vec::new();
    let mut members: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for id in CHANNELS {
        let idx: Vec<usize> = (0..events.len())
            .filter(|i| sendable(&events[*i]) && cfg.channels.of(route(&events[*i])).iter().any(|x| x == id))
            .collect();
        let list: Vec<&Event> = idx.iter().map(|i| &events[*i]).collect();
        if let Some(note) = alert_note(&list, &c, &zone, budget(id)) {
            notes.push((id.to_string(), note));
            members.insert(id.to_string(), idx);
        }
    }
    let mut records: Vec<DeliveryRecord> = if notes.is_empty() {
        Vec::new()
    } else {
        deliver_to(app, &notes).await.into_iter().map(Into::into).collect()
    };
    let mut queue = Vec::new();
    for d in records.iter_mut().filter(|d| !d.ok && d.definite && cfg.retry) {
        let due = now + RETRY_AFTER;
        d.retry_at = Some(due);
        let idx = &members[&d.id];
        let note = &notes.iter().find(|(id, _)| *id == d.id).expect("sent").1;
        let routes: std::collections::BTreeSet<String> =
            idx.iter().map(|i| route(&events[*i]).to_owned()).collect();
        queue.push(Retry {
            due,
            channel: d.id.clone(),
            routes: routes.into_iter().collect(),
            report: None,
            events: idx.iter().map(|i| keys[*i].clone()).collect(),
            event: "anomaly".into(),
            title: note.title.clone(),
            message: note.message.clone(),
        });
    }
    for (i, e) in events.iter_mut().enumerate() {
        if !e.delivery.is_empty() {
            continue;
        }
        if e.kind == "recovered" && !c.recovery_notice {
            e.delivery = "off".into();
            continue;
        }
        e.deliveries =
            records.iter().filter(|d| members.get(&d.id).is_some_and(|m| m.contains(&i))).cloned().collect();
        e.delivery = status_of(&e.deliveries).into();
    }
    for (key, e) in keys.iter().zip(&events) {
        app.db.set(key, &serde_json::to_string(e).expect("an event serializes"))?;
    }
    enqueue(app, queue);
    if !events.is_empty() {
        info!("inspection: {} alert events", events.len());
    }
    Ok(events)
}

// ---- scheduling ----

/// One inspection job at a time, scheduled or by hand.
pub(crate) static JOB: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn due_daily(c: &Daily, s: &Sched, local: chrono::DateTime<chrono::FixedOffset>) -> bool {
    c.enabled
        && time_of(&c.time).is_some_and(|t| local.time() >= t)
        && s.daily_last.as_deref() != Some(&local.date_naive().to_string())
}

fn due_weekly(c: &Weekly, s: &Sched, local: chrono::DateTime<chrono::FixedOffset>) -> bool {
    c.enabled
        && local.weekday().number_from_monday() == c.weekday
        && time_of(&c.time).is_some_and(|t| local.time() >= t)
        && s.weekly_last.as_deref() != Some(&local.date_naive().to_string())
}

/// The completed day before `today`, and the completed Monday–Sunday week
/// before the one holding `today`.
fn daily_window(zone: &Zone, today: NaiveDate) -> (i64, i64) {
    (midnight(zone, today - Days::days(1)), midnight(zone, today))
}

fn weekly_window(zone: &Zone, today: NaiveDate) -> (i64, i64) {
    let monday = today - Days::days(i64::from(today.weekday().num_days_from_monday()));
    (midnight(zone, monday - Days::days(7)), midnight(zone, monday))
}

async fn tick(app: &Shared) {
    let Ok(_job) = JOB.try_lock() else { return };
    let now = Utc::now();
    scheduled_reports(app, now, &crate::analysis::GATE).await;
    let c = config(app);
    if c.alerts.enabled {
        let mut s = sched(app);
        let slot = now.timestamp().div_euclid(EVAL_EVERY) * EVAL_EVERY;
        if slot > s.eval_last {
            s.eval_last = slot;
            save_sched(app, &s);
            let _gate = crate::analysis::GATE.acquire().await;
            if let Err(e) = evaluate(app, now.timestamp(), &online_now(app)).await {
                warn!("evaluating alerts failed: {e:#}");
            }
            prune(app);
        }
    }
    run_retries(app, now.timestamp()).await;
}

/// Builds and sends the reports that are due.
///
/// Missed-report policy: a report is due only on its own day. A hub down for
/// the whole day skips it; nothing is sent in arrears.
///
/// Within the day: a busy analysis slot leaves the report due, and the next
/// minute's check tries again, so contention delays it and never skips it.
/// A build that fails is recorded as a failed build (`build_failed`, distinct
/// from a failed delivery) and tried again 15 minutes later, `BUILD_TRIES`
/// times in all. Each attempt is counted before it starts, so a build that
/// crashes the hub is not repeated in a loop; once a build succeeds the day
/// is marked done before anything is sent, so a crash while sending does not
/// send it twice.
async fn scheduled_reports(app: &Shared, now: DateTime<Utc>, slots: &tokio::sync::Semaphore) {
    let c = config(app);
    let mut s = sched(app);
    let zone = app.db.hub_zone();
    let local = zone.local(now);
    let today = local.date_naive();
    let date = today.to_string();
    for kind in ["daily", "weekly"] {
        let due =
            if kind == "daily" { due_daily(&c.daily, &s, local) } else { due_weekly(&c.weekly, &s, local) };
        if !due {
            continue;
        }
        let done = |s: &mut Sched| {
            if kind == "daily" {
                s.daily_last = Some(date.clone())
            } else {
                s.weekly_last = Some(date.clone())
            }
            s.tries.remove(kind);
        };
        let mut t = s
            .tries
            .get(kind)
            .filter(|t| t.date == date)
            .cloned()
            .unwrap_or_else(|| Try { date: date.clone(), ..Default::default() });
        if t.n >= BUILD_TRIES {
            // Every attempt used, the last one by a hub that did not survive it.
            done(&mut s);
            save_sched(app, &s);
            continue;
        }
        if now.timestamp() < t.next {
            continue;
        }
        let Ok(gate) = slots.try_acquire() else {
            info!("{kind} report waits for a free analysis slot");
            continue;
        };
        t.n += 1;
        t.next = now.timestamp() + RETRY_AFTER;
        s.tries.insert(kind.into(), t.clone());
        save_sched(app, &s);
        let (from, to) =
            if kind == "daily" { daily_window(&zone, today) } else { weekly_window(&zone, today) };
        let sections = if kind == "daily" { c.daily.sections.clone() } else { c.weekly.sections.clone() };
        let built = {
            let app = app.clone();
            let kind = kind.to_owned();
            tokio::task::spawn_blocking(move || build(&app, &kind, from, to, &sections, now)).await
        };
        drop(gate);
        let error = match built {
            Ok(Ok(mut r)) => {
                done(&mut s);
                save_sched(app, &s);
                r.trigger = "schedule".into();
                let quiet = kind == "daily"
                    && c.daily.only_issues
                    && r.sections.iter().all(|x| x.issues == 0 && x.obligations == 0);
                if quiet {
                    r.status = "quiet".into();
                } else {
                    send_report(app, &mut r, true).await;
                }
                store_report(app, &mut r);
                info!("{kind} report {}: {}", r.id, r.status);
                continue;
            }
            Ok(Err(e)) => format!("{e:#}"),
            Err(e) => format!("生成过程意外中止：{e}"),
        };
        warn!("building the {kind} report failed (attempt {} of {BUILD_TRIES}): {error}", t.n);
        let local = |ts: i64| zone.local(DateTime::<Utc>::from_timestamp(ts, 0).unwrap_or_default());
        let what = if kind == "weekly" {
            format!("📊 每周运行报告 {}–{}", local(from).format("%m-%d"), local(to - 1).format("%m-%d"))
        } else {
            format!("📋 每日巡检 {}", local(from).format("%m-%d"))
        };
        let last = t.n >= BUILD_TRIES;
        let mut r = Report {
            kind: kind.into(),
            trigger: "schedule".into(),
            generated_at: now.timestamp(),
            from,
            to,
            zone: zone.describe(),
            title: format!(
                "{what}（生成失败，第 {}/{BUILD_TRIES} 次{}）",
                t.n,
                if last { "，今天不再重试" } else { "，15 分钟后重试" }
            ),
            status: "build_failed".into(),
            error,
            ..Default::default()
        };
        r.id = format!("{:012}-{kind}", now.timestamp());
        store_report(app, &mut r);
        if last {
            done(&mut s);
            save_sched(app, &s);
        }
    }
}

/// Checks once a minute whether a report or an evaluation is due. With
/// everything switched off it reads two settings and does nothing else.
pub async fn run(app: Shared) {
    let mut every = tokio::time::interval(std::time::Duration::from_secs(60));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        tick(&app).await;
    }
}

// ---- API ----

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    kind: String,
    #[serde(default)]
    send: bool,
    /// Keep in the history; a preview is not kept.
    #[serde(default)]
    keep: bool,
}

/// `GET /api/inspect`: settings, schedule, recent reports (summaries),
/// open alerts and recent alert events.
pub async fn overview(_: Admin, State(app): State<Shared>) -> Response {
    let reports: Vec<serde_json::Value> = match app.db.prefixed(REPORT_PREFIX) {
        Ok(rows) => rows
            .iter()
            .rev()
            .filter_map(|(_, v)| serde_json::from_str::<Report>(v).ok())
            .map(|r| json!({"id": r.id, "kind": r.kind, "trigger": r.trigger, "generated_at": r.generated_at, "from": r.from, "to": r.to,
                            "title": r.title, "status": r.status, "issues": r.sections.iter().map(|s| s.issues).sum::<usize>(),
                            "obligations": r.sections.iter().map(|s| s.obligations).sum::<usize>(), "took_ms": r.took_ms}))
            .collect(),
        Err(e) => return fail(e),
    };
    let log: Vec<Event> = match app.db.prefixed(LOG_PREFIX) {
        Ok(rows) => rows.iter().rev().take(200).filter_map(|(_, v)| serde_json::from_str(v).ok()).collect(),
        Err(e) => return fail(e),
    };
    let zone = app.db.hub_zone();
    let offset = zone.offset(Utc::now()).local_minus_utc();
    // The queue without the texts.
    let pending: Vec<serde_json::Value> = retries(&app)
        .iter()
        .map(|r| json!({"due": r.due, "channel": r.channel, "title": r.title, "report": r.report, "events": r.events.len()}))
        .collect();
    Json(json!({
        "config": config(&app), "defaults": Config::default(), "schedule": sched(&app),
        "zone": { "name": app.db.get("timezone").unwrap_or_default(), "offset": offset }, "channels": crate::notify::channel_ids(&app),
        "reports": reports, "alerts": alerts_state(&app).open, "log": log, "retries": pending,
    }))
    .into_response()
}

/// `GET /api/inspect/reports/{id}`: one stored snapshot.
pub async fn report(_: Admin, State(app): State<Shared>, Path(id): Path<String>) -> Response {
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || id.len() > 40 {
        return answer(StatusCode::BAD_REQUEST, "报告编号不对");
    }
    match app.db.lookup(&format!("{REPORT_PREFIX}{id}")) {
        Ok(Some(v)) => (StatusCode::OK, [("content-type", "application/json")], v).into_response(),
        Ok(None) => answer(StatusCode::NOT_FOUND, "报告不存在，可能已过保留期"),
        Err(e) => fail(e),
    }
}

/// `POST /api/inspect/run`: builds a report over the window the schedule
/// would use now. A preview is neither kept nor sent; `keep` stores it as a
/// manual report; `send` also sends it. Neither touches the schedule.
pub async fn run_now(
    _: Admin,
    State(app): State<Shared>,
    body: Result<Json<Run>, JsonRejection>,
) -> Response {
    let Ok(Json(q)) = body else { return answer(StatusCode::BAD_REQUEST, "请求格式不对") };
    if q.kind != "daily" && q.kind != "weekly" {
        return answer(StatusCode::BAD_REQUEST, "只能生成每日或每周报告");
    }
    let Ok(_job) = JOB.try_lock() else {
        return answer(StatusCode::SERVICE_UNAVAILABLE, "巡检任务正在运行，稍后再试");
    };
    let Ok(_gate) = crate::analysis::GATE.try_acquire() else {
        return answer(StatusCode::SERVICE_UNAVAILABLE, "分析请求太多，稍后再试");
    };
    let c = config(&app);
    let now = Utc::now();
    let zone = app.db.hub_zone();
    let today = zone.date(now);
    let (from, to) = if q.kind == "daily" { daily_window(&zone, today) } else { weekly_window(&zone, today) };
    let sections = if q.kind == "daily" { c.daily.sections } else { c.weekly.sections };
    let kind = q.kind.clone();
    let built = {
        let app = app.clone();
        tokio::task::spawn_blocking(move || build(&app, &kind, from, to, &sections, now)).await
    };
    let mut r = match built {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => return fail(e),
        Err(e) => return fail(anyhow::Error::from(e)),
    };
    r.trigger = if q.send { "test".into() } else { "manual".into() };
    if q.send {
        send_report(&app, &mut r, false).await;
    }
    if q.keep || q.send {
        store_report(&app, &mut r);
    }
    Json(json!({ "report": r })).into_response()
}

/// `POST /api/inspect/reports/{id}/send`: sends a stored snapshot again, as
/// it was; the schedule is untouched.
pub async fn resend(_: Admin, State(app): State<Shared>, Path(id): Path<String>) -> Response {
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || id.len() > 40 {
        return answer(StatusCode::BAD_REQUEST, "报告编号不对");
    }
    let key = format!("{REPORT_PREFIX}{id}");
    let mut r: Report = match app.db.lookup(&key) {
        Ok(Some(v)) => match serde_json::from_str(&v) {
            Ok(r) => r,
            Err(e) => return fail(anyhow::Error::from(e)),
        },
        Ok(None) => return answer(StatusCode::NOT_FOUND, "报告不存在，可能已过保留期"),
        Err(e) => return fail(e),
    };
    if r.status == "build_failed" {
        return answer(StatusCode::BAD_REQUEST, "这份报告没有生成成功，没有内容可发送");
    }
    // The earlier outcome is kept, and a pending automatic retry is dropped:
    // this send replaces it.
    if !r.delivery.is_empty() {
        let at = r.delivery.iter().map(|d| d.at).max().unwrap_or(r.generated_at);
        r.previous.push(Previous { at, status: r.status.clone(), delivery: std::mem::take(&mut r.delivery) });
        if r.previous.len() > 10 {
            r.previous.remove(0);
        }
    }
    let mut queue = retries(&app);
    let before = queue.len();
    queue.retain(|x| x.report.as_deref() != Some(id.as_str()));
    if queue.len() != before {
        save_retries(&app, &queue);
    }
    send_report(&app, &mut r, false).await;
    if let Err(e) = app.db.set(&key, &serde_json::to_string(&r).expect("a report serializes")) {
        return fail(e);
    }
    Json(json!({ "report": r })).into_response()
}

/// `PUT /api/inspect/config`.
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
        Ok(()) => {
            prune(&app);
            Json(json!({ "ok": true, "config": c })).into_response()
        }
        Err(e) => fail(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn breach(v: &str) -> Reading {
        Reading::Breach(v.into())
    }

    fn one(id: &str, r: Reading) -> BTreeMap<String, (i64, String, Reading)> {
        BTreeMap::from([(id.to_owned(), (1, "n1 CPU 持续偏高".to_owned(), r))])
    }

    #[test]
    fn an_alert_needs_confirmation_and_recovers_only_on_evidence() {
        let c = Config::default().alerts;
        let mut s = Alerts2::default();
        let id = "res:1:cpu";
        // Two breaching evaluations: pending, nothing said.
        assert!(step(&mut s, &one(id, breach("95%")), &c, 0).is_empty());
        assert!(step(&mut s, &one(id, breach("96%")), &c, 900).is_empty());
        assert_eq!(s.open[id].state, "pending");
        // A single spike that clears: back to normal without a word.
        let mut spike = Alerts2::default();
        step(&mut spike, &one(id, breach("99%")), &c, 0);
        assert!(step(&mut spike, &one(id, Reading::Normal), &c, 900).is_empty());
        assert!(spike.open.is_empty());
        // The third: active, one event.
        let e = step(&mut s, &one(id, breach("97%")), &c, 1_800);
        assert_eq!((e.len(), e[0].kind.as_str()), (1, "active"));
        // Unknown (offline, no data) changes nothing: not a recovery.
        assert!(step(&mut s, &one(id, Reading::Unknown), &c, 2_700).is_empty());
        assert_eq!(s.open[id].state, "active");
        // Still breaching: no repeat until the reminder is due.
        assert!(step(&mut s, &one(id, breach("97%")), &c, 3_600).is_empty());
        let e = step(&mut s, &one(id, breach("97%")), &c, 1_800 + 24 * 3_600);
        assert_eq!(e[0].kind, "reminder");
        // One normal evaluation is not enough; two are.
        assert!(step(&mut s, &one(id, Reading::Normal), &c, 100_000).is_empty());
        let e = step(&mut s, &one(id, Reading::Normal), &c, 100_900);
        assert_eq!(e[0].kind, "recovered");
        assert!(s.open.is_empty());
        // Back within the cooldown: tracked, but the notification is suppressed.
        for t in 0..3 {
            let e = step(&mut s, &one(id, breach("98%")), &c, 101_800 + t * 900);
            if t == 2 {
                assert_eq!((e[0].kind.as_str(), e[0].delivery.as_str()), ("active", "suppressed"));
            }
        }
        // A condition no longer evaluated (node gone) is closed, never "recovered".
        let e = step(&mut s, &BTreeMap::new(), &c, 200_000);
        assert_eq!((e[0].kind.as_str(), e[0].delivery.as_str()), ("closed", "off"));
    }

    #[test]
    fn reports_are_due_once_on_their_own_day_in_the_hub_zone() {
        let zone = Zone::hub(Some("Asia/Shanghai"));
        let at = |s: &str| zone.local(DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc));
        let c = Config::default();
        let daily = Daily { enabled: true, ..c.daily.clone() };
        let mut s = Sched::default();
        assert!(!due_daily(&c.daily, &s, at("2027-03-01T02:00:00Z")), "off by default");
        assert!(!due_daily(&daily, &s, at("2027-03-01T00:30:00Z")), "08:30 local: not yet");
        assert!(due_daily(&daily, &s, at("2027-03-01T01:00:00Z")), "09:00 local");
        s.daily_last = Some("2027-03-01".into());
        assert!(!due_daily(&daily, &s, at("2027-03-01T10:00:00Z")), "once a day, restarts included");
        // Moving the time later after today's report does not send another.
        let later = Daily { time: "20:00".into(), ..daily.clone() };
        assert!(!due_daily(&later, &s, at("2027-03-01T13:00:00Z")));
        assert!(due_daily(&daily, &s, at("2027-03-02T01:00:00Z")), "the next day");
        // Weekly: Monday 09:00 local, once.
        let weekly = Weekly { enabled: true, ..c.weekly.clone() };
        assert!(!due_weekly(&weekly, &s, at("2027-03-02T02:00:00Z")), "a Tuesday");
        assert!(due_weekly(&weekly, &s, at("2027-03-08T01:00:00Z")), "Monday 09:00");
        s.weekly_last = Some("2027-03-08".into());
        assert!(!due_weekly(&weekly, &s, at("2027-03-08T05:00:00Z")));
        // Windows: yesterday, and the last whole Monday–Sunday.
        let today = NaiveDate::from_ymd_opt(2027, 3, 10).unwrap();
        let (f, t) = daily_window(&zone, today);
        assert_eq!(
            (t - f, f),
            (86_400, DateTime::parse_from_rfc3339("2027-03-08T16:00:00Z").unwrap().timestamp())
        );
        let (f, t) = weekly_window(&zone, today);
        assert_eq!(t - f, 7 * 86_400);
        assert_eq!(zone.date(DateTime::from_timestamp(f, 0).unwrap()).weekday(), chrono::Weekday::Mon);
        // A daylight-saving day is 23 hours long, and the window says so.
        let ny = Zone::hub(Some("America/New_York"));
        let (f, t) = daily_window(&ny, NaiveDate::from_ymd_opt(2027, 3, 15).unwrap());
        assert_eq!(t - f, 23 * 3_600, "2027-03-14 lost an hour");
    }

    #[test]
    fn messages_stay_within_channel_limits() {
        let long: String = (0..400).map(|i| format!("• 节点{i}🔥：内存 P95 95%\n")).collect();
        let link = Some("https://hub.example.test/admin/inspect");
        let m = clip(&long, link, budget("webhook"));
        assert!(m.len() <= MESSAGE_BYTES, "{}", m.len());
        assert!(m.contains("其余见面板") && m.ends_with("/admin/inspect"));
        // Telegram counts UTF-16 units (an emoji is two) up to 4096.
        let t = clip(&long, link, budget("telegram"));
        assert!(t.encode_utf16().count() <= TELEGRAM_UNITS, "{}", t.encode_utf16().count());
        assert!(t.lines().count() > m.lines().count() * 2, "Telegram's room is used");
        assert!(t.contains("其余见面板") && t.ends_with("/admin/inspect"));
        assert_eq!(clip("短", None, budget("telegram")), "短");
        // Every section survives in both, the longer list shortened more.
        let sections = vec![
            Section {
                key: "resource".into(),
                title: "资源".into(),
                lines: (0..300).map(|i| format!("• 节点{i}：CPU P95 95%")).collect(),
                ..Default::default()
            },
            Section {
                key: "finance".into(),
                title: "费用".into(),
                lines: vec!["合计 ¥10".into()],
                ..Default::default()
            },
        ];
        for c in CHANNELS {
            let text = render(&sections, 1, 0, link, budget(c));
            assert!(text.contains("【费用】") && text.contains("合计 ¥10"), "{c}: {text}");
            assert!(budget(c).size(&text) <= budget(c).limit(), "{c}");
        }
    }

    #[test]
    fn alert_texts_tell_recurrence_from_sustained_load() {
        let c = Config::default().alerts;
        let zone = Zone::hub(Some("Asia/Shanghai"));
        let mut s = Alerts2::default();
        let id = "res:1:cpu";
        let t0 = 1_800_000_000; // a quarter hour
        let mut e = Vec::new();
        for i in 0..3 {
            e = step(
                &mut s,
                &one(id, breach("近 1 小时 CPU P95 92%，均值 38%（分钟均值）")),
                &c,
                t0 + i * 900,
            );
        }
        assert_eq!((e[0].hits, e[0].checks, e[0].since), (3, 3, t0));
        let refs: Vec<&Event> = e.iter().collect();
        for ch in CHANNELS {
            let n = alert_note(&refs, &c, &zone, budget(ch)).unwrap();
            assert!(n.message.contains("均值 38%"), "{}", n.message);
            assert!(n.message.contains("连续 3 次检查超出，覆盖约 1.5 小时"), "{}", n.message);
            assert!(
                n.message.contains("相邻检查的时段互相重叠") && n.message.contains("不代表每分钟都处于高位")
            );
        }
        // A reminder counts the evaluations with data and the breaches among them.
        step(&mut s, &one(id, Reading::Normal), &c, t0 + 2_700);
        step(&mut s, &one(id, Reading::Unknown), &c, t0 + 3_600);
        let e = step(&mut s, &one(id, breach("95%")), &c, t0 + 1_800 + 24 * 3_600);
        assert_eq!((e[0].kind.as_str(), e[0].checks, e[0].hits), ("reminder", 5, 4));
        let refs: Vec<&Event> = e.iter().collect();
        let n = alert_note(&refs, &c, &zone, budget("webhook")).unwrap();
        assert!(n.message.contains("有数据的 5 次检查中 4 次超出"), "{}", n.message);
    }

    #[test]
    fn settings_are_bounded() {
        assert!(Config::default().validate().is_ok());
        let mut c = Config::default();
        c.daily.time = "25:00".into();
        assert!(c.validate().is_err());
        let mut c = Config::default();
        c.weekly.weekday = 0;
        assert!(c.validate().is_err());
        let mut c = Config::default();
        c.retention.daily_days = 0;
        assert!(c.validate().is_err());
        let mut c = Config::default();
        c.daily.sections = vec!["status".into(), "nonsense".into()];
        assert_eq!(c.validate().unwrap().daily.sections, ["status"]);
        let d = Config::default();
        assert!(!d.daily.enabled && !d.weekly.enabled && !d.alerts.enabled, "everything off by default");
        let _ = Utc.timestamp_opt(0, 0);
    }

    /// A webhook receiver on the loopback: answers `status` and keeps bodies.
    async fn receiver(status: u16) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use axum::routing::post;
        let got = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let keep = got.clone();
        let app = axum::Router::new().route(
            "/hook",
            post(move |body: String| {
                let keep = keep.clone();
                async move {
                    keep.lock().unwrap().push(body);
                    StatusCode::from_u16(status).unwrap()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, got)
    }

    /// Through the router and a real local webhook: admin only, previews that
    /// change nothing, a sent report recorded with its delivery, a failed
    /// delivery recorded as failed, alerts that survive a restart without
    /// notifying twice, and nothing in public frames.
    #[tokio::test]
    async fn inspection_through_the_router_and_a_local_webhook() {
        use crate::auth::{sha256, COOKIE};
        use crate::db::{Db, Node};
        use axum::http::{header, Request};
        use std::sync::Arc;
        use tower::ServiceExt;

        let dir = std::env::temp_dir().join(format!("monitor-inspect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("live.db");
        let app = Arc::new(crate::App::for_test(Db::open(file.to_str().unwrap()).unwrap()));
        let node = |name: &str, price: f64, currency: &str| Node {
            name: name.into(),
            price,
            currency: currency.into(),
            billing_cycle: "monthly".into(),
            ..Default::default()
        };
        // A name that would break a naive template or JSON body: kept as data.
        let busy = app.db.create_node(&node("busy\"{{site}}<b>", 10.0, "USD"), &"a".repeat(64)).unwrap();
        let _yen = app.db.create_node(&node("yen", 1000.0, "JPY"), &"b".repeat(64)).unwrap();
        app.db.touch_seen(busy, 0, &json!({"mem_total": 1_000, "disk_total": 10_000})).unwrap();
        app.db.set("asset_base", "USD").unwrap();
        let now = Utc::now().timestamp();
        for m in 0..60 {
            let row = json!({"cpu": 97.0, "cpu_max": 99.0, "mem_used": 500, "disk_used": 2_000});
            app.db.insert_metric(busy, (now / 60 - 60 + m) * 60, &row).unwrap();
        }
        app.db.commit_batch();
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
            ("GET", "/api/inspect"),
            ("PUT", "/api/inspect/config"),
            ("POST", "/api/inspect/run"),
            ("GET", "/api/inspect/reports/x"),
            ("POST", "/api/inspect/reports/x/send"),
        ] {
            assert_eq!(send(m, p, "{}", false).await.0, StatusCode::UNAUTHORIZED, "{m} {p}");
        }
        // A preview: built, returned, nothing stored, schedule untouched, nothing sent.
        let (hook, got) = receiver(200).await;
        app.db.set("notify_webhook_url", &hook).unwrap();
        let (status, body) = send("POST", "/api/inspect/run", r#"{"kind":"daily"}"#, true).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let r = &v(&body)["report"];
        assert_eq!((r["status"].clone(), r["trigger"].clone()), (json!("not_sent"), json!("manual")));
        let text = r["message"].as_str().unwrap();
        assert!(text.contains("【费用（按月折算）】") && text.contains("不是当天实际收支"), "{text}");
        assert!(text.contains("缺少 JPY"), "incomplete totals are said: {text}");
        assert!(app.db.prefixed(REPORT_PREFIX).unwrap().is_empty());
        assert_eq!(sched(&app), Sched::default());
        assert!(got.lock().unwrap().is_empty());
        // A test send: delivered to the local receiver and recorded; schedule untouched.
        let (_, body) = send("POST", "/api/inspect/run", r#"{"kind":"weekly","send":true}"#, true).await;
        let r = &v(&body)["report"];
        assert_eq!((r["status"].clone(), r["trigger"].clone()), (json!("sent"), json!("test")));
        assert_eq!(got.lock().unwrap().len(), 1);
        let payload = v(&got.lock().unwrap()[0]);
        assert_eq!(payload["event"], "report_weekly", "the webhook contract: event, node, title, message");
        assert!(payload["message"].as_str().unwrap().contains("建议关注"));
        assert_eq!(sched(&app), Sched::default());
        let id = r["id"].as_str().unwrap().to_owned();
        let (status, body) = send("GET", &format!("/api/inspect/reports/{id}"), "", true).await;
        assert_eq!((status, v(&body)["delivery"][0]["ok"].clone()), (StatusCode::OK, json!(true)));
        // A receiver that refuses: recorded as failed, not retried forever.
        let (bad, refused) = receiver(404).await;
        app.db.set("notify_webhook_url", &bad).unwrap();
        let (_, body) = send("POST", &format!("/api/inspect/reports/{id}/send"), "", true).await;
        assert_eq!(v(&body)["report"]["status"], "failed");
        assert_eq!(v(&body)["report"]["previous"][0]["status"], "sent", "the earlier outcome is kept");
        assert!(retries(&app).is_empty(), "a manual resend is not retried automatically");
        assert_eq!(refused.lock().unwrap().len(), 1, "a 404 is not retried");
        // Alerts: sustained CPU, confirmed over three evaluations, one notification;
        // the state survives a restart, so the next evaluation does not notify again.
        app.db.set("notify_webhook_url", &hook).unwrap();
        let mut c = Config::default();
        c.alerts.enabled = true;
        app.db.set(CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
        let online = std::collections::HashSet::from([busy]);
        for i in 0..3 {
            let events = evaluate(&app, now + i, &online).await.unwrap();
            assert_eq!(events.len(), usize::from(i == 2), "evaluation {i}");
        }
        assert_eq!(got.lock().unwrap().len(), 2, "one alert message");
        let alert = v(got.lock().unwrap().last().unwrap());
        assert_eq!(alert["event"], "anomaly");
        assert!(alert["message"].as_str().unwrap().contains("busy\"{{site}}<b> CPU 持续偏高"), "{alert}");
        drop(routes);
        let restarted = crate::App::for_test(Db::open(file.to_str().unwrap()).unwrap());
        assert!(
            evaluate(&restarted, now + 3, &online).await.unwrap().is_empty(),
            "no repeat after a restart"
        );
        // Offline: unknown, so no recovery and no new alert.
        assert!(evaluate(&restarted, now + 4, &Default::default()).await.unwrap().is_empty());
        assert_eq!(alerts_state(&restarted).open["res:1:cpu"].state, "active");
        // History and public isolation.
        let (_, body) = send_after(&app, "GET", "/api/inspect").await;
        let o = v(&body);
        assert!(!o["reports"].as_array().unwrap().is_empty() && o["log"].as_array().unwrap().len() == 1);
        for (path, admin) in [("/api/nodes", false), ("/api/nodes", true), ("/api/settings", true)] {
            let (_, body) = send_after(&app, "GET", path).await;
            let _ = admin;
            for leak in ["inspect_", "report_daily", "持续偏高"] {
                assert!(!body.contains(leak), "{path} carries {leak}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A loopback receiver for either channel: keeps (path, body) and answers
    /// whatever `status` holds at the time.
    async fn catcher() -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
        std::sync::Arc<std::sync::atomic::AtomicU16>,
    ) {
        use std::sync::atomic::{AtomicU16, Ordering};
        use std::sync::{Arc, Mutex};
        let got = Arc::new(Mutex::new(Vec::new()));
        let status = Arc::new(AtomicU16::new(200));
        let (keep, answer) = (got.clone(), status.clone());
        let app = axum::Router::new().fallback(move |uri: axum::http::Uri, body: String| {
            let (keep, answer) = (keep.clone(), answer.clone());
            async move {
                keep.lock().unwrap().push((uri.path().to_owned(), body));
                StatusCode::from_u16(answer.load(Ordering::SeqCst)).unwrap()
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, got, status)
    }

    /// A receiver that reads the request and hangs up without answering: the
    /// message may or may not have been taken.
    async fn hangup() -> String {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/hook", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = [0u8; 8192];
                let _ = s.read(&mut buf).await;
            }
        });
        url
    }

    /// Per-kind channels, Telegram's own text, the scheduler under slot
    /// contention and build failures, and the one retry: of definite failures
    /// only, of the failed channel only, across a restart.
    #[tokio::test]
    async fn channels_retries_and_the_schedule() {
        use crate::db::{Db, Node};
        use std::sync::atomic::Ordering;
        use std::sync::Arc;
        use tokio::sync::Semaphore;

        let dir = std::env::temp_dir().join(format!("monitor-inspect-ch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("live.db");
        let app = Arc::new(crate::App::for_test(Db::open(file.to_str().unwrap()).unwrap()));
        // Markup characters in a name: Telegram gets them verbatim, without a parse mode.
        let name = "busy*_[x]<b>&\"{{site}}";
        let busy = app
            .db
            .create_node(
                &Node {
                    name: name.into(),
                    price: 5.0,
                    currency: "USD".into(),
                    billing_cycle: "monthly".into(),
                    ..Default::default()
                },
                &"a".repeat(64),
            )
            .unwrap();
        app.db.touch_seen(busy, 0, &json!({"mem_total": 1_000, "disk_total": 10_000})).unwrap();
        let now = Utc::now();
        for m in 0..60 {
            let row = json!({"cpu": 97.0, "cpu_max": 99.0, "mem_used": 500, "disk_used": 2_000});
            app.db.insert_metric(busy, (now.timestamp() / 60 - 60 + m) * 60, &row).unwrap();
        }
        app.db.commit_batch();
        let (tg, tg_got, _) = catcher().await;
        let (wh, wh_got, wh_status) = catcher().await;
        *crate::notify::TEST_TELEGRAM_API.lock().unwrap() = Some(tg);
        app.db.set("notify_telegram_token", "123456:test-token").unwrap();
        app.db.set("notify_telegram_chat", "-1001").unwrap();
        app.db.set("notify_webhook_url", &format!("{wh}/hook")).unwrap();
        let zone = app.db.hub_zone();
        let today = zone.local(now).date_naive();
        let mut c = Config::default();
        c.daily = Daily { enabled: true, time: "00:00".into(), only_issues: false, ..c.daily };
        c.weekly = Weekly {
            enabled: true,
            time: "00:00".into(),
            weekday: today.weekday().number_from_monday(),
            ..c.weekly
        };
        c.alerts.enabled = true;
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        c.channels = Routes {
            daily: ids(&["telegram"]),
            weekly: ids(&["webhook"]),
            alerts: ids(&["telegram", "webhook"]),
            recovery: ids(&["telegram"]),
        };
        app.db.set(CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
        let stored = |app: &crate::App| -> Vec<Report> {
            app.db
                .prefixed(REPORT_PREFIX)
                .unwrap()
                .iter()
                .map(|(_, v)| serde_json::from_str(v).unwrap())
                .collect()
        };

        // Both analysis slots taken: nothing built, nothing counted, still due.
        scheduled_reports(&app, now, &Semaphore::new(0)).await;
        assert_eq!(sched(&app), Sched::default(), "contention leaves the report due");
        assert!(stored(&app).is_empty());

        // A build that fails is a failed build, not a failed delivery, and is tried again.
        let away = rusqlite::Connection::open(&file).unwrap();
        away.execute_batch("ALTER TABLE ping_task RENAME TO ping_task_away").unwrap();
        scheduled_reports(&app, now, &Semaphore::new(2)).await;
        let s = sched(&app);
        assert_eq!((s.daily_last.clone(), s.tries["daily"].n, s.tries["weekly"].n), (None, 1, 1));
        let failed = stored(&app);
        assert_eq!(failed.len(), 2);
        assert!(failed
            .iter()
            .all(|r| r.status == "build_failed" && r.delivery.is_empty() && !r.error.is_empty()));
        assert!(failed[0].title.contains("生成失败，第 1/3 次，15 分钟后重试"), "{}", failed[0].title);
        scheduled_reports(&app, now, &Semaphore::new(2)).await;
        assert_eq!(sched(&app).tries["daily"].n, 1, "not before 15 minutes");
        away.execute_batch("ALTER TABLE ping_task_away RENAME TO ping_task").unwrap();
        let mut s = sched(&app);
        s.tries.get_mut("daily").unwrap().next = 0;
        // The weekly report used every attempt, the last by a hub that crashed.
        s.tries.insert("weekly".into(), Try { date: today.to_string(), n: BUILD_TRIES, next: 0 });
        save_sched(&app, &s);
        scheduled_reports(&app, now, &Semaphore::new(2)).await;
        let s = sched(&app);
        assert_eq!(
            (s.daily_last.clone(), s.weekly_last.clone()),
            (Some(today.to_string()), Some(today.to_string()))
        );
        assert!(s.tries.is_empty());
        assert!(wh_got.lock().unwrap().is_empty(), "the exhausted weekly report is not built again");
        // The daily report went to Telegram only, as plain text.
        let (path, body) = tg_got.lock().unwrap()[0].clone();
        assert_eq!(path, "/bot123456:test-token/sendMessage");
        let tg_body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(tg_body.get("parse_mode").is_none(), "{body}");
        assert_eq!(tg_body["chat_id"], "-1001");
        assert!(tg_body["text"].as_str().unwrap().starts_with("📋 每日巡检"), "{body}");
        let daily = stored(&app).into_iter().find(|r| r.status == "sent").unwrap();
        assert_eq!((daily.delivery.len(), daily.delivery[0].id.as_str()), (1, "telegram"));
        assert!(daily.messages["telegram"].encode_utf16().count() <= TELEGRAM_UNITS);
        assert!(daily.messages["webhook"].len() <= MESSAGE_BYTES);

        // Alerts: Telegram accepts, the webhook refuses (401): only the webhook is retried.
        wh_status.store(401, Ordering::SeqCst);
        let online = std::collections::HashSet::from([busy]);
        let t = now.timestamp();
        for i in 0..3 {
            evaluate(&app, t + i, &online).await.unwrap();
        }
        assert_eq!(tg_got.lock().unwrap().len(), 2);
        let alert_text = serde_json::from_str::<serde_json::Value>(&tg_got.lock().unwrap()[1].1).unwrap()
            ["text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(alert_text.contains(&format!("{name} CPU 持续偏高")), "{alert_text}");
        assert_eq!(wh_got.lock().unwrap().len(), 1, "a refusal is not repeated at once");
        let queue = retries(&app);
        assert_eq!((queue.len(), queue[0].channel.as_str()), (1, "webhook"));
        let log = |app: &crate::App| -> Vec<Event> {
            app.db
                .prefixed(LOG_PREFIX)
                .unwrap()
                .iter()
                .map(|(_, v)| serde_json::from_str(v).unwrap())
                .collect()
        };
        assert_eq!(log(&app)[0].delivery, "partial");
        // The queue survives a restart; the retry waits 15 minutes and goes out once.
        let restarted = crate::App::for_test(Db::open(file.to_str().unwrap()).unwrap());
        run_retries(&restarted, t + 60).await;
        assert_eq!(wh_got.lock().unwrap().len(), 1, "not yet due");
        wh_status.store(200, Ordering::SeqCst);
        run_retries(&restarted, t + 2 + RETRY_AFTER).await;
        run_retries(&restarted, t + 2 + 2 * RETRY_AFTER).await;
        assert_eq!(wh_got.lock().unwrap().len(), 2, "one retry, once");
        assert_eq!(tg_got.lock().unwrap().len(), 2, "the channel that succeeded is not sent again");
        let retried: serde_json::Value = serde_json::from_str(&wh_got.lock().unwrap()[1].1).unwrap();
        assert_eq!(retried["event"], "anomaly", "the webhook contract is unchanged");
        let e = &log(&restarted)[0];
        let hook = e.deliveries.iter().find(|d| d.id == "webhook").unwrap();
        assert!(!hook.ok && hook.retry.as_ref().unwrap().ok, "the failure and the retry both kept");
        assert_eq!(e.delivery, "sent");
        assert!(retries(&restarted).is_empty());

        // An uncertain outcome (no answer) is recorded as such and not retried.
        let mut c2 = config(&app);
        c2.channels.daily = ids(&["webhook"]);
        app.db.set(CONFIG_KEY, &serde_json::to_string(&c2).unwrap()).unwrap();
        app.db.set("notify_webhook_url", &hangup().await).unwrap();
        save_sched(&app, &Sched { weekly_last: Some(today.to_string()), ..Default::default() });
        // Weekly: a definite refusal, retried later into success, then resent by hand.
        let mut r = build(&app, "weekly", 0, 3_600, &["finance".into()], now).unwrap();
        r.generated_at += 1;
        scheduled_reports(&app, now, &Semaphore::new(2)).await;
        let unsure = stored(&app).into_iter().filter(|r| r.status == "uncertain").collect::<Vec<_>>();
        assert_eq!(unsure.len(), 1);
        assert!(!unsure[0].delivery[0].definite && unsure[0].delivery[0].error.contains("可能已送达"));
        assert!(retries(&app).is_empty(), "an uncertain delivery is not retried");
        app.db.set("notify_webhook_url", &format!("{wh}/hook")).unwrap();
        wh_status.store(401, Ordering::SeqCst);
        send_report(&app, &mut r, true).await;
        store_report(&app, &mut r);
        assert_eq!(r.status, "retrying");
        wh_status.store(200, Ordering::SeqCst);
        run_retries(&app, Utc::now().timestamp() + RETRY_AFTER + 1).await;
        let after: Report =
            serde_json::from_str(&app.db.get(&format!("{REPORT_PREFIX}{}", r.id)).unwrap()).unwrap();
        assert_eq!(after.status, "sent");
        assert_eq!(after.delivery[0].error, "对方拒绝了鉴权，检查 URL 或请求头里的凭据（HTTP 401）");
        *crate::notify::TEST_TELEGRAM_API.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A weekly report built on Monday at 09:00, when single probe results
    /// reach back only 7 days, so the week's first hours are gone from them:
    /// read from hours it covers the whole week.
    #[tokio::test]
    async fn the_weekly_report_reads_a_whole_week_past_the_raw_retention() {
        use crate::db::{Db, Node, PingTask};
        let dir = std::env::temp_dir().join(format!("monitor-inspect-wk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = crate::App::for_test(Db::open(dir.join("live.db").to_str().unwrap()).unwrap());
        app.db.set("timezone", "UTC").unwrap();
        let zone = app.db.hub_zone();
        let a =
            app.db.create_node(&Node { name: "a".into(), ..Default::default() }, &"a".repeat(64)).unwrap();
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
        // "Now" is the last Monday 09:00 UTC before the real clock, so prune's
        // real clock and the report agree on what is raw.
        let real = Utc::now();
        let mut monday = real.date_naive();
        while monday.weekday() != chrono::Weekday::Mon
            || monday.and_hms_opt(9, 0, 0).unwrap().and_utc() > real
        {
            monday -= Days::days(1);
        }
        let at = monday.and_hms_opt(9, 0, 0).unwrap().and_utc();
        let (from, to) = weekly_window(&zone, monday);
        assert_eq!(to - from, 7 * 86_400);
        // Every minute from the week before the report's week to now: results and online rows.
        let (start, end) = (from - 7 * 86_400, real.timestamp() / 60 * 60);
        let mut results = Vec::new();
        for ts in (start..end).step_by(60) {
            results.push((task, ts, 20 + (ts / 60) % 7));
            app.db.insert_metric(a, ts, &json!({"cpu": 1.0})).unwrap();
        }
        app.db.insert_pings(a, &results).unwrap();
        app.db.commit_batch();
        app.db.set(crate::db::ROLLED, &start.to_string()).unwrap();
        app.db.roll_up(real.timestamp(), 30).unwrap();
        // Raw kept as on a live hub at that Monday 09:00: the last 7 days.
        let raw_from = at.timestamp() - 7 * 86_400;
        let c = rusqlite::Connection::open(dir.join("live.db")).unwrap();
        c.execute("DELETE FROM ping_record WHERE ts < ?1", [raw_from]).unwrap();
        c.execute("DELETE FROM metric WHERE ts < ?1", [raw_from]).unwrap();
        assert!(raw_from > from, "the week's first hours are past the raw retention");
        let nc = crate::network::config(&app);
        let window = |hourly| crate::network::Window { days: 7, hourly, since: from, now: to, kept_days: 0 };
        let raw =
            crate::network::analyse(&app, a, task, 60, None, &window(false), &zone, &nc, false).unwrap().0;
        let hours =
            crate::network::analyse(&app, a, task, 60, None, &window(true), &zone, &nc, false).unwrap().0;
        assert!(raw.all.attempts < 7 * 1_440, "single results miss the start: {}", raw.all.attempts);
        assert_eq!(hours.all.attempts, 7 * 1_440, "hours hold the whole week");
        let r = build_with(&app, "weekly", from, to, &["network".into()], at, Default::default()).unwrap();
        let lines = &r.sections[0].lines;
        assert!(lines[0].starts_with("小时汇总"), "{lines:?}");
        assert!(!lines.iter().any(|l| l.contains("不足本期的 90%")), "a complete week: {lines:?}");
        // The daily report keeps single results, inside the raw week.
        let (df, dt) = daily_window(&zone, monday);
        let d = build_with(&app, "daily", df, dt, &["network".into()], at, Default::default()).unwrap();
        assert!(d.sections[0].lines[0].starts_with("单次探测结果"), "{:?}", d.sections[0].lines);
        assert!(!d.sections[0].lines.iter().any(|l| l.contains("不足本期")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The cost of building reports and of one alert evaluation with every
    /// node online, on a copy of a large database:
    /// `INSPECT_BENCH_DB=<copy> cargo test --release bench_inspection -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn bench_inspection() {
        let Ok(path) = std::env::var("INSPECT_BENCH_DB") else { return };
        let app = crate::App::for_test(crate::db::Db::open(&path).unwrap());
        let last: i64 = std::env::var("INSPECT_BENCH_NOW")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| Utc::now().timestamp());
        let online: std::collections::HashSet<i64> = app.db.nodes().unwrap().iter().map(|n| n.id).collect();
        let zone = app.db.hub_zone();
        let at = DateTime::<Utc>::from_timestamp(last, 0).unwrap();
        let today = zone.date(at);
        for kind in ["daily", "weekly"] {
            let (from, to) =
                if kind == "daily" { daily_window(&zone, today) } else { weekly_window(&zone, today) };
            let sections: Vec<String> = if kind == "daily" {
                DAILY_SECTIONS.map(String::from).to_vec()
            } else {
                WEEKLY_SECTIONS.map(String::from).to_vec()
            };
            for run in 0..2 {
                let t = std::time::Instant::now();
                let r = build_with(&app, kind, from, to, &sections, at, online.clone()).unwrap();
                println!(
                    "{kind} report, run {run}: {} ms, snapshot {} bytes, message {} bytes",
                    t.elapsed().as_millis(),
                    serde_json::to_string(&r).unwrap().len(),
                    r.message.len()
                );
            }
        }
        let mut c = Config::default();
        c.alerts.enabled = true;
        app.db.set(CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
        for run in 0..2 {
            let t = std::time::Instant::now();
            let r = readings(&app, last, &online).unwrap();
            println!(
                "alert evaluation, all online, run {run}: {} ms, {} conditions",
                t.elapsed().as_millis(),
                r.len()
            );
        }
        let t = std::time::Instant::now();
        let r = readings(&app, last, &Default::default()).unwrap();
        println!("alert evaluation, all offline: {} ms, {} conditions", t.elapsed().as_millis(), r.len());
    }

    /// Notification examples for both channels from a copy of a synthetic
    /// database, through loopback receivers only:
    /// `INSPECT_EXAMPLES_DB=<copy> INSPECT_EXAMPLES_OUT=<dir> INSPECT_BENCH_NOW=<unix>
    /// cargo test examples_for_both_channels -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn examples_for_both_channels() {
        let (Ok(path), Ok(out)) =
            (std::env::var("INSPECT_EXAMPLES_DB"), std::env::var("INSPECT_EXAMPLES_OUT"))
        else {
            return;
        };
        let app = std::sync::Arc::new(crate::App::for_test(crate::db::Db::open(&path).unwrap()));
        let now: i64 = std::env::var("INSPECT_BENCH_NOW").unwrap().parse().unwrap();
        let (tg, tg_got, _) = catcher().await;
        let (wh, wh_got, wh_status) = catcher().await;
        *crate::notify::TEST_TELEGRAM_API.lock().unwrap() = Some(tg);
        app.db.set("notify_telegram_token", "123456:example-token").unwrap();
        app.db.set("notify_telegram_chat", "-1001").unwrap();
        app.db.set("notify_webhook_url", &format!("{wh}/hook")).unwrap();
        // A WeCom group bot's text message, as such a template is usually written.
        app.db
            .set("notify_webhook_body", r#"{"msgtype":"text","text":{"content":"{{title}}\n{{message}}"}}"#)
            .unwrap();
        let mut c = Config::default();
        c.alerts.enabled = true;
        app.db.set(CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
        // Online: nodes with a minute row in the last five minutes.
        let online: std::collections::HashSet<i64> = app
            .db
            .nodes()
            .unwrap()
            .iter()
            .filter(|n| {
                let mut seen = false;
                app.db.analysis_rows_until(n.id, now - 300, now, false, |_| seen = true).unwrap();
                seen
            })
            .map(|n| n.id)
            .collect();
        let at = DateTime::<Utc>::from_timestamp(now, 0).unwrap();
        let zone = app.db.hub_zone();
        let today = zone.date(at);
        let mut names = Vec::new();
        for kind in ["daily", "weekly"] {
            let (from, to) =
                if kind == "daily" { daily_window(&zone, today) } else { weekly_window(&zone, today) };
            let sections = if kind == "daily" { c.daily.sections.clone() } else { c.weekly.sections.clone() };
            let mut r = build_with(&app, kind, from, to, &sections, at, online.clone()).unwrap();
            send_report(&app, &mut r, false).await;
            names.push(kind);
        }
        for i in 0..3 {
            evaluate(&app, now - 1_800 + i * 900, &online).await.unwrap();
        }
        if tg_got.lock().unwrap().len() > 2 {
            names.push("anomaly");
        }
        std::fs::create_dir_all(&out).unwrap();
        let tg = tg_got.lock().unwrap().clone();
        let wh = wh_got.lock().unwrap().clone();
        for (i, kind) in names.iter().enumerate() {
            let t: serde_json::Value = serde_json::from_str(&tg[i].1).unwrap();
            let w: serde_json::Value = serde_json::from_str(&wh[i].1).unwrap();
            let text = t["text"].as_str().unwrap();
            let content = w["text"]["content"].as_str().unwrap();
            std::fs::write(format!("{out}/telegram-{kind}.txt"), text).unwrap();
            std::fs::write(
                format!("{out}/telegram-{kind}.request.json"),
                serde_json::to_string_pretty(&t).unwrap(),
            )
            .unwrap();
            std::fs::write(format!("{out}/wecom-{kind}.txt"), content).unwrap();
            std::fs::write(
                format!("{out}/wecom-{kind}.request.json"),
                serde_json::to_string_pretty(&w).unwrap(),
            )
            .unwrap();
            println!(
                "{kind}: Telegram {} UTF-16 units of 4096, WeCom content {} bytes of 2048 (body {} bytes)",
                text.encode_utf16().count(),
                content.len(),
                wh[i].1.len()
            );
        }
        // For the page: stored snapshots, the weekly one refused by the webhook
        // (401) and retried into success, Telegram delivered first time.
        for kind in ["daily", "weekly"] {
            let (from, to) =
                if kind == "daily" { daily_window(&zone, today) } else { weekly_window(&zone, today) };
            let sections = if kind == "daily" { c.daily.sections.clone() } else { c.weekly.sections.clone() };
            let mut r = build_with(&app, kind, from, to, &sections, at, online.clone()).unwrap();
            r.trigger = "schedule".into();
            wh_status.store(if kind == "weekly" { 401 } else { 200 }, std::sync::atomic::Ordering::SeqCst);
            send_report(&app, &mut r, true).await;
            store_report(&app, &mut r);
        }
        wh_status.store(200, std::sync::atomic::Ordering::SeqCst);
        run_retries(&app, Utc::now().timestamp() + RETRY_AFTER + 1).await;
        *crate::notify::TEST_TELEGRAM_API.lock().unwrap() = None;
    }

    async fn send_after(app: &std::sync::Arc<crate::App>, method: &str, path: &str) -> (StatusCode, String) {
        use crate::auth::COOKIE;
        use axum::http::{header, Request};
        use tower::ServiceExt;
        let r = crate::router(app.clone())
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header(header::COOKIE, format!("{COOKIE}=s3cret-session"))
                    .header("sec-fetch-site", "same-origin")
                    .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from(([127, 0, 0, 1], 1))))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = r.status();
        let body = axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }
}
