//! Enhanced fork (Phase 12): AI credentials, what each one grants, and the
//! installation state that makes every restore void them.
//!
//! A credential is a `setting` row `ai:cred:<id>` holding the SHA-256 of its
//! secret, never the secret. The rows are read into an in-memory cache, and
//! every change is written to the database first and the cache rebuilt from
//! it (write-through): a revocation applies to the very next request, with no
//! TTL to wait out.
//!
//! # Restore invalidation (custom/AI.md, "备份与恢复")
//!
//! A backup holds the credential rows. Restoring one must not make a single
//! credential issued before the restore usable again, revoked or not, and
//! re-enabling the integration must not either. Three mechanisms, each enough
//! for the restore paths it covers:
//!
//! 1. **The panel restore** calls [`invalidate`] once the database is
//!    replaced, whatever the restored file holds.
//! 2. **The panel backup** voids every credential in the copy it hands out
//!    ([`scrub_backup`]), so that file restores nothing usable by any path,
//!    a hand copy included.
//! 3. **The state file.** `monitor-ai.state` beside the database holds a
//!    random generation and an epoch, and the `ai_state` row holds the same
//!    pair. The epoch rises with every credential change, written to the file
//!    before the database. At startup a missing file, another generation, or
//!    another epoch voids every credential. A database copied back by hand is
//!    behind the file; the documented volume restore deletes the file. The
//!    file also records the database file's inode and birth time: a volume
//!    restore extracts a new file, so a tar that carried the state file
//!    along is seen too.
//!    Each credential also records the generation it was issued under and is
//!    accepted only under the current one.
//!
//! A voided credential cannot be re-activated: the administrator issues a new
//! one. What no mechanism inside the machine can see is a rollback of the
//! database *and* the file together (a whole-disk or VM snapshot); the
//! 全部作废 button and `--ai-invalidate-all` cover it.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use crate::App;

pub const CRED_PREFIX: &str = "ai:cred:";
pub const STATE_KEY: &str = "ai_state";
/// The file beside the database. Excluded from the volume backup and deleted
/// by the documented volume restore (custom/DEPLOYMENT.md).
pub const STATE_FILE: &str = "monitor-ai.state";
/// At most this many credentials, revoked and voided ones included until
/// deleted.
pub const MAX_CREDENTIALS: usize = 50;
/// The longest a static credential may live (D11).
pub const MAX_DAYS: i64 = 90;
/// `mai_` and 43 base64url characters: 256 bits from the OS generator.
pub const TOKEN_PREFIX: &str = "mai_";
const TOKEN_LEN: usize = 4 + 43;

/// The scopes, by bit. One list for REST, MCP and the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Status = 0,
    Resource,
    Network,
    Exposure,
    Services,
    Assets,
    Inspection,
    Finance,
    Addresses,
    Notes,
}

pub const SCOPES: [(Scope, &str); 10] = [
    (Scope::Status, "monitor.status"),
    (Scope::Resource, "monitor.resource"),
    (Scope::Network, "monitor.network"),
    (Scope::Exposure, "monitor.exposure"),
    (Scope::Services, "monitor.services"),
    (Scope::Assets, "monitor.assets"),
    (Scope::Inspection, "monitor.inspection"),
    (Scope::Finance, "monitor.finance"),
    (Scope::Addresses, "monitor.addresses"),
    (Scope::Notes, "monitor.notes"),
];

impl Scope {
    pub fn name(self) -> &'static str {
        SCOPES.get(self as usize).map_or("", |s| s.1)
    }
}

/// A set of scopes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scopes(u16);

impl Scopes {
    pub fn has(self, s: Scope) -> bool {
        self.0 & (1 << s as u16) != 0
    }

    pub fn with(mut self, s: Scope) -> Self {
        self.0 |= 1 << s as u16;
        self
    }

    /// Unknown names are refused, never ignored: a typo must not read as a
    /// narrower grant than intended, nor a wider one.
    pub fn parse(names: &[String]) -> Option<Scopes> {
        let mut out = Scopes::default();
        for n in names {
            let (s, _) = SCOPES.iter().find(|(_, name)| name == n)?;
            out = out.with(*s);
        }
        Some(out)
    }

    pub fn names(self) -> Vec<&'static str> {
        SCOPES.iter().filter(|(s, _)| self.has(*s)).map(|(_, n)| *n).collect()
    }

    #[cfg(test)]
    pub fn all() -> Scopes {
        SCOPES.iter().fold(Scopes::default(), |acc, (s, _)| acc.with(*s))
    }
}

/// The default profile of a new credential: everything but the three
/// sensitive scopes (D8).
pub const DEFAULT_SCOPES: [&str; 7] = [
    "monitor.status",
    "monitor.resource",
    "monitor.network",
    "monitor.exposure",
    "monitor.services",
    "monitor.assets",
    "monitor.inspection",
];

pub const PROTOCOLS: [&str; 2] = ["api", "mcp"];
/// What custom.12 wrote as every new credential's `reach`, and what
/// custom.13 still writes: never read for a credential issued since, kept so
/// a rollback to custom.12 serves it (custom.12 refuses a missing reach).
pub const LEGACY_REACH: &str = "private";
/// [`Credential::model`] of credentials issued or confirmed since custom.13:
/// defined by protocols, nodes, scopes, expiry, rate and revocation only.
pub const MODEL_NEUTRAL: u32 = 2;
pub const ASSISTANTS: [&str; 10] = [
    "claude_code",
    "codex",
    "grok_cli",
    "grok_bot",
    "xai_api",
    "chatgpt",
    "muse",
    "grok_app",
    "script",
    "other",
];

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct NodeSel {
    /// `all` (every node, those added later included) | `ids` | `groups`.
    pub mode: String,
    pub ids: Vec<i64>,
    pub groups: Vec<String>,
}

impl NodeSel {
    pub fn admits(&self, id: i64, group: &str) -> bool {
        match self.mode.as_str() {
            "all" => true,
            "ids" => self.ids.contains(&id),
            "groups" => !group.is_empty() && self.groups.iter().any(|g| g == group),
            _ => false,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct Credential {
    pub id: String,
    pub name: String,
    pub assistant: String,
    pub protocols: Vec<String>,
    pub nodes: NodeSel,
    pub scopes: Vec<String>,
    /// Legacy (custom.12): `private` / `public`, see [`LEGACY_REACH`]. Read
    /// only while [`Credential::model`] is 0.
    pub reach: Vec<String>,
    /// 0: issued before custom.13, under its network rule, and served only
    /// within it until an administrator confirms the credential
    /// (`super::legacy_admits`). [`MODEL_NEUTRAL`]: issued or confirmed since.
    /// custom.12 ignores the field, so a rollback keeps working.
    pub model: u32,
    /// When it was confirmed for the network-neutral model; 0 if issued so.
    pub confirmed_at: i64,
    pub created_at: i64,
    pub expires_at: i64,
    /// 0 while not revoked.
    pub revoked_at: i64,
    /// Voided by a restore, a state mismatch or 全部作废: final.
    pub void_at: i64,
    pub void_reason: String,
    /// sha256 of the secret, hex.
    pub hash: String,
    /// `mai_` and the first four characters, for recognising it.
    pub shown: String,
    /// The installation generation it was issued under.
    pub generation: String,
    /// The previous secret during a rotation grace, and until when.
    pub old_hash: String,
    pub old_until: i64,
    pub rotated_at: i64,
    /// Requests per minute.
    pub rate: u32,
    /// The first 8 hex digits of the creating session's digest.
    pub created_by: String,
}

impl Credential {
    /// `active` | `revoked` | `expired` | `void`, in that precedence after
    /// void.
    pub fn status(&self, now: i64, generation: &str) -> &'static str {
        if self.void_at != 0 || self.generation != generation {
            "void"
        } else if self.revoked_at != 0 {
            "revoked"
        } else if now >= self.expires_at {
            "expired"
        } else {
            "active"
        }
    }
}

/// What one authenticated request may read.
#[derive(Debug, Clone)]
pub struct Grant {
    pub cred: String,
    pub name: String,
    pub nodes: NodeSel,
    pub scopes: Scopes,
    pub expires_at: i64,
    pub protocols: Vec<String>,
    /// `Some(reach)` for a credential from before custom.13 not yet
    /// confirmed: custom.12's network rule still applies to it.
    pub legacy_reach: Option<Vec<String>>,
    pub rate: u32,
}

impl Grant {
    pub fn all_nodes(&self) -> bool {
        self.nodes.mode == "all"
    }

    #[cfg(test)]
    pub fn test(nodes: NodeSel, scopes: Scopes) -> Grant {
        Grant {
            cred: "test".into(),
            name: "test".into(),
            nodes,
            scopes,
            expires_at: i64::MAX,
            protocols: vec!["api".into(), "mcp".into()],
            legacy_reach: None,
            rate: 60,
        }
    }
}

/// Why a presented token was refused. Every variant answers the same 401.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// Not a token this hub issued, or not one at all.
    Unknown,
    /// Issued here, no longer valid: worth a security notice.
    Dead { cred: String, name: String, status: &'static str },
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct State {
    pub v: u32,
    pub generation: String,
    pub epoch: u64,
    /// The database file's identity when this was written: its inode and
    /// its birth time in nanoseconds (0: not known). A volume restore
    /// extracts a new file, so even a tar that brought the state file back
    /// with it is seen. The birth time is what makes that reliable: a
    /// filesystem may hand the new file the inode number the deleted one
    /// had (measured in CI), but not its creation time, which tar cannot
    /// set. SQLite never replaces the file: it writes, vacuums and restores
    /// in place.
    pub db_ino: u64,
    #[serde(default)]
    pub db_born: u128,
}

/// The database file's inode and birth time, zeros where there is no file
/// (`:memory:`) or the filesystem keeps no birth time.
pub fn identity_of(db_file: &str) -> (u64, u128) {
    use rustix::fs::{statx, AtFlags, StatxFlags, CWD};
    if db_file.is_empty() {
        return (0, 0);
    }
    match statx(CWD, db_file, AtFlags::empty(), StatxFlags::INO | StatxFlags::BTIME) {
        Ok(s) => {
            let born = if s.stx_mask & StatxFlags::BTIME.bits() != 0 {
                (s.stx_btime.tv_sec.max(0) as u128) * 1_000_000_000 + u128::from(s.stx_btime.tv_nsec)
            } else {
                0
            };
            (s.stx_ino, born)
        }
        Err(_) => (0, 0),
    }
}

/// Whether the file now is another than the one `st` was written for.
fn replaced(st: &State, now: (u64, u128)) -> bool {
    (st.db_born != 0 && now.1 != 0 && st.db_born != now.1)
        || (st.db_ino != 0 && now.0 != 0 && st.db_ino != now.0)
}

/// The cache: every credential by id, and the active hashes.
#[derive(Default)]
pub struct Cache {
    pub creds: HashMap<String, Credential>,
    by_hash: HashMap<[u8; 32], (String, bool)>,
    pub generation: String,
    /// Why the state could not be read or written, which stops the
    /// integration until resolved: empty when healthy.
    pub broken: String,
}

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn digest_hex(token: &str) -> String {
    hex::encode(digest(token))
}

fn from_hex(h: &str) -> Option<[u8; 32]> {
    let v = hex::decode(h).ok()?;
    v.try_into().ok()
}

/// A plausible token: the prefix and 43 base64url characters. Anything else
/// is refused before a lookup.
pub(super) fn well_formed(token: &str) -> bool {
    token.len() == TOKEN_LEN
        && token.starts_with(TOKEN_PREFIX)
        && token
            .strip_prefix(TOKEN_PREFIX)
            .is_some_and(|t| t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

pub fn new_secret() -> String {
    let bytes = rand::random::<[u8; 32]>();
    format!("{TOKEN_PREFIX}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

fn new_generation() -> String {
    hex::encode(rand::random::<[u8; 16]>())
}

pub fn new_id() -> String {
    hex::encode(rand::random::<[u8; 6]>())
}

impl Cache {
    fn build(creds: Vec<Credential>, generation: String) -> Cache {
        let mut by_hash = HashMap::new();
        for c in &creds {
            if let Some(h) = from_hex(&c.hash) {
                by_hash.insert(h, (c.id.clone(), false));
            }
            if !c.old_hash.is_empty() {
                if let Some(h) = from_hex(&c.old_hash) {
                    by_hash.insert(h, (c.id.clone(), true));
                }
            }
        }
        Cache {
            creds: creds.into_iter().map(|c| (c.id.clone(), c)).collect(),
            by_hash,
            generation,
            broken: String::new(),
        }
    }

    /// The grant a bearer token holds now. Checked on every request.
    pub fn authenticate(&self, token: &str, now: i64) -> Result<Grant, Refusal> {
        if !well_formed(token) || !self.broken.is_empty() {
            return Err(Refusal::Unknown);
        }
        let Some((id, old)) = self.by_hash.get(&digest(token)) else { return Err(Refusal::Unknown) };
        let Some(c) = self.creds.get(id) else { return Err(Refusal::Unknown) };
        let dead = |status| Refusal::Dead { cred: c.id.clone(), name: c.name.clone(), status };
        // A rotated-out secret past its grace is a dead credential's secret.
        if *old && now >= c.old_until {
            return Err(dead("rotated"));
        }
        match c.status(now, &self.generation) {
            "active" => {}
            s => return Err(dead(s)),
        }
        let Some(scopes) = Scopes::parse(&c.scopes) else { return Err(dead("void")) };
        Ok(Grant {
            cred: c.id.clone(),
            name: c.name.clone(),
            nodes: c.nodes.clone(),
            scopes,
            expires_at: c.expires_at,
            protocols: c.protocols.clone(),
            legacy_reach: (c.model < MODEL_NEUTRAL).then(|| c.reach.clone()),
            rate: c.rate,
        })
    }

    /// The live grant of credential `id`, for the panel's export under it.
    pub fn grant_of(&self, id: &str, now: i64) -> Option<Grant> {
        let c = self.creds.get(id)?;
        if c.status(now, &self.generation) != "active" {
            return None;
        }
        Some(Grant {
            cred: c.id.clone(),
            name: c.name.clone(),
            nodes: c.nodes.clone(),
            scopes: Scopes::parse(&c.scopes)?,
            expires_at: c.expires_at,
            protocols: c.protocols.clone(),
            legacy_reach: (c.model < MODEL_NEUTRAL).then(|| c.reach.clone()),
            rate: c.rate,
        })
    }
}

// ---- the state file ----

/// The state file beside the database; none for a database without a file
/// (`:memory:`), which has nothing to restore either.
pub fn state_path(db_file: &str) -> Option<PathBuf> {
    (!db_file.is_empty())
        .then(|| Path::new(db_file).parent().unwrap_or_else(|| Path::new(".")).join(STATE_FILE))
}

fn path_of(app: &App) -> Option<PathBuf> {
    state_path(&app.db.file())
}

fn read_file(path: &Option<PathBuf>) -> Result<Option<State>> {
    let Some(path) = path else { return Ok(None) };
    match std::fs::read_to_string(path) {
        Ok(raw) => Ok(Some(serde_json::from_str(&raw).context("the AI state file is not readable")?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("reading the AI state file"),
    }
}

/// Write to a temporary name, flush it to disk, rename over the file and
/// flush the directory: the file is the old state or the new one, never
/// half of either.
fn write_file(path: &Option<PathBuf>, st: &State) -> Result<()> {
    let Some(path) = path else { return Ok(()) };
    let tmp = path.with_extension("state.tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(&tmp).context("writing the AI state file")?;
    f.write_all(serde_json::to_string(st)?.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path).context("replacing the AI state file")?;
    if let Some(dir) = path.parent() {
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

fn db_state(app: &App) -> Result<Option<State>> {
    Ok(app.db.lookup(STATE_KEY)?.map(|raw| serde_json::from_str(&raw).unwrap_or_default()))
}

pub fn read_all(app: &App) -> Result<Vec<Credential>> {
    Ok(app
        .db
        .prefixed(CRED_PREFIX)?
        .into_iter()
        .filter_map(|(_, v)| serde_json::from_str::<Credential>(&v).ok())
        .collect())
}

/// Rebuilds the caches (credentials and `ai_config`) from the database.
pub fn reload(app: &App) -> Result<()> {
    super::reload_config(app);
    let creds = read_all(app)?;
    let generation = db_state(app)?.map(|s| s.generation).unwrap_or_default();
    let fresh = Cache::build(creds, generation);
    let mut cache = app.ai.creds.write().unwrap_or_else(|e| e.into_inner());
    let broken = std::mem::take(&mut cache.broken);
    *cache = fresh;
    cache.broken = broken;
    Ok(())
}

fn mark_broken(app: &App, why: &str) {
    app.ai.creds.write().unwrap_or_else(|e| e.into_inner()).broken = why.to_owned();
}

/// At startup, before either listener serves. Voids everything when the file
/// and the database disagree, or when asked to. Never fatal: on failure the
/// integration refuses every token and says why on 外部接入, and monitoring
/// continues.
pub fn startup(app: &App, invalidate_all: bool) {
    if let Err(e) = startup_inner(app, invalidate_all) {
        warn!("AI integration state: {e:#}; every AI credential is refused until this is resolved");
        mark_broken(app, &format!("{e:#}"));
        return;
    }
    if let Err(e) = reload(app) {
        warn!("AI credentials could not be read: {e:#}");
        mark_broken(app, "credentials unreadable");
    }
}

fn startup_inner(app: &App, invalidate_all: bool) -> Result<()> {
    let path = path_of(app);
    let in_db = db_state(app)?;
    let creds = read_all(app)?;
    if invalidate_all {
        info!("--ai-invalidate-all: voiding every AI credential");
        return invalidate(app, "manual");
    }
    // Nothing was ever issued: no file is created until something is, so a
    // hub that never uses the integration writes nothing new.
    if in_db.is_none() && creds.is_empty() {
        return Ok(());
    }
    let on_disk = read_file(&path);
    let why = match (&in_db, &on_disk) {
        (_, Err(e)) => Some(format!("state file unreadable ({e:#})")),
        (None, _) => Some("credentials without a state row".to_owned()),
        (Some(_), Ok(None)) => Some("state file missing (restore, move or new volume)".to_owned()),
        (Some(d), Ok(Some(f))) if d.generation != f.generation => {
            Some("state file of another installation".to_owned())
        }
        (Some(d), Ok(Some(f))) if d.epoch != f.epoch => Some(format!(
            "database epoch {} differs from the file's {} (restored database)",
            d.epoch, f.epoch
        )),
        (Some(_), Ok(Some(f))) if replaced(f, identity_of(&app.db.file())) => {
            Some("the database file was replaced (volume restore)".to_owned())
        }
        _ => None,
    };
    if let Some(why) = why {
        let live = creds.iter().filter(|c| c.void_at == 0).count();
        warn!("AI integration: {why}; voiding {live} credential(s) and switching the integration off");
        invalidate(app, "restore")?;
    }
    Ok(())
}

/// Voids every credential, starts a new generation and switches the
/// integration off. Used by the panel restore, a state mismatch at startup,
/// 全部作废 and `--ai-invalidate-all`.
///
/// The database is written even when the file cannot be: the credentials
/// are then void in the database already, and the next start voids again.
pub fn invalidate(app: &App, reason: &str) -> Result<()> {
    let _held = app.ai.mutate.lock().unwrap_or_else(|e| e.into_inner());
    let now = chrono::Utc::now().timestamp();
    let path = path_of(app);
    let on_disk = read_file(&path);
    let in_db = db_state(app)?;
    // Nothing was ever issued here: nothing to void, and no file to create.
    if in_db.is_none() && read_all(app)?.is_empty() && matches!(on_disk, Ok(None)) {
        app.ai.enabled.store(false, std::sync::atomic::Ordering::SeqCst);
        if app.db.lookup(super::CONFIG_KEY)?.is_some() {
            let mut cfg = super::config(app);
            cfg.enabled = false;
            app.db.set(super::CONFIG_KEY, &serde_json::to_string(&cfg)?)?;
        }
        return reload(app);
    }
    let file_epoch = on_disk.ok().flatten().map_or(0, |s| s.epoch);
    let id = identity_of(&app.db.file());
    let db_epoch = in_db.map_or(0, |s| s.epoch);
    let st = State {
        v: 1,
        generation: new_generation(),
        epoch: file_epoch.max(db_epoch) + 1,
        db_ino: id.0,
        db_born: id.1,
    };
    let file_written = write_file(&path, &st);
    let mut writes = Vec::new();
    for mut c in read_all(app)? {
        if c.void_at == 0 {
            c.void_at = now;
            c.void_reason = reason.to_owned();
        }
        writes.push((format!("{CRED_PREFIX}{}", c.id), Some(serde_json::to_string(&c)?)));
    }
    writes.push((STATE_KEY.to_owned(), Some(serde_json::to_string(&st)?)));
    let mut cfg = super::config(app);
    cfg.enabled = false;
    writes.push((super::CONFIG_KEY.to_owned(), Some(serde_json::to_string(&cfg)?)));
    app.db.put_settings(&writes)?;
    app.ai.enabled.store(false, std::sync::atomic::Ordering::SeqCst);
    reload(app)?;
    super::audit::security(
        app,
        "invalidated",
        "",
        "",
        &format!("全部 AI 凭据已作废（{}）", reason_text(reason)),
    );
    match file_written {
        Ok(()) => {
            mark_broken(app, "");
            Ok(())
        }
        Err(e) => {
            mark_broken(app, "state file not writable");
            Err(e)
        }
    }
}

pub fn reason_text(reason: &str) -> &'static str {
    match reason {
        "restore" => "数据库恢复或迁移",
        "manual" => "管理员全部作废",
        "backup" => "来自备份文件",
        _ => "其他原因",
    }
}

/// Applies `edit` to the credentials and stores the result, raising the
/// epoch: the file first, then the credentials and the state row in one
/// transaction. A failed database write puts the file back. Returns what
/// `edit` returned.
pub fn change<T>(app: &App, edit: impl FnOnce(&mut Vec<Credential>, &str) -> Result<T>) -> Result<T> {
    let _held = app.ai.mutate.lock().unwrap_or_else(|e| e.into_inner());
    let path = path_of(app);
    let stored = db_state(app)?;
    let had_row = stored.is_some();
    let current = match stored {
        Some(s) => s,
        // The first credential: a new installation generation.
        None if read_all(app)?.is_empty() => {
            State { v: 1, generation: new_generation(), epoch: 0, db_ino: 0, db_born: 0 }
        }
        None => refuse!("AI 状态异常，请先全部作废"),
    };
    if !app.ai.creds.read().unwrap_or_else(|e| e.into_inner()).broken.is_empty() {
        refuse!("AI 状态文件不可用，请查看日志");
    }
    let before = read_all(app)?;
    let id = identity_of(&app.db.file());
    let mut creds = before.clone();
    let out = edit(&mut creds, &current.generation)?;
    let next = State {
        v: 1,
        generation: current.generation.clone(),
        epoch: current.epoch + 1,
        db_ino: id.0,
        db_born: id.1,
    };
    write_file(&path, &next).map_err(|e| {
        warn!("AI state file: {e:#}");
        anyhow::Error::msg(crate::Shown("无法写入 AI 状态文件（数据库目录不可写？）".into()))
    })?;
    let mut writes: Vec<(String, Option<String>)> = Vec::new();
    for c in &creds {
        writes.push((format!("{CRED_PREFIX}{}", c.id), Some(serde_json::to_string(c)?)));
    }
    for gone in before.iter().filter(|b| !creds.iter().any(|c| c.id == b.id)) {
        writes.push((format!("{CRED_PREFIX}{}", gone.id), None));
    }
    writes.push((STATE_KEY.to_owned(), Some(serde_json::to_string(&next)?)));
    if let Err(e) = app.db.put_settings(&writes) {
        // Back to what the database still holds.
        if had_row {
            let _ = write_file(&path, &current);
        } else if let Some(p) = &path {
            let _ = std::fs::remove_file(p);
        }
        return Err(e);
    }
    reload(app)?;
    Ok(out)
}

/// Issues a secret for `c`, returning it: shown once, never stored.
pub fn issue(c: &mut Credential) -> String {
    let secret = new_secret();
    c.hash = digest_hex(&secret);
    c.shown = secret.chars().take(8).collect();
    secret
}

/// Voids every credential in a backup copy and switches the integration off
/// in it, so the file the panel hands out restores no usable credential by
/// any path (src/api.rs `db_backup`). The live database is untouched.
pub fn scrub_backup(copy: &str) -> Result<()> {
    let conn = rusqlite::Connection::open(copy)?;
    let now = chrono::Utc::now().timestamp();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE setting SET value = json_set(value, '$.void_at', ?1, '$.void_reason', 'backup')
         WHERE key >= 'ai:cred:' AND key < 'ai:cred;' AND json_valid(value)
           AND COALESCE(json_extract(value, '$.void_at'), 0) = 0",
        [now],
    )?;
    tx.execute(
        "UPDATE setting SET value = json_set(value, '$.enabled', json('false'))
         WHERE key = ?1 AND json_valid(value)",
        [super::CONFIG_KEY],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_256_bits_in_the_documented_shape() {
        let t = new_secret();
        assert!(well_formed(&t), "{t}");
        assert_ne!(t, new_secret());
        assert!(!well_formed(&t[..46]));
        assert!(!well_formed(&t.to_uppercase()) || t == t.to_uppercase());
        assert!(!well_formed(&format!("mat_{}", &t[4..])));
    }

    #[test]
    fn scopes_parse_strictly() {
        let s = Scopes::parse(&["monitor.status".into(), "monitor.notes".into()]).unwrap();
        assert!(s.has(Scope::Status) && s.has(Scope::Notes) && !s.has(Scope::Finance));
        assert_eq!(Scopes::parse(&["monitor.statuss".into()]), None);
        assert_eq!(s.names(), vec!["monitor.status", "monitor.notes"]);
    }

    #[test]
    fn node_selection_is_resolved_at_read_time() {
        let g = NodeSel { mode: "groups".into(), groups: vec!["HK".into()], ..Default::default() };
        assert!(g.admits(1, "HK") && !g.admits(1, "JP") && !g.admits(1, ""));
        let ids = NodeSel { mode: "ids".into(), ids: vec![3], ..Default::default() };
        assert!(ids.admits(3, "") && !ids.admits(4, ""));
        assert!(!NodeSel::default().admits(1, "HK"), "no mode admits nothing");
    }

    fn cache_with(c: Credential, generation: &str) -> Cache {
        Cache::build(vec![c], generation.into())
    }

    fn cred(now: i64) -> (Credential, String) {
        let mut c = Credential {
            id: "c1".into(),
            name: "laptop".into(),
            protocols: vec!["mcp".into()],
            nodes: NodeSel { mode: "all".into(), ..Default::default() },
            scopes: vec!["monitor.status".into()],
            reach: vec!["private".into()],
            created_at: now,
            expires_at: now + 100,
            generation: "g1".into(),
            rate: 60,
            ..Default::default()
        };
        let s = issue(&mut c);
        (c, s)
    }

    #[test]
    fn only_a_live_credential_of_this_generation_authenticates() {
        let now = 1_000;
        let (c, secret) = cred(now);
        assert!(cache_with(c.clone(), "g1").authenticate(&secret, now).is_ok());
        assert!(matches!(
            cache_with(c.clone(), "g1").authenticate(&new_secret(), now),
            Err(Refusal::Unknown)
        ));
        // Another generation: a restored database's credential.
        assert!(matches!(
            cache_with(c.clone(), "g2").authenticate(&secret, now),
            Err(Refusal::Dead { status: "void", .. })
        ));
        assert!(matches!(
            cache_with(c.clone(), "g1").authenticate(&secret, now + 100),
            Err(Refusal::Dead { status: "expired", .. })
        ));
        let mut r = c.clone();
        r.revoked_at = now;
        assert!(matches!(
            cache_with(r, "g1").authenticate(&secret, now),
            Err(Refusal::Dead { status: "revoked", .. })
        ));
        let mut v = c;
        v.void_at = now;
        assert!(matches!(
            cache_with(v, "g1").authenticate(&secret, now),
            Err(Refusal::Dead { status: "void", .. })
        ));
    }

    #[test]
    fn a_rotated_secret_works_only_within_its_grace() {
        let now = 1_000;
        let (mut c, old) = cred(now);
        c.old_hash = c.hash.clone();
        c.old_until = now + 10;
        let new = issue(&mut c);
        let cache = cache_with(c, "g1");
        assert!(cache.authenticate(&new, now).is_ok());
        assert!(cache.authenticate(&old, now + 9).is_ok());
        assert!(matches!(cache.authenticate(&old, now + 10), Err(Refusal::Dead { status: "rotated", .. })));
    }

    #[test]
    fn a_broken_state_refuses_everything() {
        let (c, secret) = cred(0);
        let mut cache = cache_with(c, "g1");
        cache.broken = "x".into();
        assert!(matches!(cache.authenticate(&secret, 0), Err(Refusal::Unknown)));
    }
}
