//! Enhanced fork (Phase 12): the REST API under `/api/ai/v1/`, GET only,
//! over [`super::query`]. The document is `openapi.json`, written by hand and
//! held equal to the router by a test.

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Extension;
use serde::Deserialize;
use serde_json::Value;

use super::grant::{Grant, Scope};
use super::query::{self, Page, QErr};
use super::{bounded, error, note, NoteSlot};
use crate::Shared;

pub const OPENAPI: &str = include_str!("openapi.json");
pub const MAX_REPLY: usize = 256 * 1024;
pub const MAX_EXPORT: usize = 2 * 1024 * 1024;

pub fn reply_error(e: QErr) -> Response {
    match e {
        QErr::NotFound => error(StatusCode::NOT_FOUND, "not_found", "not found"),
        QErr::Scope(s) => {
            let mut r = error(
                StatusCode::FORBIDDEN,
                "forbidden_scope",
                &format!("this credential lacks the scope {}", s.name()),
            );
            if let Ok(v) =
                HeaderValue::from_str(&format!("Bearer error=\"insufficient_scope\", scope=\"{}\"", s.name()))
            {
                r.headers_mut().insert(header::WWW_AUTHENTICATE, v);
            }
            r
        }
        QErr::Bad(m) => error(StatusCode::BAD_REQUEST, "bad_request", m),
        QErr::Busy(s) => {
            let mut r = error(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "history queries are busy, retry shortly",
            );
            if let Ok(v) = HeaderValue::from_str(&s.to_string()) {
                r.headers_mut().insert(header::RETRY_AFTER, v);
            }
            r
        }
        QErr::Rate(s) => {
            let mut r = error(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "history queries are limited per credential",
            );
            if let Ok(v) = HeaderValue::from_str(&s.to_string()) {
                r.headers_mut().insert(header::RETRY_AFTER, v);
            }
            r
        }
        QErr::Internal => error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "the query failed"),
    }
}

fn reason_of(e: &QErr) -> &'static str {
    match e {
        QErr::NotFound => "not_found",
        QErr::Scope(_) => "scope",
        QErr::Bad(_) => "bad_request",
        QErr::Busy(_) => "busy",
        QErr::Rate(_) => "rate",
        QErr::Internal => "error",
    }
}

/// Counts the node objects in a reply, for the access log.
pub fn nodes_in(v: &Value) -> u32 {
    match (v.get("nodes"), v.get("node")) {
        (Some(Value::Array(a)), _) => a.len() as u32,
        (_, Some(Value::Object(_))) => 1,
        _ => 0,
    }
}

/// Runs `f` off the runtime and answers it under `max`.
async fn run(
    app: Shared,
    slot: NoteSlot,
    args: String,
    max: usize,
    history: Option<&Grant>,
    f: impl FnOnce(&crate::App) -> query::Q + Send + 'static,
) -> Response {
    note(&slot, |n| n.args = args);
    let permit = match history {
        Some(g) => match query::history_admit(&app, g).await {
            Ok(p) => Some(p),
            Err(e) => {
                note(&slot, |n| n.reason = reason_of(&e).into());
                return reply_error(e);
            }
        },
        None => None,
    };
    let done = tokio::task::spawn_blocking(move || {
        let _held = permit;
        f(&app)
    })
    .await;
    match done {
        Ok(Ok(v)) => {
            note(&slot, |n| n.nodes = nodes_in(&v));
            let r = bounded(&v, max);
            if r.status() == StatusCode::PAYLOAD_TOO_LARGE {
                note(&slot, |n| n.reason = "too_large".into());
            }
            r
        }
        Ok(Err(e)) => {
            note(&slot, |n| n.reason = reason_of(&e).into());
            reply_error(e)
        }
        Err(_) => reply_error(QErr::Internal),
    }
}

#[derive(Deserialize, Default)]
pub struct Params {
    range: Option<String>,
    limit: Option<u32>,
    cursor: Option<String>,
    node: Option<i64>,
    target: Option<i64>,
    group: Option<String>,
    status: Option<String>,
    since_days: Option<i64>,
    days: Option<i64>,
    heatmap: Option<bool>,
    sections: Option<String>,
}

type P = Result<Query<Params>, axum::extract::rejection::QueryRejection>;

macro_rules! take {
    ($p:expr) => {
        match $p {
            Ok(Query(p)) => p,
            Err(_) => return error(StatusCode::BAD_REQUEST, "bad_request", "invalid query parameters"),
        }
    };
}

fn describe(p: &Params) -> String {
    let mut s = Vec::new();
    if let Some(r) = &p.range {
        s.push(format!("range={}", r.chars().take(4).collect::<String>()));
    }
    if let Some(n) = p.node {
        s.push(format!("node={n}"));
    }
    if let Some(t) = p.target {
        s.push(format!("target={t}"));
    }
    if let Some(l) = p.limit {
        s.push(format!("limit={l}"));
    }
    s.join(" ")
}

pub async fn whoami(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
) -> Response {
    run(app, slot, String::new(), MAX_REPLY, None, move |a| query::whoami(&g, a)).await
}

pub async fn overview(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
) -> Response {
    run(app, slot, String::new(), MAX_REPLY, None, move |a| query::overview(a, &g)).await
}

pub async fn nodes(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    p: P,
) -> Response {
    let p = take!(p);
    let page = match Page::new(p.limit, p.cursor.as_deref(), 50, 200) {
        Ok(pg) => pg,
        Err(e) => return reply_error(e),
    };
    let args = describe(&p);
    run(app, slot, args, MAX_REPLY, None, move |a| {
        query::list_nodes(a, &g, p.group.as_deref(), p.status.as_deref(), page)
    })
    .await
}

pub async fn node(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    id: Result<Path<i64>, axum::extract::rejection::PathRejection>,
) -> Response {
    let Ok(Path(id)) = id else { return reply_error(QErr::NotFound) };
    run(app, slot, format!("node={id}"), MAX_REPLY, None, move |a| query::node_detail(a, &g, id)).await
}

pub async fn resources(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    p: P,
) -> Response {
    let p = take!(p);
    if !g.scopes.has(Scope::Resource) {
        return reply_error(QErr::Scope(Scope::Resource));
    }
    let (range, page) =
        match (query::range(p.range.as_deref(), "30d"), Page::new(p.limit, p.cursor.as_deref(), 50, 200)) {
            (Ok(r), Ok(pg)) => (r, pg),
            (Err(e), _) | (_, Err(e)) => return reply_error(e),
        };
    let args = describe(&p);
    let h = g.clone();
    run(app, slot, args, MAX_REPLY, Some(&h), move |a| query::resources(a, &g, range, p.node, false, page))
        .await
}

pub async fn node_resources(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    id: Result<Path<i64>, axum::extract::rejection::PathRejection>,
    p: P,
) -> Response {
    let Ok(Path(id)) = id else { return reply_error(QErr::NotFound) };
    let p = take!(p);
    if !g.scopes.has(Scope::Resource) {
        return reply_error(QErr::Scope(Scope::Resource));
    }
    let range = match query::range(p.range.as_deref(), "30d") {
        Ok(r) => r,
        Err(e) => return reply_error(e),
    };
    let heat = p.heatmap.unwrap_or(true);
    let h = g.clone();
    run(app, slot, format!("node={id} {}", describe(&p)), MAX_REPLY, Some(&h), move |a| {
        query::resources(a, &g, range, Some(id), heat, Page { limit: 1, offset: 0 })
    })
    .await
}

pub async fn network_targets(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
) -> Response {
    run(app, slot, String::new(), MAX_REPLY, None, move |a| query::network_targets(a, &g)).await
}

pub async fn network(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    p: P,
) -> Response {
    let p = take!(p);
    if !g.scopes.has(Scope::Network) {
        return reply_error(QErr::Scope(Scope::Network));
    }
    let range = match query::range(p.range.as_deref(), "7d") {
        Ok(r) => r,
        Err(e) => return reply_error(e),
    };
    let page = match Page::new(p.limit, p.cursor.as_deref(), 50, 200) {
        Ok(pg) => pg,
        Err(e) => return reply_error(e),
    };
    let args = describe(&p);
    let h = g.clone();
    let history = p.target.is_some().then_some(&h);
    run(app, slot, args, MAX_REPLY, history, move |a| query::network(a, &g, range, p.target, p.node, page))
        .await
}

pub async fn node_network(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    id: Result<Path<i64>, axum::extract::rejection::PathRejection>,
    p: P,
) -> Response {
    let Ok(Path(id)) = id else { return reply_error(QErr::NotFound) };
    let p = take!(p);
    if !g.scopes.has(Scope::Network) {
        return reply_error(QErr::Scope(Scope::Network));
    }
    let Some(target) = p.target else { return reply_error(QErr::Bad("target is required")) };
    let range = match query::range(p.range.as_deref(), "7d") {
        Ok(r) => r,
        Err(e) => return reply_error(e),
    };
    let h = g.clone();
    run(app, slot, format!("node={id} {}", describe(&p)), MAX_REPLY, Some(&h), move |a| {
        query::network(a, &g, range, Some(target), Some(id), Page { limit: 1, offset: 0 })
    })
    .await
}

pub async fn exposure(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    p: P,
) -> Response {
    let p = take!(p);
    let args = describe(&p);
    run(app, slot, args, MAX_REPLY, None, move |a| query::exposure(a, &g, p.node, false, 7, 0)).await
}

pub async fn node_exposure(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    id: Result<Path<i64>, axum::extract::rejection::PathRejection>,
) -> Response {
    let Ok(Path(id)) = id else { return reply_error(QErr::NotFound) };
    run(app, slot, format!("node={id}"), MAX_REPLY, None, move |a| {
        query::exposure(a, &g, Some(id), true, 7, 100)
    })
    .await
}

pub async fn exposure_changes(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    p: P,
) -> Response {
    let p = take!(p);
    let page = match Page::new(p.limit, p.cursor.as_deref(), 100, 500) {
        Ok(pg) => pg,
        Err(e) => return reply_error(e),
    };
    let args = describe(&p);
    run(app, slot, args, MAX_REPLY, None, move |a| {
        query::exposure_changes(a, &g, p.node, p.since_days.unwrap_or(7), page)
    })
    .await
}

pub async fn services(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    p: P,
) -> Response {
    let p = take!(p);
    let args = describe(&p);
    run(app, slot, args, MAX_REPLY, None, move |a| query::services(a, &g, p.node)).await
}

pub async fn assets(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    p: P,
) -> Response {
    let p = take!(p);
    let args = describe(&p);
    run(app, slot, args, MAX_REPLY, None, move |a| query::assets(a, &g, p.node)).await
}

pub async fn inspection(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    p: P,
) -> Response {
    let p = take!(p);
    let days = p.days.unwrap_or(7);
    run(app, slot, format!("days={days}"), MAX_REPLY, None, move |a| query::inspection(a, &g, days)).await
}

pub async fn versions(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
) -> Response {
    run(app, slot, String::new(), MAX_REPLY, None, move |a| query::versions(a, &g)).await
}

pub fn sections_of(raw: Option<&str>) -> Result<Vec<String>, QErr> {
    let list: Vec<String> = match raw {
        None | Some("") => query::SECTIONS.iter().map(|s| (*s).to_owned()).collect(),
        Some(s) => s.split(',').map(|x| x.trim().to_owned()).collect(),
    };
    if list.is_empty()
        || list.len() > query::SECTIONS.len()
        || list.iter().any(|s| !query::SECTIONS.contains(&s.as_str()))
    {
        return Err(QErr::Bad("unknown section"));
    }
    Ok(list)
}

pub async fn export(
    State(app): State<Shared>,
    Extension(g): Extension<Grant>,
    Extension(slot): Extension<NoteSlot>,
    p: P,
) -> Response {
    let p = take!(p);
    let (sections, range) =
        match (sections_of(p.sections.as_deref()), query::range(p.range.as_deref(), "30d")) {
            (Ok(s), Ok(r)) => (s, r),
            (Err(e), _) | (_, Err(e)) => return reply_error(e),
        };
    let h = g.clone();
    run(app, slot, format!("range={range} sections={}", sections.join(",")), MAX_EXPORT, Some(&h), move |a| {
        query::export(a, &g, &sections, range)
    })
    .await
}

pub async fn openapi(Extension(slot): Extension<NoteSlot>) -> Response {
    note(&slot, |n| n.op = "/openapi.json".into());
    ([(header::CONTENT_TYPE, "application/json")], OPENAPI).into_response()
}
