//! Enhanced fork: recovery projects and the payments received for them. See
//! `custom/ASSETS.md` §13.
//!
//! A node can be partly paid for by others: a friend renting a share, a
//! forwarding customer. Each such arrangement is a *project* with its own
//! amount, currency, interval and next due date. When money arrives the
//! administrator confirms it (已收款), which records a *payment* and advances
//! the due date by exactly the date they confirm. Nothing here marks anything
//! paid, advances an unpaid period or forgets an overdue one by itself: a due
//! date moves only by a confirmation or an edit.
//!
//! Three things are kept apart throughout:
//! - **expected** recurring recovery: amount ÷ months of every active project,
//!   a normalised figure computed by the panel (`lib/assets.ts`);
//! - **outstanding**: a due date that has passed without a confirmation;
//! - **received**: the payment records, as confirmed, in the currency received.
//!
//! Storage: two `setting` rows per node, `asset:recv:<id>` with its projects
//! and `asset:pay:<id>` with its payments, written together in one
//! transaction. Apart so that the asset list, which needs every node's
//! projects, never parses payment histories. Both are kept out of the node's main record
//! (`asset:node:<id>`) so that the main record stays exactly what custom.3
//! reads: rolled back, custom.3 shows the node's purposes and notes, ignores
//! the projects, and a save there cannot erase them. Admin-only like every
//! asset route; never in `NodeView`.

use std::collections::{BTreeMap, HashSet};

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tracing::{info, warn};

use crate::api::{answer, fail, Admin};
use crate::assets::{self, amount, currency, text, Asset};
use crate::notify::Note;
use crate::{App, Shared};

/// The `setting` key of node `id`'s book is this followed by the id.
pub const PREFIX: &str = "asset:recv:";
/// The `setting` key of node `id`'s payments.
pub const PAY_PREFIX: &str = "asset:pay:";

const MAX_PROJECTS: usize = 20;
/// A monthly project confirmed for 80 years. Far beyond any VPS; it bounds the
/// row (about 300 bytes a payment) so one node cannot grow without limit.
const MAX_PAYMENTS: usize = 1_000;
const MAX_NAME: usize = 40;
const MAX_COUNTERPARTY: usize = 40;
const MAX_NOTES: usize = 500;
const MAX_PAYMENT_NOTE: usize = 200;
const MAX_LEAD: u16 = 90;
/// Days ahead a project is listed when it sets no lead time of its own.
pub const DEFAULT_LEAD: i64 = 7;
pub const LEAD_KEY: &str = "asset_recv_lead";
pub const NOTIFY_KEY: &str = "asset_recv_notify";
const SENT_KEY: &str = "asset_recv_sent";
/// Projects named in one daily summary before the rest are only counted, for
/// the same message limits as the hub's other digests.
const LISTED: usize = 20;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Book {
    /// Raised by every write, so an editor holding an older copy is refused
    /// rather than putting back a due date a confirmation has since moved.
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub projects: Vec<Project>,
    /// Stored in the node's `asset:pay:` row, not with the projects.
    #[serde(default)]
    pub payments: Vec<Payment>,
}

/// What the `asset:pay:` row holds.
#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Ledger {
    #[serde(default)]
    payments: Vec<Payment>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Active,
    Paused,
    Ended,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// Assigned by the hub when a new project arrives with none.
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub counterparty: String,
    pub amount: f64,
    pub currency: String,
    /// `monthly`, `quarterly`, `semiannual`, `yearly` or `<n>m` (1–120).
    pub cycle: String,
    /// The next payment's due date, YYYY-MM-DD. None: 需配置, never invented.
    #[serde(default)]
    pub due: Option<String>,
    /// The day of the month due dates fall on, kept by the hub so that a
    /// project due on the 31st returns to the 31st after February. The panel
    /// reads it to step due dates; what it sends is ignored.
    #[serde(default)]
    pub anchor: Option<u8>,
    /// Days ahead of the due date the project is listed; None follows the
    /// hub-wide setting.
    #[serde(default)]
    pub lead: Option<u16>,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub notes: String,
    /// The latest payment date recorded for it, kept by the hub so the list
    /// need not read the payments. What the panel sends is ignored.
    #[serde(default)]
    pub last_paid: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Payment {
    pub id: String,
    pub project: String,
    /// The project's name when confirmed, so the record still reads after the
    /// project is renamed or removed.
    pub project_name: String,
    /// What actually arrived, which can differ from the project's amount.
    pub amount: f64,
    pub currency: String,
    pub paid_on: String,
    /// The billing period this payment settles.
    pub period_from: String,
    pub period_to: String,
    /// The project's due date and anchor before and after the confirmation,
    /// so an undo can put them back exactly.
    pub due_before: String,
    #[serde(default)]
    pub anchor_before: Option<u8>,
    pub due_after: String,
    #[serde(default)]
    pub note: String,
    /// The panel's key for this confirmation: a repeat of the same request
    /// (a double click, a retried call) finds it and records nothing more.
    pub request: String,
    pub recorded_at: i64,
    #[serde(default)]
    pub edited_at: Option<i64>,
}

fn new_id(kind: &str) -> String {
    format!("{kind}_{:016x}", rand::random::<u64>())
}

fn date(value: &str, field: &str) -> Result<NaiveDate, String> {
    let d = NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").map_err(|_| format!("{field}格式不对"))?;
    // The range node.expires_at accepts; beyond it is a typing slip.
    if !(2000..=2200).contains(&d.year()) {
        return Err(format!("{field}超出范围"));
    }
    Ok(d)
}

/// Months in a project's interval, as `cycleMonths` in `lib/format.ts` reads
/// the same spellings. Recovery has no one-off or multi-year plans.
pub fn cycle_months(cycle: &str) -> Option<u32> {
    match cycle {
        "monthly" => Some(1),
        "quarterly" => Some(3),
        "semiannual" => Some(6),
        "yearly" => Some(12),
        _ => cycle
            .strip_suffix('m')
            .filter(|n| !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|n| n.parse().ok())
            .filter(|n| (1..=120).contains(n)),
    }
}

fn is_month_end(d: NaiveDate) -> bool {
    d.succ_opt().is_none_or(|next| next.month() != d.month())
}

/// The day due dates keep after `due` replaces a date with `anchor`: kept
/// while the new date is that day or clamped to a shorter month's end
/// (31 → Feb 28/29), otherwise the new date's own day.
pub fn next_anchor(anchor: Option<u8>, due: NaiveDate) -> u8 {
    let day = due.day() as u8;
    match anchor {
        Some(a) if day == a || (day < a && is_month_end(due)) => a,
        _ => day,
    }
}

/// `due` plus `months`, on the `anchor` day or the month's last day when it
/// is shorter: 01-31 → 02-28 (02-29 in a leap year) → 03-31. The panel's
/// `stepDue` does the stepping; this is the same rule, kept to test the hub's
/// anchor bookkeeping against it. The inspection reports step with it to
/// count outstanding periods.
pub fn step(due: NaiveDate, months: u32, anchor: u8) -> NaiveDate {
    let first = due.with_day(1).expect("day 1") + chrono::Months::new(months);
    let last = (first + chrono::Months::new(1)).pred_opt().expect("a day before").day();
    first.with_day(u32::from(anchor).min(last)).expect("a day in the month")
}

/// Normalises a project list as the editor sends it against what is stored:
/// ids kept or issued, anchors maintained, duplicates and bad values refused.
fn validate_projects(mut projects: Vec<Project>, stored: &[Project]) -> Result<Vec<Project>, String> {
    if projects.len() > MAX_PROJECTS {
        return Err(format!("回血项目最多 {MAX_PROJECTS} 个"));
    }
    let mut seen = HashSet::new();
    for p in &mut projects {
        p.id = p.id.trim().to_owned();
        if p.id.is_empty() {
            p.id = new_id("p");
        } else if !(p.id.len() <= 40
            && p.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
        {
            return Err("回血项目的编号不对，请刷新页面".into());
        }
        if !seen.insert(p.id.clone()) {
            return Err("回血项目的编号重复，请刷新页面".into());
        }
        text(&mut p.name, MAX_NAME, false, "项目名称")?;
        if p.name.is_empty() {
            return Err("回血项目要有名称".into());
        }
        text(&mut p.counterparty, MAX_COUNTERPARTY, false, "对方昵称")?;
        text(&mut p.notes, MAX_NOTES, true, "项目备注")?;
        p.amount = amount(p.amount, "回血金额")?;
        currency(&mut p.currency, "回血货币")?;
        if cycle_months(&p.cycle).is_none() {
            return Err("收款周期只能是月、季、半年、年，或 1–120 个月".into());
        }
        if p.lead.is_some_and(|l| l > MAX_LEAD) {
            return Err(format!("提前提醒最多 {MAX_LEAD} 天"));
        }
        let old = stored.iter().find(|s| s.id == p.id);
        p.last_paid = old.and_then(|o| o.last_paid.clone());
        match p.due.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            None => {
                p.due = None;
                p.anchor = None;
            }
            Some(due) => {
                let d = date(due, "下次收款日")?;
                p.due = Some(d.to_string());
                p.anchor = Some(match old {
                    Some(o) if o.due == p.due => o.anchor.unwrap_or(d.day() as u8),
                    Some(o) => next_anchor(o.anchor, d),
                    None => d.day() as u8,
                });
            }
        }
    }
    Ok(projects)
}

/// A confirmation of money received, as the 已收款 dialog sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirm {
    pub request: String,
    /// The due date the dialog was opened on. Another tab confirming first has
    /// moved it, and this one is refused rather than settling a second period.
    pub expect_due: String,
    pub amount: f64,
    pub currency: String,
    pub paid_on: String,
    pub period_from: String,
    pub period_to: String,
    pub next_due: String,
    #[serde(default)]
    pub note: String,
}

/// A correction of a recorded payment. The due date is not part of it: that
/// moved with the confirmation and moves back only by undoing it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correct {
    pub amount: f64,
    pub currency: String,
    pub paid_on: String,
    pub period_from: String,
    pub period_to: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug)]
pub enum Refusal {
    Invalid(String),
    Conflict(String),
    Missing(String),
    /// The node itself is gone.
    NoNode,
    Failed(anyhow::Error),
}

impl Refusal {
    fn respond(self) -> Response {
        match self {
            Refusal::Invalid(m) => answer(StatusCode::BAD_REQUEST, m),
            Refusal::Conflict(m) => answer(StatusCode::CONFLICT, m),
            Refusal::Missing(m) => answer(StatusCode::NOT_FOUND, m),
            Refusal::NoNode => missing_node(),
            Refusal::Failed(e) => fail(e),
        }
    }
}

impl From<String> for Refusal {
    fn from(m: String) -> Self {
        Refusal::Invalid(m)
    }
}

fn period(from: &str, to: &str) -> Result<(String, String), String> {
    let (f, t) = (date(from, "结算周期开始")?, date(to, "结算周期结束")?);
    if f > t {
        return Err("结算周期的开始不能晚于结束".into());
    }
    Ok((f.to_string(), t.to_string()))
}

/// Records a confirmation in `book`. Returns the payment and whether it was a
/// repeat of one already recorded.
pub fn confirm(
    book: &mut Book,
    pid: &str,
    c: Confirm,
    today: NaiveDate,
    now: i64,
) -> Result<(Payment, bool), Refusal> {
    let request = c.request.trim();
    if !(8..=64).contains(&request.len())
        || !request.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Refusal::Invalid("请求编号不对，请刷新页面".into()));
    }
    if let Some(done) = book.payments.iter().find(|p| p.request == request) {
        return Ok((done.clone(), true));
    }
    if book.payments.len() >= MAX_PAYMENTS {
        return Err(Refusal::Invalid(format!("这台节点的收款记录已达 {MAX_PAYMENTS} 条上限")));
    }
    let project = book
        .projects
        .iter_mut()
        .find(|p| p.id == pid)
        .ok_or_else(|| Refusal::Missing("回血项目不存在，可能已被删除".into()))?;
    if project.status == Status::Ended {
        return Err(Refusal::Invalid("项目已结束，不能再确认收款".into()));
    }
    let Some(due) = project.due.clone() else {
        return Err(Refusal::Invalid("先在节点的「资产」里设置下次收款日".into()));
    };
    if due != c.expect_due.trim() {
        return Err(Refusal::Conflict(format!("这一期已在别处处理，下次收款日现在是 {due}，请刷新后再确认")));
    }
    let amount = amount(c.amount, "实收金额")?;
    let mut code = c.currency;
    currency(&mut code, "实收货币")?;
    let paid = date(&c.paid_on, "收款日期")?;
    if paid > today + chrono::Days::new(1) {
        return Err(Refusal::Invalid("收款日期不能晚于今天".into()));
    }
    let (period_from, period_to) = period(&c.period_from, &c.period_to)?;
    let next = date(&c.next_due, "下次收款日")?;
    let due_date = date(&due, "当前收款日")?;
    if next <= due_date {
        return Err(Refusal::Invalid("确认收款后，下次收款日要晚于本期收款日".into()));
    }
    let mut note = c.note;
    text(&mut note, MAX_PAYMENT_NOTE, false, "收款备注")?;
    let payment = Payment {
        id: new_id("pay"),
        project: project.id.clone(),
        project_name: project.name.clone(),
        amount,
        currency: code,
        paid_on: paid.to_string(),
        period_from,
        period_to,
        due_before: due,
        anchor_before: project.anchor,
        due_after: next.to_string(),
        note,
        request: request.to_owned(),
        recorded_at: now,
        edited_at: None,
    };
    project.anchor = Some(next_anchor(project.anchor, next));
    project.due = Some(next.to_string());
    book.payments.push(payment.clone());
    book.version += 1;
    Ok((payment, false))
}

/// Removes payment `pay`. The project's due date goes back to what it was
/// before the confirmation only when nothing has moved it since: this is the
/// project's latest payment and the due date is still the one it set. Any other
/// payment can be removed only with `keep_due`, which leaves the due date alone.
pub fn undo(book: &mut Book, pay: &str, keep_due: bool) -> Result<Payment, Refusal> {
    let at = book
        .payments
        .iter()
        .position(|p| p.id == pay)
        .ok_or_else(|| Refusal::Missing("收款记录不存在，可能已被撤销".into()))?;
    let payment = book.payments[at].clone();
    let latest = !book.payments[at + 1..].iter().any(|p| p.project == payment.project);
    let project = book.projects.iter_mut().find(|p| p.id == payment.project);
    let restorable = latest && project.as_ref().is_some_and(|p| p.due.as_deref() == Some(&payment.due_after));
    if !keep_due && !restorable {
        return Err(Refusal::Conflict(
            "这条记录之后收款日已经变过，撤销它无法安全恢复收款日。可以只删除这条记录，收款日保持不变".into(),
        ));
    }
    if !keep_due {
        if let Some(p) = project {
            p.due = Some(payment.due_before.clone());
            p.anchor = payment.anchor_before;
        }
    }
    book.payments.remove(at);
    book.version += 1;
    Ok(payment)
}

pub fn correct(
    book: &mut Book,
    pay: &str,
    c: Correct,
    today: NaiveDate,
    now: i64,
) -> Result<Payment, Refusal> {
    let payment = book
        .payments
        .iter_mut()
        .find(|p| p.id == pay)
        .ok_or_else(|| Refusal::Missing("收款记录不存在，可能已被撤销".into()))?;
    let amount = amount(c.amount, "实收金额")?;
    let mut code = c.currency;
    currency(&mut code, "实收货币")?;
    let paid = date(&c.paid_on, "收款日期")?;
    if paid > today + chrono::Days::new(1) {
        return Err(Refusal::Invalid("收款日期不能晚于今天".into()));
    }
    let (from, to) = period(&c.period_from, &c.period_to)?;
    let mut note = c.note;
    text(&mut note, MAX_PAYMENT_NOTE, false, "收款备注")?;
    payment.amount = amount;
    payment.currency = code;
    payment.paid_on = paid.to_string();
    payment.period_from = from;
    payment.period_to = to;
    payment.note = note;
    payment.edited_at = Some(now);
    let out = payment.clone();
    book.version += 1;
    Ok(out)
}

/// Parses a stored row; an unreadable one reads as empty with a warning, its
/// content unlogged, as an unreadable asset record does.
fn parse<T: Default + for<'de> Deserialize<'de>>(id: i64, raw: &str) -> T {
    serde_json::from_str(raw).unwrap_or_else(|_| {
        warn!("recovery row of node {id} is unreadable; shown as empty");
        T::default()
    })
}

/// A node's book from its two rows, `[projects, payments]`.
fn load(id: i64, rows: &[Option<String>]) -> Book {
    let mut book: Book = rows[0].as_deref().map(|raw| parse(id, raw)).unwrap_or_default();
    let ledger: Ledger = rows[1].as_deref().map(|raw| parse(id, raw)).unwrap_or_default();
    book.payments = ledger.payments;
    book
}

/// The two rows for `book`, each project's `last_paid` brought up to date.
fn store(book: &mut Book, rows: &mut [Option<String>]) {
    for p in &mut book.projects {
        p.last_paid = book.payments.iter().filter(|x| x.project == p.id).map(|x| x.paid_on.clone()).max();
    }
    let projects = json!({ "version": book.version, "projects": book.projects });
    rows[0] = Some(projects.to_string());
    rows[1] = (!book.payments.is_empty() || rows[1].is_some())
        .then(|| json!({ "payments": book.payments }).to_string());
}

/// Every node's book, for the asset list. Free text (project notes, payment
/// notes) and the payment history stay with the editor; the list carries what
/// the table, the overview and the reminders need.
pub fn listed(app: &App) -> anyhow::Result<BTreeMap<String, serde_json::Value>> {
    let rows = app.db.node_records(PREFIX)?;
    Ok(rows
        .iter()
        .map(|(id, raw)| {
            let book: Book = parse(*id, raw);
            let projects: Vec<_> = book
                .projects
                .iter()
                .map(|p| {
                    let last = &p.last_paid;
                    json!({
                        "id": p.id, "name": p.name, "counterparty": p.counterparty, "amount": p.amount,
                        "currency": p.currency, "cycle": p.cycle, "due": p.due, "anchor": p.anchor,
                        "lead": p.lead, "status": p.status, "notes": !p.notes.is_empty(), "last_paid": last,
                    })
                })
                .collect();
            (id.to_string(), json!({ "version": book.version, "projects": projects }))
        })
        .collect())
}

/// Enhanced fork, for the inspection reports: every node's book with its
/// payments, by node id.
pub(crate) fn books(app: &App) -> anyhow::Result<BTreeMap<i64, Book>> {
    let mut out: BTreeMap<i64, Book> = BTreeMap::new();
    for (id, raw) in app.db.node_records(PREFIX)? {
        out.insert(id, parse(id, &raw));
    }
    for (id, raw) in app.db.node_records(PAY_PREFIX)? {
        out.entry(id).or_default().payments = parse::<Ledger>(id, &raw).payments;
    }
    Ok(out)
}

/// Due dates of `p` before `today`, the one stored included: periods owed.
pub(crate) fn overdue_periods(p: &Project, today: NaiveDate) -> u32 {
    let (Some(due), Some(months)) =
        (p.due.as_deref().and_then(|d| d.parse::<NaiveDate>().ok()), cycle_months(&p.cycle))
    else {
        return 0;
    };
    let anchor = p.anchor.unwrap_or(due.day() as u8);
    let (mut d, mut n) = (due, 0);
    while d < today && n < 1_200 {
        n += 1;
        d = step(d, months, anchor);
    }
    n
}

fn missing_node() -> Response {
    answer(StatusCode::NOT_FOUND, "节点不存在，可能已被删除")
}

/// Edits node `id`'s book under the writer lock. `edit` sees the stored book
/// and leaves it unwritten by returning a refusal.
fn edit<T>(app: &App, id: i64, edit: impl FnOnce(&mut Book) -> Result<T, Refusal>) -> Result<T, Refusal> {
    let done = app.db.edit_node_records(id, &[PREFIX, PAY_PREFIX], |rows| {
        let mut book = load(id, rows);
        let out = edit(&mut book)?;
        store(&mut book, rows);
        Ok(out)
    });
    match done {
        Ok(Some(out)) => out,
        Ok(None) => Err(Refusal::NoNode),
        Err(e) => Err(Refusal::Failed(e)),
    }
}

fn today(app: &App) -> NaiveDate {
    app.db.hub_zone().date(Utc::now())
}

/// `GET /api/assets/{id}/recovery`: the whole book, notes and history included.
pub async fn book(_: Admin, State(app): State<Shared>, Path(id): Path<i64>) -> Response {
    match app.db.node(id) {
        Ok(Some(_)) => {}
        Ok(None) => return missing_node(),
        Err(e) => return fail(e),
    }
    let rows = [app.db.lookup(&format!("{PREFIX}{id}")), app.db.lookup(&format!("{PAY_PREFIX}{id}"))];
    match rows {
        [Ok(a), Ok(b)] => Json(json!({ "book": load(id, &[a, b]) })).into_response(),
        [Err(e), _] | [_, Err(e)] => fail(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Projects {
    pub version: u64,
    pub projects: Vec<Project>,
}

/// `PUT /api/assets/{id}/recovery`: replaces the project list. Payments stay,
/// including those of a project removed here: their records name it.
pub async fn save(
    _: Admin,
    State(app): State<Shared>,
    Path(id): Path<i64>,
    body: Result<Json<Projects>, JsonRejection>,
) -> Response {
    let Ok(Json(sent)) = body else {
        return answer(StatusCode::BAD_REQUEST, "回血项目数据格式不对");
    };
    let done = edit(&app, id, |book| {
        if sent.version != book.version {
            return Err(Refusal::Conflict("回血项目或收款记录在别处更新了，请关闭后重新打开再修改".into()));
        }
        book.projects = validate_projects(sent.projects, &book.projects)?;
        book.version += 1;
        Ok(book.clone())
    });
    match done {
        Ok(book) => Json(json!({ "ok": true, "book": book })).into_response(),
        Err(r) => r.respond(),
    }
}

/// `POST /api/assets/{id}/recovery/{pid}/payments`: 已收款.
pub async fn receive(
    _: Admin,
    State(app): State<Shared>,
    Path((id, pid)): Path<(i64, String)>,
    body: Result<Json<Confirm>, JsonRejection>,
) -> Response {
    let Ok(Json(c)) = body else { return answer(StatusCode::BAD_REQUEST, "收款数据格式不对") };
    let (today, now) = (today(&app), Utc::now().timestamp());
    match edit(&app, id, |book| confirm(book, &pid, c, today, now)) {
        Ok((payment, repeat)) => {
            Json(json!({ "ok": true, "payment": payment, "repeat": repeat })).into_response()
        }
        Err(r) => r.respond(),
    }
}

#[derive(Deserialize)]
pub struct Undo {
    #[serde(default)]
    keep_due: bool,
}

/// `DELETE /api/assets/{id}/recovery/payments/{pay}`: undoes a confirmation.
pub async fn remove(
    _: Admin,
    State(app): State<Shared>,
    Path((id, pay)): Path<(i64, String)>,
    Query(q): Query<Undo>,
) -> Response {
    match edit(&app, id, |book| undo(book, &pay, q.keep_due)) {
        Ok(payment) => Json(json!({ "ok": true, "payment": payment })).into_response(),
        Err(r) => r.respond(),
    }
}

/// `PUT /api/assets/{id}/recovery/payments/{pay}`: corrects a recorded payment.
pub async fn amend(
    _: Admin,
    State(app): State<Shared>,
    Path((id, pay)): Path<(i64, String)>,
    body: Result<Json<Correct>, JsonRejection>,
) -> Response {
    let Ok(Json(c)) = body else { return answer(StatusCode::BAD_REQUEST, "收款数据格式不对") };
    let (today, now) = (today(&app), Utc::now().timestamp());
    match edit(&app, id, |book| correct(book, &pay, c, today, now)) {
        Ok(payment) => Json(json!({ "ok": true, "payment": payment })).into_response(),
        Err(r) => r.respond(),
    }
}

#[derive(Deserialize)]
pub struct Range {
    from: String,
    to: String,
}

/// `GET /api/assets/payments?from=&to=`: payments received between two dates
/// on every node, for the cash-flow calendar. At most about a year at a time.
pub async fn received(_: Admin, State(app): State<Shared>, Query(r): Query<Range>) -> Response {
    let (Ok(from), Ok(to)) = (date(&r.from, "开始日期"), date(&r.to, "结束日期")) else {
        return answer(StatusCode::BAD_REQUEST, "日期格式不对");
    };
    if from > to || (to - from).num_days() > 400 {
        return answer(StatusCode::BAD_REQUEST, "一次最多查询 400 天");
    }
    let rows = match app.db.node_records(PAY_PREFIX) {
        Ok(rows) => rows,
        Err(e) => return fail(e),
    };
    let (from, to) = (from.to_string(), to.to_string());
    let mut out = Vec::new();
    for (id, raw) in &rows {
        for p in parse::<Ledger>(*id, raw).payments {
            if p.paid_on >= from && p.paid_on <= to {
                out.push(json!({
                    "node": id, "id": p.id, "project": p.project, "project_name": p.project_name,
                    "amount": p.amount, "currency": p.currency, "paid_on": p.paid_on,
                    "period_from": p.period_from, "period_to": p.period_to,
                }));
            }
        }
    }
    Json(json!({ "payments": out })).into_response()
}

/// Called once a node is deleted, with its asset record.
pub fn forget(app: &App, id: i64) {
    for prefix in [PREFIX, PAY_PREFIX] {
        if let Err(e) = app.db.drop_node_record(prefix, id) {
            warn!("dropping the recovery records of deleted node {id} failed: {e:#}");
        }
    }
}

/// Phase 7 kept one recovery in the node's record. Each such record is
/// rewritten without it and the recovery appended to the node's book as a
/// project, both in one transaction, so a crash between them cannot lose or
/// duplicate it, and a second run finds nothing left to move. No due date
/// and no payment are invented: the project is 需配置 until one is set.
/// Called at startup and on every housekeeping pass: a record written by
/// custom.3 during a rollback is picked up when this build runs again.
pub fn migrate(app: &App) -> anyhow::Result<usize> {
    // Books of nodes deleted by a build that did not know of them.
    app.db.sweep_node_records(PREFIX)?;
    app.db.sweep_node_records(PAY_PREFIX)?;
    let mut moved = 0;
    for (id, raw) in app.db.node_records(assets::PREFIX)? {
        // Cheap test first: almost every pass finds nothing.
        if !raw.contains("\"recovery\"") {
            continue;
        }
        let done = app.db.edit_node_records(id, &[assets::PREFIX, PREFIX], |rows| {
            let Some(mut asset) = rows[0].as_deref().and_then(|r| serde_json::from_str::<Asset>(r).ok())
            else {
                return false;
            };
            let Some(old) = asset.recovery.take() else { return false };
            let mut book: Book = rows[1].as_deref().map(|raw| parse(id, raw)).unwrap_or_default();
            let note = old.note.trim();
            book.projects.push(Project {
                id: new_id("p"),
                name: if note.is_empty() { "回血".into() } else { note.chars().take(MAX_NAME).collect() },
                counterparty: String::new(),
                amount: old.amount,
                currency: old.currency,
                cycle: old.cycle,
                due: None,
                anchor: None,
                lead: None,
                status: if old.enabled { Status::Active } else { Status::Paused },
                notes: note.to_owned(),
                last_paid: None,
            });
            book.version += 1;
            rows[0] = Some(serde_json::to_string(&asset).expect("an asset serializes"));
            rows[1] = Some(json!({ "version": book.version, "projects": book.projects }).to_string());
            true
        })?;
        if done == Some(true) {
            moved += 1;
        }
    }
    if moved > 0 {
        info!("moved the expected recovery of {moved} nodes into recovery projects");
    }
    Ok(moved)
}

/// How a project stands on `today`: days until due (negative when overdue)
/// and whether that is inside its reminder window. None when it is not
/// active or has no due date.
pub(crate) fn standing(p: &Project, today: NaiveDate, default_lead: i64) -> Option<(NaiveDate, i64, bool)> {
    if p.status != Status::Active {
        return None;
    }
    let due = p.due.as_deref()?.parse::<NaiveDate>().ok()?;
    let left = (due - today).num_days();
    let lead = p.lead.map_or(default_lead, i64::from);
    Some((due, left, left <= lead))
}

pub fn lead_days(app: &App) -> i64 {
    app.db
        .get(LEAD_KEY)
        .and_then(|v| v.parse().ok())
        .filter(|d| (0..=i64::from(MAX_LEAD)).contains(d))
        .unwrap_or(DEFAULT_LEAD)
}

/// Once a day from 09:00 in the hub's zone, one summary of the collections due
/// within their reminder window and those overdue, to the administrator's own
/// channels. Nothing goes to a counterparty. The date is stored once sent, so
/// a restart does not repeat it, and not while no channel is configured, as
/// with the expiry digest. A day with nothing due sends nothing.
pub fn digest(app: &App, now: DateTime<impl TimeZone>) -> anyhow::Result<Option<Note>> {
    let now = now.with_timezone(&Utc);
    let local = app.db.hub_zone().local(now);
    let today = local.date_naive();
    if app.db.get(NOTIFY_KEY).as_deref() == Some("off")
        || local.hour() < 9
        || app.db.get(SENT_KEY) == Some(today.to_string())
        || !crate::notify::configured(app)
    {
        return Ok(None);
    }
    let lead = lead_days(app);
    let names: BTreeMap<i64, String> = app.db.nodes()?.into_iter().map(|n| (n.id, n.name)).collect();
    let mut items: Vec<(NaiveDate, i64, String)> = Vec::new();
    let mut unset = 0;
    for (id, raw) in app.db.node_records(PREFIX)? {
        for p in parse::<Book>(id, &raw).projects {
            if p.status == Status::Active && p.due.is_none() {
                unset += 1;
            }
            let Some((due, left, listed)) = standing(&p, today, lead) else { continue };
            if !listed {
                continue;
            }
            let node = names.get(&id).map_or("?", String::as_str);
            let who =
                if p.counterparty.is_empty() { String::new() } else { format!("（{}）", p.counterparty) };
            let when = match left {
                l if l < 0 => format!("已逾期 {} 天", -l),
                0 => "今天".into(),
                l => format!("还剩 {l} 天"),
            };
            items.push((
                due,
                left,
                format!("{node} · {}{who} · {:.2} {} · {due} {when}", p.name, p.amount, p.currency),
            ));
        }
    }
    app.db.set(SENT_KEY, &today.to_string())?;
    if items.is_empty() {
        return Ok(None);
    }
    items.sort();
    let overdue = items.iter().filter(|(_, left, _)| *left < 0).count();
    let mut lines: Vec<String> = items.iter().take(LISTED).map(|(.., line)| line.clone()).collect();
    if items.len() > LISTED {
        lines.push(format!("……另外 {} 项", items.len() - LISTED));
    }
    if unset > 0 {
        lines.push(format!("另有 {unset} 个项目未设置收款日"));
    }
    let title = match (overdue, items.len() - overdue) {
        (0, n) => format!("💰 {n} 项回血即将到期收款"),
        (o, 0) => format!("💰 {o} 项回血已逾期未收"),
        (o, n) => format!("💰 {o} 项回血已逾期未收，{n} 项即将到期"),
    };
    Ok(Some(Note {
        event: "collection",
        node: String::new(),
        title,
        message: lines.join("\n"),
        ..Default::default()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn project(id: &str, due: Option<&str>) -> Project {
        Project {
            id: id.into(),
            name: "出租".into(),
            amount: 10.0,
            currency: "USD".into(),
            cycle: "monthly".into(),
            due: due.map(Into::into),
            anchor: due.map(|x| d(x).day() as u8),
            ..Default::default()
        }
    }

    fn confirming(request: &str, expect: &str, next: &str) -> Confirm {
        Confirm {
            request: request.into(),
            expect_due: expect.into(),
            amount: 10.0,
            currency: "usd".into(),
            paid_on: "2027-01-31".into(),
            period_from: expect.into(),
            period_to: next.into(),
            next_due: next.into(),
            note: String::new(),
        }
    }

    #[test]
    fn steps_keep_the_month_end_and_leap_days() {
        let mut due = d("2027-01-31");
        let mut anchor = 31;
        let mut seen = Vec::new();
        for _ in 0..4 {
            due = step(due, 1, anchor);
            anchor = next_anchor(Some(anchor), due);
            seen.push(due.to_string());
        }
        assert_eq!(
            seen,
            ["2027-02-28", "2027-03-31", "2027-04-30", "2027-05-31"],
            "back to the 31st after February"
        );
        assert_eq!(step(d("2028-01-31"), 1, 31), d("2028-02-29"), "leap year");
        assert_eq!(step(d("2028-02-29"), 12, 29), d("2029-02-28"), "yearly from a leap day");
        assert_eq!(step(d("2029-02-28"), 12, 29), d("2030-02-28"));
        assert_eq!(step(d("2031-02-28"), 12, 29), d("2032-02-29"), "a leap year again");
        assert_eq!(step(d("2027-11-30"), 3, 30), d("2028-02-29"));
        assert_eq!(step(d("2027-12-15"), 1, 15), d("2028-01-15"), "across the year");
        // An admin moving the date to the 15th re-anchors; moving to a clamped end keeps it.
        assert_eq!(next_anchor(Some(31), d("2027-06-15")), 15);
        assert_eq!(next_anchor(Some(31), d("2027-06-30")), 31);
        assert_eq!(next_anchor(Some(30), d("2027-06-29")), 29);
    }

    #[test]
    fn cycles_follow_the_node_spellings() {
        for (c, m) in
            [("monthly", 1), ("quarterly", 3), ("semiannual", 6), ("yearly", 12), ("2m", 2), ("120m", 120)]
        {
            assert_eq!(cycle_months(c), Some(m), "{c}");
        }
        for bad in ["once", "biennial", "0m", "121m", "05m", "m", "1.5m", ""] {
            assert_eq!(cycle_months(bad), None, "{bad}");
        }
    }

    #[test]
    fn projects_get_ids_anchors_and_bounds() {
        let sent = vec![Project { id: String::new(), ..project("", Some("2027-01-31")) }];
        let saved = validate_projects(sent, &[]).unwrap();
        assert!(saved[0].id.starts_with("p_"));
        assert_eq!(saved[0].anchor, Some(31));
        // The panel's anchor is ignored; an unchanged due keeps the stored one.
        let mut again = saved.clone();
        again[0].anchor = Some(3);
        assert_eq!(validate_projects(again, &saved).unwrap()[0].anchor, Some(31));
        let mut moved = saved.clone();
        moved[0].due = Some("2027-02-28".into());
        assert_eq!(validate_projects(moved, &saved).unwrap()[0].anchor, Some(31), "clamped end keeps it");
        let mut unset = saved.clone();
        unset[0].due = Some(" ".into());
        let unset = validate_projects(unset, &saved).unwrap();
        assert_eq!((unset[0].due.clone(), unset[0].anchor), (None, None), "需配置");

        let bad = |f: fn(&mut Project)| {
            let mut p = project("p1", None);
            f(&mut p);
            validate_projects(vec![p], &[]).unwrap_err()
        };
        bad(|p| p.name = " ".into());
        bad(|p| p.amount = 0.0);
        bad(|p| p.amount = 1.005);
        bad(|p| p.currency = "US".into());
        bad(|p| p.cycle = "once".into());
        bad(|p| p.lead = Some(91));
        bad(|p| p.due = Some("2027-02-30".into()));
        bad(|p| p.id = "../x".into());
        bad(|p| p.notes = "\u{7}".into());
        assert!(
            validate_projects(vec![project("a", None), project("a", None)], &[]).is_err(),
            "duplicate ids"
        );
        assert!(validate_projects((0..21).map(|i| project(&format!("p{i}"), None)).collect(), &[]).is_err());
        assert!(serde_json::from_str::<Project>(
            r#"{"name":"x","amount":1,"currency":"USD","cycle":"monthly","paid":true}"#
        )
        .is_err());
    }

    #[test]
    fn a_confirmation_records_once_and_advances_by_what_was_confirmed() {
        let mut book = Book { projects: vec![project("p1", Some("2027-01-31"))], ..Default::default() };
        let today = d("2027-02-01");
        let (first, repeat) =
            confirm(&mut book, "p1", confirming("req-00001", "2027-01-31", "2027-02-28"), today, 1).unwrap();
        assert!(!repeat);
        assert_eq!((first.currency.as_str(), first.due_before.as_str()), ("USD", "2027-01-31"));
        assert_eq!(book.projects[0].due.as_deref(), Some("2027-02-28"));
        assert_eq!(book.projects[0].anchor, Some(31), "February's end keeps the 31st");
        // The same request again (a double click, a retry): nothing more is recorded.
        let (again, repeat) =
            confirm(&mut book, "p1", confirming("req-00001", "2027-01-31", "2027-02-28"), today, 2).unwrap();
        assert!(repeat);
        assert_eq!((again.id, book.payments.len()), (first.id.clone(), 1));
        // Another tab, opened on the old due date, with a fresh request: refused.
        let stale = confirm(&mut book, "p1", confirming("req-00002", "2027-01-31", "2027-02-28"), today, 3);
        assert!(matches!(stale, Err(Refusal::Conflict(_))));
        assert_eq!(book.payments.len(), 1);

        let refused = |book: &mut Book, f: fn(&mut Confirm)| {
            let mut c = confirming("req-00009", "2027-02-28", "2027-03-31");
            f(&mut c);
            confirm(book, "p1", c, today, 4).unwrap_err()
        };
        refused(&mut book, |c| c.next_due = "2027-02-28".into());
        refused(&mut book, |c| c.next_due = "2027-02-01".into());
        refused(&mut book, |c| c.paid_on = "2027-02-05".into());
        refused(&mut book, |c| c.amount = -1.0);
        refused(&mut book, |c| c.period_to = "2027-01-01".into());
        refused(&mut book, |c| c.request = "short".into());
        assert_eq!(book.payments.len(), 1, "nothing recorded by a refusal");
        assert!(matches!(
            confirm(&mut book, "nope", confirming("req-00003", "2027-02-28", "2027-03-31"), today, 5),
            Err(Refusal::Missing(_))
        ));
        book.projects[0].status = Status::Ended;
        assert!(
            confirm(&mut book, "p1", confirming("req-00004", "2027-02-28", "2027-03-31"), today, 6).is_err()
        );
        let mut unset = Book { projects: vec![project("p1", None)], ..Default::default() };
        assert!(
            confirm(&mut unset, "p1", confirming("req-00005", "", "2027-03-31"), today, 7).is_err(),
            "需配置 first"
        );
    }

    #[test]
    fn undo_restores_the_due_date_only_when_nothing_moved_it_since() {
        let mut book = Book { projects: vec![project("p1", Some("2027-01-31"))], ..Default::default() };
        let today = d("2027-03-31");
        let (a, _) =
            confirm(&mut book, "p1", confirming("req-0000a", "2027-01-31", "2027-02-28"), today, 1).unwrap();
        let (b, _) =
            confirm(&mut book, "p1", confirming("req-0000b", "2027-02-28", "2027-03-31"), today, 2).unwrap();
        // The older one is not the latest: refused unless the due date is left alone.
        assert!(matches!(undo(&mut book, &a.id, false), Err(Refusal::Conflict(_))));
        // The latest goes back exactly, anchor included.
        undo(&mut book, &b.id, false).unwrap();
        assert_eq!(
            (book.projects[0].due.as_deref(), book.projects[0].anchor),
            (Some("2027-02-28"), Some(31))
        );
        // An admin edit after the confirmation: undo would clobber it.
        book.projects[0].due = Some("2027-03-15".into());
        assert!(matches!(undo(&mut book, &a.id, false), Err(Refusal::Conflict(_))));
        undo(&mut book, &a.id, true).unwrap();
        assert_eq!(book.projects[0].due.as_deref(), Some("2027-03-15"), "kept");
        assert!(book.payments.is_empty());
        assert!(
            matches!(undo(&mut book, &a.id, true), Err(Refusal::Missing(_))),
            "a repeated undo finds nothing"
        );
    }

    #[test]
    fn a_correction_changes_the_record_but_not_the_due_date() {
        let mut book = Book { projects: vec![project("p1", Some("2027-01-31"))], ..Default::default() };
        let today = d("2027-02-10");
        let (p, _) =
            confirm(&mut book, "p1", confirming("req-0000c", "2027-01-31", "2027-02-28"), today, 1).unwrap();
        let fixed = Correct {
            amount: 70.5,
            currency: "cny".into(),
            paid_on: "2027-02-02".into(),
            period_from: "2027-01-31".into(),
            period_to: "2027-02-28".into(),
            note: "按人民币付".into(),
        };
        let out = correct(&mut book, &p.id, fixed, today, 9).unwrap();
        assert_eq!((out.amount, out.currency.as_str(), out.edited_at), (70.5, "CNY", Some(9)));
        assert_eq!(book.projects[0].due.as_deref(), Some("2027-02-28"));
    }

    /// At the limit a confirmation is refused with the reason; nothing is
    /// dropped to make room, and correcting or undoing still works.
    #[test]
    fn a_full_history_refuses_new_payments_and_keeps_every_record() {
        let mut book = Book { projects: vec![project("p1", Some("2027-01-31"))], ..Default::default() };
        book.payments = (0..MAX_PAYMENTS)
            .map(|i| Payment {
                id: format!("pay_{i}"),
                project: "p1".into(),
                request: format!("req-old-{i:05}"),
                ..Default::default()
            })
            .collect();
        let before = book.clone();
        let refused = confirm(
            &mut book,
            "p1",
            confirming("req-at-limit", "2027-01-31", "2027-02-28"),
            d("2027-02-01"),
            1,
        );
        assert!(matches!(&refused, Err(Refusal::Invalid(m)) if m.contains("上限")), "{refused:?}");
        assert_eq!(book, before, "nothing recorded, nothing removed, due date unchanged");
        // A repeat of a recorded request is still recognised at the limit.
        let (again, repeat) =
            confirm(&mut book, "p1", confirming("req-old-00000", "x", "x"), d("2027-02-01"), 2).unwrap();
        assert!(repeat && again.id == "pay_0");
        // Removing one makes room; the rest stay.
        undo(&mut book, "pay_5", true).unwrap();
        assert_eq!(book.payments.len(), MAX_PAYMENTS - 1);
        assert!(confirm(
            &mut book,
            "p1",
            confirming("req-after-01", "2027-01-31", "2027-02-28"),
            d("2027-02-01"),
            3
        )
        .is_ok());
        assert_eq!(book.payments.len(), MAX_PAYMENTS);
        assert_eq!(book.payments[0].id, "pay_0", "the oldest record is still there");
    }

    /// The daily summary is dated in the hub's zone (设置 → 时区), not the
    /// host's: 09:00 there, and "today" for due and overdue there too.
    #[test]
    fn the_summary_follows_the_hub_time_zone() {
        use crate::db::{Db, Node};
        let app = App::for_test(Db::open(":memory:").unwrap());
        let id = app.db.create_node(&Node { name: "hk".into(), ..Default::default() }, "t").unwrap();
        app.db
            .set(
                &format!("{PREFIX}{id}"),
                &json!({"version": 1, "projects": [project("p1", Some("2027-03-02"))]}).to_string(),
            )
            .unwrap();
        app.db.set("notify_webhook_url", "http://127.0.0.1:9/").unwrap();
        app.db.set("timezone", "Asia/Shanghai").unwrap();
        // 2027-03-02 00:30 UTC is 08:30 in Shanghai: not yet.
        assert!(digest(&app, Utc.with_ymd_and_hms(2027, 3, 2, 0, 30, 0).unwrap()).unwrap().is_none());
        // 01:00 UTC is 09:00 in Shanghai, while UTC itself is still 01:00.
        let note = digest(&app, Utc.with_ymd_and_hms(2027, 3, 2, 1, 0, 0).unwrap()).unwrap().unwrap();
        assert!(note.message.contains("2027-03-02 今天"), "{}", note.message);
        assert_eq!(app.db.get(SENT_KEY).as_deref(), Some("2027-03-02"), "the day sent is Shanghai's");
        // 16:30 UTC is already 03-03 00:30 in Shanghai: a new day, before nine.
        assert!(digest(&app, Utc.with_ymd_and_hms(2027, 3, 2, 16, 30, 0).unwrap()).unwrap().is_none());
        let note = digest(&app, Utc.with_ymd_and_hms(2027, 3, 3, 1, 0, 0).unwrap()).unwrap().unwrap();
        assert!(note.message.contains("已逾期 1 天"), "{}", note.message);
    }

    /// The summary goes only where every other alert goes: the channels the
    /// administrator configured. With none, nothing is produced and the day
    /// is not spent.
    #[test]
    fn the_summary_needs_an_administrator_channel() {
        use crate::db::{Db, Node};
        let app = App::for_test(Db::open(":memory:").unwrap());
        let id = app.db.create_node(&Node { name: "hk".into(), ..Default::default() }, "t").unwrap();
        let mut p = project("p1", Some("2027-03-02"));
        p.counterparty = "friend".into();
        app.db.set(&format!("{PREFIX}{id}"), &json!({"version": 1, "projects": [p]}).to_string()).unwrap();
        app.db.set("timezone", "UTC").unwrap();
        let nine = Utc.with_ymd_and_hms(2027, 3, 2, 9, 0, 0).unwrap();
        assert!(digest(&app, nine).unwrap().is_none());
        assert_eq!(app.db.get(SENT_KEY), None);
        app.db.set("notify_telegram_token", "x").unwrap();
        app.db.set("notify_telegram_chat", "1").unwrap();
        let note = digest(&app, nine).unwrap().unwrap();
        assert_eq!(
            (note.event, note.node.as_str()),
            ("collection", ""),
            "no recipient field beyond the channel"
        );
    }

    #[test]
    fn standing_and_lead_times() {
        let today = d("2027-02-10");
        let mut p = project("p1", Some("2027-02-15"));
        assert_eq!(standing(&p, today, 7), Some((d("2027-02-15"), 5, true)));
        p.lead = Some(3);
        assert_eq!(standing(&p, today, 7).map(|s| s.2), Some(false), "its own lead time");
        p.due = Some("2027-02-01".into());
        assert_eq!(standing(&p, today, 7).map(|s| s.1), Some(-9), "overdue stays listed");
        p.status = Status::Paused;
        assert_eq!(standing(&p, today, 7), None);
    }

    /// Through the whole router: migration of a Phase 7 record, who may read
    /// and write, a confirmation clicked twice, an undo, the list, and every
    /// place the data must not appear.
    #[tokio::test]
    async fn projects_and_payments_through_the_router() {
        use crate::auth::{sha256, COOKIE};
        use crate::db::{Db, Node};
        use axum::http::{header, Request};
        use chrono::Local;
        use std::sync::Arc;
        use tower::ServiceExt;

        let dir = std::env::temp_dir().join(format!("monitor-recovery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = Arc::new(crate::App::for_test(Db::open(dir.join("live.db").to_str().unwrap()).unwrap()));
        let node =
            |name: &str| Node { name: name.into(), billing_cycle: "monthly".into(), ..Default::default() };
        let id = app.db.create_node(&node("share-1"), &"a".repeat(64)).unwrap();
        let other = app.db.create_node(&node("share-2"), &"b".repeat(64)).unwrap();
        app.db.create_session(&sha256("s3cret-session"), Utc::now().timestamp() + 3_600).unwrap();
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
        let value = |body: &str| serde_json::from_str::<serde_json::Value>(body).unwrap();

        // A Phase 7 record, as custom.3 stored it, becomes one project needing a due date.
        let legacy = r#"{"purposes":["出租"],"important":false,"intent":"keep","provider":"","free":false,"notes":"",
            "recovery":{"enabled":true,"amount":3,"currency":"USD","cycle":"quarterly","note":"COUNTERPARTY-NOTE"},"services":[]}"#;
        app.db.set(&format!("{}{id}", assets::PREFIX), legacy).unwrap();
        assert_eq!(migrate(&app).unwrap(), 1);
        assert_eq!(migrate(&app).unwrap(), 0, "idempotent");
        let main = app.db.get(&format!("{}{id}", assets::PREFIX)).unwrap();
        assert!(
            !main.contains("recovery") && main.contains("出租"),
            "the main record stays custom.3's shape"
        );
        let (_, body) = send("GET", &format!("/api/assets/{id}/recovery"), "", true).await;
        let book = value(&body)["book"].clone();
        let project = &book["projects"][0];
        assert_eq!((project["amount"].clone(), project["cycle"].clone()), (json!(3.0), json!("quarterly")));
        assert_eq!(
            (project["due"].clone(), project["status"].clone()),
            (json!(null), json!("active")),
            "需配置"
        );
        assert_eq!(book["payments"], json!([]), "no receipts invented");
        let pid = project["id"].as_str().unwrap().to_owned();

        // Anonymous callers are refused everywhere.
        for (method, path) in [
            ("GET", format!("/api/assets/{id}/recovery")),
            ("PUT", format!("/api/assets/{id}/recovery")),
            ("POST", format!("/api/assets/{id}/recovery/{pid}/payments")),
            ("DELETE", format!("/api/assets/{id}/payments/x")),
            ("GET", "/api/assets/payments?from=2026-11-01&to=2026-11-30".into()),
            ("GET", "/api/assets/config".into()),
            ("PUT", "/api/assets/config".into()),
            ("POST", "/api/assets/rates/refresh".into()),
        ] {
            assert_eq!(send(method, &path, "{}", false).await.0, StatusCode::UNAUTHORIZED, "{method} {path}");
        }

        // A due date set, against the version read; a stale version is refused.
        let mut projects = book["projects"].clone();
        projects[0]["due"] = json!("2026-10-31");
        projects[0]["counterparty"] = json!("PRIVATE-FRIEND");
        projects[0]["notes"] = json!("PROJECT-NOTES-PRIVATE");
        let save = json!({"version": book["version"], "projects": projects}).to_string();
        let (status, body) = send("PUT", &format!("/api/assets/{id}/recovery"), &save, true).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(value(&body)["book"]["projects"][0]["anchor"], 31);
        assert_eq!(
            send("PUT", &format!("/api/assets/{id}/recovery"), &save, true).await.0,
            StatusCode::CONFLICT
        );

        // 已收款, clicked twice: one payment, the due date advanced once.
        let paid = json!({"request": "req-router-1", "expect_due": "2026-10-31", "amount": 3, "currency": "USD",
            "paid_on": "2026-11-02", "period_from": "2026-10-31", "period_to": "2027-01-31", "next_due": "2027-01-31"})
        .to_string();
        let path = format!("/api/assets/{id}/recovery/{pid}/payments");
        let (first, second) =
            tokio::join!(send("POST", &path, &paid, true), send("POST", &path, &paid, true));
        assert_eq!((first.0, second.0), (StatusCode::OK, StatusCode::OK));
        let (a, b) = (value(&first.1), value(&second.1));
        assert_eq!(a["payment"]["id"], b["payment"]["id"]);
        assert!(a["repeat"] != b["repeat"], "one recorded, one recognised");
        let (_, body) = send("GET", &format!("/api/assets/{id}/recovery"), "", true).await;
        let book = value(&body)["book"].clone();
        assert_eq!(book["payments"].as_array().unwrap().len(), 1);
        assert_eq!(book["projects"][0]["due"], "2027-01-31");
        let pay = book["payments"][0]["id"].as_str().unwrap().to_owned();
        // A second tab still showing January: refused, not a second period settled.
        let stale = paid.replace("req-router-1", "req-router-2");
        assert_eq!(send("POST", &path, &stale, true).await.0, StatusCode::CONFLICT);

        // The list carries projects without notes; the calendar sees the payment.
        let (_, body) = send("GET", "/api/assets", "", true).await;
        let listed = value(&body);
        let mine = &listed["recovery"][id.to_string()]["projects"][0];
        assert_eq!(
            (mine["due"].clone(), mine["last_paid"].clone()),
            (json!("2027-01-31"), json!("2026-11-02"))
        );
        assert_eq!(mine["notes"], json!(true));
        assert!(!body.contains("PROJECT-NOTES-PRIVATE"), "project notes stay with the editor");
        let (_, body) = send("GET", "/api/assets/payments?from=2026-11-01&to=2026-11-30", "", true).await;
        assert_eq!(value(&body)["payments"][0]["node"], json!(id));
        assert_eq!(
            send("GET", "/api/assets/payments?from=2026-01-01&to=2027-12-31", "", true).await.0,
            StatusCode::BAD_REQUEST
        );

        // Nowhere else: the node lists, settings, a theme's view.
        for (path, admin) in [("/api/nodes", false), ("/api/nodes", true), ("/api/settings", true)] {
            let (status, body) = send("GET", path, "", admin).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            for leak in [
                "PRIVATE-FRIEND",
                "COUNTERPARTY-NOTE",
                "PROJECT-NOTES-PRIVATE",
                "req-router",
                "asset_",
                "\"projects\"",
            ] {
                assert!(!body.contains(leak), "{path} (admin {admin}) carries {leak}");
            }
        }
        // Rate settings are not settings-API keys either way.
        assert_eq!(
            send("PUT", "/api/settings", r#"{"asset_base":"USD"}"#, true).await.0,
            StatusCode::BAD_REQUEST
        );

        // The daily summary: to the admin's channel, overdue first, once a day.
        app.db.set("notify_webhook_url", "https://example.invalid/hook").unwrap();
        let at = |y, m, d, h| Local.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap();
        assert!(digest(&app, at(2027, 1, 20, 9)).unwrap().is_none(), "not yet within seven days");
        assert!(digest(&app, at(2027, 1, 26, 8)).unwrap().is_none(), "not before nine");
        let note = digest(&app, at(2027, 1, 26, 9)).unwrap().unwrap();
        assert_eq!(note.title, "💰 1 项回血即将到期收款");
        assert!(
            note.message
                .contains("share-1 · COUNTERPARTY-NOTE（PRIVATE-FRIEND） · 3.00 USD · 2027-01-31 还剩 5 天"),
            "{}",
            note.message
        );
        assert!(digest(&app, at(2027, 1, 26, 10)).unwrap().is_none(), "once a day");
        let note = digest(&app, at(2027, 2, 3, 9)).unwrap().unwrap();
        assert!(
            note.title.contains("已逾期") && note.message.contains("已逾期 3 天"),
            "overdue is never dropped"
        );
        app.db.set(NOTIFY_KEY, "off").unwrap();
        assert!(digest(&app, at(2027, 2, 4, 9)).unwrap().is_none(), "switched off");

        // Undo puts the due date back; undoing again finds nothing.
        let (status, _) = send("DELETE", &format!("/api/assets/{id}/payments/{pay}"), "", true).await;
        assert_eq!(status, StatusCode::OK);
        let (_, body) = send("GET", &format!("/api/assets/{id}/recovery"), "", true).await;
        assert_eq!(value(&body)["book"]["projects"][0]["due"], "2026-10-31");
        assert_eq!(
            send("DELETE", &format!("/api/assets/{id}/payments/{pay}"), "", true).await.0,
            StatusCode::NOT_FOUND
        );

        // A backup carries the book; deleting the node deletes it; another node's book is untouched.
        app.db.set(&format!("{PREFIX}{other}"), r#"{"version":1,"projects":[]}"#).unwrap();
        let backup = dir.join("backup.db");
        app.db.backup_into(backup.to_str().unwrap()).unwrap();
        let restored = Db::open(dir.join("other.db").to_str().unwrap()).unwrap();
        restored.check_backup(backup.to_str().unwrap()).unwrap();
        restored.restore_from(backup.to_str().unwrap()).unwrap();
        assert_eq!(restored.node_records(PREFIX).unwrap().len(), 2);
        assert_eq!(send("DELETE", &format!("/api/nodes/{id}"), "", true).await.0, StatusCode::OK);
        assert_eq!(app.db.get(&format!("{PREFIX}{id}")), None);
        assert_eq!(app.db.get(&format!("{PAY_PREFIX}{id}")), None, "payments go with the node");
        assert!(app.db.get(&format!("{PREFIX}{other}")).is_some());
        // An orphan left by a build that did not know of books is swept.
        app.db.set(&format!("{PREFIX}4242"), "{}").unwrap();
        migrate(&app).unwrap();
        assert_eq!(app.db.get(&format!("{PREFIX}4242")), None);

        drop(restored);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
