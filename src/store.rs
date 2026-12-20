//! The `.toma` project file: one SQLite database holding embedded assets and
//! the full edit history. State is never stored; it is rebuilt from the
//! stored operations and checked against each revision's hash.

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use crate::contract::*;
use crate::state::{self, sha256_hex, state_hash, AssetCheck};
use crate::{image, text};

/// "TOMA" in ASCII, stored as SQLite's application_id.
const APPLICATION_ID: i64 = 0x544F_4D41;
const FORMAT: i64 = 1;
pub const MAX_ASSET_BYTES: u64 = 16 * 1024 * 1024;
/// Aggregate budget for everything embedded in one project.
pub const MAX_EMBEDDED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_CANVAS: u32 = 4096;

fn db(e: rusqlite::Error) -> Error {
    Error::new(Code::Io, format!("project database: {e}"))
}

fn corrupt(msg: impl Into<String>) -> Error {
    Error::new(Code::Corrupt, msg)
}

fn json<T: serde::de::DeserializeOwned>(s: &str, what: &str) -> Result<T> {
    serde_json::from_str(s).map_err(|e| corrupt(format!("stored {what} is unreadable: {e}")))
}

pub fn create(path: &Path, canvas: Canvas) -> Result<Connection> {
    let ok = |v: u32| (16..=MAX_CANVAS).contains(&v);
    if !ok(canvas.width) || !ok(canvas.height) {
        return Err(Error::new(Code::InvalidRequest, format!("width and height must be between 16 and {MAX_CANVAS}")));
    }
    let mut conn = Connection::open(path).map_err(db)?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    tx.execute_batch(&format!(
        "PRAGMA application_id = {APPLICATION_ID};
         PRAGMA user_version = {FORMAT};
         CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
         CREATE TABLE assets (
             hash TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL,
             bytes BLOB NOT NULL, width INTEGER, height INTEGER) WITHOUT ROWID;
         CREATE TABLE revisions (
             id INTEGER PRIMARY KEY, parent INTEGER REFERENCES revisions(id),
             kind TEXT NOT NULL, undoes INTEGER REFERENCES revisions(id),
             batch_id TEXT UNIQUE, request_hash TEXT, label TEXT,
             ops TEXT NOT NULL, inverse TEXT NOT NULL, state_hash TEXT NOT NULL);"
    ))
    .map_err(db)?;
    let initial = State { canvas, background: None, layers: Vec::new() };
    tx.execute("INSERT INTO meta VALUES ('contract', ?1), ('canvas', ?2)", params![CONTRACT_VERSION, serde_json::to_string(&canvas).unwrap()])
        .map_err(db)?;
    tx.execute("INSERT INTO revisions (id, kind, ops, inverse, state_hash) VALUES (0, 'create', '[]', '[]', ?1)", params![state_hash(&initial)])
        .map_err(db)?;
    tx.commit().map_err(db)?;
    Ok(conn)
}

pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| Error::new(Code::NotFound, format!("cannot open project: {e}")))?;
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(db)?;
    let pragma = |name: &str| conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0));
    match (pragma("application_id"), pragma("user_version")) {
        (Ok(APPLICATION_ID), Ok(FORMAT)) => Ok(conn),
        (Ok(APPLICATION_ID), Ok(v)) => Err(corrupt(format!("project format {v} is not supported by this build (expects {FORMAT})"))),
        _ => Err(corrupt("not a .toma project file")),
    }
}

pub fn head(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT max(id) FROM revisions", [], |r| r.get::<_, Option<i64>>(0)).map_err(db)?.ok_or_else(|| corrupt("project has no revisions"))
}

fn canvas(conn: &Connection) -> Result<Canvas> {
    let s: String = conn.query_row("SELECT value FROM meta WHERE key = 'canvas'", [], |r| r.get(0)).map_err(db)?;
    json(&s, "canvas")
}

pub fn revisions(conn: &Connection) -> Result<Vec<Revision>> {
    let mut q = conn.prepare("SELECT id, parent, kind, undoes, batch_id, label, ops, state_hash FROM revisions ORDER BY id").map_err(db)?;
    let rows = q
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get::<_, String>(6)?, r.get(7)?))
        })
        .map_err(db)?;
    let mut out = Vec::new();
    for row in rows {
        let (revision, parent, kind, undoes, batch_id, label, ops, state_hash) = row.map_err(db)?;
        let kind = match kind.as_str() {
            "create" => RevisionKind::Create,
            "edit" => RevisionKind::Edit,
            "undo" => RevisionKind::Undo,
            other => return Err(corrupt(format!("revision {revision} has unknown kind {other:?}"))),
        };
        out.push(Revision { revision, parent, kind, undoes, batch_id, label, ops: json(&ops, "operations")?, state_hash });
    }
    Ok(out)
}

/// Rebuild the state at `revision` (head when `None`) from stored operations
/// alone, checking every revision's parent link and state hash on the way.
/// Returns the revision number, its state and its hash.
pub fn replay(conn: &Connection, revision: Option<i64>) -> Result<(i64, State, String)> {
    let all = revisions(conn)?;
    let target = revision.unwrap_or(all.len() as i64 - 1);
    if target < 0 || target >= all.len() as i64 {
        return Err(Error::new(Code::NotFound, format!("no revision {target}; head is {}", all.len() as i64 - 1)));
    }
    let mut state = State { canvas: canvas(conn)?, background: None, layers: Vec::new() };
    for (i, rev) in all.iter().enumerate().take(target as usize + 1) {
        let expect_parent = if i == 0 { None } else { Some(i as i64 - 1) };
        if rev.revision != i as i64 || rev.parent != expect_parent {
            return Err(corrupt(format!("history is not a single line at revision {}", rev.revision)));
        }
        for (k, op) in rev.ops.iter().enumerate() {
            state::apply(&mut state, op, rev.revision, k, None).map_err(|e| corrupt(format!("revision {} does not replay: {}", rev.revision, e.message)))?;
        }
        if state_hash(&state) != rev.state_hash {
            return Err(corrupt(format!("revision {} replays to a different state than was committed", rev.revision)));
        }
    }
    let hash = state_hash(&state);
    Ok((target, state, hash))
}

struct Check<'a>(&'a Connection);

impl AssetCheck for Check<'_> {
    fn kind(&self, hash: &str) -> Result<Option<AssetKind>> {
        let k: Option<String> = self.0.query_row("SELECT kind FROM assets WHERE hash = ?1", [hash], |r| r.get(0)).optional().map_err(db)?;
        Ok(k.map(|k| if k == "font" { AssetKind::Font } else { AssetKind::Image }))
    }
    fn missing_glyphs(&self, font: &str, text: &str) -> Result<Vec<char>> {
        text::missing_glyphs(&asset_bytes(self.0, font)?, text)
    }
}

fn stale(expected: i64, head: i64) -> Error {
    Error {
        code: Code::StaleRevision,
        message: format!("expected_revision {expected} is not the head; the project is at revision {head}. Read the current state, then retry with {head}"),
        head_revision: Some(head),
    }
}

/// Commit a batch as one revision, or nothing at all.
pub fn commit(conn: &mut Connection, expected: i64, ops: &[Op], batch_id: Option<&str>, label: Option<&str>) -> Result<Commit> {
    if ops.is_empty() {
        return Err(Error::new(Code::InvalidOp, "ops is empty"));
    }
    if label.is_some_and(|l| l.len() > 2000) || batch_id.is_some_and(|b| b.is_empty() || b.len() > 200) {
        return Err(Error::new(Code::InvalidRequest, "label is limited to 2000 bytes and batch_id to 1..200"));
    }
    let request_hash = sha256_hex(&serde_json::to_vec(&(expected, ops)).unwrap());
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;

    // A retried batch returns the result of its first commit, even if the head moved since.
    if let Some(batch_id) = batch_id {
        let prior: Option<(i64, i64, Option<String>, String, String)> = tx
            .query_row("SELECT id, parent, request_hash, ops, state_hash FROM revisions WHERE batch_id = ?1", [batch_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .optional()
            .map_err(db)?;
        if let Some((revision, parent, hash, ops, state_hash)) = prior {
            if hash.as_deref() != Some(request_hash.as_str()) {
                return Err(Error::new(Code::BatchConflict, format!("batch_id {batch_id:?} was already committed as revision {revision} with different content")));
            }
            return Ok(Commit { revision, parent, state_hash, ops: json(&ops, "operations")?, retried: true });
        }
    }

    let head = head(&tx)?;
    if expected != head {
        return Err(stale(expected, head));
    }
    let (_, mut state, _) = replay(&tx, Some(head))?;
    let revision = head + 1;
    let (mut stored, mut inverse) = (Vec::new(), Vec::new());
    for (i, op) in ops.iter().enumerate() {
        let (s, inv) = state::apply(&mut state, op, revision, i, Some(&Check(&tx))).map_err(|mut e| {
            e.message = format!("ops[{i}]: {}. Nothing was committed; the project is still at revision {head}", e.message);
            e
        })?;
        stored.push(s);
        inverse.push(inv);
    }
    inverse.reverse();
    let hash = state_hash(&state);
    tx.execute(
        "INSERT INTO revisions (id, parent, kind, batch_id, request_hash, label, ops, inverse, state_hash) VALUES (?1, ?2, 'edit', ?3, ?4, ?5, ?6, ?7, ?8)",
        params![revision, head, batch_id, request_hash, label, serde_json::to_string(&stored).unwrap(), serde_json::to_string(&inverse).unwrap(), hash],
    )
    .map_err(db)?;
    tx.commit().map_err(db)?;
    Ok(Commit { revision, parent: head, state_hash: hash, ops: stored, retried: false })
}

/// Undo the newest edit that has not been undone, as a new revision.
pub fn undo(conn: &mut Connection, expected: i64) -> Result<Undo> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    let head = head(&tx)?;
    if expected != head {
        return Err(stale(expected, head));
    }
    let target: Option<(i64, String, String)> = tx
        .query_row(
            "SELECT id, ops, inverse FROM revisions WHERE kind = 'edit' AND id NOT IN (SELECT undoes FROM revisions WHERE undoes IS NOT NULL) ORDER BY id DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(db)?;
    let Some((target, original, inverse_json)) = target else {
        return Err(Error::new(Code::NothingToUndo, "there is no edit left to undo"));
    };
    let inverse: Vec<Op> = json(&inverse_json, "inverse operations")?;
    let (_, mut state, _) = replay(&tx, Some(head))?;
    let revision = head + 1;
    for (i, op) in inverse.iter().enumerate() {
        state::apply(&mut state, op, revision, i, None).map_err(|e| corrupt(format!("revision {target} cannot be undone: {}", e.message)))?;
    }
    let hash = state_hash(&state);
    tx.execute(
        "INSERT INTO revisions (id, parent, kind, undoes, ops, inverse, state_hash) VALUES (?1, ?2, 'undo', ?3, ?4, ?5, ?6)",
        params![revision, head, target, inverse_json, original, hash],
    )
    .map_err(db)?;
    tx.commit().map_err(db)?;
    Ok(Undo { revision, undone_revision: target, state_hash: hash })
}

pub fn assets(conn: &Connection) -> Result<Vec<AssetInfo>> {
    let mut q = conn.prepare("SELECT hash, kind, name, length(bytes), width, height FROM assets ORDER BY hash").map_err(db)?;
    let rows = q
        .query_map([], |r| {
            Ok(AssetInfo {
                hash: r.get(0)?,
                kind: if r.get::<_, String>(1)? == "font" { AssetKind::Font } else { AssetKind::Image },
                name: r.get(2)?,
                bytes: r.get::<_, i64>(3)? as u64,
                width: r.get(4)?,
                height: r.get(5)?,
            })
        })
        .map_err(db)?;
    rows.collect::<rusqlite::Result<_>>().map_err(db)
}

pub fn asset_bytes(conn: &Connection, hash: &str) -> Result<Vec<u8>> {
    let bytes: Option<Vec<u8>> = conn.query_row("SELECT bytes FROM assets WHERE hash = ?1", [hash], |r| r.get(0)).optional().map_err(db)?;
    let bytes = bytes.ok_or_else(|| Error::new(Code::NotFound, format!("no embedded asset {hash}")))?;
    if sha256_hex(&bytes) != hash {
        return Err(corrupt(format!("embedded asset {hash} does not match its hash")));
    }
    Ok(bytes)
}

/// Validate and embed an asset under its content hash. Importing the same
/// bytes twice is a no-op. Assets are not part of the edit history.
pub fn import_asset(conn: &mut Connection, name: &str, kind: AssetKind, bytes: &[u8]) -> Result<AssetInfo> {
    if bytes.len() as u64 > MAX_ASSET_BYTES {
        return Err(Error::new(Code::InvalidRequest, format!("asset is {} bytes; the limit for an embedded asset is {MAX_ASSET_BYTES}", bytes.len())));
    }
    let (width, height) = match kind {
        AssetKind::Image => {
            let img = image::decode_png(bytes)?;
            (Some(img.width), Some(img.height))
        }
        AssetKind::Font => {
            text::validate_font(bytes)?;
            (None, None)
        }
    };
    let hash = sha256_hex(bytes);
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    let known: Option<String> = tx.query_row("SELECT kind FROM assets WHERE hash = ?1", [&hash], |r| r.get(0)).optional().map_err(db)?;
    let kind_name = if kind == AssetKind::Font { "font" } else { "image" };
    if known.is_none() {
        let used: i64 = tx.query_row("SELECT coalesce(sum(length(bytes)), 0) FROM assets", [], |r| r.get(0)).map_err(db)?;
        if used as u64 + bytes.len() as u64 > MAX_EMBEDDED_BYTES {
            return Err(Error::new(Code::InvalidRequest, format!("embedding this asset would pass the project budget of {MAX_EMBEDDED_BYTES} bytes ({used} used)")));
        }
        tx.execute("INSERT INTO assets VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![hash, kind_name, name, bytes, width, height]).map_err(db)?;
        tx.commit().map_err(db)?;
    } else if known.as_deref() != Some(kind_name) {
        return Err(Error::new(Code::InvalidRequest, "these bytes are already embedded as a different kind"));
    }
    Ok(AssetInfo { hash, kind, name: name.to_string(), bytes: bytes.len() as u64, width, height })
}
