//! The effect files a project holds, each under the hash of its text, in an
//! optional table beside the history. Like assets they are not part of the
//! edit history: a revision names the version it uses by hash.

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::{corrupt, db};
use crate::contract::{Code, Error, MediaInfo, Result};
use crate::effects::{EffectParams, File, MAX_FILES};
use crate::sounds::{file, Sound};
use crate::state::sha256_hex;

const TABLE: &str = "CREATE TABLE IF NOT EXISTS effects (added INTEGER PRIMARY KEY, hash TEXT NOT NULL UNIQUE, name TEXT NOT NULL, source TEXT NOT NULL)";

/// Sound files lie in the same table and are never taken for effects: a name can be
/// that of one of each.
const PICTURE: &str = "source NOT LIKE '/* tomada sound%'";
const SOUND: &str = "source LIKE '/* tomada sound%'";

/// One stored file, not yet checked.
pub struct Row {
    pub hash: String,
    pub name: String,
    pub source: String,
}

fn has_table(conn: &Connection) -> Result<bool> {
    super::has_table(conn, "effects")
}

/// Every file, the one stored last first.
pub fn all(conn: &Connection) -> Result<Vec<Row>> {
    all_of(conn, PICTURE)
}

/// Every sound file likewise.
pub fn sounds(conn: &Connection) -> Result<Vec<Row>> {
    all_of(conn, SOUND)
}

fn all_of(conn: &Connection, kind: &str) -> Result<Vec<Row>> {
    if !has_table(conn)? {
        return Ok(Vec::new());
    }
    let mut q = conn.prepare(&format!("SELECT hash, name, source FROM effects WHERE {kind} ORDER BY added DESC")).map_err(db)?;
    let rows = q
        .query_map([], |r| {
            Ok(Row {
                hash: r.get(0)?,
                name: r.get(1)?,
                source: r.get(2)?,
            })
        })
        .map_err(db)?;
    rows.map(|row| row.map_err(db).and_then(whole)).collect()
}

/// A file by its hash, or by its name for the version stored last.
pub fn find(conn: &Connection, asked: &str) -> Result<Option<Row>> {
    find_of(conn, asked, PICTURE)
}

/// A sound file likewise.
pub fn find_sound(conn: &Connection, asked: &str) -> Result<Option<Row>> {
    find_of(conn, asked, SOUND)
}

fn find_of(conn: &Connection, asked: &str, kind: &str) -> Result<Option<Row>> {
    if !has_table(conn)? {
        return Ok(None);
    }
    let row = conn
        .query_row(
            &format!("SELECT hash, name, source FROM effects WHERE (hash = ?1 OR name = ?1) AND {kind} ORDER BY hash = ?1 DESC, added DESC LIMIT 1"),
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
    row.map(whole).transpose()
}

/// An effect in a project that this engine cannot read. Where a newer engine
/// has written to the project, that is the reason and not the file.
pub fn unread(conn: &Connection, e: Error) -> Error {
    if matches!(e.code, Code::InvalidEffect | Code::Unsupported) && super::written_by_newer(conn).is_some() {
        return super::newer(conn, format!("an effect file in it is of a kind this engine does not know ({})", e.message));
    }
    e
}

fn whole(row: Row) -> Result<Row> {
    if sha256_hex(row.source.as_bytes()) != row.hash {
        return Err(corrupt(format!("the stored effect {:?} ({}) does not match its hash", row.name, row.hash)));
    }
    Ok(row)
}

/// Store a checked file as the newest of its name, within the caller's
/// transaction. Returns whether these very bytes were there already.
pub fn put(conn: &Connection, file: &File) -> Result<bool> {
    put_text(conn, &file.hash, &file.manifest.name, &file.source)
}

fn put_text(conn: &Connection, hash: &str, name: &str, source: &str) -> Result<bool> {
    conn.execute_batch(TABLE).map_err(db)?;
    let next: i64 = conn.query_row("SELECT coalesce(max(added), 0) + 1 FROM effects", [], |r| r.get(0)).map_err(db)?;
    let already = conn.execute("UPDATE effects SET added = ?2 WHERE hash = ?1", params![hash, next]).map_err(db)? == 1;
    if !already {
        conn.execute("INSERT INTO effects VALUES (?1, ?2, ?3, ?4)", params![next, hash, name, source]).map_err(db)?;
    }
    Ok(already)
}

/// How many files the project holds.
pub(super) fn held(conn: &Connection) -> Result<i64> {
    if !has_table(conn)? {
        return Ok(0);
    }
    conn.query_row("SELECT count(*) FROM effects", [], |r| r.get(0)).map_err(db)
}

/// Store a checked file as the oldest there is, so that its name goes on meaning what it did in this project.
/// Returns whether the name means another file.
pub(super) fn put_behind(conn: &Connection, hash: &str, name: &str, source: &str, sound: bool) -> Result<bool> {
    conn.execute_batch(TABLE).map_err(db)?;
    // Tomada's own comes in first, or this one would stand for it.
    let own = if sound { file::own(name).map(|s| (s.hash.clone(), s.source.clone())) } else { crate::effects::builtin::find(name).map(|f| (f.hash.clone(), f.source.clone())) };
    let kind = if sound { SOUND } else { PICTURE };
    let there = |hash: &str| conn.query_row("SELECT 1 FROM effects WHERE hash = ?1", [hash], |_| Ok(())).optional().map_err(db);
    let named = conn.query_row(&format!("SELECT 1 FROM effects WHERE name = ?1 AND {kind}"), [name], |_| Ok(())).optional().map_err(db)?;
    if let Some((own, text)) = own.filter(|(own, _)| named.is_none() && own != hash) {
        put_text(conn, &own, name, &text)?;
    }
    if there(hash)?.is_none() {
        let first: i64 = conn.query_row("SELECT coalesce(min(added), 1) - 1 FROM effects", [], |r| r.get(0)).map_err(db)?;
        conn.execute("INSERT INTO effects VALUES (?1, ?2, ?3, ?4)", params![first, hash, name, source]).map_err(db)?;
    }
    let meant: String = conn.query_row(&format!("SELECT hash FROM effects WHERE name = ?1 AND {kind} ORDER BY added DESC LIMIT 1"), [name], |r| r.get(0)).map_err(db)?;
    Ok(meant != hash)
}

/// [`put`] on its own. Older versions of the name which no revision ever used go.
pub fn keep(conn: &mut Connection, file: &File) -> Result<bool> {
    keep_text(conn, (&file.hash, &file.manifest.name, &file.source), PICTURE)
}

/// [`keep`] for a sound file.
pub fn keep_sound(conn: &mut Connection, sound: &Sound) -> Result<bool> {
    keep_text(conn, (&sound.hash, &sound.recipe.name, &sound.source), SOUND)
}

fn keep_text(conn: &mut Connection, (hash, name, source): (&str, &str, &str), kind: &str) -> Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    let already = put_text(&tx, hash, name, source)?;
    tx.execute(
        &format!("DELETE FROM effects WHERE name = ?1 AND hash != ?2 AND {kind} AND NOT EXISTS (SELECT 1 FROM revisions WHERE instr(revisions.ops, effects.hash) OR instr(revisions.inverse, effects.hash))"),
        params![name, hash],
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

// ------------------------------------------------------------------ made sounds

/// Each sound with the values some clip has given it, under the hash it has among the media.
const MADE: &str = "CREATE TABLE IF NOT EXISTS made_sounds (media TEXT PRIMARY KEY, sound TEXT NOT NULL, params TEXT NOT NULL)";

/// The sound `asked` for in the project, or Tomada's own, which is copied into it.
pub fn sound(conn: &Connection, asked: &str) -> Result<Sound> {
    let row = find_sound(conn, asked)?;
    if row.as_ref().is_none_or(|r| r.hash != asked && file::own(&r.hash).is_some()) {
        if let Some(own) = file::own(asked) {
            put_text(conn, &own.hash, &own.recipe.name, &own.source)?;
            return Sound::parse(&own.source);
        }
    }
    let row = row.ok_or_else(|| {
        let names: Vec<&str> = file::builtin().iter().map(|s| s.recipe.name.as_str()).collect();
        Error::new(Code::InvalidOp, format!("there is no sound {asked:?}. Tomada has {}; effect_create puts one of your own in the project", names.join(", ")))
    })?;
    Sound::parse(&row.source).map_err(|e| unread(conn, e))
}

/// Remember a sound with its values, within the caller's transaction.
pub fn put_made(conn: &Connection, sound: &Sound, params: &EffectParams) -> Result<MediaInfo> {
    conn.execute_batch(MADE).map_err(db)?;
    let info = sound.info(params)?;
    conn.execute("INSERT OR IGNORE INTO made_sounds VALUES (?1, ?2, ?3)", params![info.hash, sound.hash, serde_json::to_string(params).expect("numbers serialise")]).map_err(db)?;
    Ok(info)
}

/// The made sound that has this hash among the media.
pub fn made(conn: &Connection, media: &str) -> Result<Option<(Sound, EffectParams)>> {
    if !super::has_table(conn, "made_sounds")? {
        return Ok(None);
    }
    let row: Option<(String, String)> = conn.query_row("SELECT sound, params FROM made_sounds WHERE media = ?1", [media], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(db)?;
    let Some((hash, params)) = row else { return Ok(None) };
    let found = find_sound(conn, &hash)?.filter(|r| r.hash == hash).ok_or_else(|| corrupt(format!("the sound file {hash} is missing")))?;
    let params = serde_json::from_str(&params).map_err(|e| corrupt(format!("the values of a sound are unreadable: {e}")))?;
    Ok(Some((Sound::parse(&found.source).map_err(|e| unread(conn, e))?, params)))
}

/// The hashes of all made sounds of the project.
pub fn all_made(conn: &Connection) -> Result<Vec<String>> {
    if !super::has_table(conn, "made_sounds")? {
        return Ok(Vec::new());
    }
    let mut q = conn.prepare("SELECT media FROM made_sounds").map_err(db)?;
    let rows = q.query_map([], |r| r.get(0)).map_err(db)?;
    rows.map(|r| r.map_err(db)).collect()
}
