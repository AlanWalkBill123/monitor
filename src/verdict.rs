//! Enhanced fork: the panel's verdicts, for the hub's own reports and alerts
//! (src/inspect.rs). The panel computes these in TypeScript:
//! - money: `economics` and `summarize` in `web-admin/src/lib/assets.ts`;
//! - resources: `assess` in `web-admin/src/lib/analysis.ts`;
//! - network: `assessNet` in `web-admin/src/lib/network.ts`.
//!
//! A scheduled report runs with no browser, so the same rules live here once
//! more. To keep the two from drifting, both test suites run the cases in
//! `custom/fixtures/verdicts.json` and must reach the same answers; a change to
//! a rule in one place fails the other's tests until it is made there too.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::analysis::{Config as ResourceConfig, Stats};
use crate::assets::Intent;
use crate::finance::{Cache, Manual};
use crate::network::{Config as NetConfig, NetStats, NodeResult};
use crate::recovery::{Project, Status};

// ---- money ----

/// What conversion needs, as the panel's `Rates`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Rates {
    pub base: String,
    #[serde(default)]
    pub manual: Vec<Manual>,
    #[serde(default)]
    pub quotes: BTreeMap<String, crate::finance::Quote>,
}

impl Rates {
    pub fn from(config: &crate::finance::Config, cache: &Cache) -> Self {
        Rates { base: config.base.clone(), manual: config.manual.clone(), quotes: cache.rates.clone() }
    }

    /// Units of `to` per one `from`; None without a rate, never 1.
    pub fn rate(&self, from: &str, to: &str) -> Option<f64> {
        if from == to {
            return Some(1.0);
        }
        if let Some(m) = self.manual.iter().find(|m| m.from == from && m.to == to) {
            return Some(m.rate);
        }
        if let Some(m) = self.manual.iter().find(|m| m.from == to && m.to == from) {
            return Some(1.0 / m.rate);
        }
        let (a, b) = (self.quotes.get(from)?, self.quotes.get(to)?);
        (a.rate > 0.0 && b.rate > 0.0).then(|| b.rate / a.rate)
    }

    pub fn to_base(&self, amount: f64, currency: &str) -> Option<f64> {
        self.rate(currency, &self.base).map(|r| amount * r)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CostState {
    Recurring,
    Free,
    Unknown,
    Once,
    Unsupported,
}

/// A node's billing, as `node` stores it.
#[derive(Debug, Clone, Deserialize)]
pub struct Billing {
    pub price: f64,
    pub currency: String,
    pub billing_cycle: String,
}

/// The asset fields the verdicts read.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Core {
    #[serde(default)]
    pub purposes: Vec<String>,
    #[serde(default)]
    pub important: bool,
    #[serde(default)]
    pub intent: Intent,
    #[serde(default)]
    pub free: bool,
    #[serde(default)]
    pub projects: Vec<Project>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Economics {
    pub state: CostState,
    pub currency: String,
    /// Monthly cost in its own currency; None unless recurring or free.
    pub monthly: Option<f64>,
    pub cost_base: Option<f64>,
    pub recovery_base: Option<f64>,
    /// Active projects contribute.
    pub lines: usize,
    pub status: &'static str,
    pub net: Option<f64>,
    pub ratio: Option<f64>,
    pub missing: Vec<String>,
}

fn months(cycle: &str) -> Option<u32> {
    if cycle == "once" {
        return Some(0);
    }
    crate::cycle_months(cycle)
}

/// `economics` of `lib/assets.ts`.
pub fn economics(b: &Billing, a: &Core, r: &Rates) -> Economics {
    let (state, monthly) = if b.price <= 0.0 || !b.price.is_finite() {
        if a.free {
            (CostState::Free, Some(0.0))
        } else {
            (CostState::Unknown, None)
        }
    } else {
        match months(&b.billing_cycle) {
            Some(0) => (CostState::Once, None),
            Some(m) => (CostState::Recurring, Some(b.price / f64::from(m))),
            None => (CostState::Unsupported, None),
        }
    };
    let lines: Vec<(f64, &str)> = a
        .projects
        .iter()
        .filter(|p| p.status == Status::Active && p.amount > 0.0)
        .filter_map(|p| {
            crate::recovery::cycle_months(&p.cycle).map(|m| (p.amount / f64::from(m), p.currency.as_str()))
        })
        .collect();
    let mut missing = BTreeSet::new();
    let mut base = |amount: f64, currency: &str| {
        let v = r.to_base(amount, currency);
        if v.is_none() {
            missing.insert(currency.to_owned());
        }
        v
    };
    let cost_base = match monthly {
        None => None,
        Some(0.0) => Some(0.0),
        Some(m) => base(m, &b.currency),
    };
    let parts: Vec<Option<f64>> = lines.iter().map(|(m, c)| base(*m, c)).collect();
    let recovery_base =
        if parts.iter().any(Option::is_none) { None } else { Some(parts.iter().flatten().sum()) };
    let single = lines.first().map(|l| l.1).filter(|c| lines.iter().all(|l| l.1 == *c));
    let recovery_own: f64 = lines.iter().map(|l| l.0).sum();
    let mut e = Economics {
        state,
        currency: b.currency.clone(),
        monthly,
        cost_base,
        recovery_base,
        lines: lines.len(),
        status: "none",
        net: cost_base,
        ratio: None,
        missing: missing.into_iter().collect(),
    };
    if lines.is_empty() {
        return e;
    }
    let Some(cost) = monthly else {
        e.status = "nocost";
        e.net = None;
        return e;
    };
    if single == Some(b.currency.as_str()) {
        e.ratio = (cost > 0.0).then(|| recovery_own / cost);
        e.status = if recovery_own >= cost { "full" } else { "partial" };
        e.net = cost_base.zip(recovery_base).map(|(c, r)| c - r);
        return e;
    }
    match (cost_base, recovery_base) {
        (Some(c), Some(rb)) => {
            e.status = if rb >= c { "full" } else { "partial" };
            e.net = Some(c - rb);
            e.ratio = (c > 0.0).then(|| rb / c);
        }
        _ => {
            e.status = "norate";
            e.net = None;
        }
    }
    e
}

/// The unified totals of `summarize`, in the base currency.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Totals {
    pub base: String,
    pub cost: f64,
    pub recovery: f64,
    pub net: f64,
    pub coverage: Option<f64>,
    pub savings: f64,
    pub dropping: usize,
    pub counted: usize,
    /// Currency → nodes whose cost or recovery it kept out.
    pub missing: BTreeMap<String, usize>,
    /// Nodes left out of the totals: cost unknown, one-off or unreadable.
    pub excluded: usize,
}

pub fn totals(nodes: &[(i64, Billing, Core)], r: &Rates) -> Totals {
    let mut t = Totals { base: r.base.clone(), ..Default::default() };
    let mut missing: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    for (id, b, a) in nodes {
        let e = economics(b, a, r);
        let Some(monthly) = e.monthly else {
            t.excluded += 1;
            continue;
        };
        let rate = if monthly == 0.0 { Some(0.0) } else { r.rate(&b.currency, &r.base) };
        let Some(rate) = rate else {
            missing.entry(b.currency.clone()).or_default().insert(*id);
            continue;
        };
        t.cost += monthly * rate;
        t.counted += 1;
        for p in a.projects.iter().filter(|p| p.status == Status::Active && p.amount > 0.0) {
            let Some(m) = crate::recovery::cycle_months(&p.cycle) else { continue };
            match r.to_base(p.amount / f64::from(m), &p.currency) {
                Some(v) => t.recovery += v,
                None => {
                    missing.entry(p.currency.clone()).or_default().insert(*id);
                }
            }
        }
        if a.intent == Intent::Drop {
            if let Some(n) = e.net {
                t.savings += n;
                t.dropping += 1;
            }
        }
    }
    t.net = t.cost - t.recovery;
    t.coverage = (t.cost > 0.0).then(|| t.recovery / t.cost);
    t.missing = missing.into_iter().map(|(c, ids)| (c, ids.len())).collect();
    t
}

// ---- resources ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Utilization {
    Insufficient,
    Tight,
    Low,
    Roomy,
    Normal,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Resource {
    pub utilization: Utilization,
    pub pressure: Vec<String>,
    pub review: bool,
    /// Why a low-utilisation node is not proposed, when it is not.
    pub protected: Option<&'static str>,
    pub net_saving: Option<f64>,
}

/// `assess` of `lib/analysis.ts`: the verdict, the pressure found and whether
/// the node is proposed for a renewal review.
#[allow(clippy::too_many_arguments)]
pub fn resource(
    s: &Stats,
    disk_total: i64,
    online: bool,
    id: i64,
    a: &Core,
    e: &Economics,
    c: &ResourceConfig,
) -> Resource {
    let pct = |v: f64| if v < 10.0 { format!("{v:.1}%") } else { format!("{}%", v.round()) };
    let mut pressure = Vec::new();
    if let Some(p) = s.cpu_p95.filter(|p| *p >= c.tight_cpu_p95) {
        pressure.push(format!("CPU P95 {}", pct(p)));
    }
    if let Some(p) = s.mem_p95.filter(|p| !s.capacity_changed && *p >= c.tight_mem_p95) {
        pressure.push(format!("内存 P95 {}", pct(p)));
    }
    let disk_pct = s.disk_used.filter(|_| disk_total > 0).map(|d| d as f64 / disk_total as f64 * 100.0);
    if let Some(d) = disk_pct.filter(|d| *d >= c.tight_disk) {
        pressure.push(format!("磁盘 {}", pct(d)));
    }
    let days_full = match (s.disk_used, s.disk_growth_per_day) {
        (Some(u), Some(g)) if disk_total > 0 && g > 0.0 => Some((disk_total - u) as f64 / g),
        _ => None,
    };
    if let Some(d) = days_full.filter(|d| *d < 30.0) {
        pressure.push(format!("磁盘约 {} 天后写满", d.round().max(0.0)));
    }
    let net = s.rx_avg.zip(s.tx_avg).map(|(a, b)| a + b);
    let enough = s.observed_minutes > 0 && s.coverage * 100.0 >= c.min_coverage;
    let utilization = if !enough {
        Utilization::Insufficient
    } else if !pressure.is_empty() {
        Utilization::Tight
    } else if let (Some(p95), Some(avg), Some(m), Some(n)) = (s.cpu_p95, s.cpu_avg, s.mem_p95, net) {
        if !s.capacity_changed
            && p95 < c.low_cpu_p95
            && avg < c.low_cpu_avg
            && m < c.low_mem_p95
            && n < c.low_net_avg
        {
            Utilization::Low
        } else if !s.capacity_changed && p95 < c.roomy_cpu_p95 && m < c.roomy_mem_p95 {
            Utilization::Roomy
        } else {
            Utilization::Normal
        }
    } else if let (Some(p95), Some(m)) = (s.cpu_p95, s.mem_p95) {
        if !s.capacity_changed && p95 < c.roomy_cpu_p95 && m < c.roomy_mem_p95 {
            Utilization::Roomy
        } else {
            Utilization::Normal
        }
    } else {
        Utilization::Normal
    };
    let covered = (e.status == "full" && e.monthly.unwrap_or(0.0) > 0.0) || e.net.is_some_and(|n| n <= 0.0);
    let protected = if utilization != Utilization::Low {
        None
    } else if !online {
        Some("当前离线")
    } else if a.important {
        Some("重要节点")
    } else if a.purposes.iter().any(|p| p == "备用资源") {
        Some("备用节点")
    } else if c.exclude.contains(&id) {
        Some("已排除")
    } else if a.intent == Intent::Drop {
        Some("已标记到期不续")
    } else if e.state == CostState::Free {
        Some("免费节点")
    } else if covered {
        Some("成本已覆盖")
    } else if e.monthly.is_none() {
        Some("成本未知")
    } else {
        None
    };
    let review = utilization == Utilization::Low && protected.is_none();
    let net_saving = if review {
        match e.cost_base {
            Some(c) if e.lines == 0 => Some(c),
            Some(c) => e.recovery_base.map(|r| c - r),
            None => None,
        }
    } else {
        None
    };
    Resource { utilization, pressure, review, protected, net_saving }
}

// ---- network ----

fn enough(s: &NetStats, c: &NetConfig, min: i64) -> bool {
    s.attempts >= min && s.coverage.unwrap_or(0.0) >= c.min_coverage
}

pub(crate) fn worse(now: Option<f64>, before: Option<f64>, c: &NetConfig) -> bool {
    match (now, before) {
        (Some(n), Some(b)) => n - b >= c.degrade_ms && (b <= 0.0 || (n - b) / b * 100.0 >= c.degrade_ratio),
        _ => false,
    }
}

/// `assessNet` of `lib/network.ts` for the all-day period: the indicators.
pub fn network(r: &NodeResult, c: &NetConfig, interval: i64) -> Vec<&'static str> {
    let s = &r.all;
    let mut flags = Vec::new();
    let sufficient = enough(s, c, c.min_samples);
    if !sufficient {
        flags.push("insufficient");
    }
    let expected_online = (interval > 0).then(|| (s.online_minutes * 60) as f64 / interval as f64);
    if s.attempts > 0 && s.fail_rate.is_some_and(|f| f >= c.fail_rate) && s.failed >= c.fail_min {
        flags.push("failures");
    }
    if enough(&r.peak, c, c.min_period_samples) && enough(&r.off, c, c.min_period_samples) {
        let lat = worse(r.peak.p50, r.off.p50, c);
        let tail = r.peak.p50_exact && worse(r.peak.p95, r.off.p95, c);
        let fail = match (r.peak.fail_rate, r.off.fail_rate) {
            (Some(p), Some(o)) => p - o >= c.degrade_fail_pp && r.peak.failed >= c.fail_min,
            _ => false,
        };
        if lat || tail || fail {
            flags.push("peak");
        }
    }
    let within = if flags.contains(&"peak") && enough(&r.off, c, c.min_period_samples) { &r.off } else { s };
    let spike_share = match within.spikes {
        Some(n) if within.answered > 0 => n as f64 / within.answered as f64 * 100.0,
        _ => 0.0,
    };
    if sufficient && spike_share >= c.spike_share && within.spikes.unwrap_or(0) >= c.fail_min {
        flags.push("volatile");
    }
    if sufficient && !flags.contains(&"volatile") {
        if within.p50_exact {
            if let (Some(sp), Some(p50)) = (within.spread, within.p50) {
                if sp >= c.spread_ms && sp >= p50 * c.spread_ratio / 100.0 {
                    flags.push("volatile");
                }
            }
        } else if let (Some(h), Some(p50)) = (within.hourly_p95, within.p50) {
            let d = h - p50;
            if d >= c.spread_ms && d >= p50 * c.spread_ratio / 100.0 {
                flags.push("volatile");
            }
        }
    }
    if r.cmp_available
        && enough(&r.recent, c, c.min_period_samples)
        && enough(&r.previous, c, c.min_period_samples)
    {
        let lat = worse(r.recent.p50, r.previous.p50, c);
        let tail = worse(r.recent.p95.or(r.recent.hourly_p95), r.previous.p95.or(r.previous.hourly_p95), c);
        let fail = match (r.recent.fail_rate, r.previous.fail_rate) {
            (Some(n), Some(p)) => n - p >= c.degrade_fail_pp && r.recent.failed >= c.fail_min,
            _ => false,
        };
        if lat || tail || fail {
            flags.push("decline");
        }
    }
    let missing_online = match expected_online {
        Some(e) if e > 0.0 => (100.0 - s.attempts as f64 / e * 100.0).max(0.0),
        _ => 0.0,
    };
    if sufficient && flags.is_empty() {
        flags.push(if missing_online >= 10.0 || !s.p50_exact { "limited" } else { "stable" });
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const FIXTURE: &str = include_str!("../custom/fixtures/verdicts.json");

    fn close(a: Option<f64>, b: &Value) -> bool {
        match (a, b.as_f64()) {
            (None, None) => b.is_null(),
            (Some(x), Some(y)) => (x - y).abs() < 1e-6,
            _ => false,
        }
    }

    /// The same cases the panel's tests run (`lib/verdicts.test.ts`).
    #[test]
    fn the_panel_and_the_hub_reach_the_same_verdicts() {
        let f: Value = serde_json::from_str(FIXTURE).unwrap();
        let rates: Rates = serde_json::from_value(f["rates"].clone()).unwrap();
        for case in f["economics"].as_array().unwrap() {
            let b: Billing = serde_json::from_value(case["node"].clone()).unwrap();
            let a: Core = serde_json::from_value(case["asset"].clone()).unwrap();
            let e = economics(&b, &a, &rates);
            let x = &case["expect"];
            let name = case["name"].as_str().unwrap();
            assert_eq!(e.status, x["status"].as_str().unwrap(), "{name}");
            assert!(
                close(e.cost_base, &x["costBase"]),
                "{name}: cost {:?} vs {}",
                e.cost_base,
                x["costBase"]
            );
            assert!(close(e.recovery_base, &x["recoveryBase"]), "{name}: recovery {:?}", e.recovery_base);
            assert!(close(e.net, &x["net"]), "{name}: net {:?} vs {}", e.net, x["net"]);
            assert_eq!(serde_json::to_value(&e.missing).unwrap(), x["missing"], "{name}");
        }
        let nodes: Vec<(i64, Billing, Core)> = f["economics"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(i, c)| {
                (
                    i as i64,
                    serde_json::from_value(c["node"].clone()).unwrap(),
                    serde_json::from_value(c["asset"].clone()).unwrap(),
                )
            })
            .collect();
        let t = totals(&nodes, &rates);
        let x = &f["totals"];
        assert!((t.cost - x["cost"].as_f64().unwrap()).abs() < 1e-6, "totals cost {}", t.cost);
        assert!(
            (t.recovery - x["recovery"].as_f64().unwrap()).abs() < 1e-6,
            "totals recovery {}",
            t.recovery
        );
        assert_eq!(t.counted as u64, x["counted"].as_u64().unwrap());
        let rc: ResourceConfig = serde_json::from_value(f["resourceConfig"].clone()).unwrap();
        assert_eq!(rc, ResourceConfig::default(), "the panel's defaults are the hub's");
        for case in f["resources"].as_array().unwrap() {
            let s: Stats = serde_json::from_value(case["stats"].clone()).unwrap();
            let b: Billing = serde_json::from_value(case["node"].clone()).unwrap();
            let a: Core = serde_json::from_value(case["asset"].clone()).unwrap();
            let e = economics(&b, &a, &rates);
            let v = resource(&s, 40_000_000_000, case["online"].as_bool().unwrap(), 1, &a, &e, &rc);
            let x = &case["expect"];
            let name = case["name"].as_str().unwrap();
            assert_eq!(serde_json::to_value(v.utilization).unwrap(), x["utilization"], "{name}");
            assert_eq!(v.review, x["review"].as_bool().unwrap(), "{name}");
            assert!(close(v.net_saving, &x["net"]), "{name}: saving {:?}", v.net_saving);
        }
        let nc: NetConfig = serde_json::from_value(f["netConfig"].clone()).unwrap();
        assert_eq!(nc, NetConfig::default(), "the panel's defaults are the hub's");
        for case in f["networks"].as_array().unwrap() {
            let r: NodeResult = serde_json::from_value(case["result"].clone()).unwrap();
            let flags = network(&r, &nc, 60);
            assert_eq!(serde_json::to_value(&flags).unwrap(), case["expect"], "{}", case["name"]);
        }
    }
}
