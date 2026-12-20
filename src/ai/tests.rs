//! Enhanced fork (Phase 12): the AI listener end to end, through its router:
//! separation from the main router, authentication, revocation, restore
//! invalidation, node and scope isolation, secrets, missing data, MCP, limits.
//! custom/AI.md lists what each test stands for.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

use super::grant::{self, Credential, NodeSel};

mod net;
use crate::db::{Db, Node, NodePatch};
use crate::{App, Shared};

const PRICE: f64 = 12345.67;
const REMARK: &str = "PRIVATE-REMARK-71";
const NOTE: &str = "PRIVATE-NOTE-XYZ";
const SVC_NOTE: &str = "SVC-NOTE-SECRET";
const IP: &str = "203.0.113.77";
const LISTEN_IP: &str = "198.51.100.9";
const HOOK: &str = "https://hooks.example.invalid/SECRET-HOOK";
const REPORT_TEXT: &str = "REPORT-TEXT-SECRET";
const AGENT_TOKEN: &str = "agent-token-web1-0123456789abcdef";

struct Hub {
    dir: crate::TempDir,
    app: Shared,
    web: i64,
    db1: i64,
    never: i64,
}

fn peer() -> SocketAddr {
    SocketAddr::from(([192, 0, 2, 7], 50_000))
}

fn file(dir: &crate::TempDir) -> String {
    dir.0.join("monitor.db").to_string_lossy().into_owned()
}

fn open(dir: &crate::TempDir) -> Shared {
    let app = Arc::new(App::for_test(Db::open(&file(dir)).unwrap()));
    super::startup(&app, false);
    app
}

fn enable(app: &App, on: bool) {
    let mut c = super::config(app);
    c.enabled = on;
    app.db.set(super::CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
    super::reload_config(app);
    app.ai.enabled.store(on, std::sync::atomic::Ordering::SeqCst);
}

fn hub() -> Hub {
    let dir = crate::TempDir::new("ai");
    let app = open(&dir);
    let mk = |name: &str, token: &str, price: f64| {
        app.db
            .create_node(
                &Node {
                    name: name.into(),
                    price,
                    remark: REMARK.into(),
                    currency: "USD".into(),
                    billing_cycle: "monthly".into(),
                    expires_at: Some("2030-01-01".into()),
                    ..Default::default()
                },
                token,
            )
            .unwrap()
    };
    let web = mk("web1", AGENT_TOKEN, PRICE);
    let db1 = mk("db1", "agent-token-db1-xxxxxxxxxxxxxxxxx", 5.0);
    let never = mk("never1", "agent-token-never-xxxxxxxxxxxxxxx", 0.0);
    let group = |id, g: &str| {
        app.db
            .update_node(
                id,
                &NodePatch { group: Some(g.into()), ipv4_pin: Some(IP.into()), ..Default::default() },
            )
            .unwrap();
    };
    group(web, "HK");
    group(db1, "JP");
    group(never, "JP");
    // web1 has reported and is connected; db1 reported once, long ago.
    app.db.set_ip_other(web, IP).unwrap();
    {
        let conn = rusqlite::Connection::open(file(&dir)).unwrap();
        conn.execute(
            "UPDATE node SET last_seen = ?1 WHERE id = ?2",
            rusqlite::params![chrono::Utc::now().timestamp() - 5, web],
        )
        .unwrap();
        conn.execute("UPDATE node SET last_seen = 1000 WHERE id = ?1", [db1]).unwrap();
    }
    let (tx, _rx) = tokio::sync::mpsc::channel(1);
    let mut agent = crate::agent_ws::Agent::new(1, tx);
    agent.last_seen = chrono::Utc::now().timestamp();
    app.agents.write().unwrap().insert(web, agent);
    app.db
        .put_node_record(
            crate::assets::PREFIX,
            web,
            &json!({ "purposes": ["建站"], "important": true, "intent": "keep", "provider": "ExampleHost", "free": false,
                     "notes": NOTE, "services": [{ "name": "nginx", "note": SVC_NOTE }] })
            .to_string(),
        )
        .unwrap();
    app.db.set("notify_webhook_url", HOOK).unwrap();
    app.db.set("github_client_secret", "GH-CLIENT-SECRET-1").unwrap();
    let now = chrono::Utc::now().timestamp();
    let st = json!({ "supported": true, "enabled": true, "edition": "custom-linux", "received": now, "at": now, "status": "ok",
                     "endpoints": [{ "p": "t", "a": "0.0.0.0", "port": 443, "n": 1 }, { "p": "t", "a": LISTEN_IP, "port": 8443, "n": 1 }],
                     "baseline": { "t|0.0.0.0|443": { "note": "", "required": true, "since": now, "by": "admin" } }, "reviewed": true });
    app.db.put_node_record(crate::exposure::NODE_PREFIX, web, &st.to_string()).unwrap();
    // db1: collection switched on long ago, nothing fresh.
    let stale = json!({ "supported": true, "enabled": true, "received": 1000, "at": 1000, "status": "ok",
                        "endpoints": [{ "p": "t", "a": "0.0.0.0", "port": 22, "n": 1 }] });
    app.db.put_node_record(crate::exposure::NODE_PREFIX, db1, &stale.to_string()).unwrap();
    app.db
        .set(
            crate::inspect::ALERTS_KEY,
            &json!({ "open": {
                format!("res:{web}:cpu"): { "state": "active", "node": web, "since": now - 3600, "value": "近 1 小时 CPU P95 97%", "checks": 4, "hits": 4 },
                format!("res:{db1}:mem"): { "state": "active", "node": db1, "since": now - 3600, "value": "近 1 小时内存 P95 95%", "checks": 4, "hits": 4 },
                format!("net:{db1}:9:fail"): { "state": "pending", "node": db1, "since": now - 600, "value": "x" },
            }, "resolved": {} })
            .to_string(),
        )
        .unwrap();
    app.db
        .set(
            &format!("{}{:012}-0000", crate::inspect::LOG_PREFIX, now - 100),
            &json!({ "at": now - 100, "kind": "active", "id": format!("res:{db1}:mem"), "label": "db1 内存", "value": "95%", "delivery": "sent",
                     "deliveries": [{ "id": "webhook", "channel": "webhook", "ok": false, "error": HOOK }] })
            .to_string(),
        )
        .unwrap();
    app.db
        .set(
            &format!("{}r1", crate::inspect::REPORT_PREFIX),
            &json!({ "id": "r1", "kind": "daily", "trigger": "schedule", "generated_at": now - 50, "from": now - 86_400, "to": now,
                     "zone": "UTC", "title": format!("日报 {REPORT_TEXT}"), "message": REPORT_TEXT, "status": "failed",
                     "sections": [{ "key": "status", "title": "状态", "lines": [REPORT_TEXT], "issues": 1, "obligations": 0 },
                                  { "key": "finance", "title": "财务", "lines": [REPORT_TEXT], "issues": 2, "obligations": 3 }],
                     "delivery": [{ "id": "webhook", "channel": "webhook", "ok": false, "definite": true, "attempts": 1, "error": HOOK, "at": now }],
                     "took_ms": 3 })
            .to_string(),
        )
        .unwrap();
    enable(&app, true);
    let mut c = super::config(&app);
    c.global_per_min = 3_000;
    app.db.set(super::CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
    super::reload_config(&app);
    Hub { dir, app, web, db1, never }
}

fn all_nodes() -> NodeSel {
    NodeSel { mode: "all".into(), ..Default::default() }
}

fn hdr(authorization: &str) -> axum::http::HeaderMap {
    let mut h = axum::http::HeaderMap::new();
    h.insert(axum::http::header::AUTHORIZATION, authorization.parse().unwrap());
    h
}

fn issue(app: &App, nodes: NodeSel, scopes: &[&str]) -> (String, String) {
    issue_with(app, nodes, scopes, &["api", "mcp"], 600)
}

fn issue_with(app: &App, nodes: NodeSel, scopes: &[&str], protocols: &[&str], rate: u32) -> (String, String) {
    let now = chrono::Utc::now().timestamp();
    grant::change(app, |all, generation| {
        let mut c = Credential {
            id: grant::new_id(),
            name: "test".into(),
            assistant: "claude_code".into(),
            protocols: protocols.iter().map(|s| (*s).to_owned()).collect(),
            nodes,
            scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
            reach: vec![grant::LEGACY_REACH.into()],
            model: grant::MODEL_NEUTRAL,
            created_at: now,
            expires_at: now + 86_400,
            generation: generation.to_owned(),
            rate,
            ..Default::default()
        };
        let secret = grant::issue(&mut c);
        all.push(c.clone());
        Ok((c.id, secret))
    })
    .unwrap()
}

const EVERYTHING: [&str; 10] = [
    "monitor.status",
    "monitor.resource",
    "monitor.network",
    "monitor.exposure",
    "monitor.services",
    "monitor.assets",
    "monitor.inspection",
    "monitor.finance",
    "monitor.addresses",
    "monitor.notes",
];

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

async fn send_to(router: &Router, req: Request<Body>) -> Reply {
    let r = router.clone().oneshot(req).await.unwrap();
    let status = r.status();
    let headers = r.headers().clone();
    let body = axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap();
    Reply { status, headers, body: String::from_utf8_lossy(&body).into_owned() }
}

fn req(method: &str, path: &str, token: Option<&str>) -> axum::http::request::Builder {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "192.0.2.1:28082")
        .extension(axum::extract::ConnectInfo(peer()));
    if let Some(t) = token {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    b
}

async fn get(app: &Shared, path: &str, token: Option<&str>) -> Reply {
    send_to(&super::router(app.clone()), req("GET", path, token).body(Body::empty()).unwrap()).await
}

async fn mcp(app: &Shared, token: &str, version: &str, body: Value) -> Reply {
    let r = req("POST", "/mcp", Some(token))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", version)
        .body(Body::from(body.to_string()))
        .unwrap();
    send_to(&super::router(app.clone()), r).await
}

fn initialize(version: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": version, "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } } })
}

/// A JSON-RPC answer, whether sent as JSON or as one SSE event.
fn rpc(r: &Reply) -> Value {
    if let Ok(v) = serde_json::from_str::<Value>(&r.body) {
        return v;
    }
    r.body
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find(|v| v.get("id").is_some())
        .unwrap_or(Value::Null)
}

async fn call_tool(app: &Shared, token: &str, name: &str, args: Value) -> Value {
    let r = mcp(app, token, "2025-11-25", json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": args } })).await;
    assert_eq!(r.status, StatusCode::OK, "{name}: {}", r.body);
    rpc(&r)["result"].clone()
}

// ---- separation ----

/// Every path of the main router, read from its source: none is served on
/// the AI listener, whatever the method, and nothing sets a cookie.
#[tokio::test]
async fn no_main_router_path_is_served_on_the_ai_listener() {
    let h = hub();
    let (_, secret) = issue(&h.app, all_nodes(), &EVERYTHING);
    let main = include_str!("../main.rs");
    let mut paths: Vec<String> = main
        .split(".route(\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(|p| {
            p.replace("{id}", "1")
                .replace("{short}", "x")
                .replace("{arch}", "x86_64")
                .replace("{file}", "x")
                .replace("{pid}", "1")
                .replace("{pay}", "1")
                .replace("{node}", "1")
        })
        .collect();
    assert!(paths.len() > 60, "{}", paths.len());
    paths.extend(
        [
            "/",
            "/admin",
            "/admin/overview",
            "/assets/index.js",
            "/install.sh",
            "//api/db/backup",
            "/api/ai/v1/../db/backup",
            "/api/ai/v1/%2e%2e/db/backup",
            "/api/ai/v1/..%2fdb/backup",
            "/API/AI/V1/",
            "/mcp/../api/settings",
        ]
        .map(String::from),
    );
    let router = super::router(h.app.clone());
    for p in &paths {
        for m in ["GET", "POST", "PUT", "DELETE"] {
            for token in [None, Some(secret.as_str())] {
                let mut b = req(m, p, token).header("upgrade", "websocket").header("connection", "upgrade");
                b = b.header("cookie", "monitor_session=whatever");
                let r = send_to(&router, b.body(Body::empty()).unwrap()).await;
                assert!(
                    matches!(r.status, StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED),
                    "{m} {p} with token {}: {} {}",
                    token.is_some(),
                    r.status,
                    r.body
                );
                assert!(r.headers.get("set-cookie").is_none(), "{m} {p}");
            }
        }
    }
}

#[tokio::test]
async fn only_get_reaches_the_rest_routes() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    for m in ["POST", "PUT", "DELETE", "PATCH"] {
        let r = send_to(
            &super::router(h.app.clone()),
            req(m, "/api/ai/v1/overview", Some(&s)).body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(r.status, StatusCode::METHOD_NOT_ALLOWED, "{m}");
    }
    let r = get(&h.app, "/mcp", Some(&s)).await;
    assert!(r.status.is_client_error(), "GET /mcp: {}", r.status);
}

// ---- authentication ----

#[tokio::test]
async fn every_malformed_or_foreign_credential_is_refused_alike() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let path = "/api/ai/v1/overview";
    assert_eq!(get(&h.app, path, Some(&s)).await.status, StatusCode::OK);
    let wrong_prefix = format!("mat_{}", &s[4..]);
    for bad in [
        None,
        Some(""),
        Some("mai_"),
        Some(&s[..s.len() - 1]),
        Some(&s.to_lowercase()),
        Some(wrong_prefix.as_str()),
        Some("Bearer"),
    ] {
        // Each from a fresh start: the lockout is tested on its own.
        h.app.ai.throttle.clear(peer().ip());
        let r = get(&h.app, path, bad).await;
        if bad.is_some_and(|b| b == s.to_lowercase()) && s == s.to_lowercase() {
            continue;
        }
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{bad:?}");
        assert!(r.headers.get("www-authenticate").unwrap().to_str().unwrap().starts_with("Bearer"));
        assert_eq!(r.json()["error"]["code"], "unauthorized");
    }
    // Not in the URL: refused before authentication, so it never authenticates.
    for q in ["token", "access_token", "key", "api_key"] {
        let r = get(&h.app, &format!("{path}?{q}={s}"), None).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{q}");
    }
    // Neither a cookie nor a forwarding header authenticates.
    for (k, v) in [
        ("cookie", "monitor_session=abc"),
        ("x-forwarded-for", "127.0.0.1"),
        ("x-real-ip", "127.0.0.1"),
        ("x-api-key", s.as_str()),
    ] {
        h.app.ai.throttle.clear(peer().ip());
        let r = send_to(
            &super::router(h.app.clone()),
            req("GET", path, None).header(k, v).body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{k}");
    }
    // A bare token, as xAI's `authorization` field may send it: accepted
    // only in the exact Monitor format, and then checked like a Bearer one.
    h.app.ai.throttle.clear(peer().ip());
    let bare = send_to(
        &super::router(h.app.clone()),
        req("GET", path, None).header("authorization", s.as_str()).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(bare.status, StatusCode::OK);
    assert_eq!(super::bearer(&hdr(s.as_str())), Some(s.as_str()));
    let unknown = super::grant::new_secret();
    assert_eq!(super::bearer(&hdr(&unknown)), Some(unknown.as_str()));
    for bad in [
        "mai_nope".to_owned(),
        format!("{s}x"),
        s[..s.len() - 1].to_owned(),
        format!("{}!", &s[..s.len() - 1]),
        format!("MAI_{}", &s[4..]),
        s[4..].to_owned(),
        format!("{s},{s}"),
    ] {
        assert_eq!(super::bearer(&hdr(&bad)), None, "{bad}");
        h.app.ai.throttle.clear(peer().ip());
        let r = send_to(
            &super::router(h.app.clone()),
            req("GET", path, None).header("authorization", bad.as_str()).body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{bad}");
    }
    // A well-formed bare token that was never issued is an unknown token,
    // counted towards the lockout exactly like a Bearer one.
    h.app.ai.throttle.clear(peer().ip());
    let r = send_to(
        &super::router(h.app.clone()),
        req("GET", path, None).header("authorization", unknown.as_str()).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // A revoked credential sent bare is refused like a revoked Bearer one.
    let (id2, s2) = issue(&h.app, all_nodes(), &EVERYTHING);
    grant::change(&h.app, |all, _| {
        all.iter_mut().find(|c| c.id == id2).unwrap().revoked_at = chrono::Utc::now().timestamp();
        Ok(())
    })
    .unwrap();
    h.app.ai.throttle.clear(peer().ip());
    for v in [s2.clone(), format!("Bearer {s2}")] {
        let r = send_to(
            &super::router(h.app.clone()),
            req("GET", path, None).header("authorization", v.as_str()).body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{v}");
    }
    // A scheme other than Bearer.
    h.app.ai.throttle.clear(peer().ip());
    let r = send_to(
        &super::router(h.app.clone()),
        req("GET", path, None).header("authorization", format!("Basic {s}")).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn browser_origins_and_rebinding_host_names_are_refused() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let path = "/api/ai/v1/overview";
    let with = |k: &'static str, v: &'static str| {
        let s = s.clone();
        let app = h.app.clone();
        async move {
            send_to(&super::router(app), req("GET", path, Some(&s)).header(k, v).body(Body::empty()).unwrap())
                .await
        }
    };
    assert_eq!(with("origin", "https://evil.example").await.status, StatusCode::FORBIDDEN);
    assert_eq!(with("origin", "null").await.status, StatusCode::FORBIDDEN);
    let mut r = req("GET", path, Some(&s)).body(Body::empty()).unwrap();
    r.headers_mut().insert("host", "evil.example".parse().unwrap());
    assert_eq!(send_to(&super::router(h.app.clone()), r).await.status, StatusCode::FORBIDDEN);
    // A configured name is accepted; IP literals always are.
    let mut c = super::config(&h.app);
    c.allowed_hosts = vec!["monitor-ai.example.com".into()];
    h.app.db.set(super::CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
    super::reload_config(&h.app);
    let mut r = req("GET", path, Some(&s)).body(Body::empty()).unwrap();
    r.headers_mut().insert("host", "monitor-ai.example.com".parse().unwrap());
    assert_eq!(send_to(&super::router(h.app.clone()), r).await.status, StatusCode::OK);
    let mut r = req("GET", path, Some(&s)).body(Body::empty()).unwrap();
    r.headers_mut().insert("host", "[fd00::1]:28082".parse().unwrap());
    assert_eq!(send_to(&super::router(h.app.clone()), r).await.status, StatusCode::OK);
}

// ---- revocation, expiry, rotation, the switch ----

#[tokio::test]
async fn revocation_applies_to_the_very_next_request() {
    let h = hub();
    let (id, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let router = super::router(h.app.clone());
    let one = || send_to(&router, req("GET", "/api/ai/v1/", Some(&s)).body(Body::empty()).unwrap());
    assert_eq!(one().await.status, StatusCode::OK);
    grant::change(&h.app, |all, _| {
        all.iter_mut().find(|c| c.id == id).unwrap().revoked_at = chrono::Utc::now().timestamp();
        Ok(())
    })
    .unwrap();
    assert_eq!(one().await.status, StatusCode::UNAUTHORIZED);
    // Re-enabling the integration does not revive it.
    enable(&h.app, false);
    enable(&h.app, true);
    assert_eq!(one().await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn expiry_and_rotation_are_enforced() {
    let h = hub();
    let (id, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    grant::change(&h.app, |all, _| {
        all.iter_mut().find(|c| c.id == id).unwrap().expires_at = chrono::Utc::now().timestamp() - 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&s)).await.status, StatusCode::UNAUTHORIZED);

    // Rotation without grace: the old secret ends at once.
    let (id, old) = issue(&h.app, all_nodes(), &EVERYTHING);
    let new = grant::change(&h.app, |all, _| Ok(grant::issue(all.iter_mut().find(|c| c.id == id).unwrap())))
        .unwrap();
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&old)).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&new)).await.status, StatusCode::OK);
    // With a grace of an hour both work.
    let newer = grant::change(&h.app, |all, _| {
        let c = all.iter_mut().find(|c| c.id == id).unwrap();
        c.old_hash = c.hash.clone();
        c.old_until = chrono::Utc::now().timestamp() + 3_600;
        Ok(grant::issue(c))
    })
    .unwrap();
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&new)).await.status, StatusCode::OK);
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&newer)).await.status, StatusCode::OK);
}

#[tokio::test]
async fn the_global_switch_stops_everything_at_once() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    enable(&h.app, false);
    let r = get(&h.app, "/api/ai/v1/", Some(&s)).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(r.headers.get("retry-after").is_some());
    let r = mcp(&h.app, &s, "2025-11-25", initialize("2025-11-25")).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn a_credential_is_bound_to_its_protocols() {
    let h = hub();
    let (_, api_only) = issue_with(&h.app, all_nodes(), &EVERYTHING, &["api"], 600);
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&api_only)).await.status, StatusCode::OK);
    assert_eq!(
        mcp(&h.app, &api_only, "2025-11-25", initialize("2025-11-25")).await.status,
        StatusCode::FORBIDDEN
    );
    let (_, mcp_only) = issue_with(&h.app, all_nodes(), &EVERYTHING, &["mcp"], 600);
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&mcp_only)).await.status, StatusCode::FORBIDDEN);
}

/// One credential flooding past its own rate does not spend the global
/// allowance: another credential is still served.
#[tokio::test]
async fn a_credential_past_its_rate_leaves_the_global_allowance_to_others() {
    let h = hub();
    let mut c = super::config(&h.app);
    c.global_per_min = 60;
    h.app.db.set(super::CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
    super::reload_config(&h.app);
    h.app.ai.limits.clear();
    let (_, noisy) = issue_with(&h.app, all_nodes(), &EVERYTHING, &["api"], 20);
    let (_, quiet) = issue_with(&h.app, all_nodes(), &EVERYTHING, &["api"], 20);
    let mut served = 0;
    for _ in 0..300 {
        if get(&h.app, "/api/ai/v1/", Some(&noisy)).await.status == StatusCode::OK {
            served += 1;
        }
    }
    assert_eq!(served, 20, "the noisy credential's own burst");
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&quiet)).await.status, StatusCode::OK);
}

// ---- credentials from before custom.13 (custom/AI.md, "从 custom.12 升级") ----

/// A credential as custom.12 stored it: no `model`, `reach` as given.
fn legacy(app: &App, reach: &[&str]) -> (String, String) {
    let (id, s) = issue(app, all_nodes(), &EVERYTHING);
    grant::change(app, |all, _| {
        let c = all.iter_mut().find(|c| c.id == id).unwrap();
        c.model = 0;
        c.reach = reach.iter().map(|r| (*r).to_owned()).collect();
        Ok(())
    })
    .unwrap();
    (id, s)
}

fn listen(app: &App, configured: &str, wildcard: bool, peers: &[&str]) {
    let mut l = app.ai.listener.lock().unwrap();
    l.configured = configured.into();
    l.wildcard = wildcard;
    l.allow_peers = peers.iter().map(|p| (*p).to_owned()).collect();
}

async fn confirm(app: &Shared, id: &str) {
    let r = super::admin::confirm(crate::api::Admin, State(app.clone()), axum::extract::Path(id.to_owned()))
        .await;
    assert_eq!(r.status(), StatusCode::OK);
}

/// custom.12 served a credential only on a listener it would start (no
/// wildcard without --ai-allow-peer) and only for its reach. Each path it
/// refused stays refused for its credentials until an administrator
/// confirms them; then the credential is served like a new one.
#[tokio::test]
async fn a_legacy_credential_keeps_its_old_boundary_until_confirmed() {
    let h = hub();
    let refused = |r: &Reply| r.status == StatusCode::FORBIDDEN && r.json()["error"]["code"] == "forbidden";
    // 1. Within custom.12's boundary: served, unchanged.
    let (id, s) = legacy(&h.app, &["private"]);
    listen(&h.app, "0.0.0.0:28082", true, &["192.0.2.0/24"]);
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&s)).await.status, StatusCode::OK);
    listen(&h.app, "192.0.2.1:28082", false, &[]);
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&s)).await.status, StatusCode::OK, "a named address");
    // 2. A wildcard without --ai-allow-peer, which custom.12 never started:
    // refused, logged, until confirmed.
    listen(&h.app, "0.0.0.0:28082", true, &[]);
    let r = get(&h.app, "/api/ai/v1/", Some(&s)).await;
    assert!(refused(&r), "{}", r.body);
    super::audit::flush(&h.app);
    assert!(super::audit::recent(&h.app, 50, Some(&id), None).iter().any(|e| e.reason == "legacy_network"));
    // A new credential is served there.
    let (_, fresh) = issue(&h.app, all_nodes(), &EVERYTHING);
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&fresh)).await.status, StatusCode::OK);
    confirm(&h.app, &id).await;
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&s)).await.status, StatusCode::OK);
    let c = h.app.ai.creds.read().unwrap().creds[&id].clone();
    assert_eq!(
        (c.model, c.reach.clone()),
        (grant::MODEL_NEUTRAL, vec!["private".to_owned()]),
        "reach kept for a rollback"
    );
    assert!(c.confirmed_at > 0);
    // 3. A request custom.12 counted as public (a hand-set public_peers)
    // against a private-only credential, and a hand-set public-only
    // credential from a private peer: both refused as before.
    listen(&h.app, "0.0.0.0:28082", true, &["192.0.2.0/24"]);
    let (pid, ps) = legacy(&h.app, &["private"]);
    let mut c = super::config(&h.app);
    c.public_peers = vec![format!("{}/32", peer().ip())];
    h.app.db.set(super::CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
    super::reload_config(&h.app);
    assert!(refused(&get(&h.app, "/api/ai/v1/", Some(&ps)).await));
    let (qid, qs) = legacy(&h.app, &["public"]);
    c.public_peers.clear();
    h.app.db.set(super::CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
    super::reload_config(&h.app);
    assert!(refused(&get(&h.app, "/api/ai/v1/", Some(&qs)).await));
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&ps)).await.status, StatusCode::OK, "private again");
    // Confirmed, neither reach is read any more.
    confirm(&h.app, &qid).await;
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&qs)).await.status, StatusCode::OK);
    let _ = pid;
}

/// What the admin API issues: the network-neutral model, and the reach
/// custom.12 needs to serve it after a rollback. The access-route option is
/// gone from both forms.
#[tokio::test]
async fn new_credentials_are_neutral_and_still_roll_back() {
    let h = hub();
    let body = json!({ "name": "n", "assistant": "grok_bot", "protocols": ["mcp"], "nodes": { "mode": "all" },
                       "scopes": ["monitor.status"], "days": 7 });
    let r = super::admin::create(
        crate::api::Admin,
        State(h.app.clone()),
        HeaderMap::new(),
        Ok(axum::Json(serde_json::from_value(body.clone()).unwrap())),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);
    let raw = h.app.db.prefixed(grant::CRED_PREFIX).unwrap();
    let stored: serde_json::Value = serde_json::from_str(&raw.last().unwrap().1).unwrap();
    assert_eq!(stored["reach"], json!(["private"]));
    assert_eq!(stored["model"], json!(grant::MODEL_NEUTRAL));
    let mut with_reach = body;
    with_reach["reach"] = json!(["public"]);
    assert!(serde_json::from_value::<super::admin::CredIn>(with_reach).is_err(), "no access route any more");
    // public_peers can no longer be set.
    let mut cfg = serde_json::to_value(super::config(&h.app)).unwrap();
    cfg["public_peers"] = json!(["198.51.100.0/24"]);
    let r = super::admin::put_config(
        crate::api::Admin,
        State(h.app.clone()),
        Ok(axum::Json(serde_json::from_value(cfg).unwrap())),
    )
    .await;
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    assert!(super::config(&h.app).public_peers.is_empty());
}

// ---- restore invalidation (custom/AI.md, 备份与恢复) ----

async fn usable(app: &Shared, s: &str) -> bool {
    get(app, "/api/ai/v1/", Some(s)).await.status == StatusCode::OK
}

/// The panel restore, of a backup taken before the credential was revoked,
/// from this very installation (the generation in the file still matches).
#[tokio::test]
async fn the_panel_restore_voids_every_credential_even_from_the_same_installation() {
    let h = hub();
    let (id, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let (_, kept) = issue(&h.app, all_nodes(), &EVERYTHING);
    // A plain copy (what a hand-made or volume backup holds), taken while both work.
    let copy = h.dir.0.join("before-revoke.db").to_string_lossy().into_owned();
    h.app.db.backup_into(&copy).unwrap();
    grant::change(&h.app, |all, _| {
        all.iter_mut().find(|c| c.id == id).unwrap().revoked_at = chrono::Utc::now().timestamp();
        Ok(())
    })
    .unwrap();
    assert!(!usable(&h.app, &s).await && usable(&h.app, &kept).await);
    crate::api::restore(&h.app, &copy).await.unwrap();
    assert!(!super::config(&h.app).enabled, "the restore switches the integration off");
    enable(&h.app, true);
    assert!(!usable(&h.app, &s).await, "the revoked credential came back");
    assert!(!usable(&h.app, &kept).await, "a credential issued before the restore still works");
    let c = h.app.ai.creds.read().unwrap();
    assert!(c.creds.values().all(|c| c.void_at != 0 && c.void_reason == "restore"));
}

/// The panel's backup file carries no usable credential, by any restore path.
#[tokio::test]
async fn the_panel_backup_file_carries_only_void_credentials() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let copy = h.dir.0.join("panel-backup.db").to_string_lossy().into_owned();
    h.app.db.backup_into(&copy).unwrap();
    grant::scrub_backup(&copy).unwrap();
    // Copied over the database by hand while the hub is stopped, with the
    // state file left in place.
    drop(h.app);
    std::fs::copy(&copy, file(&h.dir)).unwrap();
    for leftover in ["monitor.db-wal", "monitor.db-shm"] {
        let _ = std::fs::remove_file(h.dir.0.join(leftover));
    }
    let app = open(&h.dir);
    enable(&app, true);
    assert!(!usable(&app, &s).await);
}

/// A database copied back by hand, taken before a revocation: its epoch is
/// behind the state file's.
#[tokio::test]
async fn a_hand_copied_older_database_is_seen_at_startup() {
    let h = hub();
    let (id, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let copy = h.dir.0.join("old.db").to_string_lossy().into_owned();
    h.app.db.backup_into(&copy).unwrap();
    grant::change(&h.app, |all, _| {
        all.iter_mut().find(|c| c.id == id).unwrap().revoked_at = chrono::Utc::now().timestamp();
        Ok(())
    })
    .unwrap();
    let dir = h.dir;
    drop(h.app);
    // cp over the file in place: the inode is kept, the epoch is not.
    std::fs::write(file(&dir), std::fs::read(&copy).unwrap()).unwrap();
    for leftover in ["monitor.db-wal", "monitor.db-shm"] {
        let _ = std::fs::remove_file(dir.0.join(leftover));
    }
    let app = open(&dir);
    enable(&app, true);
    assert!(!usable(&app, &s).await);
}

/// The documented volume restore: the database comes back as a new file. The
/// state file is deleted by the procedure; even when a tar brought it back
/// (matching generation and epoch), the new file is seen.
#[tokio::test]
async fn a_volume_restore_is_seen_with_or_without_the_state_file() {
    for keep_state in [false, true] {
        let h = hub();
        let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
        let snapshot = std::fs::read(h.dir.0.join(grant::STATE_FILE)).unwrap();
        let copy = h.dir.0.join("tar.db").to_string_lossy().into_owned();
        h.app.db.backup_into(&copy).unwrap();
        let dir = h.dir;
        drop(h.app);
        // rm -rf /data/* && tar -x: every file new.
        for f in ["monitor.db", "monitor.db-wal", "monitor.db-shm", grant::STATE_FILE] {
            let _ = std::fs::remove_file(dir.0.join(f));
        }
        std::fs::rename(&copy, file(&dir)).unwrap();
        if keep_state {
            std::fs::write(dir.0.join(grant::STATE_FILE), &snapshot).unwrap();
        }
        let app = open(&dir);
        enable(&app, true);
        assert!(!usable(&app, &s).await, "keep_state={keep_state}");
    }
}

#[tokio::test]
async fn invalidate_all_voids_and_new_credentials_work() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    grant::invalidate(&h.app, "manual").unwrap();
    enable(&h.app, true);
    assert!(!usable(&h.app, &s).await);
    // A void credential cannot be edited back to life.
    let edited = grant::change(&h.app, |all, generation| {
        for c in all.iter_mut() {
            c.void_at = 0;
            c.void_reason.clear();
        }
        let _ = generation;
        Ok(())
    });
    assert!(edited.is_ok());
    assert!(!usable(&h.app, &s).await, "its generation is gone with the state it was issued under");
    let (_, fresh) = issue(&h.app, all_nodes(), &EVERYTHING);
    assert!(usable(&h.app, &fresh).await);
    // And a restart leaves the new one working.
    let dir = h.dir;
    drop(h.app);
    let app = open(&dir);
    enable(&app, true);
    assert!(usable(&app, &fresh).await);
}

// ---- node isolation ----

#[tokio::test]
async fn a_node_outside_the_grant_reads_exactly_like_a_missing_one() {
    let h = hub();
    let (_, s) =
        issue(&h.app, NodeSel { mode: "ids".into(), ids: vec![h.web], ..Default::default() }, &EVERYTHING);
    let outside = get(&h.app, &format!("/api/ai/v1/nodes/{}", h.db1), Some(&s)).await;
    let missing = get(&h.app, "/api/ai/v1/nodes/99999", Some(&s)).await;
    assert_eq!(outside.status, StatusCode::NOT_FOUND);
    assert_eq!((outside.status, outside.body.clone()), (missing.status, missing.body));
    for p in [
        format!("/api/ai/v1/nodes/{}/exposure", h.db1),
        format!("/api/ai/v1/nodes/{}/resources", h.db1),
        format!("/api/ai/v1/services?node={}", h.db1),
    ] {
        assert_eq!(get(&h.app, &p, Some(&s)).await.status, StatusCode::NOT_FOUND, "{p}");
    }
    let o = get(&h.app, "/api/ai/v1/overview", Some(&s)).await.json();
    assert_eq!(o["nodes"]["total"], 1);
    assert_eq!(o["open_alerts"]["count"], 1, "{o}");
    let body = get(&h.app, "/api/ai/v1/export", Some(&s)).await.body;
    assert!(!body.contains("db1") && !body.contains("never1"), "{body}");
    // The report index is fleet-wide: withheld from a node-limited grant.
    let i = get(&h.app, "/api/ai/v1/inspection", Some(&s)).await.json();
    assert!(i["reports"].as_str().unwrap().starts_with("withheld"), "{i}");
    assert_eq!(i["events"].as_array().unwrap().len(), 0, "db1's event leaked: {i}");
}

#[tokio::test]
async fn groups_are_resolved_on_every_request() {
    let h = hub();
    let (_, s) = issue(
        &h.app,
        NodeSel { mode: "groups".into(), groups: vec!["JP".into()], ..Default::default() },
        &EVERYTHING,
    );
    let ids = |v: Value| {
        v["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    let mut got = ids(get(&h.app, "/api/ai/v1/nodes", Some(&s)).await.json());
    got.sort();
    let mut want = vec![h.db1, h.never];
    want.sort();
    assert_eq!(got, want);
    h.app.db.update_node(h.db1, &NodePatch { group: Some("HK".into()), ..Default::default() }).unwrap();
    assert_eq!(ids(get(&h.app, "/api/ai/v1/nodes", Some(&s)).await.json()), vec![h.never]);
}

#[tokio::test]
async fn a_warm_cache_never_carries_another_credentials_view() {
    let h = hub();
    let (_, wide) = issue(&h.app, all_nodes(), &EVERYTHING);
    let (_, narrow) = issue(
        &h.app,
        NodeSel { mode: "ids".into(), ids: vec![h.web], ..Default::default() },
        &["monitor.resource"],
    );
    let a = get(&h.app, "/api/ai/v1/resources?range=7d", Some(&wide)).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(a.json()["nodes"].as_array().unwrap().len(), 3);
    assert!(a.body.contains("not_proposed_because"));
    let b = get(&h.app, "/api/ai/v1/resources?range=7d", Some(&narrow)).await;
    assert_eq!(b.status, StatusCode::OK, "{}", b.body);
    let v = b.json();
    assert_eq!(v["nodes"].as_array().unwrap().len(), 1);
    assert!(v["nodes"][0]["verdict"]["renewal_review"].as_str().unwrap().starts_with("withheld"));
}

// ---- scope isolation and secrets ----

const ALL_GETS: [&str; 14] = [
    "/api/ai/v1/",
    "/api/ai/v1/overview",
    "/api/ai/v1/nodes",
    "/api/ai/v1/nodes/{web}",
    "/api/ai/v1/resources?range=24h",
    "/api/ai/v1/network/targets",
    "/api/ai/v1/exposure",
    "/api/ai/v1/nodes/{web}/exposure",
    "/api/ai/v1/exposure/changes",
    "/api/ai/v1/services",
    "/api/ai/v1/assets",
    "/api/ai/v1/inspection",
    "/api/ai/v1/versions",
    "/api/ai/v1/export?range=24h",
];

async fn everything(app: &Shared, s: &str, web: i64) -> String {
    let mut all = String::new();
    for p in ALL_GETS {
        let r = get(app, &p.replace("{web}", &web.to_string()), Some(s)).await;
        assert!(matches!(r.status, StatusCode::OK | StatusCode::FORBIDDEN), "{p}: {} {}", r.status, r.body);
        all.push_str(&r.body);
    }
    all.push_str(&get(app, "/openapi.json", Some(s)).await.body);
    for tool in super::mcp::tool_names() {
        let args = if tool == "get_node_detail" { json!({ "node_id": web }) } else { json!({}) };
        all.push_str(&call_tool(app, s, tool, args).await.to_string());
    }
    all
}

/// Secrets no response may ever carry, whatever the scopes.
fn assert_no_secrets(app: &App, body: &str) {
    let session = "session-digest-for-test";
    let _ = app.db.create_session(&crate::auth::sha256(session), i64::MAX);
    for secret in
        [AGENT_TOKEN, HOOK, "SECRET-HOOK", "GH-CLIENT-SECRET-1", REPORT_TEXT, &crate::auth::sha256(session)]
    {
        assert!(!body.contains(secret), "leaked {secret}");
    }
    if let Some(hash) = app.db.get("admin_password_hash") {
        assert!(!body.contains(&hash));
    }
    if let Some(key) = app.db.get("register_key") {
        assert!(key.is_empty() || !body.contains(&key));
    }
}

#[tokio::test]
async fn sensitive_classes_are_absent_without_their_scopes() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &grant::DEFAULT_SCOPES);
    let all = everything(&h.app, &s, h.web).await;
    for leaked in [&PRICE.to_string(), "12345.67", REMARK, NOTE, SVC_NOTE, IP, LISTEN_IP, "2030-01-01"] {
        assert!(!all.contains(leaked), "leaked {leaked}");
    }
    assert!(all.contains("withheld: scope monitor.finance not granted"));
    assert_no_secrets(&h.app, &all);
    // With every scope the same fields appear, and still no secret.
    let (_, wide) = issue(&h.app, all_nodes(), &EVERYTHING);
    let all = everything(&h.app, &wide, h.web).await;
    for shown in ["12345.67", REMARK, NOTE, SVC_NOTE, IP, LISTEN_IP] {
        assert!(all.contains(shown), "missing {shown}");
    }
    assert_no_secrets(&h.app, &all);
}

#[tokio::test]
async fn a_missing_scope_hides_the_tool_and_refuses_the_call() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &["monitor.status"]);
    let r = mcp(&h.app, &s, "2025-11-25", json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).await;
    let names: Vec<String> = rpc(&r)["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["get_overview", "list_nodes", "get_node_detail"]);
    let res = call_tool(&h.app, &s, "get_exposure", json!({})).await;
    assert_eq!(res["isError"], true);
    assert!(res.to_string().contains("monitor.exposure"));
    let r = get(&h.app, "/api/ai/v1/exposure", Some(&s)).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert!(r.headers.get("www-authenticate").unwrap().to_str().unwrap().contains("insufficient_scope"));
}

/// Report metadata: no text, title, channel or error ever; each section's
/// counts only under its scope; only for all-node grants.
#[tokio::test]
async fn inspection_report_metadata_follows_field_permissions() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &grant::DEFAULT_SCOPES);
    let i = get(&h.app, "/api/ai/v1/inspection", Some(&s)).await;
    let v = i.json();
    let r = &v["reports"][0];
    assert_eq!(r["id"], "r1");
    assert_eq!(r["delivery_status"], "failed");
    assert_eq!(r["sections"][0]["needs_attention"], 1);
    assert!(r["sections"][1]["counts"].as_str().unwrap().starts_with("withheld: scope monitor.finance"));
    assert!(
        !i.body.contains(REPORT_TEXT) && !i.body.contains(HOOK) && !i.body.contains("webhook"),
        "{}",
        i.body
    );
    assert!(v["summary"]["renewals_within_30_days"].as_str().unwrap().starts_with("withheld"));
    let (_, f) = issue(&h.app, all_nodes(), &EVERYTHING);
    let v = get(&h.app, "/api/ai/v1/inspection", Some(&f)).await.json();
    assert_eq!(v["reports"][0]["sections"][1]["obligations"], 3);
    // A network alert needs monitor.network as well as monitor.inspection.
    let (_, only_insp) = issue(&h.app, all_nodes(), &["monitor.inspection", "monitor.resource"]);
    let v = get(&h.app, "/api/ai/v1/inspection", Some(&only_insp)).await.json();
    assert!(v["open_alerts"].as_array().unwrap().iter().all(|a| a["kind"] == "resource"), "{v}");
}

// ---- missing data ----

#[tokio::test]
async fn missing_data_is_never_zero_or_healthy() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let never = get(&h.app, &format!("/api/ai/v1/nodes/{}", h.never), Some(&s)).await.json();
    assert_eq!(never["node"]["data"]["state"], "never_reported");
    assert!(never["node"]["now"].is_null());
    let off = get(&h.app, &format!("/api/ai/v1/nodes/{}", h.db1), Some(&s)).await.json();
    assert_eq!(off["node"]["data"]["state"], "offline");
    assert!(off["node"]["now"].is_null());
    let e = get(&h.app, "/api/ai/v1/exposure", Some(&s)).await.json();
    let by: std::collections::HashMap<i64, &Value> =
        e["nodes"].as_array().unwrap().iter().map(|n| (n["id"].as_i64().unwrap(), n)).collect();
    assert_eq!(by[&h.web]["state"], "ok");
    assert_eq!(by[&h.web]["reachability"], "not_assessed");
    // Exposure UX v2, additive: the observed family and a port-based hint
    // that says it is one; the custom.8 fields and counts are unchanged.
    let l443 = by[&h.web]["listeners"].as_array().unwrap().iter().find(|l| l["port"] == 443).unwrap();
    assert_eq!(l443["address_family"], "ipv4");
    assert_eq!(l443["service_hint"]["name"], "HTTPS");
    assert_eq!(l443["service_hint"]["basis"], "port", "a guess from the port, never an observed process");
    assert_eq!(l443["in_baseline"], true);
    assert!(l443.get("process").is_none());
    let l8443 = by[&h.web]["listeners"].as_array().unwrap().iter().find(|l| l["port"] == 8443).unwrap();
    assert!(l8443["address"].is_string(), "addresses as granted (this credential holds monitor.addresses)");
    assert_eq!(by[&h.web]["counts"]["unexpected"], 0, "8443 is not confirmed: the counts keep their meaning");
    assert_eq!(by[&h.web]["counts"]["attention"], 0);
    assert_eq!(by[&h.never]["state"], "not_collected");
    assert!(by[&h.never]["listeners"].is_null() || by[&h.never].get("listeners").is_none());
    // db1 is offline: its old endpoints are not presented as current.
    assert_ne!(by[&h.db1]["state"], "ok");
    assert!(by[&h.db1]["listeners"].is_null(), "{}", by[&h.db1]);
    let r = get(&h.app, "/api/ai/v1/resources?range=24h", Some(&s)).await.json();
    for n in r["nodes"].as_array().unwrap() {
        assert!(n["cpu"]["mean_pct"].is_null(), "no history must not read as 0: {n}");
        assert_ne!(n["data"]["state"], "ok");
        assert_eq!(n["verdict"]["utilization"], "insufficient");
    }
}

// ---- MCP ----

#[tokio::test]
async fn mcp_negotiates_and_serves_every_tool_read_only() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    for v in ["2025-06-18", "2025-11-25"] {
        let r = mcp(&h.app, &s, v, initialize(v)).await;
        assert_eq!(r.status, StatusCode::OK, "{v}: {}", r.body);
        let init = rpc(&r);
        assert_eq!(init["result"]["serverInfo"]["name"], "monitor-ai", "{init}");
        assert!(init["result"]["instructions"].as_str().unwrap().len() <= 512);
        assert!(r.headers.get("mcp-session-id").is_none(), "stateless");
    }
    let r = mcp(&h.app, &s, "2025-11-25", json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).await;
    let tools = rpc(&r)["result"]["tools"].as_array().unwrap().clone();
    assert_eq!(tools.len(), 9);
    for t in &tools {
        assert_eq!(t["annotations"]["readOnlyHint"], true, "{t}");
        assert_eq!(t["annotations"]["destructiveHint"], false);
        assert_eq!(t["inputSchema"]["additionalProperties"], false);
    }
    for t in super::mcp::tool_names() {
        let args = if t == "get_node_detail" { json!({ "node_id": h.web }) } else { json!({}) };
        let res = call_tool(&h.app, &s, t, args).await;
        assert_ne!(res["isError"], true, "{t}: {res}");
        assert!(res["structuredContent"].is_object(), "{t}");
    }
    // Unknown arguments, out-of-range values and unknown tools are tool errors.
    for (t, a) in [
        ("list_nodes", json!({ "bogus": 1 })),
        ("list_nodes", json!({ "limit": 0 })),
        ("get_resource_analysis", json!({ "range": "1y" })),
        ("nope", json!({})),
    ] {
        assert_eq!(call_tool(&h.app, &s, t, a.clone()).await["isError"], true, "{t} {a}");
    }
    // An out-of-grant node is a tool error, worded like a missing one.
    let (_, narrow) =
        issue(&h.app, NodeSel { mode: "ids".into(), ids: vec![h.web], ..Default::default() }, &EVERYTHING);
    let a = call_tool(&h.app, &narrow, "get_node_detail", json!({ "node_id": h.db1 })).await;
    let b = call_tool(&h.app, &narrow, "get_node_detail", json!({ "node_id": 99_999 })).await;
    assert_eq!(a, b);
}

#[tokio::test]
async fn malformed_mcp_requests_are_refused_without_harm() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let raw = |body: &'static str| {
        let s = s.clone();
        let app = h.app.clone();
        async move {
            let r = req("POST", "/mcp", Some(&s))
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("mcp-protocol-version", "2025-11-25")
                .body(Body::from(body))
                .unwrap();
            send_to(&super::router(app), r).await
        }
    };
    for body in
        ["", "{", "[]", "null", "{\"jsonrpc\":\"2.0\"}", "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"nope\"}"]
    {
        let r = raw(body).await;
        assert!(r.status != StatusCode::INTERNAL_SERVER_ERROR, "{body}: {}", r.status);
    }
    let big = "x".repeat(super::BODY_MAX + 1);
    let with_length = send_to(
        &super::router(h.app.clone()),
        req("POST", "/mcp", Some(&s))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("content-length", big.len())
            .body(Body::from(big.clone()))
            .unwrap(),
    )
    .await;
    assert_eq!(with_length.status, StatusCode::PAYLOAD_TOO_LARGE);
    // Chunked, no length: the ceiling holds while streaming.
    let r = send_to(
        &super::router(h.app.clone()),
        req("POST", "/mcp", Some(&s))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(Body::from(big))
            .unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
}

// ---- limits ----

#[tokio::test]
async fn the_rate_limit_answers_429_with_retry_after() {
    let h = hub();
    let (_, s) = issue_with(&h.app, all_nodes(), &EVERYTHING, &["api", "mcp"], 1);
    let mut limited = None;
    for _ in 0..25 {
        let r = get(&h.app, "/api/ai/v1/", Some(&s)).await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            limited = Some(r);
            break;
        }
    }
    let r = limited.expect("the burst of 20 is exceeded");
    assert!(r.headers.get("retry-after").is_some());
    assert_eq!(r.json()["error"]["code"], "rate_limited");
}

#[tokio::test]
async fn history_queries_back_off_while_an_inspection_job_runs() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let _job = crate::inspect::JOB.lock().await;
    let r = get(&h.app, "/api/ai/v1/resources?range=24h", Some(&s)).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(r.headers.get("retry-after").is_some());
    // Not a history query: served.
    assert_eq!(get(&h.app, "/api/ai/v1/overview", Some(&s)).await.status, StatusCode::OK);
}

/// Unknown tokens lock their address out of further unknown tokens; a
/// valid credential from the same address (NAT, a shared proxy) is still
/// served, and dead credentials never lock anyone out.
#[tokio::test]
async fn a_lockout_holds_back_guesses_but_never_valid_credentials() {
    let h = hub();
    let (_, good) = issue(&h.app, all_nodes(), &EVERYTHING);
    let (dead_id, dead) = issue(&h.app, all_nodes(), &EVERYTHING);
    grant::change(&h.app, |all, _| {
        all.iter_mut().find(|c| c.id == dead_id).unwrap().revoked_at = 1;
        Ok(())
    })
    .unwrap();
    for _ in 0..50 {
        assert_eq!(get(&h.app, "/api/ai/v1/", Some(&dead)).await.status, StatusCode::UNAUTHORIZED);
    }
    assert!(!h.app.ai.throttle.locked(peer().ip()), "a dead credential is not a guess");
    for _ in 0..super::LOCK_AFTER {
        assert_eq!(
            get(&h.app, "/api/ai/v1/", Some(&grant::new_secret())).await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    let r = get(&h.app, "/api/ai/v1/", Some(&grant::new_secret())).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS, "{}", r.body);
    assert_eq!(get(&h.app, "/api/ai/v1/", Some(&good)).await.status, StatusCode::OK);
    // Another address is unaffected.
    let other = Request::builder()
        .uri("/api/ai/v1/")
        .header("host", "192.0.2.1:28082")
        .header("authorization", format!("Bearer {}", grant::new_secret()))
        .extension(axum::extract::ConnectInfo(SocketAddr::from(([192, 0, 2, 8], 1))))
        .body(Body::empty())
        .unwrap();
    assert_eq!(send_to(&super::router(h.app.clone()), other).await.status, StatusCode::UNAUTHORIZED);
}

#[test]
fn peers_are_matched_on_the_address_family_they_belong_to() {
    let c = super::Cidr::parse("100.64.0.0/10").unwrap();
    assert!(c.contains("100.100.1.2".parse().unwrap()));
    assert!(c.contains("::ffff:100.100.1.2".parse().unwrap()), "v4-mapped");
    assert!(!c.contains("100.128.0.1".parse().unwrap()));
    assert!(!c.contains("fd00::1".parse().unwrap()));
    assert!(!c.contains("172.17.0.1".parse().unwrap()), "outside the range");
    assert_eq!(super::Cidr::parse("10.0.0.0/33"), None);
    assert_eq!(super::Cidr::parse("x"), None);
    let one = super::Cidr::parse("fd7a::5").unwrap();
    assert!(one.contains("fd7a::5".parse().unwrap()) && !one.contains("fd7a::6".parse().unwrap()));
}

#[test]
fn the_openapi_document_lists_exactly_the_rest_routes() {
    let doc: Value = serde_json::from_str(super::rest::OPENAPI).unwrap();
    let mut documented: Vec<&str> = doc["paths"].as_object().unwrap().keys().map(String::as_str).collect();
    let mut routed: Vec<&str> = super::ROUTES.iter().copied().filter(|p| *p != "/mcp").collect();
    documented.sort();
    routed.sort();
    assert_eq!(documented, routed);
    for (_, item) in doc["paths"].as_object().unwrap() {
        assert_eq!(item.as_object().unwrap().keys().collect::<Vec<_>>(), ["get"], "GET only");
    }
}

/// The access log holds no token and no free text.
#[tokio::test]
async fn the_access_log_records_without_secrets() {
    let h = hub();
    let (id, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    get(&h.app, &format!("/api/ai/v1/nodes/{}", h.web), Some(&s)).await;
    call_tool(&h.app, &s, "get_resource_analysis", json!({ "range": "7d", "node_id": h.web })).await;
    get(&h.app, "/api/ai/v1/", Some(&grant::new_secret())).await;
    super::audit::flush(&h.app);
    let log = super::audit::recent(&h.app, 100, None, None);
    let text = serde_json::to_string(&log).unwrap();
    assert!(!text.contains(&s) && !text.contains(&s[4..20]));
    assert!(
        log.iter().any(|e| e.cred == id
            && e.op.starts_with("tools/call get_resource_analysis")
            && e.args.contains("range=7d")),
        "{text}"
    );
    assert!(log.iter().any(|e| e.reason == "unknown_token"), "{text}");
    let stats = h.app.ai.audit.lock().unwrap().stats.get(&id).cloned().unwrap();
    assert_eq!(stats.requests, 2);
}

#[tokio::test]
async fn a_failed_bind_leaves_the_hub_running_and_says_why() {
    let h = hub();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap();
    let task = tokio::spawn(super::run_listener(h.app.clone(), addr, vec![]));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let l = h.app.ai.listener.lock().unwrap().clone();
    assert!(!l.bound && !l.error.is_empty(), "{l:?}");
    assert!(!task.is_finished(), "it keeps retrying rather than ending");
    task.abort();
}

/// MCP 2026-07-28: no initialize, no session; each request carries its own
/// metadata and the standard headers.
#[tokio::test]
async fn mcp_2026_07_28_is_served_statelessly() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "1" },
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let post = |method: &'static str, name: Option<&'static str>, params: Value| {
        let s = s.clone();
        let app = h.app.clone();
        async move {
            let mut b = req("POST", "/mcp", Some(&s))
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("mcp-protocol-version", "2026-07-28")
                .header("mcp-method", method);
            if let Some(n) = name {
                b = b.header("mcp-name", n);
            }
            let body = json!({ "jsonrpc": "2.0", "id": 3, "method": method, "params": params });
            send_to(&super::router(app), b.body(Body::from(body.to_string())).unwrap()).await
        }
    };
    let d = post("server/discover", None, json!({ "_meta": meta })).await;
    assert_eq!(d.status, StatusCode::OK, "{}", d.body);
    let dv = rpc(&d);
    assert!(dv["result"]["supportedVersions"].to_string().contains("2026-07-28"), "{dv}");
    let l = post("tools/list", None, json!({ "_meta": meta })).await;
    assert_eq!(rpc(&l)["result"]["tools"].as_array().map(Vec::len), Some(9), "{}", l.body);
    let c = post(
        "tools/call",
        Some("get_overview"),
        json!({ "_meta": meta, "name": "get_overview", "arguments": {} }),
    )
    .await;
    let cv = rpc(&c);
    assert_eq!(cv["result"]["structuredContent"]["nodes"]["total"], 3, "{cv}");
    assert!(c.headers.get("mcp-session-id").is_none());
    // The Mcp-Name header contradicting the body is refused by the SDK.
    let m = post(
        "tools/call",
        Some("list_nodes"),
        json!({ "_meta": meta, "name": "get_overview", "arguments": {} }),
    )
    .await;
    let mv = rpc(&m);
    assert!(m.status == StatusCode::BAD_REQUEST || mv["error"]["code"] == -32020, "{} {}", m.status, m.body);
}

/// Gate G-P evidence: seeded random inputs into every parser the AI listener
/// has (the MCP JSON-RPC body, tool arguments, REST query strings, path ids,
/// the Authorization header). None may produce a 500 or a panic. 1,500 cases
/// in CI; the review runs more with `AI_FUZZ_ITERS` (custom/AI.md, "公网暴露评审").
#[tokio::test]
async fn random_inputs_never_panic_or_fail_internally() {
    use rand::{Rng, SeedableRng};
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let mut rng = rand::rngs::StdRng::seed_from_u64(12);
    let router = super::router(h.app.clone());
    let atoms = [
        json!(null),
        json!(true),
        json!(-1),
        json!(0),
        json!(i64::MAX),
        json!(1.5e300),
        json!(""),
        json!("7d"),
        json!("x".repeat(300)),
        json!([]),
        json!({}),
        json!([1, 2]),
        json!({"a": {"b": [null]}}),
        json!("\u{202e}\u{0000}"),
    ];
    let pick = |rng: &mut rand::rngs::StdRng| atoms[rng.random_range(0..atoms.len())].clone();
    let tools = super::mcp::tool_names();
    let keys = [
        "node_id",
        "range",
        "limit",
        "cursor",
        "include_heatmap",
        "target_id",
        "since_days",
        "days",
        "group",
        "status",
        "include_changes",
        "zzz",
    ];
    let mut served = 0;
    let iters: u64 = std::env::var("AI_FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(1_500);
    let methods = [
        "initialize",
        "server/discover",
        "tools/list",
        "tools/call",
        "ping",
        "notifications/initialized",
        "resources/list",
        "prompts/get",
        "completion/complete",
        "logging/setLevel",
        "",
        "\u{0}",
    ];
    let versions = ["2026-07-28", "2025-11-25", "2025-06-18", "2024-11-05", "", "9999-99-99", "x"];
    for i in 0..iters {
        let r = match i % 6 {
            4 => {
                // A structurally plausible JSON-RPC message with one part
                // wrong: the method, the id, the version, the params' shape,
                // a batch, deep nesting, a per-request `_meta`.
                let mut m = json!({ "jsonrpc": "2.0", "id": i, "method": methods[rng.random_range(0..methods.len())],
                                    "params": { "protocolVersion": versions[rng.random_range(0..versions.len())],
                                                "capabilities": {}, "clientInfo": { "name": "f", "version": "1" } } });
                match rng.random_range(0..9) {
                    0 => m["jsonrpc"] = pick(&mut rng),
                    1 => m["id"] = pick(&mut rng),
                    2 => m["params"] = pick(&mut rng),
                    3 => {
                        m["params"]["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": versions[rng.random_range(0..versions.len())], "progressToken": pick(&mut rng) })
                    }
                    4 => m = json!([m.clone(), m]),
                    5 => {
                        let depth = rng.random_range(1..400);
                        m["params"]["x"] =
                            serde_json::from_str(&format!("{}{}", "[".repeat(depth), "]".repeat(depth)))
                                .unwrap_or_default();
                    }
                    6 => {
                        if let Some(o) = m.as_object_mut() {
                            o.remove("id");
                        }
                    }
                    7 => m["method"] = pick(&mut rng),
                    _ => m["params"]["name"] = json!(tools[rng.random_range(0..tools.len())]),
                }
                let mut body = m.to_string();
                if rng.random_bool(0.2) {
                    // Deep nesting past serde_json's recursion limit.
                    body = format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":{}{}}}",
                        "[".repeat(5_000),
                        "]".repeat(5_000)
                    );
                }
                let mut b = req("POST", "/mcp", Some(&s))
                    .header(
                        "content-type",
                        ["application/json", "text/plain", "application/json; charset=x"]
                            [rng.random_range(0..3)],
                    )
                    .header(
                        "accept",
                        ["application/json, text/event-stream", "application/json", "*/*", ""]
                            [rng.random_range(0..4)],
                    );
                if rng.random_bool(0.7) {
                    b = b.header("mcp-protocol-version", versions[rng.random_range(0..versions.len())]);
                }
                if rng.random_bool(0.2) {
                    b = b.header("mcp-session-id", "x".repeat(rng.random_range(0..200)));
                }
                b.body(Body::from(body)).unwrap()
            }
            5 => {
                // Other methods and paths on /mcp and REST.
                let method =
                    ["GET", "DELETE", "PUT", "PATCH", "OPTIONS", "HEAD", "POST"][rng.random_range(0..7)];
                let path = [
                    "/mcp",
                    "/mcp/",
                    "/api/ai/v1/overview",
                    "/openapi.json",
                    "/api/ai/v1/../v1/nodes",
                    "/%2e%2e/api",
                ][rng.random_range(0..6)];
                req(method, path, Some(&s))
                    .header("accept", "text/event-stream")
                    .body(Body::from(vec![b'{'; rng.random_range(0..64)]))
                    .unwrap()
            }
            0 => {
                // A tools/call with random arguments.
                let mut args = serde_json::Map::new();
                for _ in 0..rng.random_range(0..4) {
                    args.insert(keys[rng.random_range(0..keys.len())].into(), pick(&mut rng));
                }
                let name = if rng.random_bool(0.9) {
                    json!(tools[rng.random_range(0..tools.len())])
                } else {
                    pick(&mut rng)
                };
                let body = json!({ "jsonrpc": "2.0", "id": i, "method": "tools/call", "params": { "name": name, "arguments": args } });
                req("POST", "/mcp", Some(&s))
                    .header("content-type", "application/json")
                    .header("accept", "application/json, text/event-stream")
                    .header("mcp-protocol-version", "2025-11-25")
                    .body(Body::from(body.to_string()))
                    .unwrap()
            }
            1 => {
                // Random bytes as an MCP body.
                let n = rng.random_range(0..400);
                let bytes: Vec<u8> = (0..n).map(|_| rng.random()).collect();
                req("POST", "/mcp", Some(&s))
                    .header("content-type", "application/json")
                    .header("accept", "application/json, text/event-stream")
                    .body(Body::from(bytes))
                    .unwrap()
            }
            2 => {
                // REST with random query strings and path ids.
                let paths = [
                    "/api/ai/v1/nodes",
                    "/api/ai/v1/resources",
                    "/api/ai/v1/network",
                    "/api/ai/v1/exposure/changes",
                    "/api/ai/v1/inspection",
                    "/api/ai/v1/export",
                    "/api/ai/v1/nodes/{x}/resources",
                    "/api/ai/v1/nodes/{x}",
                ];
                let ids = ["1", "-1", "0", "99999999999999999999", "abc", "%00", "1.5"];
                let p = paths[rng.random_range(0..paths.len())]
                    .replace("{x}", ids[rng.random_range(0..ids.len())]);
                let q: Vec<String> = (0..rng.random_range(0..4))
                    .map(|_| {
                        format!(
                            "{}={}",
                            [
                                "range",
                                "limit",
                                "cursor",
                                "node",
                                "target",
                                "since_days",
                                "days",
                                "sections",
                                "heatmap"
                            ][rng.random_range(0..9)],
                            ["", "7d", "-5", "999999", "%ff", "a,b", "true", "o:9", "bzo6OQ"]
                                [rng.random_range(0..9)]
                        )
                    })
                    .collect();
                req("GET", &format!("{p}?{}", q.join("&")), Some(&s)).body(Body::empty()).unwrap()
            }
            _ => {
                // Random Authorization values.
                let n = rng.random_range(0..80);
                let v: String = (0..n).map(|_| char::from(rng.random_range(0x20u8..0x7f))).collect();
                req("GET", "/api/ai/v1/", None).header("authorization", v).body(Body::empty()).unwrap()
            }
        };
        h.app.ai.throttle.clear(peer().ip());
        h.app.ai.limits.clear();
        let got = send_to(&router, r).await;
        assert_ne!(got.status, StatusCode::INTERNAL_SERVER_ERROR, "case {i}: {}", got.body);
        if got.status == StatusCode::OK {
            served += 1;
        }
    }
    assert!(served > 300, "the generator reaches the handlers: {served}");
    eprintln!("random inputs: {iters} cases, {served} served (200), no 500, no panic");
}

/// The restored database is recognised by its birth time even when the
/// filesystem reuses the deleted file's inode number (seen in CI): a state
/// file that matches in generation and epoch, and an inode that matches,
/// still void the credentials when the file was created anew.
#[test]
fn a_new_file_with_a_reused_inode_is_still_another_file() {
    let dir = crate::TempDir::new("ai-born");
    let f = dir.0.join("x.db").to_string_lossy().into_owned();
    std::fs::write(&f, b"a").unwrap();
    let (ino, born) = grant::identity_of(&f);
    assert!(ino != 0, "statx gives the inode");
    if born == 0 {
        eprintln!("this filesystem keeps no birth time; the inode alone is checked here");
        return;
    }
    // In place: same file.
    std::fs::write(&f, b"bb").unwrap();
    assert_eq!(grant::identity_of(&f), (ino, born));
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::remove_file(&f).unwrap();
    std::fs::write(&f, b"c").unwrap();
    let (ino2, born2) = grant::identity_of(&f);
    assert_ne!(born2, born, "a new file is born anew, whatever inode it gets (inode {ino} -> {ino2})");
}

/// Network results are paged by node, like the other multi-node replies, and
/// the per-credential history rate answers 429, not 503.
#[tokio::test]
async fn network_pages_by_node_and_history_rate_is_429() {
    let h = hub();
    let (_, s) = issue(&h.app, all_nodes(), &EVERYTHING);
    let t = h
        .app
        .db
        .save_ping_task(&crate::db::PingTask {
            name: "probe".into(),
            target: "192.0.2.1:443".into(),
            interval: 60,
            nodes: vec![h.web, h.db1, h.never],
            ..Default::default()
        })
        .unwrap();
    let r = get(&h.app, &format!("/api/ai/v1/network?target={t}&limit=2"), Some(&s)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let v = r.json();
    assert_eq!(v["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(v["total"], 3);
    let next = v["next_cursor"].as_str().unwrap().to_owned();
    let v =
        get(&h.app, &format!("/api/ai/v1/network?target={t}&limit=2&cursor={next}"), Some(&s)).await.json();
    assert_eq!(v["nodes"].as_array().unwrap().len(), 1);
    assert!(v["next_cursor"].is_null());
    assert!(v["target"]["address"].is_string(), "addresses granted");
    let mut c = super::config(&h.app);
    c.history_per_min = 1;
    h.app.db.set(super::CONFIG_KEY, &serde_json::to_string(&c).unwrap()).unwrap();
    super::reload_config(&h.app);
    let mut seen = None;
    for _ in 0..10 {
        let r = get(&h.app, "/api/ai/v1/resources?range=24h", Some(&s)).await;
        if r.status != StatusCode::OK {
            seen = Some(r);
            break;
        }
    }
    let r = seen.expect("the history rate is reached");
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS, "{}", r.body);
    assert!(r.headers.get("retry-after").is_some());
}

/// custom.13: a wildcard AI listener starts without --ai-allow-peer, with
/// the effective state recorded; network exposure is the operator's choice,
/// and authentication still guards every data route.
#[tokio::test]
async fn a_wildcard_listener_starts_without_a_source_restriction() {
    let h = hub();
    let free = std::net::TcpListener::bind("0.0.0.0:0").unwrap().local_addr().unwrap().port();
    let addr = SocketAddr::from(([0, 0, 0, 0], free));
    let task = tokio::spawn(super::run_listener(h.app.clone(), addr, vec![]));
    let mut bound = false;
    for _ in 0..50 {
        if h.app.ai.listener.lock().unwrap().bound {
            bound = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let l = h.app.ai.listener.lock().unwrap().clone();
    assert!(bound && l.wildcard && l.error.is_empty(), "{l:?}");
    assert_eq!(l.source_restriction(), "none");
    assert!(l.wider_than_custom12());
    let reply =
        net::raw(free, b"GET /api/ai/v1/overview HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .await;
    assert!(reply.starts_with("HTTP/1.1 401"), "{reply}");
    task.abort();
}
