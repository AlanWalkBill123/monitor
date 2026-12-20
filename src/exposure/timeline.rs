//! Enhanced fork (exposure UX v2): one node's change history as the panel
//! reads it, a page at a time, with repetitive low-value changes folded
//! together. Display only: every stored row stays as it is, retention and
//! pruning are unchanged, and each folded entry lists the rows it holds.
//!
//! What folds (`churn`): the same endpoint of the same node appearing again
//! inside the baseline (`returned`), disappearing (`gone`), or appearing on
//! loopback only (`new_loopback`), when it is not required and its notice
//! was not sent or attempted. A DHCP client's UDP 68 coming and going is the
//! typical case. Keys are exact (protocol, canonical address, port), so a
//! wildcard and a loopback binding of one port never fold together, nor do
//! two nodes.
//!
//! What never folds: a new listener outside the baseline, a broadening, a
//! rebinding, a required endpoint's disappearance or return, anything a
//! notice went (or was meant to go) out for, namespace changes, collection
//! switched on or off, and the initial baseline. Administrator edits made in
//! one action (one timestamp, one kind) are shown as one `batch` entry that
//! lists every endpoint it touched.
//!
//! Folding happens within the page read (at most [`MAX_PAGE`] rows), so an
//! endpoint's churn may show as one entry per page; counts say how many rows
//! each entry holds, never more than were read.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::{describe, Change, LOG_PREFIX};
use crate::App;

/// Rows read per page at most.
pub const MAX_PAGE: usize = 1_000;
/// Rows listed inside one folded entry; the count is always complete.
const MAX_MEMBERS: usize = 200;

/// Deliveries that mean a notice was sent or is meant to be: such a change
/// is always shown on its own.
const NOTIFIED: [&str; 7] = ["pending", "sent", "partial", "failed", "uncertain", "retrying", "no_channel"];

const ADMIN: [&str; 4] = ["accepted", "removed", "required", "not_required"];

/// Whether `c` is low-value churn that may be folded with others of its key.
pub fn churn(c: &Change) -> bool {
    !c.key.is_empty()
        && !c.required
        && !NOTIFIED.contains(&c.delivery.as_str())
        && matches!(c.kind.as_str(), "returned" | "gone" | "new_loopback")
}

/// Whether the change row `k` belongs to `node`.
pub fn of_node(k: &str, node: i64) -> bool {
    k[LOG_PREFIX.len()..].split('-').nth(1).is_some_and(|n| n == node.to_string())
}

enum Entry {
    Event(String, Box<Change>),
    Churn { key: String, rows: Vec<(String, Change)> },
    Batch { kind: String, at: i64, rows: Vec<(String, Change)> },
}

fn member(k: &str, c: &Change) -> Value {
    json!({ "key": k, "at": c.at, "kind": c.kind, "endpoint": c.key, "delivery": c.delivery, "text": describe(c) })
}

/// One page of `node`'s history, newest first, starting after `cursor` (the
/// last row key of the previous page). Rows are `(key, value)` newest first.
pub fn page(
    rows: impl Iterator<Item = (String, String)>,
    node: i64,
    cursor: Option<&str>,
    limit: usize,
    fold: bool,
) -> Value {
    let limit = limit.clamp(1, MAX_PAGE);
    let mut entries: Vec<Entry> = Vec::new();
    // Where the open folded entry of each key or batch sits in `entries`.
    let mut churn_at: BTreeMap<String, usize> = BTreeMap::new();
    let mut batch_at: BTreeMap<(String, i64), usize> = BTreeMap::new();
    let mut read = 0usize;
    let mut last = None;
    let mut more = false;
    for (k, raw) in rows {
        if cursor.is_some_and(|c| k.as_str() >= c) || !of_node(&k, node) {
            continue;
        }
        if read == limit {
            more = true;
            break;
        }
        let Ok(c) = serde_json::from_str::<Change>(&raw) else { continue };
        read += 1;
        last = Some(k.clone());
        if fold && churn(&c) {
            if let Some(&i) = churn_at.get(&c.key) {
                if let Entry::Churn { rows, .. } = &mut entries[i] {
                    rows.push((k, c));
                }
                continue;
            }
            churn_at.insert(c.key.clone(), entries.len());
            entries.push(Entry::Churn { key: c.key.clone(), rows: vec![(k, c)] });
            continue;
        }
        if fold && ADMIN.contains(&c.kind.as_str()) {
            let id = (c.kind.clone(), c.at);
            if let Some(&i) = batch_at.get(&id) {
                if let Entry::Batch { rows, .. } = &mut entries[i] {
                    rows.push((k, c));
                }
                continue;
            }
            batch_at.insert(id, entries.len());
            entries.push(Entry::Batch { kind: c.kind.clone(), at: c.at, rows: vec![(k, c)] });
            continue;
        }
        entries.push(Entry::Event(k, Box::new(c)));
    }
    let list: Vec<Value> = entries
        .into_iter()
        .map(|e| match e {
            // A fold of one is shown as the event itself.
            Entry::Churn { rows, .. } | Entry::Batch { rows, .. } if rows.len() == 1 => {
                let (k, c) = rows.into_iter().next().expect("one row");
                json!({ "type": "event", "key": k, "change": c, "text": describe(&c) })
            }
            Entry::Event(k, c) => json!({ "type": "event", "key": k, "change": c, "text": describe(&c) }),
            Entry::Churn { key, rows } => {
                let newest = &rows[0].1;
                let oldest = &rows[rows.len() - 1].1;
                let appeared = rows.iter().filter(|(_, c)| c.kind != "gone").count();
                let mut deliveries: BTreeMap<&str, usize> = BTreeMap::new();
                for (_, c) in &rows {
                    *deliveries.entry(c.delivery.as_str()).or_default() += 1;
                }
                json!({
                    "type": "churn", "endpoint": key, "proto": newest.proto, "addr": newest.addr,
                    "port": newest.port, "class": newest.class, "expected": newest.expected,
                    "first": oldest.at, "last": newest.at, "count": rows.len(),
                    "appeared": appeared, "disappeared": rows.len() - appeared,
                    "deliveries": deliveries,
                    "members": rows.iter().take(MAX_MEMBERS).map(|(k, c)| member(k, c)).collect::<Vec<_>>(),
                })
            }
            Entry::Batch { kind, at, rows } => json!({
                "type": "batch", "kind": kind, "at": at, "count": rows.len(),
                "members": rows.iter().take(MAX_MEMBERS).map(|(k, c)| member(k, c)).collect::<Vec<_>>(),
            }),
        })
        .collect();
    json!({ "entries": list, "read": read, "next_cursor": if more { last } else { None } })
}

/// The page for `node` from the stored history.
pub fn read(app: &App, node: i64, cursor: Option<&str>, limit: usize, fold: bool) -> anyhow::Result<Value> {
    let rows = app.db.prefixed(LOG_PREFIX)?;
    Ok(page(rows.into_iter().rev(), node, cursor, limit, fold))
}
