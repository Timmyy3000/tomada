//! The effect files a project holds, each under the hash of its text, in an
//! optional table beside the history. Like assets they are not part of the
//! edit history: a revision names the version it uses by hash.

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::{corrupt, db};
use crate::contract::{Code, Error, Result};
use crate::effects::{File, MAX_FILES};
use crate::state::sha256_hex;

const TABLE: &str = "CREATE TABLE IF NOT EXISTS effects (added INTEGER PRIMARY KEY, hash TEXT NOT NULL UNIQUE, name TEXT NOT NULL, source TEXT NOT NULL)";

/// One stored file, not yet checked.
pub struct Row {
    pub hash: String,
    pub name: String,
    pub source: String,
}

fn has_table(conn: &Connection) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'effects'", [], |r| r.get(0))
        .optional()
        .map_err(db)?;
    Ok(found.is_some())
}

/// Every file, the one stored last first.
pub fn all(conn: &Connection) -> Result<Vec<Row>> {
    if !has_table(conn)? {
        return Ok(Vec::new());
    }
    let mut q = conn.prepare("SELECT hash, name, source FROM effects ORDER BY added DESC").map_err(db)?;
    let rows = q
        .query_map([], |r| {
            Ok(Row {
                hash: r.get(0)?,
                name: r.get(1)?,
                source: r.get(2)?,
            })
        })
        .map_err(db)?;
    rows.map(|row| row.map_err(db).and_then(sound)).collect()
}

/// A file by its hash, or by its name for the version stored last.
pub fn find(conn: &Connection, asked: &str) -> Result<Option<Row>> {
    if !has_table(conn)? {
        return Ok(None);
    }
    let row = conn
        .query_row(
            "SELECT hash, name, source FROM effects WHERE hash = ?1 OR name = ?1 ORDER BY hash = ?1 DESC, added DESC LIMIT 1",
            [asked],
            |r| {
                Ok(Row {
                    hash: r.get(0)?,
                    name: r.get(1)?,
                    source: r.get(2)?,
                })
            },
        )
        .optional()
        .map_err(db)?;
    row.map(sound).transpose()
}

/// An effect in a project that this engine cannot read. Where a newer engine
/// has written to the project, that is the reason and not the file.
pub fn unread(conn: &Connection, e: Error) -> Error {
    if matches!(e.code, Code::InvalidEffect | Code::Unsupported) && super::written_by_newer(conn).is_some() {
        return super::newer(conn, format!("an effect file in it is of a kind this engine does not know ({})", e.message));
    }
    e
}

fn sound(row: Row) -> Result<Row> {
    if sha256_hex(row.source.as_bytes()) != row.hash {
        return Err(corrupt(format!("the stored effect {:?} ({}) does not match its hash", row.name, row.hash)));
    }
    Ok(row)
}

/// Store a checked file as the newest of its name, within the caller's
/// transaction. Returns whether these very bytes were there already.
pub fn put(conn: &Connection, file: &File) -> Result<bool> {
    conn.execute_batch(TABLE).map_err(db)?;
    let next: i64 = conn
        .query_row("SELECT coalesce(max(added), 0) + 1 FROM effects", [], |r| r.get(0))
        .map_err(db)?;
    let already = conn
        .execute("UPDATE effects SET added = ?2 WHERE hash = ?1", params![file.hash, next])
        .map_err(db)?
        == 1;
    if !already {
        conn.execute(
            "INSERT INTO effects VALUES (?1, ?2, ?3, ?4)",
            params![next, file.hash, file.manifest.name, file.source],
        )
        .map_err(db)?;
    }
    Ok(already)
}

/// [`put`] on its own. Older versions of the name which no revision ever used go.
pub fn keep(conn: &mut Connection, file: &File) -> Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    let already = put(&tx, file)?;
    tx.execute(
        "DELETE FROM effects WHERE name = ?1 AND hash != ?2 AND NOT EXISTS (SELECT 1 FROM revisions WHERE instr(revisions.ops, effects.hash) OR instr(revisions.inverse, effects.hash))",
        params![file.manifest.name, file.hash],
    )
    .map_err(db)?;
    let held: i64 = tx.query_row("SELECT count(*) FROM effects", [], |r| r.get(0)).map_err(db)?;
    if held > MAX_FILES {
        return Err(Error::new(Code::InvalidRequest, format!("a project holds at most {MAX_FILES} effect files")));
    }
    super::sign(&tx)?;
    tx.commit().map_err(db)?;
    Ok(already)
}
