//! Enhanced fork: the asset page's base currency and exchange rates, and the
//! collection reminder settings. See `custom/ASSETS.md` §12.
//!
//! The panel converts; the hub only keeps the rates. Each rate is either one
//! the administrator entered (手动) or one fetched from Frankfurter
//! (frankfurter.dev), a free service publishing central-bank reference rates.
//! Fetching is off until switched on, and then:
//! - only the hub fetches, from one fixed HTTPS address, with no query: the
//!   request names no currency, amount, node or anything else of this hub's;
//! - at most once a day after a success, every six hours after a failure, and
//!   by hand at most once every five minutes;
//! - the answer is bounded in size, checked field by field, and stored only
//!   when it is wholly sound. The last good set stays until a better one
//!   arrives, so a failure leaves the rates as they were, dated, never blank.
//!
//! Rates are never guessed: a currency with neither a manual nor a fetched
//! rate is reported missing by the panel, never converted 1:1.

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;

use axum::extract::rejection::JsonRejection;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{info, warn};

use crate::api::{answer, fail, Admin};
use crate::recovery::{lead_days, LEAD_KEY, NOTIFY_KEY};
use crate::{App, Shared};

/// The only address rates are fetched from. Fixed: not a setting, so nothing
/// stored in the database can point the hub elsewhere. No query string: the
/// full table (about 13 kB) is fetched, so the request says nothing about
/// which currencies this hub uses.
pub const SOURCE: &str = "https://api.frankfurter.dev/v2/rates";
pub const PROVIDER: &str = "Frankfurter";

const BASE_KEY: &str = "asset_base";
const AUTO_KEY: &str = "asset_fx_auto";
const MANUAL_KEY: &str = "asset_fx_manual";
pub(crate) const CACHE_KEY: &str = "asset_fx_cache";
const STATUS_KEY: &str = "asset_fx_status";
pub const DEFAULT_BASE: &str = "CNY";

const MAX_MANUAL: usize = 50;
/// The current table is about 13 kB; anything far beyond is not that table.
const MAX_BODY: usize = 512 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
const DAY: i64 = 86_400;
const RETRY: i64 = 6 * 3_600;
const BY_HAND: i64 = 300;

/// A rate the administrator entered: one `from` is `rate` of `to`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manual {
    pub from: String,
    pub to: String,
    pub rate: f64,
    /// When it was entered, YYYY-MM-DD, shown beside it as its observation date.
    pub date: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Quote {
    /// Units of this currency per one euro, as published.
    pub rate: f64,
    /// The date the source published this rate for.
    pub date: String,
}

/// The last sound set of fetched rates, all against the euro.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Cache {
    pub provider: String,
    pub fetched_at: i64,
    pub rates: BTreeMap<String, Quote>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Attempt {
    pub at: i64,
    /// Empty after a success; otherwise a short reason in Chinese, never the
    /// far end's text.
    pub error: String,
}

/// What the panel edits.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub base: String,
    pub auto: bool,
    pub manual: Vec<Manual>,
    /// Days ahead a collection is listed, for projects without their own.
    pub lead: i64,
    /// Whether the daily collection summary is sent.
    pub notify: bool,
}

fn code(c: &str) -> bool {
    c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase())
}

pub(crate) fn read<T: for<'de> Deserialize<'de>>(app: &App, key: &str) -> Option<T> {
    app.db.get(key).filter(|v| !v.is_empty()).and_then(|v| serde_json::from_str(&v).ok())
}

pub fn config(app: &App) -> Config {
    Config {
        base: app.db.get(BASE_KEY).filter(|b| code(b)).unwrap_or_else(|| DEFAULT_BASE.into()),
        auto: app.db.get(AUTO_KEY).as_deref() == Some("on"),
        manual: read(app, MANUAL_KEY).unwrap_or_default(),
        lead: lead_days(app),
        notify: app.db.get(NOTIFY_KEY).as_deref() != Some("off"),
    }
}

fn validate(mut c: Config) -> Result<Config, String> {
    let mut base = c.base;
    crate::assets::currency(&mut base, "基准货币")?;
    c.base = base;
    if !(0..=90).contains(&c.lead) {
        return Err("收款提前提醒天数要在 0–90 之间".into());
    }
    if c.manual.len() > MAX_MANUAL {
        return Err(format!("手动汇率最多 {MAX_MANUAL} 条"));
    }
    let mut pairs = std::collections::HashSet::new();
    for m in &mut c.manual {
        crate::assets::currency(&mut m.from, "汇率的货币")?;
        crate::assets::currency(&mut m.to, "汇率的货币")?;
        if m.from == m.to {
            return Err("手动汇率的两种货币不能相同".into());
        }
        // Six significant figures cover every published reference rate; the
        // bounds keep a typing slip from inflating a total a billionfold.
        if !(m.rate.is_finite() && m.rate > 0.0 && (1e-6..=1e6).contains(&m.rate)) {
            return Err(format!("{} → {} 的汇率要在 0.000001 到 1000000 之间", m.from, m.to));
        }
        let d = NaiveDate::parse_from_str(m.date.trim(), "%Y-%m-%d")
            .map_err(|_| "手动汇率的日期格式不对".to_string())?;
        m.date = d.to_string();
        let (a, b) = if m.from < m.to { (&m.from, &m.to) } else { (&m.to, &m.from) };
        if !pairs.insert((a.clone(), b.clone())) {
            return Err(format!("{} 和 {} 之间只能有一条手动汇率", m.from, m.to));
        }
    }
    Ok(c)
}

/// `GET /api/assets/config`: the settings and the rates the panel converts with.
pub async fn get_config(_: Admin, State(app): State<Shared>) -> Response {
    let cache: Cache = read(&app, CACHE_KEY).unwrap_or_default();
    let attempt: Attempt = read(&app, STATUS_KEY).unwrap_or_default();
    Json(json!({
        "config": config(&app),
        "rates": { "provider": PROVIDER, "source": SOURCE, "fetched_at": cache.fetched_at, "quotes": cache.rates },
        "attempt": attempt,
    }))
    .into_response()
}

/// `PUT /api/assets/config`.
pub async fn put_config(
    _: Admin,
    State(app): State<Shared>,
    body: Result<Json<Config>, JsonRejection>,
) -> Response {
    let Ok(Json(sent)) = body else { return answer(StatusCode::BAD_REQUEST, "设置格式不对") };
    let c = match validate(sent) {
        Ok(c) => c,
        Err(m) => return answer(StatusCode::BAD_REQUEST, m),
    };
    let writes = [
        (BASE_KEY, c.base.clone()),
        (AUTO_KEY, if c.auto { "on" } else { "off" }.into()),
        (MANUAL_KEY, serde_json::to_string(&c.manual).expect("rates serialize")),
        (LEAD_KEY, c.lead.to_string()),
        (NOTIFY_KEY, if c.notify { "on" } else { "off" }.into()),
    ];
    for (key, value) in writes {
        if let Err(e) = app.db.set(key, &value) {
            return fail(e);
        }
    }
    Json(json!({ "ok": true, "config": c })).into_response()
}

/// `POST /api/assets/rates/refresh`: fetch now, at most once every five minutes.
pub async fn refresh(_: Admin, State(app): State<Shared>) -> Response {
    let last: Attempt = read(&app, STATUS_KEY).unwrap_or_default();
    let now = Utc::now().timestamp();
    if now - last.at < BY_HAND {
        return answer(StatusCode::TOO_MANY_REQUESTS, "刚刚更新过，请几分钟后再试");
    }
    match update(&app).await {
        Ok(n) => Json(json!({ "ok": true, "count": n })).into_response(),
        Err(why) => answer(StatusCode::BAD_GATEWAY, why),
    }
}

/// The client rates are fetched with: no redirects (the address is fixed and
/// a redirect would lead elsewhere), HTTPS only, a short timeout. Built on
/// first use, so a hub that never fetches never builds it.
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(TIMEOUT)
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .https_only(true)
            .user_agent("monitor-hub")
            .build()
            .expect("http client")
    })
}

#[derive(Deserialize)]
struct Raw {
    date: String,
    base: String,
    quote: String,
    rate: f64,
}

/// Checks a fetched table and keeps what is sound: three-letter codes against
/// the euro, finite positive rates, plausible dates. Refused whole when it is
/// not the table expected: a different base, too few rates, the euro's own
/// partners missing.
pub fn parse(body: &[u8], today: NaiveDate) -> Result<BTreeMap<String, Quote>, String> {
    let raw: Vec<Raw> = serde_json::from_slice(body).map_err(|_| "汇率服务返回的内容格式不对".to_string())?;
    let mut out = BTreeMap::new();
    let earliest = today - chrono::Days::new(400);
    let latest = today + chrono::Days::new(1);
    for r in raw {
        if r.base != "EUR" {
            return Err("汇率服务返回的基准货币不对".into());
        }
        // Metals and tokens use longer codes; node prices are in currencies.
        if !code(&r.quote) || !(r.rate.is_finite() && r.rate > 0.0 && r.rate < 1e9) {
            continue;
        }
        let Ok(d) = NaiveDate::parse_from_str(&r.date, "%Y-%m-%d") else { continue };
        if d < earliest || d > latest {
            continue;
        }
        out.insert(r.quote, Quote { rate: r.rate, date: d.to_string() });
    }
    if out.len() < 10 || !out.contains_key("USD") {
        return Err("汇率服务返回的汇率太少".into());
    }
    let newest = out.values().map(|q| q.date.clone()).max().expect("not empty");
    out.entry("EUR".into()).or_insert(Quote { rate: 1.0, date: newest });
    Ok(out)
}

async fn fetch() -> Result<Vec<u8>, String> {
    let mut response = client()
        .get(SOURCE)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|e| if e.is_timeout() { "连接汇率服务超时" } else { "连不上汇率服务" }.to_string())?;
    if !response.status().is_success() {
        return Err(format!("汇率服务返回 HTTP {}", response.status().as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "读取汇率时连接中断".to_string())? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BODY {
            return Err("汇率服务返回的内容过大".into());
        }
    }
    Ok(body)
}

/// Fetches, checks and stores the rates; the attempt is recorded either way.
async fn update(app: &App) -> Result<usize, String> {
    let now = Utc::now().timestamp();
    let result = match fetch().await {
        Ok(body) => parse(&body, Utc::now().date_naive()),
        Err(e) => Err(e),
    };
    let attempt = Attempt { at: now, error: result.as_ref().err().cloned().unwrap_or_default() };
    let stored = match &result {
        Ok(rates) => {
            let cache = Cache { provider: PROVIDER.into(), fetched_at: now, rates: rates.clone() };
            app.db.set(CACHE_KEY, &serde_json::to_string(&cache).expect("rates serialize"))
        }
        Err(_) => Ok(()),
    };
    let noted = app.db.set(STATUS_KEY, &serde_json::to_string(&attempt).expect("an attempt serializes"));
    if let Err(e) = stored.and(noted) {
        warn!("storing exchange rates failed: {e:#}");
        return Err("保存汇率失败，详见 hub 日志".into());
    }
    match result {
        Ok(rates) => {
            info!("exchange rates updated from {PROVIDER}: {} currencies", rates.len());
            Ok(rates.len())
        }
        Err(why) => {
            warn!("exchange rates not updated: {why}");
            Err(why)
        }
    }
}

/// Whether the background check should fetch now: switched on, and a day since
/// the last good set or six hours since a failed try.
fn due(auto: bool, cache: &Cache, attempt: &Attempt, now: i64) -> bool {
    if !auto {
        return false;
    }
    if !attempt.error.is_empty() && now - attempt.at < RETRY {
        return false;
    }
    now - cache.fetched_at >= DAY
}

/// Checks every half hour whether automatic rates are due. A hub with them
/// switched off makes no request at all.
pub async fn run(app: Shared) {
    let mut tick = tokio::time::interval(Duration::from_secs(1_800));
    loop {
        tick.tick().await;
        let cache: Cache = read(&app, CACHE_KEY).unwrap_or_default();
        let attempt: Attempt = read(&app, STATUS_KEY).unwrap_or_default();
        if due(config(&app).auto, &cache, &attempt, Utc::now().timestamp()) {
            let _ = update(&app).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
        {"date":"2026-12-07","base":"EUR","quote":"USD","rate":1.0821},
        {"date":"2026-12-07","base":"EUR","quote":"CNY","rate":7.2059},
        {"date":"2026-12-07","base":"EUR","quote":"HKD","rate":8.483},
        {"date":"2026-12-07","base":"EUR","quote":"JPY","rate":162.1},
        {"date":"2026-12-07","base":"EUR","quote":"GBP","rate":0.85},
        {"date":"2026-12-07","base":"EUR","quote":"SGD","rate":1.45},
        {"date":"2026-12-07","base":"EUR","quote":"TWD","rate":35.714},
        {"date":"2026-12-07","base":"EUR","quote":"KRW","rate":1500},
        {"date":"2026-12-04","base":"EUR","quote":"RUB","rate":89.91},
        {"date":"2026-12-07","base":"EUR","quote":"AUD","rate":1.64},
        {"date":"2026-12-07","base":"EUR","quote":"USDT","rate":1.08},
        {"date":"2026-12-07","base":"EUR","quote":"XXZ","rate":-1},
        {"date":"1999-01-04","base":"EUR","quote":"DEM","rate":1.95}
    ]"#;

    #[test]
    fn a_table_is_checked_and_kept_whole() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let rates = parse(SAMPLE.as_bytes(), today).unwrap();
        assert_eq!(rates["CNY"].rate, 7.2059);
        assert_eq!(rates["RUB"].date, "2026-12-04", "each rate keeps its own date");
        assert_eq!(rates["EUR"].rate, 1.0, "the base itself");
        for skipped in ["USDT", "XXZ", "DEM"] {
            assert!(!rates.contains_key(skipped), "{skipped}");
        }
        assert!(parse(br#"{"message":"x"}"#, today).is_err());
        assert!(parse(
            SAMPLE.replace("\"EUR\",\"quote\":\"USD\"", "\"USD\",\"quote\":\"USD\"").as_bytes(),
            today
        )
        .is_err());
        assert!(
            parse(br#"[{"date":"2026-12-07","base":"EUR","quote":"USD","rate":1.08}]"#, today).is_err(),
            "too few"
        );
        let future = SAMPLE.replace("2026-12-07", "2027-06-01");
        assert!(parse(future.as_bytes(), today).is_err(), "dated in the future: nothing usable left");
    }

    #[test]
    fn fetching_waits_a_day_after_success_and_six_hours_after_failure() {
        let fresh = Cache { fetched_at: 1_000_000, ..Default::default() };
        let ok = Attempt { at: 1_000_000, error: String::new() };
        assert!(!due(false, &Cache::default(), &Attempt::default(), 2_000_000), "off: never");
        assert!(due(true, &Cache::default(), &Attempt::default(), 2_000_000), "on and never fetched");
        assert!(!due(true, &fresh, &ok, 1_000_000 + DAY - 1));
        assert!(due(true, &fresh, &ok, 1_000_000 + DAY));
        let failed = Attempt { at: 1_000_000 + DAY, error: "x".into() };
        assert!(!due(true, &fresh, &failed, 1_000_000 + DAY + RETRY - 1));
        assert!(due(true, &fresh, &failed, 1_000_000 + DAY + RETRY));
    }

    #[test]
    fn settings_are_checked() {
        let c =
            |manual: Vec<Manual>| Config { base: " usd ".into(), auto: false, manual, lead: 7, notify: true };
        let m = |from: &str, to: &str, rate: f64| Manual {
            from: from.into(),
            to: to.into(),
            rate,
            date: "2026-12-07".into(),
        };
        assert_eq!(validate(c(vec![])).unwrap().base, "USD");
        assert!(validate(c(vec![m("usd", "cny", 7.2)])).is_ok());
        assert!(validate(c(vec![m("USD", "USD", 1.0)])).is_err());
        assert!(validate(c(vec![m("USD", "CNY", 0.0)])).is_err());
        assert!(validate(c(vec![m("USD", "CNY", f64::NAN)])).is_err());
        assert!(validate(c(vec![m("USD", "CNY", 7.2), m("CNY", "USD", 0.14)])).is_err(), "one per pair");
        assert!(validate(Config { lead: 91, ..c(vec![]) }).is_err());
        assert!(validate(Config { base: "RMB1".into(), ..c(vec![]) }).is_err());
    }

    #[test]
    fn the_source_is_fixed_https_and_carries_nothing() {
        let url = reqwest::Url::parse(SOURCE).unwrap();
        assert_eq!((url.scheme(), url.host_str(), url.query()), ("https", Some("api.frankfurter.dev"), None));
    }
}
