//! Enhanced fork: what each VPS is for and what it earns back, kept beside the
//! node rather than in it. See `custom/ASSETS.md`.
//!
//! Administrative and private throughout. A record is served only by the two
//! admin routes here: never in `NodeView`, so neither the public list, the live
//! frames, a theme nor an agent sees it. Cost itself stays where upstream keeps
//! it, in `node.price` / `currency` / `billing_cycle`; a record holds nothing
//! that duplicates those, only whether a price of 0 means free.
//!
//! Each record is one `setting` row (see `Db::node_records`), stored as the
//! normalised JSON of [`Asset`]. A node with no row has the defaults: no
//! purpose (未分类), not important, undecided, nothing recovered. Existing
//! nodes are therefore never "unused" until an administrator says so.

use std::collections::BTreeMap;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::warn;

use crate::api::{answer, fail, Admin};
use crate::Shared;

/// The `setting` key of node `id`'s record is this followed by the id.
pub const PREFIX: &str = "asset:node:";

/// The purpose that marks a machine the administrator has found no use for.
/// It contradicts every other purpose, so it stands alone.
pub const UNUSED: &str = "暂无用途";

const MAX_PURPOSES: usize = 8;
const MAX_PURPOSE: usize = 16;
const MAX_PROVIDER: usize = 40;
const MAX_NOTES: usize = 1_000;
const MAX_RECOVERY_NOTE: usize = 100;
const MAX_SERVICES: usize = 30;
const MAX_SERVICE_NAME: usize = 40;
const MAX_SERVICE_NOTE: usize = 200;
/// A billion of any currency, monthly or yearly, is not a VPS. The ceiling
/// keeps sums far inside the range where a double holds cents exactly.
const MAX_AMOUNT: f64 = 1e9;

/// Recovery is entered the way it is agreed: per month, quarter, half year or
/// year. Spelled as `node.billing_cycle` spells the same lengths.
const RECOVERY_CYCLES: [&str; 4] = ["monthly", "quarterly", "semiannual", "yearly"];

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    #[serde(default)]
    pub purposes: Vec<String>,
    #[serde(default)]
    pub important: bool,
    #[serde(default)]
    pub intent: Intent,
    #[serde(default)]
    pub provider: String,
    /// The node's price of 0 is a free plan rather than one never entered.
    /// Without it a 0 is shown as 未填成本 and kept out of every total.
    #[serde(default)]
    pub free: bool,
    #[serde(default)]
    pub notes: String,
    /// Phase 7's single expected recovery. Read so that a record written by
    /// custom.3 still parses, and moved into a recovery project by
    /// [`crate::recovery::migrate`]; never written by this build, which keeps
    /// the stored record readable by custom.3 after a rollback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Recovery>,
    #[serde(default)]
    pub services: Vec<Service>,
}

/// Renewal intention. Advisory: nothing in the hub acts on it, the renewal
/// sweep included.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    #[default]
    Undecided,
    Keep,
    Watch,
    Drop,
}

/// Expected recurring recovery: what the node is expected to bring back, not
/// money received.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Recovery {
    #[serde(default = "yes")]
    pub enabled: bool,
    pub amount: f64,
    pub currency: String,
    pub cycle: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub name: String,
    #[serde(default)]
    pub note: String,
}

fn yes() -> bool {
    true
}

/// Trims `text` and refuses it when it is longer than `max` characters or
/// carries a control character; `lines` lets newlines through. The message
/// names the field, never the value, which may be private.
pub(crate) fn text(text: &mut String, max: usize, lines: bool, field: &str) -> Result<(), String> {
    *text = text.trim().to_owned();
    if text.chars().count() > max {
        return Err(format!("{field}最多 {max} 个字"));
    }
    if text.chars().any(|c| c.is_control() && !(lines && matches!(c, '\n' | '\t'))) {
        return Err(format!("{field}不能含控制字符"));
    }
    Ok(())
}

/// An amount as entered: above 0, at most a billion, in cents. A third decimal
/// would be stored, never shown, and silently drift every total.
pub(crate) fn amount(amount: f64, field: &str) -> Result<f64, String> {
    if !(amount.is_finite() && amount > 0.0 && amount <= MAX_AMOUNT) {
        return Err(format!("{field}要大于 0，且不超过 10 亿"));
    }
    if ((amount * 100.0).round() - amount * 100.0).abs() > 1e-6 {
        return Err(format!("{field}最多两位小数"));
    }
    Ok((amount * 100.0).round() / 100.0)
}

/// A currency code as `node.currency` holds one: three letters, upper case.
pub(crate) fn currency(code: &mut String, field: &str) -> Result<(), String> {
    *code = code.trim().to_ascii_uppercase();
    if !(code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())) {
        return Err(format!("{field}要填三个字母的代码，如 USD、CNY、HKD"));
    }
    Ok(())
}

/// Normalises a record as sent by the panel, or names what cannot be stored.
pub fn validate(mut a: Asset) -> Result<Asset, String> {
    let mut purposes: Vec<String> = Vec::new();
    for mut purpose in std::mem::take(&mut a.purposes) {
        text(&mut purpose, MAX_PURPOSE, false, "用途标签")?;
        if purpose.is_empty() {
            continue;
        }
        if !purposes.contains(&purpose) {
            purposes.push(purpose);
        }
    }
    if purposes.len() > MAX_PURPOSES {
        return Err(format!("用途标签最多 {MAX_PURPOSES} 个"));
    }
    if purposes.len() > 1 && purposes.iter().any(|p| p == UNUSED) {
        return Err(format!("「{UNUSED}」不能和其他用途同时选择"));
    }
    a.purposes = purposes;
    text(&mut a.provider, MAX_PROVIDER, false, "商家")?;
    text(&mut a.notes, MAX_NOTES, true, "私有备注")?;
    if let Some(r) = &mut a.recovery {
        r.amount = amount(r.amount, "回血金额")?;
        currency(&mut r.currency, "回血货币")?;
        if !RECOVERY_CYCLES.contains(&r.cycle.as_str()) {
            return Err("回血周期只能是月、季、半年或年".into());
        }
        text(&mut r.note, MAX_RECOVERY_NOTE, false, "回血说明")?;
    }
    if a.services.len() > MAX_SERVICES {
        return Err(format!("服务清单最多 {MAX_SERVICES} 项"));
    }
    for s in &mut a.services {
        text(&mut s.name, MAX_SERVICE_NAME, false, "服务名称")?;
        text(&mut s.note, MAX_SERVICE_NOTE, false, "服务说明")?;
        if s.name.is_empty() {
            return Err("服务名称不能为空".into());
        }
    }
    Ok(a)
}

/// What the asset page lists for one node: the record without its free text,
/// which only the editor shows. A record at every limit is about 26 KB, nearly
/// all of it notes and services; 500 of them listed whole came to 13 MB and
/// 243 ms, against what a table of short fields needs.
#[derive(Serialize)]
struct Listed<'a> {
    purposes: &'a [String],
    important: bool,
    intent: Intent,
    provider: &'a str,
    free: bool,
    /// How many services the editor holds; their names stay there.
    services: usize,
    /// Whether there are private notes, for the same reason.
    notes: bool,
}

/// Parses a stored row. One that no longer parses -- written by a later build,
/// say -- reads as unset with a warning, and its content is not logged, since it
/// is private.
fn parse(id: i64, raw: &str) -> Option<Asset> {
    serde_json::from_str(raw)
        .map_err(|_| warn!("asset record of node {id} is unreadable; shown as unset"))
        .ok()
}

/// `GET /api/assets`: every stored record in its listed form, by node id.
/// Nodes without one are absent and have the defaults.
pub async fn list(_: Admin, State(app): State<Shared>) -> Response {
    let mut rows = match app.db.node_records(PREFIX) {
        Ok(rows) => rows,
        Err(e) => return fail(e),
    };
    // A Phase 7 backup restored into the running hub: its recoveries become
    // projects now rather than at the next housekeeping pass.
    if rows.iter().any(|(_, raw)| raw.contains("\"recovery\"")) {
        if let Err(e) = crate::recovery::migrate(&app) {
            return fail(e);
        }
        rows = match app.db.node_records(PREFIX) {
            Ok(rows) => rows,
            Err(e) => return fail(e),
        };
    }
    let parsed: Vec<(i64, Asset)> =
        rows.iter().filter_map(|(id, raw)| Some((*id, parse(*id, raw)?))).collect();
    let out: BTreeMap<String, Listed> = parsed
        .iter()
        .map(|(id, a)| {
            let listed = Listed {
                purposes: &a.purposes,
                important: a.important,
                intent: a.intent,
                provider: &a.provider,
                free: a.free,
                services: a.services.len(),
                notes: !a.notes.is_empty(),
            };
            (id.to_string(), listed)
        })
        .collect();
    let recovery = match crate::recovery::listed(&app) {
        Ok(books) => books,
        Err(e) => return fail(e),
    };
    Json(json!({ "assets": out, "recovery": recovery })).into_response()
}

/// `GET /api/assets/{id}`: node `id`'s whole record, the defaults when it has
/// none. 404 for a node that does not exist.
pub async fn one(_: Admin, State(app): State<Shared>, Path(id): Path<i64>) -> Response {
    match app.db.node(id) {
        Ok(Some(_)) => {}
        Ok(None) => return answer(StatusCode::NOT_FOUND, "节点不存在，可能已被删除"),
        Err(e) => return fail(e),
    }
    let asset = match app.db.lookup(&format!("{PREFIX}{id}")) {
        Ok(raw) => raw.and_then(|raw| parse(id, &raw)).unwrap_or_default(),
        Err(e) => return fail(e),
    };
    Json(json!({ "asset": asset })).into_response()
}

/// `PUT /api/assets/{id}`: replaces node `id`'s record.
pub async fn save(
    _: Admin,
    State(app): State<Shared>,
    Path(id): Path<i64>,
    body: Result<Json<Asset>, JsonRejection>,
) -> Response {
    let Ok(Json(asset)) = body else { return answer(StatusCode::BAD_REQUEST, "资产数据格式不对") };
    // A panel loaded before the upgrade still sends Phase 7's one recovery.
    // Stored, it would come back as a second project on the next migration;
    // dropped, the edit would be lost silently. Refused, with the reason.
    if asset.recovery.is_some() {
        return answer(StatusCode::CONFLICT, "面板已升级为多个回血项目，请刷新页面后再保存");
    }
    let asset = match validate(asset) {
        Ok(asset) => asset,
        Err(message) => return answer(StatusCode::BAD_REQUEST, message),
    };
    let stored = serde_json::to_string(&asset).expect("a validated record serializes");
    match app.db.put_node_record(PREFIX, id, &stored) {
        Ok(true) => Json(json!({ "ok": true, "asset": asset })).into_response(),
        Ok(false) => answer(StatusCode::NOT_FOUND, "节点不存在，可能已被删除"),
        Err(e) => fail(e),
    }
}

// ---- Enhanced fork (Phase 11): structured service metadata ----
//
// Kept beside the record rather than in `Service`, which custom.7 parses with
// `deny_unknown_fields`: a rollback to it must still read every asset. One
// row per node, `asset:svc:<id>`, a map from service name to its metadata;
// entries whose service was renamed or removed are dropped on the next save
// and never shown.

pub const SERVICE_META_PREFIX: &str = "asset:svc:";

const INSTALLS: [&str; 6] = ["", "package", "docker", "binary", "script", "other"];
const VERSION_SOURCES: [&str; 5] = ["", "installed_package", "running_verified", "manual", "unknown"];
const ACCESS: [&str; 8] = ["", "public", "reverse_proxy", "overlay", "private", "loopback", "none", "other"];
const IMPORTANCE: [&str; 5] = ["", "critical", "high", "normal", "low"];

/// What is known about one service's software, and how it is known. Every
/// field is optional, entered by hand; nothing here is collected.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields, default)]
pub struct ServiceMeta {
    /// The software or project, e.g. Vaultwarden.
    pub software: String,
    /// package | docker | binary | script | other
    pub install: String,
    pub version: String,
    /// installed_package (what is on disk, not necessarily running) |
    /// running_verified (checked against the running service) | manual |
    /// unknown
    pub version_source: String,
    /// When the version was last checked, Unix seconds; 0 never.
    pub verified_at: i64,
    /// An image reference, e.g. vaultwarden/server:1.32.0. A tag is not a
    /// version: `latest` names whatever was pulled last.
    pub image: String,
    /// sha256:<64 hex>: identifies the image exactly, not its version.
    pub digest: String,
    /// How it is reached: public | reverse_proxy | overlay | private |
    /// loopback | none | other. Declared, not observed.
    pub access: String,
    /// The official project or advisory page, http(s).
    pub reference: String,
    /// critical | high | normal | low
    pub importance: String,
}

pub fn validate_meta(mut m: ServiceMeta) -> Result<ServiceMeta, String> {
    text(&mut m.software, 60, false, "软件名称")?;
    text(&mut m.version, 40, false, "版本")?;
    text(&mut m.image, 200, false, "镜像")?;
    text(&mut m.digest, 80, false, "镜像摘要")?;
    text(&mut m.reference, 200, false, "参考链接")?;
    let one = |v: &str, of: &[&str], field: &str| {
        if of.contains(&v) {
            Ok(())
        } else {
            Err(format!("{field}的取值不对"))
        }
    };
    one(&m.install, &INSTALLS, "安装方式")?;
    one(&m.version_source, &VERSION_SOURCES, "版本来源")?;
    one(&m.access, &ACCESS, "访问方式")?;
    one(&m.importance, &IMPORTANCE, "重要程度")?;
    if m.version.eq_ignore_ascii_case("latest") || m.version.eq_ignore_ascii_case("stable") {
        return Err("latest、stable 是镜像标签，不是版本号；版本不明时留空并把来源选为「未知」".into());
    }
    if !m.digest.is_empty() {
        let hex = m.digest.strip_prefix("sha256:").unwrap_or("");
        if !(hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())) {
            return Err("镜像摘要应为 sha256: 加 64 位十六进制".into());
        }
        m.digest = format!("sha256:{}", hex.to_ascii_lowercase());
    }
    if !m.reference.is_empty() && !(m.reference.starts_with("https://") || m.reference.starts_with("http://"))
    {
        return Err("参考链接要以 https:// 或 http:// 开头".into());
    }
    let now = chrono::Utc::now().timestamp();
    if m.verified_at < 0 || m.verified_at > now + 86_400 {
        return Err("核实时间不对".into());
    }
    if m.version_source == "running_verified" && m.version.is_empty() {
        return Err("「已核实运行版本」需要填写版本".into());
    }
    Ok(m)
}

fn metas_of(raw: Option<String>) -> BTreeMap<String, ServiceMeta> {
    raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default()
}

/// `GET /api/assets/{id}/services`: the metadata of node `id`'s services, by
/// name, with the versions the hub already knows of the node.
pub async fn services_meta(_: Admin, State(app): State<Shared>, Path(id): Path<i64>) -> Response {
    let node = match app.db.node(id) {
        Ok(Some(n)) => n,
        Ok(None) => return answer(StatusCode::NOT_FOUND, "节点不存在，可能已被删除"),
        Err(e) => return fail(e),
    };
    let names: Vec<String> = match app.db.lookup(&format!("{PREFIX}{id}")) {
        Ok(raw) => raw
            .and_then(|r| parse(id, &r))
            .map(|a| a.services.into_iter().map(|s| s.name).collect())
            .unwrap_or_default(),
        Err(e) => return fail(e),
    };
    let mut meta = match app.db.lookup(&format!("{SERVICE_META_PREFIX}{id}")) {
        Ok(raw) => metas_of(raw),
        Err(e) => return fail(e),
    };
    meta.retain(|k, _| names.contains(k));
    Json(json!({
        "meta": meta,
        "node": { "os": node.os, "kernel": node.kernel, "agent_version": node.agent_version },
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetaBody {
    pub meta: BTreeMap<String, ServiceMeta>,
}

/// `PUT /api/assets/{id}/services`: replaces the metadata, kept only for
/// services the node's record lists.
pub async fn save_services_meta(
    _: Admin,
    State(app): State<Shared>,
    Path(id): Path<i64>,
    body: Result<Json<MetaBody>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = body else { return answer(StatusCode::BAD_REQUEST, "服务信息格式不对") };
    if body.meta.len() > MAX_SERVICES {
        return answer(StatusCode::BAD_REQUEST, format!("服务清单最多 {MAX_SERVICES} 项"));
    }
    let mut clean = BTreeMap::new();
    for (name, m) in body.meta {
        match validate_meta(m) {
            Ok(m) if m != ServiceMeta::default() => {
                clean.insert(name, m);
            }
            Ok(_) => {}
            Err(message) => return answer(StatusCode::BAD_REQUEST, format!("{name}：{message}")),
        }
    }
    let result = app.db.edit_node_records(id, &[PREFIX, SERVICE_META_PREFIX], |rows| {
        let names: Vec<String> = rows[0]
            .as_deref()
            .and_then(|r| parse(id, r))
            .map(|a| a.services.into_iter().map(|s| s.name).collect())
            .unwrap_or_default();
        clean.retain(|k, _| names.contains(k));
        rows[1] = (!clean.is_empty()).then(|| serde_json::to_string(&clean).expect("metadata serializes"));
        clean.clone()
    });
    match result {
        Ok(Some(meta)) => Json(json!({ "ok": true, "meta": meta })).into_response(),
        Ok(None) => answer(StatusCode::NOT_FOUND, "节点不存在，可能已被删除"),
        Err(e) => fail(e),
    }
}

/// Called once a node is deleted. Best effort: the record of a node that no
/// longer exists is never served, and the next write drops it anyway.
pub fn forget(app: &crate::App, id: i64) {
    if let Err(e) = app.db.drop_node_record(PREFIX, id) {
        warn!("dropping the asset record of deleted node {id} failed: {e:#}");
    }
    if let Err(e) = app.db.drop_node_record(SERVICE_META_PREFIX, id) {
        warn!("dropping the service metadata of deleted node {id} failed: {e:#}");
    }
    crate::recovery::forget(app, id);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recovery(amount: f64, currency: &str, cycle: &str) -> Recovery {
        Recovery {
            enabled: true,
            amount,
            currency: currency.into(),
            cycle: cycle.into(),
            note: String::new(),
        }
    }

    #[test]
    fn a_missing_record_is_unclassified_and_undecided() {
        let a: Asset = serde_json::from_str("{}").unwrap();
        assert!(a.purposes.is_empty(), "未分类, not 暂无用途");
        assert_eq!(a.intent, Intent::Undecided);
        assert!(!a.important && !a.free && a.recovery.is_none() && a.services.is_empty());
    }

    #[test]
    fn purposes_are_trimmed_deduplicated_and_unused_stands_alone() {
        let a = Asset {
            purposes: vec![" 出租 ".into(), "出租".into(), "".into(), "落地机".into()],
            ..Default::default()
        };
        assert_eq!(validate(a).unwrap().purposes, ["出租", "落地机"]);
        let alone = Asset { purposes: vec![UNUSED.into()], ..Default::default() };
        assert!(validate(alone).is_ok());
        let both = Asset { purposes: vec![UNUSED.into(), "出租".into()], ..Default::default() };
        assert!(validate(both).unwrap_err().contains(UNUSED));
        let many = Asset { purposes: (0..9).map(|i| format!("t{i}")).collect(), ..Default::default() };
        assert!(validate(many).is_err());
        let long = Asset { purposes: vec!["一".repeat(17)], ..Default::default() };
        assert!(validate(long).is_err());
        let custom = Asset { purposes: vec!["备份机-东京".into()], ..Default::default() };
        assert_eq!(validate(custom).unwrap().purposes, ["备份机-东京"], "custom labels are allowed");
    }

    #[test]
    fn recovery_amounts_currencies_and_cycles_are_checked() {
        let with = |r: Recovery| validate(Asset { recovery: Some(r), ..Default::default() });
        let ok = with(recovery(3.0, " usd ", "monthly")).unwrap().recovery.unwrap();
        assert_eq!((ok.amount, ok.currency.as_str()), (3.0, "USD"));
        assert_eq!(with(recovery(19.99, "CNY", "yearly")).unwrap().recovery.unwrap().amount, 19.99);
        assert_eq!(
            with(recovery(0.1 + 0.2, "CNY", "yearly")).unwrap().recovery.unwrap().amount,
            0.3,
            "stored in cents"
        );
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, 1e10, 1.005, 0.001] {
            assert!(with(recovery(bad, "USD", "monthly")).is_err(), "{bad}");
        }
        for bad in ["US", "USDT", "美元", ""] {
            assert!(with(recovery(1.0, bad, "monthly")).is_err(), "{bad}");
        }
        for bad in ["weekly", "biennial", "once", "12m", ""] {
            assert!(with(recovery(1.0, "USD", bad)).is_err(), "{bad}");
        }
        for good in RECOVERY_CYCLES {
            assert!(with(recovery(1.0, "USD", good)).is_ok(), "{good}");
        }
    }

    #[test]
    fn text_is_bounded_and_free_of_control_characters() {
        let notes = |s: &str| validate(Asset { notes: s.into(), ..Default::default() });
        assert_eq!(notes("第一行\n第二行").unwrap().notes, "第一行\n第二行", "notes keep their lines");
        assert!(notes("bell\u{7}").is_err());
        assert!(notes(&"字".repeat(1_001)).is_err());
        let provider = |s: &str| validate(Asset { provider: s.into(), ..Default::default() });
        assert!(provider("a\nb").is_err(), "single-line fields refuse newlines");
        assert!(provider(&"x".repeat(41)).is_err());
        let services = |v: Vec<Service>| validate(Asset { services: v, ..Default::default() });
        let svc = |n: &str| Service { name: n.into(), note: String::new() };
        assert!(services(vec![svc("Vaultwarden"), svc("RSSHub")]).is_ok());
        assert!(services(vec![svc("  ")]).is_err(), "a service needs a name");
        assert!(services((0..31).map(|i| svc(&format!("s{i}"))).collect()).is_err());
    }

    #[test]
    fn unknown_fields_and_intents_are_refused() {
        assert!(serde_json::from_str::<Asset>(r#"{"price": 5}"#).is_err(), "cost lives in node");
        assert!(serde_json::from_str::<Asset>(r#"{"intent": "cancel"}"#).is_err());
        for (text, intent) in [
            ("undecided", Intent::Undecided),
            ("keep", Intent::Keep),
            ("watch", Intent::Watch),
            ("drop", Intent::Drop),
        ] {
            let a: Asset = serde_json::from_str(&format!(r#"{{"intent": "{text}"}}"#)).unwrap();
            assert_eq!(a.intent, intent);
        }
    }

    /// Through the whole router, as a browser reaches it: who may read and
    /// write, where a record goes, and every place it must not appear.
    #[tokio::test]
    async fn records_are_admin_only_private_and_follow_their_node() {
        use crate::auth::{sha256, COOKIE};
        use crate::db::{Db, Node};
        use axum::http::{header, Request};
        use std::sync::Arc;
        use tower::ServiceExt;

        let dir = std::env::temp_dir().join(format!("monitor-assets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("live.db");
        let app = Arc::new(crate::App::for_test(Db::open(file.to_str().unwrap()).unwrap()));
        let node =
            |name: &str| Node { name: name.into(), billing_cycle: "monthly".into(), ..Default::default() };
        let kept = app.db.create_node(&node("kept"), &"a".repeat(64)).unwrap();
        let gone = app.db.create_node(&node("gone"), &"b".repeat(64)).unwrap();
        app.db.create_session(&sha256("s3cret-session"), chrono::Utc::now().timestamp() + 3_600).unwrap();
        let routes = crate::router(app.clone());

        let send = |method: &str, path: &str, body: &str, admin: bool, site: &str| {
            let mut request = Request::builder()
                .method(method)
                .uri(path)
                .header(header::CONTENT_TYPE, "application/json")
                .header("sec-fetch-site", site)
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
        const MARK: &str = "PRIVATE-MARK<img src=x onerror=alert(1)>";
        let record = json!({
            "purposes": ["出租", "落地机"], "important": true, "intent": "drop", "provider": "Example",
            "notes": MARK,
            "services": [{"name": "Vaultwarden", "note": MARK}]
        })
        .to_string();

        // Anonymous callers are refused both ways; a sibling site's write is refused even with the cookie.
        assert_eq!(send("GET", "/api/assets", "", false, "same-origin").await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(
            send("GET", &format!("/api/assets/{kept}"), "", false, "same-origin").await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send("PUT", &format!("/api/assets/{kept}"), &record, false, "same-origin").await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send("PUT", &format!("/api/assets/{kept}"), &record, true, "same-site").await.0,
            StatusCode::FORBIDDEN
        );
        assert!(app.db.node_records(PREFIX).unwrap().is_empty(), "nothing was written by a refused call");

        // Stored, normalised and read back; existing nodes without a record are simply absent.
        let (status, body) = send("PUT", &format!("/api/assets/{kept}"), &record, true, "same-origin").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, body) = send("GET", "/api/assets", "", true, "same-origin").await;
        let listed: serde_json::Value = serde_json::from_str(&body).unwrap();
        let mine = &listed["assets"][kept.to_string()];
        assert_eq!(mine["purposes"], json!(["出租", "落地机"]));
        assert!(mine.get("recovery").is_none(), "projects are listed beside the records");
        assert_eq!(
            (mine["notes"].clone(), mine["services"].clone()),
            (json!(true), json!(1)),
            "the list counts free text"
        );
        assert!(!body.contains("PRIVATE-MARK") && !body.contains("Vaultwarden"), "and does not carry it");
        assert!(listed["assets"].get(gone.to_string()).is_none(), "defaults are not stored");
        // The editor's read: the whole record, markup returned as written.
        let (status, body) = send("GET", &format!("/api/assets/{kept}"), "", true, "same-origin").await;
        assert_eq!(status, StatusCode::OK);
        let one: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(one["asset"]["notes"], MARK);
        assert_eq!(one["asset"]["services"][0]["name"], "Vaultwarden");
        let (_, body) = send("GET", &format!("/api/assets/{gone}"), "", true, "same-origin").await;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["asset"]["intent"],
            "undecided",
            "defaults"
        );
        assert_eq!(send("GET", "/api/assets/9999", "", true, "same-origin").await.0, StatusCode::NOT_FOUND);

        // Refusals: an unknown node, a bad value, a field that belongs to the node.
        assert_eq!(
            send("PUT", "/api/assets/9999", &record, true, "same-origin").await.0,
            StatusCode::NOT_FOUND
        );
        let (status, body) = send(
            "PUT",
            &format!("/api/assets/{gone}"),
            r#"{"purposes":["暂无用途","出租"]}"#,
            true,
            "same-origin",
        )
        .await;
        assert_eq!((status, body.contains("暂无用途")), (StatusCode::BAD_REQUEST, true));
        assert_eq!(
            send("PUT", &format!("/api/assets/{gone}"), r#"{"price":5}"#, true, "same-origin").await.0,
            StatusCode::BAD_REQUEST
        );
        // A panel from before the upgrade, still sending Phase 7's one recovery.
        let (status, body) = send(
            "PUT",
            &format!("/api/assets/{gone}"),
            r#"{"recovery":{"enabled":true,"amount":3,"currency":"USD","cycle":"monthly"}}"#,
            true,
            "same-origin",
        )
        .await;
        assert_eq!((status, body.contains("刷新")), (StatusCode::CONFLICT, true));

        // Nowhere else: the public and admin node lists, the live frames' source, settings.
        for (path, admin) in [("/api/nodes", false), ("/api/nodes", true), ("/api/settings", true)] {
            let (status, body) = send("GET", path, "", admin, "same-origin").await;
            assert_eq!(status, StatusCode::OK, "{path}");
            for leak in [
                "PRIVATE-MARK",
                "RECOVERY-NOTE",
                "Vaultwarden",
                "Example",
                "落地机",
                "\"intent\"",
                "\"recovery\"",
            ] {
                assert!(!body.contains(leak), "{path} (admin {admin}) carries {leak}");
            }
        }

        // A backup carries the record, and restoring it brings it back.
        let backup = dir.join("backup.db");
        app.db.backup_into(backup.to_str().unwrap()).unwrap();
        let other = Db::open(dir.join("other.db").to_str().unwrap()).unwrap();
        assert!(other.node_records(PREFIX).unwrap().is_empty());
        other.check_backup(backup.to_str().unwrap()).unwrap();
        other.restore_from(backup.to_str().unwrap()).unwrap();
        let restored = other.node_records(PREFIX).unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(serde_json::from_str::<Asset>(&restored[0].1).unwrap().intent, Intent::Drop);

        // Deleting the node deletes its record; a record orphaned by a build that
        // did not know of it is never served and is dropped by the next write.
        assert_eq!(
            send("DELETE", &format!("/api/nodes/{kept}"), "", true, "same-origin").await.0,
            StatusCode::OK
        );
        assert_eq!(app.db.get(&format!("{PREFIX}{kept}")), None);
        app.db.set(&format!("{PREFIX}4242"), "{}").unwrap();
        let (_, body) = send("GET", "/api/assets", "", true, "same-origin").await;
        assert_eq!(body, r#"{"assets":{},"recovery":{}}"#);
        assert_eq!(
            send("PUT", &format!("/api/assets/{gone}"), "{}", true, "same-origin").await.0,
            StatusCode::OK
        );
        assert_eq!(app.db.get(&format!("{PREFIX}4242")), None, "orphan dropped");
        // A new node never inherits a deleted one's record: ids are not reissued.
        let next = app.db.create_node(&node("new"), &"c".repeat(64)).unwrap();
        assert!(next > kept && next > gone);

        drop(other);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Markup is data: it is stored and returned as written, inside a JSON
    /// string, and the panel renders it as text.
    #[test]
    fn markup_round_trips_verbatim() {
        let script = "<img src=x onerror=alert(1)><script>alert(2)</script>";
        let a = validate(Asset {
            notes: script.into(),
            services: vec![Service { name: "<b>x</b>".into(), note: script.into() }],
            ..Default::default()
        })
        .unwrap();
        let stored = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Asset>(&stored).unwrap(), a);
    }
}
