//! Enhanced fork (Phase 12): 外部接入's admin API, on the **main** router
//! only, behind the `Admin` extractor and `same_origin_writes`. Nothing here
//! is reachable on the AI listener.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;

use super::grant::{self, Credential, NodeSel, Scopes};
use super::{audit, config, Config, CONFIG_KEY};
use crate::api::{answer, fail, Admin};
use crate::Shared;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// `GET /api/ai-admin/status`: everything 外部接入 shows.
pub async fn status(_: Admin, State(app): State<Shared>) -> Response {
    let now = now();
    let cfg = config(&app);
    let (creds, generation, broken) = {
        let c = app.ai.creds.read().unwrap_or_else(|e| e.into_inner());
        (c.creds.values().cloned().collect::<Vec<_>>(), c.generation.clone(), c.broken.clone())
    };
    let (stats, today) = {
        let a = app.ai.audit.lock().unwrap_or_else(|e| e.into_inner());
        (a.stats.clone(), a.today.clone())
    };
    let mut list: Vec<_> = creds
        .iter()
        .map(|c| {
            json!({
                "id": c.id, "name": c.name, "assistant": c.assistant, "protocols": c.protocols, "nodes": c.nodes,
                "scopes": c.scopes, "created_at": c.created_at,
                "needs_confirmation": c.model < grant::MODEL_NEUTRAL, "confirmed_at": c.confirmed_at,
                "legacy_reach": (c.model < grant::MODEL_NEUTRAL).then_some(&c.reach), "expires_at": c.expires_at,
                "revoked_at": c.revoked_at, "void_at": c.void_at, "void_reason": c.void_reason,
                "status": c.status(now, &generation), "shown": c.shown, "rate": c.rate,
                "old_until": (c.old_until > now).then_some(c.old_until), "rotated_at": c.rotated_at,
                "stats": stats.get(&c.id),
            })
        })
        .collect();
    list.sort_by_key(|v| std::cmp::Reverse(v["created_at"].as_i64().unwrap_or(0)));
    let nodes: Vec<_> = match app.db.nodes() {
        Ok(n) => n.iter().map(|n| json!({ "id": n.id, "name": n.name, "group": n.group })).collect(),
        Err(e) => return fail(e),
    };
    let listener = app.ai.listener.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let day = audit::day_of(&app, now);
    Json(json!({
        "config": cfg,
        "defaults": Config::default(),
        "enabled": app.ai.enabled.load(std::sync::atomic::Ordering::SeqCst),
        "listener": listener,
        "source_restriction": listener.source_restriction(),
        "legacy_blocked": listener.wider_than_custom12(),
        "refused_peers": app.ai.refused_peers.load(std::sync::atomic::Ordering::Relaxed),
        "connections": {
            "open": app.ai.open.load(std::sync::atomic::Ordering::Relaxed),
            "max": super::serve::MAX_CONNECTIONS,
            "per_peer": super::serve::MAX_PER_PEER,
            "refused_full": app.ai.refused_full.load(std::sync::atomic::Ordering::Relaxed),
        },
        "state_problem": broken,
        "credentials": list,
        "today": if today.0 == day { json!({ "served": today.1, "refused": today.2, "rate_limited": today.3 }) } else { json!({ "served": 0, "refused": 0, "rate_limited": 0 }) },
        "nodes": nodes,
        "scopes": grant::SCOPES.iter().map(|(_, n)| *n).collect::<Vec<_>>(),
        "default_scopes": grant::DEFAULT_SCOPES,
        "assistants": grant::ASSISTANTS,
        "max_days": grant::MAX_DAYS,
        "tools": super::mcp::tool_names(),
        "now": now,
    }))
    .into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigIn {
    enabled: bool,
    #[serde(default)]
    allowed_hosts: Vec<String>,
    #[serde(default)]
    base_url: String,
    #[serde(default = "d_global")]
    global_per_min: u32,
    #[serde(default = "d_history")]
    history_per_min: u32,
    #[serde(default = "d_days")]
    audit_days: i64,
    #[serde(default)]
    notify: super::Notify,
    /// Legacy (custom.12), never settable: accepted only empty, and the
    /// stored value is kept as it is.
    #[serde(default)]
    public_peers: Vec<String>,
}

fn d_global() -> u32 {
    300
}
fn d_history() -> u32 {
    10
}
fn d_days() -> i64 {
    30
}

fn host_name_ok(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
}

/// `PUT /api/ai-admin/config`.
pub async fn put_config(
    _: Admin,
    State(app): State<Shared>,
    body: Result<Json<ConfigIn>, JsonRejection>,
) -> Response {
    let Ok(Json(c)) = body else { return answer(StatusCode::BAD_REQUEST, "请求格式不对") };
    if c.allowed_hosts.len() > 10 || !c.allowed_hosts.iter().all(|h| host_name_ok(h)) {
        return answer(
            StatusCode::BAD_REQUEST,
            "允许的主机名不对（最多 10 个，只含字母、数字、点、横线和端口）",
        );
    }
    if !c.base_url.is_empty()
        && (!(c.base_url.starts_with("http://") || c.base_url.starts_with("https://"))
            || c.base_url.len() > 200
            || c.base_url.contains(char::is_whitespace))
    {
        return answer(StatusCode::BAD_REQUEST, "访问地址需以 http:// 或 https:// 开头");
    }
    if !(1..=3_000).contains(&c.global_per_min)
        || !(1..=60).contains(&c.history_per_min)
        || !(1..=90).contains(&c.audit_days)
    {
        return answer(
            StatusCode::BAD_REQUEST,
            "限额超出范围（全局 1–3000/分钟，历史查询 1–60/分钟，日志 1–90 天）",
        );
    }
    let before = config(&app);
    if !c.public_peers.is_empty() && c.public_peers != before.public_peers {
        return answer(
            StatusCode::BAD_REQUEST,
            "访问路由已取消：网络来源由部署方控制，可选的来源限制用 --ai-allow-peer",
        );
    }
    let next = Config {
        enabled: c.enabled,
        allowed_hosts: c.allowed_hosts,
        base_url: c.base_url.trim_end_matches('/').to_owned(),
        global_per_min: c.global_per_min,
        history_per_min: c.history_per_min,
        audit_days: c.audit_days,
        notify: c.notify,
        public_peers: before.public_peers.clone(),
    };
    if c.enabled && !app.ai.creds.read().unwrap_or_else(|e| e.into_inner()).broken.is_empty() {
        return answer(StatusCode::CONFLICT, "AI 状态文件不可用，无法启用；请查看日志");
    }
    let saved =
        serde_json::to_string(&next).map_err(anyhow::Error::from).and_then(|v| app.db.set(CONFIG_KEY, &v));
    if let Err(e) = saved {
        return fail(e);
    }
    super::reload_config(&app);
    app.ai.enabled.store(next.enabled, std::sync::atomic::Ordering::SeqCst);
    if before.enabled != next.enabled {
        let what = if next.enabled { "外部接入已启用" } else { "外部接入已停用" };
        audit::record(
            &app,
            audit::Event { at: now(), op: what.into(), reason: "switch".into(), ..Default::default() },
        );
        audit::security(&app, "switch", "", if next.enabled { "on" } else { "off" }, what);
    }
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CredIn {
    name: String,
    assistant: String,
    protocols: Vec<String>,
    nodes: NodeSel,
    scopes: Vec<String>,
    #[serde(default)]
    days: Option<i64>,
    #[serde(default)]
    rate: Option<u32>,
}

/// Validates the editable fields onto `c`. `days` applies on creation only.
fn apply(app: &crate::App, c: &mut Credential, i: CredIn) -> Result<(), String> {
    let name = super::query::clean(i.name.trim(), 40);
    if name.is_empty() {
        return Err("请填写名称".into());
    }
    if !grant::ASSISTANTS.contains(&i.assistant.as_str()) {
        return Err("助手类型不对".into());
    }
    let mut protocols = i.protocols.clone();
    protocols.sort();
    protocols.dedup();
    if protocols.is_empty() || protocols.iter().any(|p| !grant::PROTOCOLS.contains(&p.as_str())) {
        return Err("请至少选择 REST API 或 MCP".into());
    }
    let Some(scopes) = Scopes::parse(&i.scopes) else { return Err("数据范围不对".into()) };
    if scopes == Scopes::default() {
        return Err("请至少选择一项数据范围".into());
    }
    let mut n = i.nodes;
    match n.mode.as_str() {
        "all" => {
            n.ids.clear();
            n.groups.clear();
        }
        "ids" => {
            n.groups.clear();
            n.ids.sort();
            n.ids.dedup();
            let known: std::collections::BTreeSet<i64> =
                app.db.nodes().map_err(|_| "读取节点失败".to_string())?.iter().map(|x| x.id).collect();
            if n.ids.is_empty() || n.ids.len() > 1_000 || n.ids.iter().any(|id| !known.contains(id)) {
                return Err("请选择存在的节点".into());
            }
        }
        "groups" => {
            n.ids.clear();
            n.groups = n.groups.iter().map(|g| g.trim().to_owned()).filter(|g| !g.is_empty()).collect();
            n.groups.sort();
            n.groups.dedup();
            if n.groups.is_empty() || n.groups.len() > 50 || n.groups.iter().any(|g| g.chars().count() > 40) {
                return Err("请选择分组".into());
            }
        }
        _ => return Err("请明确选择节点范围：全部、指定节点或按分组".into()),
    }
    let rate = i.rate.unwrap_or(60);
    if !(1..=600).contains(&rate) {
        return Err("速率需在 1–600 次/分钟之间".into());
    }
    c.name = name;
    c.assistant = i.assistant;
    c.protocols = protocols;
    c.scopes = scopes.names().iter().map(|s| (*s).to_owned()).collect();
    c.nodes = n;
    c.rate = rate;
    Ok(())
}

fn creator(headers: &HeaderMap) -> String {
    crate::auth::current_session(headers).map(|d| d.chars().take(8).collect()).unwrap_or_default()
}

/// `POST /api/ai-admin/credentials`: the secret is in this answer and nowhere
/// else, ever.
pub async fn create(
    _: Admin,
    State(app): State<Shared>,
    headers: HeaderMap,
    body: Result<Json<CredIn>, JsonRejection>,
) -> Response {
    let Ok(Json(i)) = body else { return answer(StatusCode::BAD_REQUEST, "请求格式不对") };
    let days = i.days.unwrap_or(grant::MAX_DAYS);
    if !(1..=grant::MAX_DAYS).contains(&days) {
        return answer(StatusCode::BAD_REQUEST, format!("有效期需在 1–{} 天之间", grant::MAX_DAYS));
    }
    let mut c = Credential {
        id: grant::new_id(),
        created_at: now(),
        created_by: creator(&headers),
        model: grant::MODEL_NEUTRAL,
        // Never read since custom.13; what custom.12 needs to serve it after
        // a rollback.
        reach: vec![grant::LEGACY_REACH.to_owned()],
        ..Default::default()
    };
    if let Err(m) = apply(&app, &mut c, i) {
        return answer(StatusCode::BAD_REQUEST, m);
    }
    c.expires_at = c.created_at + days * 86_400;
    let made = grant::change(&app, |all, generation| {
        if all.len() >= grant::MAX_CREDENTIALS {
            refuse!("最多 {} 个凭据，请先删除不用的", grant::MAX_CREDENTIALS);
        }
        c.generation = generation.to_owned();
        let secret = grant::issue(&mut c);
        all.push(c.clone());
        Ok((c.id.clone(), secret))
    });
    match made {
        Ok((id, secret)) => Json(json!({ "id": id, "secret": secret })).into_response(),
        Err(e) => fail(e),
    }
}

/// `PUT /api/ai-admin/credentials/{id}`: name, assistant, protocols, nodes,
/// scopes, rate. Never the secret or the expiry, and never on a revoked,
/// expired or void credential: those are reissued.
pub async fn edit(
    _: Admin,
    State(app): State<Shared>,
    Path(id): Path<String>,
    body: Result<Json<CredIn>, JsonRejection>,
) -> Response {
    let Ok(Json(i)) = body else { return answer(StatusCode::BAD_REQUEST, "请求格式不对") };
    let done = grant::change(&app, |all, generation| {
        let Some(c) = all.iter_mut().find(|c| c.id == id) else { refuse!("凭据不存在") };
        if c.status(now(), generation) != "active" {
            refuse!("该凭据已失效，不能修改，请新建");
        }
        if let Err(m) = apply(&app, c, i) {
            refuse!("{m}");
        }
        Ok(())
    });
    match done {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => fail(e),
    }
}

#[derive(Deserialize)]
pub struct RotateIn {
    #[serde(default)]
    grace: i64,
}

/// `POST /api/ai-admin/credentials/{id}/rotate`: a new secret; the old one
/// ends now, or after a grace of 1 h or 24 h.
pub async fn rotate(
    _: Admin,
    State(app): State<Shared>,
    Path(id): Path<String>,
    body: Result<Json<RotateIn>, JsonRejection>,
) -> Response {
    let Ok(Json(r)) = body else { return answer(StatusCode::BAD_REQUEST, "请求格式不对") };
    if ![0, 3_600, 86_400].contains(&r.grace) {
        return answer(StatusCode::BAD_REQUEST, "旧密钥宽限期只能是立即、1 小时或 24 小时");
    }
    let done = grant::change(&app, |all, generation| {
        let Some(c) = all.iter_mut().find(|c| c.id == id) else { refuse!("凭据不存在") };
        if c.status(now(), generation) != "active" {
            refuse!("该凭据已失效，不能轮换，请新建");
        }
        if r.grace > 0 {
            c.old_hash = c.hash.clone();
            c.old_until = (now() + r.grace).min(c.expires_at);
        } else {
            c.old_hash.clear();
            c.old_until = 0;
        }
        c.rotated_at = now();
        Ok(grant::issue(c))
    });
    match done {
        Ok(secret) => Json(json!({ "id": id, "secret": secret })).into_response(),
        Err(e) => fail(e),
    }
}

/// `POST /api/ai-admin/credentials/{id}/confirm`: the administrator accepts
/// that a credential issued before custom.13 is served wherever the AI
/// listener is reachable, no longer only within custom.12's network rule
/// (`super::legacy_admits`). Its secret, scopes and nodes stay as they are;
/// its stored `reach` too, for a rollback. Logged.
pub async fn confirm(_: Admin, State(app): State<Shared>, Path(id): Path<String>) -> Response {
    let done = grant::change(&app, |all, generation| {
        let Some(c) = all.iter_mut().find(|c| c.id == id) else { refuse!("凭据不存在") };
        if c.status(now(), generation) != "active" {
            refuse!("该凭据已失效，请新建");
        }
        if c.model >= grant::MODEL_NEUTRAL {
            return Ok(String::new());
        }
        c.model = grant::MODEL_NEUTRAL;
        c.confirmed_at = now();
        Ok(c.name.clone())
    });
    match done {
        Ok(name) => {
            if !name.is_empty() {
                audit::record(
                    &app,
                    audit::Event {
                        at: now(),
                        cred: id,
                        name,
                        op: "确认凭据适用新的网络模型".into(),
                        reason: "confirmed".into(),
                        ..Default::default()
                    },
                );
            }
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => fail(e),
    }
}

/// `POST /api/ai-admin/credentials/{id}/revoke`: final, effective on the
/// next request.
pub async fn revoke(_: Admin, State(app): State<Shared>, Path(id): Path<String>) -> Response {
    let done = grant::change(&app, |all, _| {
        let Some(c) = all.iter_mut().find(|c| c.id == id) else { refuse!("凭据不存在") };
        if c.revoked_at == 0 {
            c.revoked_at = now();
        }
        c.old_hash.clear();
        c.old_until = 0;
        Ok(())
    });
    match done {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => fail(e),
    }
}

/// `DELETE /api/ai-admin/credentials/{id}`: only a credential that no longer
/// works, so deleting never stands in for revoking by accident.
pub async fn remove(_: Admin, State(app): State<Shared>, Path(id): Path<String>) -> Response {
    let done = grant::change(&app, |all, generation| {
        let Some(at) = all.iter().position(|c| c.id == id) else { refuse!("凭据不存在") };
        if all.get(at).is_some_and(|c| c.status(now(), generation) == "active") {
            refuse!("请先撤销再删除");
        }
        all.remove(at);
        Ok(())
    });
    match done {
        Ok(()) => {
            app.ai.audit.lock().unwrap_or_else(|e| e.into_inner()).stats.remove(&id);
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => fail(e),
    }
}

/// `POST /api/ai-admin/invalidate-all`: 全部作废.
pub async fn invalidate_all(_: Admin, State(app): State<Shared>) -> Response {
    let app2 = app.clone();
    match tokio::task::spawn_blocking(move || grant::invalidate(&app2, "manual")).await {
        Ok(Ok(())) => {
            app.ai.cache.clear();
            Json(json!({ "ok": true })).into_response()
        }
        Ok(Err(e)) => fail(e),
        Err(e) => fail(anyhow::Error::from(e)),
    }
}

#[derive(Deserialize)]
pub struct AuditQ {
    #[serde(default)]
    cred: Option<String>,
    #[serde(default)]
    refused: Option<bool>,
    #[serde(default)]
    limit: Option<usize>,
}

/// `GET /api/ai-admin/audit`.
pub async fn audit_log(_: Admin, State(app): State<Shared>, Query(q): Query<AuditQ>) -> Response {
    let limit = q.limit.unwrap_or(200).clamp(1, 1_000);
    let list = audit::recent(&app, limit, q.cred.as_deref(), q.refused);
    Json(json!({ "events": list })).into_response()
}

/// `GET /api/ai-admin/openapi`: the document the AI listener serves.
pub async fn openapi(_: Admin) -> Response {
    ([(axum::http::header::CONTENT_TYPE, "application/json")], super::rest::OPENAPI).into_response()
}

#[derive(Deserialize)]
pub struct ExportQ {
    cred: String,
    #[serde(default)]
    sections: Option<String>,
    #[serde(default)]
    range: Option<String>,
}

/// `GET /api/ai-admin/export?cred=`: the export exactly as that credential
/// would receive it, for the administrator to check or download.
pub async fn export(_: Admin, State(app): State<Shared>, Query(q): Query<ExportQ>) -> Response {
    let Some(g) = app.ai.creds.read().unwrap_or_else(|e| e.into_inner()).grant_of(&q.cred, now()) else {
        return answer(StatusCode::NOT_FOUND, "凭据不存在或已失效");
    };
    let (sections, range) = match (
        super::rest::sections_of(q.sections.as_deref()),
        super::query::range(q.range.as_deref(), "30d"),
    ) {
        (Ok(s), Ok(r)) => (s, r),
        _ => return answer(StatusCode::BAD_REQUEST, "导出参数不对"),
    };
    let app2 = app.clone();
    match tokio::task::spawn_blocking(move || super::query::export(&app2, &g, &sections, range)).await {
        Ok(Ok(v)) => {
            let mut r = super::bounded(&v, super::rest::MAX_EXPORT);
            r.headers_mut().insert(
                axum::http::header::CONTENT_DISPOSITION,
                axum::http::HeaderValue::from_static("attachment; filename=\"monitor-ai-export.json\""),
            );
            r
        }
        Ok(Err(super::query::QErr::Busy(_))) => {
            answer(StatusCode::SERVICE_UNAVAILABLE, "巡检任务正在运行，稍后再试")
        }
        _ => answer(StatusCode::INTERNAL_SERVER_ERROR, "导出失败"),
    }
}

/// `DELETE /api/ai-admin/data`: every `ai*` row, before a rollback to a
/// build that does not know them, or to start over. The state file goes too.
pub async fn delete_all(_: Admin, State(app): State<Shared>) -> Response {
    let app2 = app.clone();
    let done = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let _held = app2.ai.mutate.lock().unwrap_or_else(|e| e.into_inner());
        let mut keys: Vec<String> = Vec::new();
        for p in [grant::CRED_PREFIX, audit::AUDIT_PREFIX] {
            keys.extend(app2.db.prefixed(p)?.into_iter().map(|(k, _)| k));
        }
        keys.extend([grant::STATE_KEY.to_owned(), CONFIG_KEY.to_owned(), audit::STATS_KEY.to_owned()]);
        app2.db.forget_keys(&keys)?;
        if let Some(p) = grant::state_path(&app2.db.file()) {
            let _ = std::fs::remove_file(p);
        }
        app2.ai.enabled.store(false, std::sync::atomic::Ordering::SeqCst);
        {
            let mut a = app2.ai.audit.lock().unwrap_or_else(|e| e.into_inner());
            a.stats.clear();
            a.ring.clear();
        }
        grant::reload(&app2)
    })
    .await;
    match done {
        Ok(Ok(())) => Json(json!({ "ok": true })).into_response(),
        Ok(Err(e)) => fail(e),
        Err(e) => fail(anyhow::Error::from(e)),
    }
}
