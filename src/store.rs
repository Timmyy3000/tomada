//! The `.toma` project file: one SQLite database holding embedded assets,
//! the index of linked media and the full edit history. History is a tree:
//! every revision names its parent and each branch is a named pointer to a
//! tip. State is never stored; it is rebuilt from the stored operations along
//! a revision's ancestry and checked against each revision's hash.
//!
//! To keep a long history quick to open, a commit now and then also stores
//! the state it reached in the optional `snapshots` table. A snapshot is a
//! copy, never the source: it is used only after it has been checked against
//! the history, and a file without the table, or with a bad one, opens the
//! same way, only slower. See [`replay`].

use std::borrow::Borrow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use sha2::{Digest, Sha256};

use crate::contract::*;
use crate::effects::builtin;
use crate::sequence::Touched;
use crate::state::{self, sha256_hex, state_hash, AssetCheck};
use crate::timeline::{Library, Media};
use crate::{image, media, shape, svg, text, timing};

pub mod effects;
pub mod brought;
mod left;
pub mod transcripts;

/// "TOMA" in ASCII, stored as SQLite's application_id.
const APPLICATION_ID: i64 = 0x544F_4D41;
const FORMAT: i64 = 2;
pub const MAIN: &str = "main";
/// Added in format 2. Format 1 files (M0) gain them on first open.
const FORMAT_2: &str = "
    CREATE TABLE branches (name TEXT PRIMARY KEY, tip INTEGER NOT NULL REFERENCES revisions(id), origin INTEGER NOT NULL REFERENCES revisions(id)) WITHOUT ROWID;
    CREATE TABLE media (hash TEXT PRIMARY KEY, info TEXT NOT NULL, video_index TEXT NOT NULL) WITHOUT ROWID;
    INSERT INTO branches SELECT 'main', max(id), 0 FROM revisions;
    PRAGMA user_version = 2;";
pub const MAX_ASSET_BYTES: u64 = 16 * 1024 * 1024;
/// Aggregate budget for everything embedded in one project. No row is read but those that are used, so opening one and
/// looking at it take as long however much there is. To bring in something new SQLite reads a few of the others on the
/// way to its place, and a copy takes the time to write it.
pub const MAX_EMBEDDED_BYTES: u64 = 1024 * 1024 * 1024;
/// Beyond that, for what an edit brings in by itself: the drawing of a path or a graph, a bundled font. A project
/// that is full of models still takes a word.
const RESERVE: u64 = 16 * 1024 * 1024;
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

pub fn create(path: &Path, canvas: Canvas, timeline: Option<Timeline>) -> Result<Connection> {
    let ok = |v: u32| (16..=MAX_CANVAS).contains(&v);
    if !ok(canvas.width) || !ok(canvas.height) {
        return Err(Error::new(Code::InvalidRequest, format!("width and height must be between 16 and {MAX_CANVAS}")));
    }
    if let Some(tl) = &timeline {
        let fps = tl.frame_rate;
        if fps < Time::int(1) || fps > Time::int(240) || fps.den() > 1_000_000 || !(8000..=192_000).contains(&tl.audio_rate) {
            return Err(Error::new(Code::InvalidRequest, "frame_rate must be between 1 and 240 (for example 30 or \"30000/1001\") and audio_rate between 8000 and 192000"));
        }
    }
    if let Some(journal) = beside(path)? {
        // None of this film's, and SQLite would delete it.
        left::aside(&journal)?;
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
    let initial = State { name: None, canvas, background: None, layers: Vec::new(), timeline, layer_groups: Vec::new(), moments: Vec::new(), sequences: Vec::new() };
    tx.execute("INSERT INTO meta VALUES ('contract', ?1), ('canvas', ?2)", params![CONTRACT_VERSION, serde_json::to_string(&canvas).unwrap()])
        .map_err(db)?;
    if let Some(tl) = &initial.timeline {
        tx.execute("INSERT INTO meta VALUES ('timeline', ?1)", params![serde_json::to_string(tl).unwrap()]).map_err(db)?;
    }
    tx.execute("INSERT INTO revisions (id, kind, ops, inverse, state_hash) VALUES (0, 'create', '[]', '[]', ?1)", params![state_hash(&initial)])
        .map_err(db)?;
    tx.execute_batch(FORMAT_2).map_err(db)?;
    record_step(&tx, 0, &Changes::default())?;
    tx.commit().map_err(db)?;
    Ok(conn)
}

/// Look at the files SQLite opens by itself with a project, before it does. A
/// project may come from somebody else, with these beside it. None of them may
/// be a link, and an unfinished change (`-journal`) may not name a further file,
/// which SQLite would look for wherever that is; the engine never writes one that does.
/// Gives the unfinished change, if there is one with anything in it: see [`left`].
fn beside(path: &Path) -> Result<Option<std::path::PathBuf>> {
    let refuse = |file: &Path, why: &str| -> Result<Option<std::path::PathBuf>> { Err(Error::new(Code::UnsafePath, format!("{} {why}, and the engine does not follow it. If the project came from somebody else, ask for the .toma file alone; if it is yours, move that file away and open the project again", file.display()))) };
    let mut journal = None;
    for ending in ["-journal", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(ending);
        let file = std::path::PathBuf::from(name);
        let Ok(meta) = std::fs::symlink_metadata(&file) else { continue };
        if meta.is_symlink() {
            return refuse(&file, "is a link");
        }
        if ending == "-journal" && names_another(&file).unwrap_or(false) {
            return refuse(&file, "names another file");
        }
        if ending == "-journal" && meta.len() > 0 {
            journal = Some(file);
        }
    }
    Ok(journal)
}

/// Whether a rollback journal ends in the name of a super-journal: the name,
/// its length and sum as four bytes each, and the eight a journal is known by.
fn names_another(journal: &Path) -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(journal)?;
    let mut end = [0u8; 16];
    file.seek(SeekFrom::End(-16))?;
    file.read_exact(&mut end)?;
    Ok(end[8..] == [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7] && end[..4] != [0; 4])
}

/// A project holds tables and their indexes. No Tomada has written a view, a
/// trigger or a virtual table: one of those runs what the file says when a
/// table of that name is read or written, and may never come to an end. Told by
/// the words SQLite itself begins every table and index with, so that a row of
/// the schema that says it is a table and holds something else is refused too.
fn only_tables(conn: &Connection) -> Result<()> {
    let other = "SELECT 1 FROM main.sqlite_master WHERE (CASE type WHEN 'table' THEN sql LIKE 'CREATE TABLE %'
        WHEN 'index' THEN sql IS NULL OR sql LIKE 'CREATE INDEX %' OR sql LIKE 'CREATE UNIQUE INDEX %' END) IS NOT TRUE LIMIT 1";
    match conn.query_row(other, [], |_| Ok(())).optional().map_err(db)? {
        None => Ok(()),
        Some(()) => Err(corrupt("this project file holds a view, a trigger or a virtual table, which no Tomada writes. It is damaged, or somebody changed it: it is not opened")),
    }
}

static ONLY_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// From here on this process writes to no project (`--read-only`). SQLite holds
/// to that: an edit fails, and what is only kept to be quicker next time isn't
/// kept.
pub fn only_read() {
    ONLY_READ.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn open(path: &Path) -> Result<Connection> {
    open_within(path, std::time::Duration::from_secs(5))
}

/// [`open`] that gives way to a writer for as long as `patience`, also later.
pub fn open_within(path: &Path, patience: std::time::Duration) -> Result<Connection> {
    let journal = beside(path)?;
    let reads = ONLY_READ.load(std::sync::atomic::Ordering::Relaxed);
    // One that only reads plays none back: SQLite refuses the film then.
    if let Some(journal) = journal.as_ref().filter(|_| !reads) {
        left::settle(path, journal, patience)?;
    }
    let access = if reads { rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY } else { rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE };
    let conn = Connection::open_with_flags(path, access | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| Error::new(Code::NotFound, format!("cannot open project: {e}")))?;
    conn.busy_timeout(patience).map_err(db)?;
    let plain = only_tables(&conn);
    let pragma = |name: &str| conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0));
    match (pragma("application_id"), pragma("user_version")) {
        (Ok(APPLICATION_ID), Ok(FORMAT)) => plain.map(|()| conn),
        (Ok(APPLICATION_ID), Ok(1)) if reads => plain.and(Err(Error::new(Code::Unsupported, "this project has the first project format, which is made over when it is opened, and this engine only reads (--read-only)"))),
        (Ok(APPLICATION_ID), Ok(1)) => {
            plain?;
            // An M0 project: one line of history becomes the branch `main`.
            conn.execute_batch(&format!("BEGIN IMMEDIATE; {FORMAT_2} COMMIT;")).map_err(db)?;
            Ok(conn)
        }
        (Ok(APPLICATION_ID), Ok(v)) if v > FORMAT => Err(Error::new(Code::NewerFormat, format!("this project was saved by a newer Tomada (project format {v}; this engine reads up to {FORMAT}). {UPDATE}"))),
        (Ok(APPLICATION_ID), Ok(v)) => Err(corrupt(format!("project format {v} is not supported by this build (expects {FORMAT})"))),
        _ if reads && journal.is_some() => Err(Error::new(Code::Unsupported, "a save of this project was cut off, or is under way, and this engine only reads (--read-only). It can be read again once the project was opened in Tomada, or by an engine that may write")),
        _ => Err(corrupt("not a .toma project file")),
    }
}

/// The tip of `main`.
pub fn head(conn: &Connection) -> Result<i64> {
    tip(conn, MAIN)
}

/// The tip of a branch.
pub fn tip(conn: &Connection, branch: &str) -> Result<i64> {
    let tip: Option<i64> = conn.query_row("SELECT tip FROM branches WHERE name = ?1", [branch], |r| r.get(0)).optional().map_err(db)?;
    tip.ok_or_else(|| {
        let names: Vec<String> = branch_tips(conn).map(|b| b.into_iter().map(|(name, ..)| name).collect()).unwrap_or_default();
        Error::new(Code::NotFound, format!("no branch {branch:?}; branches are {names:?}. Create one with branch_create"))
    })
}

/// The revision a read of `branch` is of: the one given, which must be in the
/// history of the branch, or its tip.
pub fn on_branch(conn: &Connection, branch: &str, revision: Option<i64>) -> Result<i64> {
    let tip = tip(conn, branch)?;
    let Some(revision) = revision else { return Ok(tip) };
    // A union takes each row once, so a damaged file does not send this round in circles.
    let line = "WITH RECURSIVE line (id) AS (SELECT ?1 UNION SELECT parent FROM revisions JOIN line USING (id) WHERE parent IS NOT NULL) SELECT 1 FROM line WHERE id = ?2";
    match conn.query_row(line, [tip, revision], |_| Ok(())).optional().map_err(db)? {
        Some(()) => Ok(revision),
        None => Err(Error::new(Code::InvalidRequest, format!("revision {revision} is not in the history of branch {branch:?}, whose tip is {tip}. Leave out revision for the tip, or branch for a revision of any branch"))),
    }
}

pub(crate) fn branch_tips(conn: &Connection) -> Result<Vec<(String, i64, i64)>> {
    let mut q = conn.prepare("SELECT name, tip, origin FROM branches ORDER BY name != 'main', name").map_err(db)?;
    let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(db)?;
    rows.collect::<rusqlite::Result<_>>().map_err(db)
}

/// What undo and redo need to know of a revision.
struct Step {
    parent: Option<i64>,
    kind: RevisionKind,
    /// The edit an undo took back, or the undo a redo took back.
    answers: Option<i64>,
    label: Option<String>,
}

fn kind_named(revision: i64, kind: &str, conn: &Connection) -> Result<RevisionKind> {
    Ok(match kind {
        "create" => RevisionKind::Create,
        "edit" => RevisionKind::Edit,
        "undo" => RevisionKind::Undo,
        "redo" => RevisionKind::Redo,
        other => return Err(newer(conn, format!("revision {revision} is of a kind this engine does not know ({other:?})"))),
    })
}

/// Every revision as undo and redo see it, without its operations.
fn steps_of(conn: &Connection) -> Result<Vec<Step>> {
    let mut q = conn.prepare("SELECT id, parent, kind, undoes, label FROM revisions ORDER BY id").map_err(db)?;
    let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?, r.get(4)?))).map_err(db)?;
    let mut out = Vec::new();
    for (i, row) in rows.enumerate() {
        let (revision, parent, kind, answers, label): (i64, Option<i64>, String, Option<i64>, Option<String>) = row.map_err(db)?;
        let parent_ok = if i == 0 { parent.is_none() } else { parent.is_some_and(|p| (0..i as i64).contains(&p)) };
        if revision != i as i64 || !parent_ok || answers.is_some_and(|a| !(0..i as i64).contains(&a)) {
            return Err(corrupt(format!("history is broken at revision {revision}")));
        }
        out.push(Step { parent, kind: kind_named(revision, &kind, conn)?, answers, label });
    }
    Ok(out)
}

/// The revisions from `tip` back to the first, newest first.
fn back_from(all: &[Step], tip: i64) -> impl Iterator<Item = i64> + '_ {
    std::iter::successors(Some(tip), |id| all[*id as usize].parent)
}

/// The newest edit behind `tip` that has not been undone: what undo takes
/// back. An edit made again by a redo counts as an edit.
fn to_undo(all: &[Step], tip: i64) -> Option<i64> {
    undoable(all, tip).next()
}

/// Every edit behind `tip` that has not been undone, the newest first: what
/// one undo after the other takes back.
fn undoable(all: &[Step], tip: i64) -> impl Iterator<Item = i64> + '_ {
    let undone: std::collections::HashSet<i64> = back_from(all, tip).filter(|id| all[*id as usize].kind == RevisionKind::Undo).filter_map(|id| all[id as usize].answers).collect();
    back_from(all, tip).filter(move |id| matches!(all[*id as usize].kind, RevisionKind::Edit | RevisionKind::Redo) && !undone.contains(id))
}

/// The edit as it was first made, of one that redos have made again.
fn first_made(all: &[Step], mut id: i64) -> i64 {
    // Each is further back: `steps_of` has seen to that. The first of all is none, whatever a damaged file says.
    while id > 0 && all[id as usize].kind == RevisionKind::Redo {
        let undo = all[id as usize].answers.unwrap_or(0);
        id = all[undo as usize].answers.unwrap_or(0);
    }
    id
}

/// The undo redo takes back, and the edit it undid: along `line`, the newest
/// first, the first undo that no redo has answered. An edit met before it
/// means there is nothing to redo.
fn to_redo(all: &[Step], line: &[i64]) -> Option<(i64, i64)> {
    let mut answered: Vec<i64> = Vec::new();
    for id in line.iter().copied() {
        let step = &all[id as usize];
        match step.kind {
            RevisionKind::Redo => answered.extend(step.answers),
            RevisionKind::Undo if !answered.contains(&id) => return step.answers.map(|edit| (id, edit)),
            RevisionKind::Undo => {}
            RevisionKind::Edit | RevisionKind::Create => return None,
        }
    }
    None
}

/// Every branch, `main` first, with the hash of the state at its tip and
/// what undo and redo would do there.
pub fn branches(conn: &Connection) -> Result<Vec<Branch>> {
    branches_from(conn, &steps_of(conn)?)
}

/// Most characters a title has.
pub const MAX_TITLE: usize = 60;

/// A title as it is kept and shown, if it can be: a few characters of any
/// script, all of which can be seen or join those that can. A title may come
/// from somebody else's file: one that turns the direction of the text around
/// it, or hides something in it, is none.
fn as_title(title: &str) -> Option<&str> {
    let title = title.trim();
    let unseen = |c: char| {
        c.is_control()
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{e000}'..='\u{f8ff}' | '\u{fdd0}'..='\u{fdef}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{ffff}' | '\u{e0000}'..)
            || c as u32 & 0xfffe == 0xfffe
    };
    // These two and what picks a form of a letter only do something to others.
    let joins = |c: char| matches!(c, '\u{200c}' | '\u{200d}' | '\u{180b}'..='\u{180f}' | '\u{fe00}'..='\u{fe0f}');
    // Bytes first: a file can hold one of any length.
    (title.len() <= MAX_TITLE * 4 && title.chars().count() <= MAX_TITLE && !title.chars().any(unseen) && !title.chars().all(|c| joins(c) || c.is_whitespace())).then_some(title)
}

fn asked_title(title: &str) -> Result<&str> {
    as_title(title).ok_or_else(|| Error::new(Code::InvalidRequest, format!("a title is 1 to {MAX_TITLE} characters on one line, of any script, and none that cannot be seen")))
}

/// What the optional table `branch_notes` says of a branch: its title, and when
/// and by whom it was made. It is a table of its own, as an older engine writes
/// `branches` with three columns, and it passes this one by. Like the marks of
/// requests it may come from somebody else: what is not as it is written here
/// is not there.
pub(crate) fn branch_note(conn: &Connection, name: &str) -> (Option<String>, Option<Created>) {
    let read = || -> rusqlite::Result<(Option<String>, Option<Created>)> {
        let mut q = conn.prepare_cached("SELECT title, at, author FROM branch_notes WHERE name = ?1")?;
        let mut rows = q.query([name])?;
        let Some(r) = rows.next()? else { return Ok(Default::default()) };
        let text = |i: usize| -> rusqlite::Result<Option<&str>> {
            Ok(match r.get_ref(i)? {
                rusqlite::types::ValueRef::Text(t) if t.len() <= MAX_TITLE.max(MAX_AUTHOR) * 4 => std::str::from_utf8(t).ok(),
                _ => None,
            })
        };
        let title = text(0)?.and_then(as_title).map(str::to_string);
        let at = if let rusqlite::types::ValueRef::Integer(at) = r.get_ref(1)? { crate::history::moment(at) } else { None };
        let author = text(2)?.and_then(|a| as_kept(Some(a))).filter(|a| !a.chars().any(char::is_control)).map(str::to_string);
        Ok((title, at.map(|at| Created { at, author })))
    };
    read().unwrap_or_default()
}

/// What the newest step of a branch was, whose tip it is.
pub(crate) fn changed(conn: &Connection, tip: i64) -> Option<Changed> {
    // An undo is spoken of as the edit it took back.
    let row = "SELECT kind, CASE kind WHEN 'undo' THEN (SELECT label FROM revisions WHERE id = r.undoes) ELSE label END FROM revisions r WHERE id = ?1";
    let (kind, label): (String, Option<String>) = conn.query_row(row, [tip], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
    let at = noted(conn, tip, tip).remove(&tip).and_then(|n| n.0).and_then(crate::history::moment);
    Some(Changed { kind: kind_named(tip, &kind, conn).ok()?, at, author: author(conn, tip), label })
}

const BRANCH_NOTES: &str = "CREATE TABLE IF NOT EXISTS branch_notes (name TEXT PRIMARY KEY, title TEXT, at INTEGER, author TEXT)";

/// Give a branch another title, or none. It is no edit: the history, every
/// hash and the branch's `name` stay.
pub fn branch_title(conn: &mut Connection, name: &str, title: Option<&str>) -> Result<Branch> {
    let title = title.map(asked_title).transpose()?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    tip(&tx, name)?;
    if branch_note(&tx, name).0.as_deref() != title {
        tx.execute_batch(BRANCH_NOTES).map_err(db)?;
        tx.execute("INSERT INTO branch_notes (name, title) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET title = excluded.title", params![name, title]).map_err(db)?;
    }
    let branch = branches(&tx)?.into_iter().find(|b| b.name == name).ok_or_else(|| corrupt("branch vanished"))?;
    tx.commit().map_err(db)?;
    Ok(branch)
}

fn branches_from(conn: &Connection, all: &[Step]) -> Result<Vec<Branch>> {
    let mut out = Vec::new();
    for (name, tip, origin) in branch_tips(conn)? {
        if !(0..all.len() as i64).contains(&tip) {
            return Err(corrupt(format!("branch {name:?} does not point into the history")));
        }
        let state_hash: String = conn.query_row("SELECT state_hash FROM revisions WHERE id = ?1", [tip], |r| r.get(0)).map_err(db)?;
        let (undo, redo) = (to_undo(all, tip), to_redo(all, &back_from(all, tip).collect::<Vec<_>>()));
        let label = |id: Option<i64>| id.and_then(|id| all[id as usize].label.clone());
        let (title, created) = branch_note(conn, &name);
        let changed = changed(conn, tip);
        out.push(Branch { name, title, changed, created, tip, origin, state_hash, can_undo: undo.is_some(), can_redo: redo.is_some(), undo_label: label(undo), redo_label: label(redo.map(|(_, edit)| edit)) });
    }
    Ok(out)
}

/// For a Tomada that is too old, for an agent that began before Tomada was updated, whose engine is the old one until
/// it is opened again, and for an agent whose engine is the copy that `npx tomada setup` made (npm/tomada/lib/copy.js).
const UPDATE: &str = "Update Tomada, if that isn't done yet, then close the agent and open it again: it keeps the engine it began with. If `npx tomada setup` connected the agent, the person updates that engine with `npx tomada@latest setup`, in a terminal of their own outside this project's folder";

/// The newest contract any engine that committed to this file spoke, when
/// it is newer than this one's.
fn written_by_newer(conn: &Connection) -> Option<String> {
    let by: String = conn.query_row("SELECT value FROM meta WHERE key = 'written_by'", [], |r| r.get(0)).ok()?;
    (version(&by)? > version(CONTRACT_VERSION)?).then_some(by)
}

fn version(contract: &str) -> Option<(u64, u64, u64)> {
    let mut parts = contract.split('.').map(|p| p.parse::<u64>().ok());
    match (parts.next()??, parts.next()??, parts.next()??, parts.next()) {
        (a, b, c, None) => Some((a, b, c)),
        _ => None,
    }
}

/// Something in the file this engine cannot read. When a newer engine has
/// written to the file, that is the reason and the file is sound; otherwise
/// the file is damaged.
fn newer(conn: &Connection, what: String) -> Error {
    match written_by_newer(conn) {
        Some(by) => Error::new(Code::NewerFormat, format!("this project was saved by a newer Tomada (contract {by}; this engine speaks {CONTRACT_VERSION}): {what}. {UPDATE}")),
        None => corrupt(what),
    }
}

/// Record that this engine has committed to the file, when no engine as new has.
fn sign(tx: &Connection) -> Result<()> {
    let by: Option<String> = tx.query_row("SELECT value FROM meta WHERE key = 'written_by'", [], |r| r.get(0)).optional().map_err(db)?;
    if by.as_deref().and_then(version) < version(CONTRACT_VERSION) {
        tx.execute("INSERT INTO meta VALUES ('written_by', ?1) ON CONFLICT (key) DO UPDATE SET value = excluded.value", [CONTRACT_VERSION]).map_err(db)?;
    }
    Ok(())
}

const BRANCH_NAME: &str = "a branch name is 1 to 64 characters of a-z, A-Z, 0-9, '-' or '_'";

pub(crate) fn is_branch_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Name an existing revision as the start of a new line of edits. Repeating
/// the same call is a no-op, even after the branch has moved on or has got
/// another title.
pub fn branch_create(conn: &mut Connection, name: &str, revision: i64, title: Option<&str>, author: Option<&str>) -> Result<Branch> {
    let title = title.map(asked_title).transpose()?;
    if !is_branch_name(name) {
        return Err(Error::new(Code::InvalidRequest, BRANCH_NAME));
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    let known: Option<i64> = tx.query_row("SELECT origin FROM branches WHERE name = ?1", [name], |r| r.get(0)).optional().map_err(db)?;
    match known {
        Some(origin) if origin == revision => {}
        Some(origin) => return Err(Error::new(Code::InvalidRequest, format!("branch {name:?} already exists, created from revision {origin}; choose another name"))),
        None => {
            let exists: Option<i64> = tx.query_row("SELECT id FROM revisions WHERE id = ?1", [revision], |r| r.get(0)).optional().map_err(db)?;
            if exists.is_none() {
                return Err(Error::new(Code::NotFound, format!("no revision {revision} to branch from")));
            }
            tx.execute("INSERT INTO branches VALUES (?1, ?2, ?2)", params![name, revision]).map_err(db)?;
            tx.execute_batch(BRANCH_NOTES).map_err(db)?;
            let note = tx.execute("INSERT OR REPLACE INTO branch_notes (name, title, at, author) VALUES (?1, ?2, ?3, ?4)", params![name, title, crate::history::now(), as_kept(author)]);
            // Without a title a table of that name in some other shape is no reason to make no branch.
            if title.is_some() {
                note.map_err(db)?;
            }
        }
    }
    let branch = branches(&tx)?.into_iter().find(|b| b.name == name).ok_or_else(|| corrupt("branch vanished"))?;
    tx.commit().map_err(db)?;
    Ok(branch)
}

fn initial(conn: &Connection) -> Result<State> {
    let meta = |key: &str| conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get::<_, String>(0)).optional().map_err(db);
    let canvas = json(&meta("canvas")?.ok_or_else(|| corrupt("project has no canvas"))?, "canvas")?;
    let timeline = match meta("timeline")? {
        Some(s) => Some(json(&s, "timeline")?),
        None => None,
    };
    Ok(State { name: None, canvas, background: None, layers: Vec::new(), timeline, layer_groups: Vec::new(), moments: Vec::new(), sequences: Vec::new() })
}

pub fn revisions(conn: &Connection) -> Result<Vec<Revision>> {
    let mut out: Vec<Revision> = stored(conn)?.0.into_iter().map(Arc::unwrap_or_clone).collect();
    for (revision, author) in authors(conn) {
        if let Some(r) = out.get_mut(revision as usize) {
            r.author = Some(author);
        }
    }
    Ok(out)
}

/// Who made each revision that records it, from the optional `authors`
/// table. A file without the table, as every file made before contract
/// 0.17.0 is, records no authors; an engine older than that ignores it.
fn authors(conn: &Connection) -> Vec<(i64, String)> {
    let read = || -> rusqlite::Result<Vec<(i64, String)>> {
        let mut q = conn.prepare("SELECT revision, author FROM authors ORDER BY revision")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    };
    read().unwrap_or_default()
}

/// Who made one revision, when the file records it.
pub fn author(conn: &Connection, revision: i64) -> Option<String> {
    conn.query_row("SELECT author FROM authors WHERE revision = ?1", [revision], |r| r.get(0)).ok()
}

/// The longest author name kept; a longer one is cut at a character boundary.
pub const MAX_AUTHOR: usize = 200;

/// An author's name as a file has it.
fn as_kept(author: Option<&str>) -> Option<&str> {
    let author = author.map(str::trim).filter(|a| !a.is_empty())?;
    let mut end = author.len().min(MAX_AUTHOR);
    while !author.is_char_boundary(end) {
        end -= 1;
    }
    Some(&author[..end])
}

fn record_author(tx: &Connection, revision: i64, author: Option<&str>) -> Result<()> {
    let Some(author) = as_kept(author) else {
        return Ok(());
    };
    tx.execute_batch("CREATE TABLE IF NOT EXISTS authors (revision INTEGER PRIMARY KEY, author TEXT NOT NULL)").map_err(db)?;
    tx.execute("INSERT OR REPLACE INTO authors VALUES (?1, ?2)", params![revision, author]).map_err(db)?;
    Ok(())
}

/// Who makes a revision, and for which request.
#[derive(Clone, Copy, Default)]
pub struct By<'a> {
    /// Such as the name an MCP client gives itself.
    pub author: Option<&'a str>,
    /// See [`request_mark`].
    pub request: Option<&'a str>,
}

/// How many hex digits stand for a request.
const MARK: usize = 16;

/// What stands for a request in a project: a short hash of who asks and what
/// they call it, so that no id of a chat is in a file that goes elsewhere.
pub fn request_mark(author: Option<&str>, request: &str) -> Option<String> {
    let request = request.trim();
    (!request.is_empty()).then(|| sha256_hex(&serde_json::to_vec(&(author, request)).unwrap())[..MARK].to_string())
}

/// What belongs together, by revision: the request an edit was made for, and
/// for one of several undos made as one the first of them.
#[derive(Default)]
struct Marks {
    request: HashMap<i64, String>,
    together: HashMap<i64, i64>,
}

/// From the optional `requests` table. Like the authors it is no part of the
/// history, and a file without it has every edit by itself. A project can come
/// from somebody else, and agents read these: a mark that is not as
/// [`request_mark`] writes them is none.
fn marked(conn: &Connection) -> Marks {
    let read = || -> rusqlite::Result<Marks> {
        let mut q = conn.prepare("SELECT revision, request, together FROM requests")?;
        let mut rows = q.query([])?;
        let mut out = Marks::default();
        while let Some(r) = rows.next()? {
            let revision = r.get(0)?;
            // Looked at where it lies: it can be of any kind and length.
            if let rusqlite::types::ValueRef::Text(mark) = r.get_ref(1)? {
                if mark.len() == MARK && mark.iter().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
                    out.request.insert(revision, String::from_utf8_lossy(mark).into_owned());
                }
            }
            r.get::<_, Option<i64>>(2)?.map(|v| out.together.insert(revision, v));
        }
        Ok(out)
    };
    read().unwrap_or_default()
}

/// A table of that name in some other shape takes no marks, and the step is kept all the same.
fn mark_as(tx: &Connection, revision: i64, request: Option<&str>, together: Option<i64>) {
    if request.is_none() && together.is_none() {
        return;
    }
    let write = || -> rusqlite::Result<()> {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS requests (revision INTEGER PRIMARY KEY, request TEXT, together INTEGER)")?;
        tx.execute("INSERT OR REPLACE INTO requests (revision, request, together) VALUES (?1, ?2, ?3)", params![revision, request, together])?;
        Ok(())
    };
    let _ = write();
}

fn record_by(tx: &Connection, revision: i64, by: By) -> Result<()> {
    record_author(tx, revision, by.author)?;
    mark_as(tx, revision, by.request, None);
    Ok(())
}

/// Note beside a revision when it was made and how much it did. Like the
/// authors it is no part of the history: an older engine passes it by, and a
/// file without it is as sound.
fn record_step(tx: &Connection, revision: i64, changes: &Changes) -> Result<()> {
    tx.execute_batch("CREATE TABLE IF NOT EXISTS steps (revision INTEGER PRIMARY KEY, at INTEGER, changes TEXT)").map_err(db)?;
    tx.execute("INSERT OR REPLACE INTO steps VALUES (?1, ?2, ?3)", params![revision, crate::history::now(), serde_json::to_string(changes).unwrap()]).map_err(db)?;
    Ok(())
}

/// When a revision was made and how much it did, where the file says.
type Noted = (Option<i64>, Option<Changes>);

/// What [`record_step`] noted of revisions `from ..= to`. A table of another
/// shape, or none, says nothing.
fn noted(conn: &Connection, from: i64, to: i64) -> HashMap<i64, Noted> {
    let read = || -> rusqlite::Result<HashMap<i64, Noted>> {
        let mut q = conn.prepare("SELECT revision, at, changes FROM steps WHERE revision BETWEEN ?1 AND ?2")?;
        let rows = q.query_map([from, to], |r| Ok((r.get(0)?, (r.get(1)?, r.get::<_, Option<String>>(2)?.and_then(|c| serde_json::from_str(&c).ok())))))?;
        rows.collect()
    };
    read().unwrap_or_default()
}

/// Counted steps of files from before they were noted, by a hash of the
/// history up to each, so that a list is counted once in a process. None: a
/// step that cannot be made again.
type Counted = HashMap<[u8; 32], Option<Changes>>;
static COUNTED: std::sync::LazyLock<std::sync::Mutex<Counted>> = std::sync::LazyLock::new(Default::default);
const MOST_COUNTED: usize = 20_000;

/// How much the steps at the places `wanted` of `chain`, in order, did, found
/// by making them again. Every step passed on the way is counted and kept, so
/// that paging back through a long history makes it again once, not for every
/// page. A step that cannot be made again leaves itself and those up to the
/// next snapshot uncounted, and fails nothing.
fn count_again(conn: &Connection, all: &[Arc<Revision>], marks: &[[u8; 32]], chain: &[i64], wanted: &[usize]) -> Result<HashMap<usize, Changes>> {
    let first = initial(conn)?;
    let sums = sums(&first, chain, marks);
    let mut out = HashMap::new();
    let mut open = Vec::new();
    {
        let kept = COUNTED.lock().unwrap_or_else(|e| e.into_inner());
        for &i in wanted {
            match kept.get(&sums[i]) {
                Some(Some(changes)) => drop(out.insert(i, changes.clone())),
                Some(None) => {}
                None => open.push(i),
            }
        }
    }
    let (Some(&low), Some(&high)) = (open.first(), open.last()) else { return Ok(out) };
    let snaps = snapshots_on(conn, chain, &sums);
    let held = |i: &usize| snapshot(conn, &all[chain[*i] as usize]).map(|s| (*i + 1, s));
    let (from, state) = snaps.iter().rev().filter(|i| **i < low).find_map(held).unwrap_or((0, first));
    let mut state = Some(state);
    let mut found: Counted = HashMap::new();
    for i in from..=high {
        if state.is_none() && i > 0 && snaps.binary_search(&(i - 1)).is_ok() {
            state = held(&(i - 1)).map(|s| s.1);
        }
        let changes = state.take().and_then(|was| {
            let mut now = was.clone();
            step(&mut now, &all[chain[i] as usize], all).ok()?;
            let changes = crate::history::changes(&was, &now);
            state = Some(now);
            Some(changes)
        });
        if let (Some(changes), Ok(_)) = (&changes, open.binary_search(&i)) {
            out.insert(i, changes.clone());
        }
        found.insert(sums[i], changes);
    }
    let mut kept = COUNTED.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() + found.len() > MOST_COUNTED {
        kept.clear();
    }
    kept.extend(found);
    Ok(out)
}

/// The edits and redos of a line whose work is there at `tip`: all that no
/// undo took back, and of what lies before a step back to a revision, what was
/// there at that one. An undo in a scene need not follow the edit it takes back.
fn in_place(all: &[Arc<Revision>], tip: i64) -> std::collections::HashSet<i64> {
    let (mut there, mut gone, mut answered) = (std::collections::HashSet::new(), std::collections::HashSet::new(), std::collections::HashSet::new());
    let mut at = Some(tip);
    while let Some(rev) = at.and_then(|id| all.get(id as usize)) {
        let undone = gone.contains(&rev.revision);
        let mut next = rev.parent;
        match rev.kind {
            RevisionKind::Create => drop(there.insert(rev.revision)),
            RevisionKind::Undo if answered.contains(&rev.revision) => {}
            RevisionKind::Undo => gone.extend(rev.undoes),
            RevisionKind::Edit | RevisionKind::Redo if undone => {}
            RevisionKind::Edit | RevisionKind::Redo => {
                answered.extend(rev.redoes);
                next = goes_back_to(&rev.ops).or(next);
                // The edit it makes again is there with it, also when what lies between is passed over.
                let mut id = rev.revision;
                there.insert(id);
                while let Some(edit) = all.get(id as usize).and_then(|r| all.get(r.redoes? as usize)?.undoes).filter(|edit| *edit < id) {
                    there.insert(edit);
                    id = edit;
                }
            }
        }
        // Always further back: a damaged row does not send this round in circles.
        at = next.filter(|id| (0..rev.revision).contains(id));
    }
    there
}

/// The edit that a redo makes again, or the revision itself.
fn made_first(all: &[Arc<Revision>], rev: &Revision) -> i64 {
    let mut id = rev.revision;
    while let Some(edit) = all.get(id as usize).and_then(|r| all.get(r.redoes? as usize)?.undoes).filter(|edit| *edit < id) {
        id = edit;
    }
    id
}

/// The operations that take a revision back, as they are stored. Of one that
/// goes back to a step, which holds what differs, and one that cannot be read, none.
fn undoing(conn: &Connection, revision: i64) -> Vec<serde_json::Value> {
    let read = conn.query_row("SELECT inverse FROM revisions WHERE id = ?1", [revision], |r| r.get::<_, String>(0));
    read.ok().and_then(|ops| serde_json::from_str(&ops).ok()).unwrap_or_default()
}

/// The revision a step makes everything as it was at, if it does that.
fn goes_back_to(ops: &[Op]) -> Option<i64> {
    ops.iter().find_map(|op| if let Op::RestoreState { revision, .. } = op { Some(*revision) } else { None })
}

/// The branch it takes that from, when it is not on the step's own line.
fn from_branch(ops: &[Op]) -> Option<&str> {
    ops.iter().find_map(|op| if let Op::RestoreState { branch, .. } = op { branch.as_deref() } else { None })
}

/// Most steps one page has.
pub const HISTORY_PAGE: u32 = 500;

/// A page of the history of a branch: `limit` steps before revision `before`,
/// the newest first, without their operations.
pub fn history_page(conn: &Connection, branch: &str, before: Option<i64>, limit: u32) -> Result<HistoryPage> {
    if !(1..=HISTORY_PAGE).contains(&limit) {
        return Err(Error::new(Code::InvalidRequest, format!("limit is 1 to {HISTORY_PAGE} steps")));
    }
    let tx = conn.unchecked_transaction().map_err(db)?;
    let (all, marks) = stored(&tx)?;
    well_formed(&all)?;
    let tip = tip(&tx, branch)?;
    if tip < 0 || tip >= all.len() as i64 {
        return Err(corrupt(format!("branch {branch:?} does not point into the history")));
    }
    let chain = ancestry(&all, tip);
    let end = before.map_or(chain.len(), |b| chain.partition_point(|id| *id < b));
    let start = end.saturating_sub(limit as usize);
    let page = &chain[start..end];
    let (Some(first), Some(last)) = (page.first(), page.last()) else {
        return Ok(HistoryPage { branch: branch.into(), steps: Vec::new(), total: chain.len() as i64, next: None });
    };
    let mut notes = noted(&tx, *first, *last);
    let open: Vec<usize> = (start..end).filter(|i| !notes.get(&chain[*i]).is_some_and(|n| n.1.is_some())).collect();
    let mut counted = if open.is_empty() { HashMap::new() } else { count_again(&tx, &all, &marks, &chain, &open)? };
    let taken_back: std::collections::HashSet<i64> = chain.iter().filter_map(|id| all[*id as usize].undoes).collect();
    let there = in_place(&all, tip);
    let requests = marked(&tx).request;
    let steps = (start..end).rev().map(|i| {
        let rev = &all[chain[i] as usize];
        let (at, changes) = notes.remove(&rev.revision).unwrap_or_default();
        // An undo is spoken of as the edit it took back.
        let of = rev.undoes.and_then(|edit| all.get(edit as usize)).unwrap_or(rev);
        let label = of.label.clone();
        HistoryStep {
            revision: rev.revision,
            parent: rev.parent,
            kind: rev.kind,
            undoes: rev.undoes,
            redoes: rev.redoes,
            restores: goes_back_to(&rev.ops).filter(|_| rev.kind != RevisionKind::Undo),
            branch: from_branch(&rev.ops).filter(|_| rev.kind != RevisionKind::Undo).map(str::to_string),
            batch_id: rev.batch_id.clone(),
            did: crate::history::did(&of.ops, &undoing(&tx, of.revision)),
            label,
            author: author(&tx, rev.revision),
            request: requests.get(&made_first(&all, rev)).cloned(),
            at: at.and_then(crate::history::moment),
            undone: taken_back.contains(&rev.revision) && !there.contains(&rev.revision),
            changes: changes.or_else(|| counted.remove(&i)),
        }
    });
    Ok(HistoryPage { branch: branch.into(), steps: steps.collect(), total: chain.len() as i64, next: (start > 0).then_some(*first) })
}

/// Make everything as it was at revision `to`, as one new edit at the tip of
/// `branch`: undo takes it back, and nothing that came after `to` is lost.
/// What is stored is what differs, not a copy. `batch_id` is a retry key as
/// in [`commit`], and like there it is kept with the revision. When all is
/// like that already nothing is stored, and the revision is the one there was.
pub fn restore(conn: &mut Connection, branch: &str, expected: i64, to: i64, batch_id: Option<&str>, by: By) -> Result<Restored> {
    make_as(conn, branch, expected, Like::Revision(to), batch_id, by)
}

/// Make everything on `main` as it is at the tip of the branch `name`, as one
/// new edit of `main`, in the way of [`restore`]. That branch stays as it is,
/// and so does the history of `main`: one undo takes this back.
pub fn branch_to_main(conn: &mut Connection, name: &str, expected: i64, batch_id: Option<&str>, by: By) -> Result<Restored> {
    if name == MAIN {
        return Err(Error::new(Code::InvalidRequest, "main is the main version already: name another branch"));
    }
    if !is_branch_name(name) {
        return Err(Error::new(Code::InvalidRequest, format!("{BRANCH_NAME}; this one cannot be named in a step")));
    }
    make_as(conn, MAIN, expected, Like::Branch(name), batch_id, by)
}

/// What a step makes everything like.
#[derive(Clone, Copy)]
enum Like<'a> {
    /// This one, behind it on its own line.
    Revision(i64),
    /// The tip of this branch.
    Branch(&'a str),
}

fn make_as(conn: &mut Connection, branch: &str, expected: i64, like: Like, batch_id: Option<&str>, by: By) -> Result<Restored> {
    if batch_id.is_some_and(|b| b.is_empty() || b.len() > 200) {
        return Err(Error::new(Code::InvalidRequest, "batch_id is limited to 1..200 bytes"));
    }
    let request = match like {
        Like::Revision(to) => serde_json::to_vec(&("restore", branch, expected, to)),
        Like::Branch(name) => serde_json::to_vec(&("branch_to_main", name, expected)),
    };
    let request_hash = sha256_hex(&request.unwrap());
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    if let Some(batch_id) = batch_id {
        let prior: Option<(i64, Option<String>, String)> =
            tx.query_row("SELECT id, request_hash, state_hash FROM revisions WHERE batch_id = ?1", [batch_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(db)?;
        if let Some((revision, hash, state_hash)) = prior {
            if hash.as_deref() != Some(request_hash.as_str()) {
                return Err(Error::new(Code::BatchConflict, format!("batch_id {batch_id:?} was already committed as revision {revision} with different content")));
            }
            let changes = noted(&tx, revision, revision).remove(&revision).and_then(|n| n.1);
            let notes = kept_notes(&tx, revision).unwrap_or_default();
            // The branch may have moved on since: what was taken then counts.
            let to = match like {
                Like::Revision(to) => to,
                Like::Branch(_) => stored(&tx)?.0.get(revision as usize).and_then(|r| goes_back_to(&r.ops)).ok_or_else(|| corrupt(format!("revision {revision} does not say what it made everything like")))?,
            };
            return Ok(Restored { revision, restored_revision: to, state_hash, changes, retried: true, notes });
        }
    }
    let head = tip(&tx, branch)?;
    if expected != head {
        return Err(stale(branch, expected, head));
    }
    let base = rebuild(&tx, Some(head), true)?;
    let (all, marks) = stored(&tx)?;
    let (to, name) = match like {
        Like::Revision(to) => (to, None),
        Like::Branch(name) => (tip(&tx, name)?, Some(name)),
    };
    let behind = ancestry(&all, head).binary_search(&to).is_ok();
    if !behind && name.is_none() {
        return Err(Error::new(Code::NotFound, format!("revision {to} is not in the history of branch {branch:?}; history_list with a limit lists what is. To go on from a revision of another branch, use branch_create")));
    }
    let then = rebuild_from(&tx, Some(to), true, &all, &marks)?;
    let (Some(there), Some(back)) = (crate::history::between(&base.state, &then.state), crate::history::between(&then.state, &base.state)) else {
        let notes = vec![match name {
            None => format!("everything is as it was at revision {to} already: nothing changed, and there is no new revision"),
            Some(name) => format!("main is as branch {name:?} is already: nothing changed, and there is no new revision"),
        }];
        return Ok(Restored { revision: head, restored_revision: to, state_hash: base.hash, changes: Some(Changes::default()), retried: false, notes });
    };
    // Named only where it must be: an engine before 0.82.0 reads the other kind.
    let ops = vec![Op::RestoreState { revision: to, branch: name.filter(|_| !behind).map(str::to_string), patch: Box::new(there) }];
    let inverse = vec![Op::RestoreState { revision: head, branch: None, patch: Box::new(back) }];
    let label = match name {
        None => format!("As it was at step {to}"),
        Some(name) => format!("Main version from {}", branch_note(&tx, name).0.as_deref().unwrap_or(name)),
    };
    // Both ways are tried before either is stored.
    let revision = next_revision(&tx)?;
    let (mut state, mut again) = (base.state.clone(), then.state.clone());
    state::apply(&mut state, &ops[0], revision, 0, None)?;
    state::apply(&mut again, &inverse[0], revision, 0, None)?;
    if state_hash(&state) != then.hash || state_hash(&again) != base.hash {
        return Err(Error::new(Code::Corrupt, format!("the way back to revision {to} does not lead there; nothing was changed")));
    }
    // And held to what opening the project will hold them to.
    restores(&ops, &then.hash, revision, Some(head), &all)?;
    restores(&inverse, &base.hash, revision, Some(head), &all)?;
    let ops_json = serde_json::to_string(&ops).unwrap();
    tx.execute(
        "INSERT INTO revisions (id, parent, kind, batch_id, request_hash, label, ops, inverse, state_hash) VALUES (?1, ?2, 'edit', ?3, ?4, ?5, ?6, ?7, ?8)",
        params![revision, head, batch_id, request_hash, label, ops_json, serde_json::to_string(&inverse).unwrap(), then.hash],
    )
    .map_err(db)?;
    advance(&tx, branch, head, revision)?;
    sign(&tx)?;
    record_by(&tx, revision, by)?;
    let changes = crate::history::changes(&base.state, &state);
    record_step(&tx, revision, &changes)?;
    keep(&tx, &base, revision, &ops_json, &state, &then.hash);
    let notes: Vec<String> = crate::notes::uncovered(&base.state, &state).into_iter().collect();
    if batch_id.is_some() && !notes.is_empty() {
        keep_notes(&tx, revision, &notes)?;
    }
    tx.commit().map_err(db)?;
    Ok(Restored { revision, restored_revision: to, state_hash: then.hash, changes: Some(changes), retried: false, notes })
}

/// A hash of what decides a revision's state as it is stored.
fn mark(revision: i64, parent: Option<i64>, ops: &str, state_hash: &str) -> [u8; 32] {
    let mut mark = Sha256::new();
    mark.update(revision.to_le_bytes());
    mark.update(parent.unwrap_or(-1).to_le_bytes());
    mark.update((ops.len() as u64).to_le_bytes());
    mark.update(ops);
    mark.update(state_hash);
    mark.finalize().into()
}

/// The hash of a history one revision longer.
fn link(sum: [u8; 32], mark: [u8; 32]) -> [u8; 32] {
    Sha256::new().chain_update(sum).chain_update(mark).finalize().into()
}

/// A revision as its row holds it, with what was made of the row.
struct Row {
    id: i64,
    parent: Option<i64>,
    kind: String,
    undoes: Option<i64>,
    batch_id: Option<String>,
    label: Option<String>,
    ops: String,
    state_hash: String,
    revision: Arc<Revision>,
    mark: [u8; 32],
}

impl Row {
    /// Whether the row read now holds what this one was made of, byte for byte.
    fn is(&self, r: &rusqlite::Row) -> rusqlite::Result<bool> {
        let text = |i: usize, was: Option<&str>| -> rusqlite::Result<bool> {
            Ok(match r.get_ref(i)? {
                rusqlite::types::ValueRef::Null => was.is_none(),
                rusqlite::types::ValueRef::Text(now) => was.map(str::as_bytes) == Some(now),
                _ => false,
            })
        };
        Ok(r.get::<_, i64>(0)? == self.id
            && r.get::<_, Option<i64>>(1)? == self.parent
            && text(2, Some(&self.kind))?
            && r.get::<_, Option<i64>>(3)? == self.undoes
            && text(4, self.batch_id.as_deref())?
            && text(5, self.label.as_deref())?
            && text(6, Some(&self.ops))?
            && text(7, Some(&self.state_hash))?)
    }

    fn read(r: &rusqlite::Row, conn: &Connection) -> Result<Row> {
        let read = || -> rusqlite::Result<_> { Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get::<_, String>(6)?, r.get::<_, String>(7)?)) };
        let (id, parent, kind, undoes, batch_id, label, ops, state_hash): (i64, Option<i64>, String, Option<i64>, Option<String>, Option<String>, String, String) = read().map_err(db)?;
        let named = kind_named(id, &kind, conn)?;
        // One column names the revision an undo or a redo answers.
        let (undone, redone) = if named == RevisionKind::Redo { (None, undoes) } else { (undoes, None) };
        let parsed = serde_json::from_str(&ops).map_err(|e| newer(conn, format!("the operations of revision {id} are unreadable: {e}")))?;
        let revision = Arc::new(Revision { revision: id, parent, kind: named, undoes: undone, redoes: redone, batch_id: batch_id.clone(), label: label.clone(), ops: parsed, state_hash: state_hash.clone(), author: None });
        let mark = mark(id, parent, &ops, &state_hash);
        Ok(Row { id, parent, kind, undoes, batch_id, label, ops, state_hash, revision, mark })
    }
}

/// The file of a project, also of one that a live preview has read into memory (see `Film::let_go`): what is remembered of
/// a project goes by it, and holds for the copy as well.
pub(crate) fn file_of(conn: &Connection) -> Option<String> {
    let named = conn.path().filter(|p| !p.is_empty()).map(str::to_string);
    let copied = || conn.prepare_cached("SELECT path FROM temp.came_from").ok()?.query_row([], |r| r.get::<_, String>(0)).ok();
    named.or_else(copied).filter(|p| !p.is_empty())
}

/// The rows of the histories read last, by project file, newest first. Every
/// read still reads every row of the file; only a row that is not the one
/// held here is parsed and hashed.
static ROWS: std::sync::Mutex<Vec<(String, Vec<Arc<Row>>)>> = std::sync::Mutex::new(Vec::new());
/// How many projects' rows are kept, and how many bytes of a project's rows
/// at the most: a larger one is read and parsed whole each time, as every
/// project was before.
const PROJECTS: usize = 2;
const MOST_ROWS: usize = 64 << 20;

/// Every revision, and beside each a hash of what decides its state as it
/// is stored: its number, its parent, its operations and its state hash.
fn stored(conn: &Connection) -> Result<(Vec<Arc<Revision>>, Vec<[u8; 32]>)> {
    let file = file_of(conn);
    let held = |rows: &std::sync::Mutex<Vec<(String, Vec<Arc<Row>>)>>| rows.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(of, _)| Some(of) == file.as_ref()).map(|(_, rows)| rows.clone());
    let before = held(&ROWS).unwrap_or_default();
    let mut q = conn.prepare("SELECT id, parent, kind, undoes, batch_id, label, ops, state_hash FROM revisions ORDER BY id").map_err(db)?;
    let mut rows = q.query([]).map_err(db)?;
    let mut now: Vec<Arc<Row>> = Vec::with_capacity(before.len() + 1);
    while let Some(r) = rows.next().map_err(db)? {
        let same = match before.get(now.len()) {
            Some(was) if was.is(r).map_err(db)? => Some(was.clone()),
            _ => None,
        };
        now.push(match same {
            Some(was) => was,
            None => {
                ROWS_READ.with(|n| n.set(n.get() + 1));
                Arc::new(Row::read(r, conn)?)
            }
        });
    }
    let out = now.iter().map(|row| (row.revision.clone(), row.mark)).unzip();
    let bytes: usize = now.iter().map(|row| row.ops.len()).sum();
    if let Some(file) = file.filter(|_| bytes <= MOST_ROWS) {
        let mut kept = ROWS.lock().unwrap_or_else(|e| e.into_inner());
        kept.retain(|(of, _)| *of != file);
        kept.insert(0, (file, now));
        kept.truncate(PROJECTS);
    }
    Ok(out)
}

/// States this process has already rebuilt and checked: the project file, a
/// revision, a hash of everything stored about that revision and its
/// ancestors, the state, and the hash of that. See [`replay`].
type Checked = Vec<(String, i64, [u8; 32], State)>;
static CHECKED: std::sync::Mutex<Checked> = std::sync::Mutex::new(Vec::new());
/// How many checked states are kept, newest first.
const KEPT: usize = 16;

thread_local! {
    static STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static ROWS_READ: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many revisions this thread has parsed, as they were not as it remembered them. For tests and measurements.
pub fn rows_read() -> u64 {
    ROWS_READ.with(|r| r.get())
}

/// How many revisions this thread has applied and checked while rebuilding
/// states. For tests and measurements.
pub fn steps() -> u64 {
    STEPS.with(|s| s.get())
}

/// A revision that does not replay in a file a newer engine has written was
/// most likely made by what that engine can do and this one cannot.
fn replay_failed(conn: &Connection, e: Error) -> Error {
    if e.code == Code::Corrupt { newer(conn, e.message) } else { e }
}

/// Hold a revision that makes the state what it was at another to that: it
/// does nothing else, the other lies behind it on its own line, or is an
/// earlier one when the step names the branch it is from, and both committed
/// the same state. What such a patch sets is checked by nothing else. The line
/// of another branch is not replayed for it; [`verify`] replays every one.
fn restores<R: Borrow<Revision>>(ops: &[Op], hash: &str, revision: i64, parent: Option<i64>, all: &[R]) -> Result<()> {
    let Some(of) = goes_back_to(ops) else { return Ok(()) };
    let behind = match from_branch(ops) {
        // Always an earlier one, as every parent is: nothing goes round in a circle.
        Some(name) => is_branch_name(name) && name != MAIN && (0..revision).contains(&of),
        None => std::iter::successors(parent, |id| all.get(*id as usize)?.borrow().parent).any(|id| id == of),
    };
    if ops.len() == 1 && behind && all.get(of as usize).is_some_and(|r| r.borrow().state_hash == hash) {
        return Ok(());
    }
    Err(corrupt(format!("a revision says it goes back to revision {of} and does not")))
}

fn step<R: Borrow<Revision>>(state: &mut State, rev: &Revision, all: &[R]) -> Result<()> {
    restores(&rev.ops, &rev.state_hash, rev.revision, rev.parent, all)?;
    STEPS.with(|s| s.set(s.get() + 1));
    for (k, op) in rev.ops.iter().enumerate() {
        state::apply(state, op, rev.revision, k, None).map_err(|e| corrupt(format!("revision {} does not replay: {}", rev.revision, e.message)))?;
    }
    if state_hash(state) != rev.state_hash {
        return Err(corrupt(format!("revision {} replays to a different state than was committed", rev.revision)));
    }
    crate::sequence::sound(state).map_err(|e| corrupt(format!("the scenes of revision {} are not in order: {}", rev.revision, e.message)))
}

/// Revision ids count up from 0 and every parent is an earlier revision.
fn well_formed<R: Borrow<Revision>>(all: &[R]) -> Result<()> {
    for (i, rev) in all.iter().map(Borrow::borrow).enumerate() {
        let parent_ok = if i == 0 { rev.parent.is_none() } else { rev.parent.is_some_and(|p| (0..i as i64).contains(&p)) };
        if rev.revision != i as i64 || !parent_ok {
            return Err(corrupt(format!("history is broken at revision {}", rev.revision)));
        }
    }
    Ok(())
}

/// A commit stores a snapshot once this many revisions lie between it and
/// the nearest one behind it.
pub const SNAPSHOT_EVERY: usize = 32;
/// Only the newest snapshots are kept, so they add a bounded amount to the file.
pub const SNAPSHOTS_KEPT: usize = 8;

/// A state rebuilt from the history.
struct Rebuilt {
    revision: i64,
    state: State,
    hash: String,
    /// The hash of every stored row that led to it.
    sum: [u8; 32],
    /// How many revisions lie between it and the nearest snapshot behind it.
    since: usize,
}

/// The revision and history hash of every stored snapshot. A file with no
/// snapshot table, or one that cannot be read, has none.
fn snapshots(conn: &Connection) -> Vec<(i64, Vec<u8>)> {
    let read = || -> rusqlite::Result<Vec<(i64, Vec<u8>)>> {
        let mut q = conn.prepare("SELECT revision, sum FROM snapshots ORDER BY revision")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.flatten().collect())
    };
    read().unwrap_or_default()
}

/// One hash per revision of `chain`, each covering all before it and the
/// state the project started from.
fn sums(first: &State, chain: &[i64], marks: &[[u8; 32]]) -> Vec<[u8; 32]> {
    let mut sum: [u8; 32] = Sha256::digest(state_hash(first)).into();
    let next = |id: &i64| {
        sum = link(sum, marks[*id as usize]);
        sum
    };
    chain.iter().map(next).collect()
}

/// The places on `chain` with a snapshot of this very history, oldest first.
fn snapshots_on(conn: &Connection, chain: &[i64], sums: &[[u8; 32]]) -> Vec<usize> {
    snapshots(conn).iter().filter_map(|(id, sum)| chain.binary_search(id).ok().filter(|i| sum.as_slice() == sums[*i].as_slice())).collect()
}

/// The state a snapshot holds, if it is the state that revision committed.
fn snapshot(conn: &Connection, rev: &Revision) -> Option<State> {
    let text: String = conn.query_row("SELECT state FROM snapshots WHERE revision = ?1", [rev.revision], |r| r.get(0)).ok()?;
    let state: State = serde_json::from_str(&text).ok()?;
    (state_hash(&state) == rev.state_hash && crate::sequence::sound(&state).is_ok()).then_some(state)
}

/// Store the state a new revision reached, if the nearest snapshot behind it
/// is far enough back. Snapshots are only a quicker way to the same answer,
/// so failing to store one is not an error.
fn keep(conn: &Connection, base: &Rebuilt, revision: i64, ops: &str, state: &State, hash: &str) {
    if base.since + 1 < SNAPSHOT_EVERY {
        return;
    }
    let sum = link(base.sum, mark(revision, Some(base.revision), ops, hash));
    let write = || -> rusqlite::Result<()> {
        conn.execute_batch("CREATE TABLE IF NOT EXISTS snapshots (revision INTEGER PRIMARY KEY, sum BLOB NOT NULL, state TEXT NOT NULL)")?;
        conn.execute("INSERT OR REPLACE INTO snapshots VALUES (?1, ?2, ?3)", params![revision, sum.as_slice(), serde_json::to_string(state).expect("state serialises")])?;
        conn.execute("DELETE FROM snapshots WHERE revision NOT IN (SELECT revision FROM snapshots ORDER BY revision DESC LIMIT ?1)", [SNAPSHOTS_KEPT as i64])?;
        Ok(())
    };
    let _ = write();
}

/// Rebuild the state at `revision` (the tip of `main` when `None`) from the
/// stored operations on its ancestry, checking every state hash on the way.
/// Sibling branches are never replayed. Returns the revision number, its
/// state and its hash.
///
/// Two shortcuts skip the oldest part of the ancestry, and both are taken
/// only when every stored row they skip is byte for byte the row that was
/// checked before. Each is tied to a hash of all those rows, and a row
/// changed behind the engine's back is a different hash: the shortcut is
/// passed over and the whole ancestry is checked again.
///
/// - A process keeps the states it has rebuilt, so it does not check the
///   same history twice.
/// - The project file may hold snapshots, stored by earlier commits. The
///   nearest one on the ancestry is used if its history hash matches and the
///   state it holds hashes to what that revision committed. A missing,
///   damaged or stale snapshot is passed over for the one before it, and
///   with none left the history is replayed from the start.
///
/// Every revision after the shortcut is applied and checked as always.
pub fn replay(conn: &Connection, revision: Option<i64>) -> Result<(i64, State, String)> {
    let r = rebuild(conn, revision, true)?;
    Ok((r.revision, r.state, r.hash))
}

/// [`replay`] with no shortcut: every revision of the ancestry is applied
/// and checked, whatever this process remembers or the file has stored.
pub fn replay_full(conn: &Connection, revision: Option<i64>) -> Result<(i64, State, String)> {
    let r = rebuild(conn, revision, false)?;
    Ok((r.revision, r.state, r.hash))
}

/// Drop every state this process has kept, as a new process would start.
/// For tests and measurements.
pub fn forget() {
    CHECKED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    ROWS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    MEDIA.lock().unwrap_or_else(|e| e.into_inner()).clear();
    COUNTED.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

fn rebuild(conn: &Connection, revision: Option<i64>, shortcuts: bool) -> Result<Rebuilt> {
    let clock = timing::start();
    let (all, marks) = stored(conn)?;
    well_formed(&all)?;
    timing::add("project: read its history", clock);
    rebuild_from(conn, revision, shortcuts, &all, &marks)
}

/// One consistent view for multi-part reads. Never reused across requests.
pub(crate) struct HistoryRead<'a> {
    pub tx: rusqlite::Transaction<'a>,
    all: Vec<Arc<Revision>>,
    marks: Vec<[u8; 32]>,
}

impl<'a> HistoryRead<'a> {
    pub fn new(conn: &'a Connection) -> Result<Self> {
        let tx = conn.unchecked_transaction().map_err(db)?;
        let (all, marks) = stored(&tx)?;
        well_formed(&all)?;
        Ok(Self { tx, all, marks })
    }

    pub fn replay(&self, revision: Option<i64>) -> Result<(i64, State, String)> {
        let r = rebuild_from(&self.tx, revision, true, &self.all, &self.marks)?;
        Ok((r.revision, r.state, r.hash))
    }

    pub fn branches(&self) -> Result<Vec<Branch>> {
        let mut steps = Vec::with_capacity(self.all.len());
        for r in &self.all {
            let answers = r.undoes.or(r.redoes);
            if answers.is_some_and(|a| !(0..r.revision).contains(&a)) {
                return Err(corrupt(format!("history is broken at revision {}", r.revision)));
            }
            steps.push(Step { parent: r.parent, kind: r.kind, answers, label: r.label.clone() });
        }
        branches_from(&self.tx, &steps)
    }

    pub fn library_counts(&self) -> Result<(i64, i64, i64)> {
        self.tx.query_row("SELECT count(*), coalesce(sum(length(bytes)), 0), (SELECT count(*) FROM media) FROM assets", [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(db)
    }
}

fn rebuild_from(conn: &Connection, revision: Option<i64>, shortcuts: bool, all: &[Arc<Revision>], marks: &[[u8; 32]]) -> Result<Rebuilt> {
    let target = match revision {
        Some(r) => r,
        None => head(conn)?,
    };
    if target < 0 || target >= all.len() as i64 {
        return Err(Error::new(Code::NotFound, format!("no revision {target}; the newest revision is {}", all.len() as i64 - 1)));
    }
    let clock = timing::start();
    let chain = ancestry(all, target);
    let mut state = initial(conn)?;
    let sums = sums(&state, &chain, marks);
    let file = file_of(conn);
    let mut from = 0;
    // The very state asked for is held already.
    let mut known = false;
    if let (true, Some(file)) = (shortcuts, &file) {
        let checked = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
        for (i, id) in chain.iter().enumerate().rev() {
            if let Some(found) = checked.iter().find(|c| &c.0 == file && c.1 == *id && c.2 == sums[i]) {
                state = found.3.clone();
                known = *id == target;
                from = i + 1;
                break;
            }
        }
    }
    // Places on the chain with a snapshot of this very history, oldest first.
    let mut snaps = snapshots_on(conn, &chain, &sums);
    if shortcuts {
        // Only one that reaches past what the process already holds is worth reading.
        while let Some(&i) = snaps.last().filter(|i| **i >= from) {
            if let Some(found) = snapshot(conn, &all[chain[i] as usize]) {
                state = found;
                from = i + 1;
                break;
            }
            snaps.pop();
        }
    }
    let clock = timing::add("project: the state it starts from", clock);
    for id in &chain[from..] {
        step(&mut state, &all[*id as usize], all).map_err(|e| replay_failed(conn, e))?;
    }
    let clock = timing::add("project: make its edits again and check each", clock);
    // Each way here has held the state against the hash that is stored with it.
    let hash = all[target as usize].state_hash.clone();
    let sum = *sums.last().expect("a chain holds its target");
    if let (true, Some(file)) = (shortcuts, file) {
        let mut checked = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
        // Another thread may have put it out since, or in a new form.
        match checked.iter().position(|c| c.0 == file && c.1 == target && c.2 == sum).filter(|_| known) {
            Some(at) => checked[..=at].rotate_right(1),
            None => {
                checked.retain(|c| !(c.0 == file && c.1 == target));
                checked.insert(0, (file, target, sum, state.clone()));
            }
        }
        checked.truncate(KEPT);
    }
    timing::add("project: keep it for the next read", clock);
    let since = chain.len() - 1 - snaps.last().copied().unwrap_or(0);
    Ok(Rebuilt { revision: target, state, hash, sum, since })
}

/// `target` and its ancestors, oldest first.
fn ancestry<R: Borrow<Revision>>(all: &[R], target: i64) -> Vec<i64> {
    let mut chain = vec![target];
    while let Some(parent) = all[*chain.last().unwrap() as usize].borrow().parent {
        chain.push(parent);
    }
    chain.reverse();
    chain
}

/// Rebuild every revision on every branch from scratch and verify each hash
/// and each branch pointer. Returns how many revisions were verified.
pub fn verify(conn: &Connection) -> Result<i64> {
    let all = revisions(conn)?;
    well_formed(&all)?;
    let mut states: Vec<State> = Vec::with_capacity(all.len());
    for rev in &all {
        let mut state = match rev.parent {
            Some(parent) => states[parent as usize].clone(),
            None => initial(conn)?,
        };
        step(&mut state, rev, &all).map_err(|e| replay_failed(conn, e))?;
        states.push(state);
    }
    for (name, tip, origin) in branch_tips(conn)? {
        let known = |r: i64| (0..all.len() as i64).contains(&r);
        if !known(tip) || !known(origin) || !ancestry(&all, tip).contains(&origin) {
            return Err(corrupt(format!("branch {name:?} does not point into the history")));
        }
    }
    Ok(all.len() as i64)
}

fn kind_of(stored: &str) -> AssetKind {
    match stored {
        "font" => AssetKind::Font,
        "svg" => AssetKind::Svg,
        "model" => AssetKind::Model,
        _ => AssetKind::Image,
    }
}

struct Check<'a>(&'a Connection);

/// What there is to say of the 3D scenes that an edit changed: what they take of what there is for one, where that is much,
/// and clear materials that are drawn as solid as the rest.
fn scenes_noted(conn: &Connection, before: &State, after: &State) -> Vec<String> {
    let of = |l: &'_ Layer| if let Layer::Scene(s) = l { Some(s.clone()) } else { None };
    let was = |s: &crate::contract::Scene| before.layers.iter().filter(|l| l.id() == s.id).find_map(of);
    // Only what is in it, and what moves in it: not when it is there.
    let changed = after.layers.iter().filter_map(of).map(|s| (was(&s), s)).filter(|(b, s)| !b.as_ref().is_some_and(|b| b.scene == s.scene && b.staging.keyframes == s.staging.keyframes));
    changed
        .filter_map(|(b, s)| {
            let laid = crate::solid::Laid::measured(&s.scene, &s.staging.keyframes, crate::solid::canvas(after, &s), |hash| Ok(std::sync::Arc::new(asset_bytes(conn, hash)?))).ok()?;
            Some([laid.used.note(&s.id), laid.clear_note(&s.id, b.as_ref().map(|b| &b.scene))])
        })
        .flatten()
        .flatten()
        .collect()
}

/// What was heard in a project's files.
struct Listened<'a>(&'a Connection, std::cell::RefCell<HashMap<String, Words>>);

/// Those of one file, once read. `None`: it was not listened to yet.
type Words = Option<std::rc::Rc<[crate::moments::Said]>>;

impl crate::moments::Heard for Listened<'_> {
    fn words(&self, media: &str) -> Result<Words> {
        if let Some(words) = self.1.borrow().get(media) {
            return Ok(words.clone());
        }
        let words = self.read(media)?;
        self.1.borrow_mut().insert(media.to_string(), words.clone());
        Ok(words)
    }
    fn name(&self, media: &str) -> String {
        Check(self.0).media(media).ok().flatten().map_or_else(|| media.to_string(), |m| m.name)
    }
}

impl Listened<'_> {
    fn read(&self, media: &str) -> Result<Words> {
        let kept = transcripts::of(self.0, media, crate::speech::RECIPE);
        let Some(audio) = Check(self.0).media(media)?.and_then(|m| m.audio).filter(|_| kept.done) else { return Ok(None) };
        let at = |n: usize| audio.start.plus(Time::int(n as i64).over(Time::int(crate::speech::RATE as i64))?);
        kept.words.into_iter().map(|w| Ok(crate::moments::Said { from: at(w.start)?, until: at(w.end)?, text: w.text })).collect::<Result<_>>().map(Some)
    }
}

impl AssetCheck for Check<'_> {
    fn kind(&self, hash: &str) -> Result<Option<AssetKind>> {
        let k: Option<String> = self.0.query_row(ASSET_KIND, [hash], |r| r.get(0)).optional().map_err(db)?;
        Ok(k.map(|k| kind_of(&k)))
    }
    fn shape_text(&self, t: &Text) -> Result<()> {
        let t = &crate::telling::with_every_digit(t);
        let fonts = std::iter::once(&t.font).chain(&t.fallback).map(|hash| asset_bytes(self.0, hash)).collect::<Result<Vec<_>>>()?;
        let fonts: Vec<&[u8]> = fonts.iter().map(Vec::as_slice).collect();
        let line = shape::layout(&fonts, t)?;
        if let Some(camera) = t.motion.as_ref().and_then(|m| m.camera.as_ref()) {
            crate::motion::rig::target(&line, t, &camera.target)?;
        }
        Ok(())
    }
    fn svg_paths(&self, hash: &str) -> Result<Vec<String>> {
        Ok(svg::parse(&asset_bytes(self.0, hash)?)?.paths.into_iter().map(|p| p.id).collect())
    }
    fn place_vector(&self, v: &Vector, outer: f64) -> Result<()> {
        let doc = svg::parse(&asset_bytes(self.0, &v.svg)?)?;
        let placed = svg::place(&doc, v)?;
        // Keys may draw it larger than it rests: judge it at that size too.
        let largest = crate::staging::largest_scale(&v.staging) * outer * v.figure.as_ref().map_or(1.0, |f| f.largest(&doc));
        if largest > 1.0 {
            svg::judge(&doc, &Vector { scale: v.scale * largest, ..v.clone() })?;
        }
        crate::figure::judge(&doc, v, largest.max(1.0))?;
        crate::figure::coloured(&doc, v)?;
        if v.motion.as_ref().is_some_and(|m| m.trim.is_some()) && !placed.iter().any(|p| p.stroke.is_some()) {
            return Err(Error::new(Code::InvalidOp, format!("motion.trim draws strokes over time, and the SVG of layer {:?} has no stroked path. Give a path a stroke and stroke-width in the SVG", v.id)));
        }
        Ok(())
    }
    fn svg(&self, hash: &str) -> Result<Vec<u8>> {
        asset_bytes(self.0, hash)
    }
    fn camera(&self, scene: &crate::contract::Scene, t: Time) -> Result<crate::effects::look::Camera> {
        let read = |hash: &str| Ok(std::sync::Arc::new(asset_bytes(self.0, hash)?));
        crate::solid::Laid::with(&scene.scene, &scene.staging.keyframes, crate::solid::seen::Canvas::LARGE, read, Some(&crate::solid::shelf::Files::nowhere()))?.seen(t)
    }
    fn lay_scene(&self, scene: &crate::solid::Space) -> Result<crate::solid::Past> {
        crate::solid::Laid::with(scene, &[], crate::solid::seen::Canvas::LARGE, |hash| Ok(std::sync::Arc::new(asset_bytes(self.0, hash)?)), Some(&crate::solid::shelf::Files::nowhere())).map(|laid| laid.past)
    }
    fn effect(&self, name: &str) -> Result<Option<(String, crate::effects::file::Manifest)>> {
        let row = effects::find(self.0, name)?;
        // The engine's own, unless the project has another of that name: a
        // clip or layer given one takes the version of today, copied into the
        // project with the edit.
        if row.as_ref().is_none_or(|r| r.hash != name && builtin::own(&r.hash)) {
            if let Some(file) = builtin::find(name) {
                effects::put(self.0, &file)?;
                return Ok(Some((file.hash.clone(), file.manifest.clone())));
            }
        }
        row.map(|r| Ok((r.hash, crate::effects::file::stored_manifest(&r.source).map_err(|e| effects::unread(self.0, e))?))).transpose()
    }
    fn missing_glyphs(&self, font: &str, text: &str) -> Result<Vec<char>> {
        text::missing_glyphs(&asset_bytes(self.0, font)?, text)
    }
    fn media(&self, hash: &str) -> Result<Option<MediaInfo>> {
        if let Some(scene) = crate::sequence::as_media(hash) {
            return Ok(Some(scene));
        }
        // Without its frame index, which is long and no edit asks for.
        let info: Option<String> = self.0.query_row("SELECT info FROM media WHERE hash = ?1", [hash], |r| r.get(0)).optional().map_err(db)?;
        match info {
            Some(info) => media_info(hash, &info).map(Some),
            None => effects::made(self.0, hash)?.map(|(sound, params)| sound.info(&params)).transpose(),
        }
    }
    fn sound(&self, name: &str, hash: Option<&str>, held: &crate::effects::EffectParams, given: &crate::effects::EffectParams) -> Result<crate::sounds::file::Ready> {
        let sound = effects::sound(self.0, hash.unwrap_or(name))?;
        if hash.is_some() && name != sound.recipe.name && name != sound.hash {
            return Err(Error::new(Code::InvalidOp, format!("the sound {} is named {:?}, not {name:?}", sound.hash, sound.recipe.name)));
        }
        let params = sound.filled(held, given)?;
        effects::put_made(self.0, &sound, &params)?;
        sound.ready(params)
    }
}

fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    let found: Option<i64> = conn.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |r| r.get(0)).optional().map_err(db)?;
    Ok(found.is_some())
}

fn stale(branch: &str, expected: i64, head: i64) -> Error {
    Error {
        code: Code::StaleRevision,
        message: format!(
            "expected_revision {expected} is not the tip of branch {branch:?}, which is at revision {head}. Read the current state, then retry with {head}; to edit from an older revision, start a new version with branch_create"
        ),
        head_revision: Some(head),
    }
}

/// The revision an edit goes on, which is the tip: where `expected` is an earlier one, only when nothing since then
/// meets what this one touches (see [`Touched::meets`]). Second: those since then. In a film without scenes everything meets.
fn onto(conn: &Connection, branch: &str, expected: i64, mine: &Touched) -> Result<(i64, Vec<Arc<Revision>>)> {
    let head = tip(conn, branch)?;
    if expected == head {
        return Ok((head, Vec::new()));
    }
    let all = stored(conn)?.0;
    let line = std::iter::successors(all.get(head as usize), |r| all.get(r.parent? as usize));
    let between: Vec<Arc<Revision>> = line.take_while(|r| r.revision > expected).cloned().collect();
    if between.last().is_none_or(|r| r.parent != Some(expected)) {
        return Err(stale(branch, expected, head));
    }
    meet(branch, expected, head, &between, mine)?;
    Ok((head, between))
}

/// Refuse an edit that touches what one of `between` did.
fn meet(branch: &str, expected: i64, head: i64, between: &[Arc<Revision>], mine: &Touched) -> Result<()> {
    let Some((met, theirs)) = between.iter().map(|r| (r, Touched::by(&r.ops, None))).find(|(_, t)| t.meets(mine)) else { return Ok(()) };
    let mut e = stale(branch, expected, head);
    // Without scenes there is nothing to tell apart.
    if !mine.scenes.is_empty() || !theirs.scenes.is_empty() {
        let what = match mine.scenes.intersection(&theirs.scenes).next() {
            Some(id) => format!("is in sequence {id:?} too"),
            None => "changed what is the film's and matters here".into(),
        };
        e.message = format!("{} {what}. {}", called(met), e.message);
    }
    Err(e)
}

/// A revision as it is spoken of.
fn called(r: &Revision) -> String {
    match &r.label {
        Some(label) => format!("revision {} ({label:?})", r.revision),
        None => format!("revision {}", r.revision),
    }
}

/// What to say of edits that came in since the one that was given as the newest.
fn came_between(between: &[Arc<Revision>]) -> Option<String> {
    let one = |r: &Arc<Revision>| {
        let t = Touched::by(&r.ops, None);
        let place = if t.scenes.is_empty() { "in the film itself".to_string() } else { format!("in sequence {}", t.scenes.iter().map(|s| format!("{s:?}")).collect::<Vec<_>>().join(", ")) };
        format!("{} {place}", called(r))
    };
    let some: Vec<String> = between.iter().take(3).map(one).collect();
    let more = if between.len() > 3 { format!(" and {} more", between.len() - 3) } else { String::new() };
    (!some.is_empty()).then(|| format!("meanwhile there was {}{more}: this went on top of it, as it touches nothing of that", some.join(", ")))
}

fn next_revision(conn: &Connection) -> Result<i64> {
    conn.query_row("SELECT max(id) + 1 FROM revisions", [], |r| r.get::<_, Option<i64>>(0)).map_err(db)?.ok_or_else(|| corrupt("project has no revisions"))
}

/// Move a branch pointer from `from` to `to`, only if it is still at `from`.
fn advance(conn: &Connection, branch: &str, from: i64, to: i64) -> Result<()> {
    match conn.execute("UPDATE branches SET tip = ?3 WHERE name = ?1 AND tip = ?2", params![branch, from, to]).map_err(db)? {
        1 => Ok(()),
        _ => Err(stale(branch, from, tip(conn, branch)?)),
    }
}

/// Commit a batch as one revision at the tip of `branch`, or nothing at all.
/// `author` names who made it, such as the MCP client's name; it is kept
/// beside the history, not in it, and changes no state or hash.
pub fn commit(conn: &mut Connection, branch: &str, expected: i64, ops: &[Op], batch_id: Option<&str>, label: Option<&str>, by: By) -> Result<Commit> {
    Ok(commit_seen(conn, branch, None, expected, ops, None, batch_id, label, by)?.0)
}

/// [`commit`] in a scene of the film. The revision it expects need not be the
/// tip where nobody touched that scene since, nor what the film gives it.
#[allow(clippy::too_many_arguments)]
pub fn commit_within(conn: &mut Connection, branch: &str, sequence: Option<&str>, expected: i64, ops: &[Op], batch_id: Option<&str>, label: Option<&str>, by: By) -> Result<Commit> {
    Ok(commit_seen(conn, branch, sequence, expected, ops, None, batch_id, label, by)?.0)
}

/// The state before a commit and the one it made.
pub(crate) type BeforeAfter = (State, State);

/// What is known of a commit that was made just now: both states, and for each
/// stored op which of the ops that were asked for it came of.
pub(crate) type Seen = (BeforeAfter, Vec<usize>);

/// Edits that were worked out before the commit from those that were asked
/// for, and what to say of them. A retry is known by what was asked.
pub(crate) struct Measured {
    pub ops: Vec<Op>,
    /// For each, which of those that were asked for it came of.
    pub of: Vec<usize>,
    pub notes: Vec<String>,
}

/// The revision that edits are to be measured on. `None`: a retry, which has
/// its answer already. A revision that they can't go on from is refused.
pub(crate) fn measured_on(conn: &Connection, branch: &str, sequence: Option<&str>, expected: i64, ops: &[Op], batch_id: Option<&str>) -> Result<Option<i64>> {
    let made = batch_id.map(|b| conn.query_row("SELECT 1 FROM revisions WHERE batch_id = ?1", [b], |_| Ok(())).optional().map_err(db)).transpose()?.flatten();
    if made.is_some() {
        return Ok(None);
    }
    // What comes in while it is measured is held to the same when it is committed.
    onto(conn, branch, expected, &Touched::by(ops, sequence)).map(|(head, _)| Some(head))
}

/// [`commit`], with what is known of it, unless it was made earlier.
#[allow(clippy::too_many_arguments)]
pub(crate) fn commit_seen(conn: &mut Connection, branch: &str, sequence: Option<&str>, expected: i64, ops: &[Op], measured: Option<&Measured>, batch_id: Option<&str>, label: Option<&str>, by: By) -> Result<(Commit, Option<Seen>)> {
    committed(conn, branch, sequence, expected, ops, measured, batch_id, label, by, true)
}

/// What [`commit`] would say to these edits, refusals too. Nothing is written.
pub(crate) fn rehearse(conn: &mut Connection, branch: &str, sequence: Option<&str>, expected: i64, ops: &[Op]) -> Result<Commit> {
    Ok(committed(conn, branch, sequence, expected, ops, None, None, None, By::default(), false)?.0)
}

/// Read-only answers about what a project holds, for edits that are thought through before they are made.
pub(crate) fn asset_check(conn: &Connection) -> impl AssetCheck + '_ {
    Check(conn)
}

/// Stored ops as they were asked for: those in a scene without its name round each.
fn unwrapped(ops: Vec<Op>) -> Vec<Op> {
    ops.into_iter().map(|op| if let Op::Within { edit, .. } = op { *edit } else { op }).collect()
}

#[allow(clippy::too_many_arguments)]
fn committed(conn: &mut Connection, branch: &str, sequence: Option<&str>, expected: i64, ops: &[Op], measured: Option<&Measured>, batch_id: Option<&str>, label: Option<&str>, by: By, write: bool) -> Result<(Commit, Option<Seen>)> {
    if ops.is_empty() {
        return Err(Error::new(Code::InvalidOp, "ops is empty: give the operations in ops, or in ops_file the path of a .json file that holds them"));
    }
    if label.is_some_and(|l| l.len() > 2000) || batch_id.is_some_and(|b| b.is_empty() || b.len() > 200) {
        return Err(Error::new(Code::InvalidRequest, "label is limited to 2000 bytes and batch_id to 1..200"));
    }
    if sequence.is_some() {
        for (i, op) in ops.iter().enumerate() {
            crate::sequence::takes(op).map_err(|e| Error::new(e.code, format!("ops[{i}]: {} Nothing was committed", e.message)))?;
        }
    }
    // `main` hashes as it did in format 1, so an old retry key still matches.
    let request_hash = if let Some(id) = sequence {
        sha256_hex(&serde_json::to_vec(&(branch, id, expected, ops)).unwrap())
    } else if branch == MAIN {
        sha256_hex(&serde_json::to_vec(&(expected, ops)).unwrap())
    } else {
        sha256_hex(&serde_json::to_vec(&(branch, expected, ops)).unwrap())
    };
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
            let ops: Vec<Op> = serde_json::from_str(&ops).map_err(|e| newer(&tx, format!("the operations of revision {revision} are unreadable: {e}")))?;
            // The ops left out are in no stored op, so a commit that had any kept its notes.
            let notes = match kept_notes(&tx, revision) {
                Some(notes) => notes,
                None => retried_notes(&tx, parent, revision, &ops)?,
            };
            return Ok((Commit { revision, parent, state_hash, ops: unwrapped(ops), retried: true, notes, stayed: Vec::new() }, None));
        }
    }

    let (head, between) = onto(&tx, branch, expected, &Touched::by(ops, sequence))?;
    let ops = measured.map_or(ops, |m| &m.ops);
    let whole = rebuild(&tx, Some(head), true)?;
    let clock = timing::start();
    // Of an edit in a scene everything here but the hash sees that scene alone.
    let opened = sequence.map(|id| crate::sequence::inside(&whole.state, id)).transpose()?;
    if let Some(id) = sequence {
        crate::locks::scene_is_free(&whole.state, id).map_err(|e| Error::new(e.code, format!("{}. Nothing was committed; branch {branch:?} is still at revision {head}", e.message)))?;
    }
    let base = opened.as_ref().unwrap_or(&whole.state);
    let mut state = base.clone();
    let clock = timing::add("edit: copy the state", clock);
    let revision = next_revision(&tx)?;
    let (mut stored, mut inverse) = (Vec::new(), Vec::new());
    let mut notes = Vec::new();
    let mut came_of = Vec::new();
    let mut nothing = None;
    // Something was said of an op that its stored form does not show.
    let mut told = false;
    let mut held = crate::locks::Held::default();
    let heard = Listened(&tx, Default::default());
    let mut links = crate::links::Links::new(ops);
    // The clips that came along with the one that was named.
    let mut along = Vec::new();
    for (k, op) in ops.iter().enumerate() {
        // Told by the number the caller knows it by.
        let i = measured.map_or(k, |m| m.of[k]);
        let drawn;
        let refused = |mut e: Error| {
            e.message = format!("ops[{i}]: {}. Nothing was committed; branch {branch:?} is still at revision {head}", e.message);
            e
        };
        let one;
        let op = match crate::asked::of_one(&state, op).map_err(refused)? {
            Some(made) => {
                one = made;
                &one
            }
            None => op,
        };
        let op = match with_file(&tx, &state, op).map_err(refused)? {
            Some(made) => {
                drawn = made;
                &drawn
            }
            None => op,
        };
        let scene;
        let op = match brought::made(&tx, &state, op).map_err(refused)? {
            Some((made, said)) => {
                told |= !said.is_empty();
                notes.extend(said.into_iter().map(|n| format!("ops[{i}]: {n}")));
                scene = made;
                &scene
            }
            None => op,
        };
        let lettered;
        let op = match with_fonts(&tx, op).map_err(refused)? {
            Some(made) => {
                lettered = made;
                &lettered
            }
            None => op,
        };
        if matches!(op, Op::FollowMoments { .. }) {
            return Err(refused(Error::new(Code::InvalidOp, "follow_moments is what the engine stores; times that hang on a moment follow by themselves")));
        }
        let hung;
        let op = match crate::moments::set(&state, op, &heard).and_then(|set| if set.is_some() { Ok(set) } else { crate::moments::timed(base, &state, &stored, op, &heard) }).map_err(refused)? {
            Some(made) => {
                hung = made;
                &hung
            }
            None => op,
        };
        let timed;
        let op = match crate::staging::motion_within(&state, op).map_err(refused)? {
            Some((made, note)) => {
                if !note.is_empty() {
                    (told, _) = (true, notes.push(format!("ops[{i}]: {note}")));
                }
                timed = made;
                &timed
            }
            None => op,
        };
        // An edit of a linked clip is one of each it is linked with.
        let spread = match plotted(&tx, &state, op) {
            Ok(None) => links.spread(&state, op, revision, i, &Check(&tx)),
            Ok(Some(steps)) => Ok(steps),
            Err(e) => Err(e),
        };
        let steps = match spread {
            Ok(steps) => steps,
            // Seen before anything was changed.
            Err(e) if state::unchanged(&e) => {
                notes.push(format!("ops[{i}] was left out: {}", e.message));
                nothing.get_or_insert(refused(e));
                continue;
            }
            Err(e) => return Err(refused(e)),
        };
        let part = (!state.moments.is_empty() && matches!(op, Op::SetSpeed { push: true, .. } | Op::MoveGroup { .. } | Op::TrimGroup { .. })).then(|| (state.clone(), op.clone()));
        // What set_sound makes or changes has its distance from it already, and so have the two parts of a split.
        let ties = (!matches!(op, Op::SetSound { .. } | Op::SplitClip { .. })).then(|| crate::moments::ties(&state));
        for step in steps {
            let op = &step.op;
            let before = matches!(op, Op::TrimClip { .. } | Op::SetCaptions { .. }).then(|| state.clone());
            let transitions = transitions_of(&state);
            let (s, inv) = match state::apply_new(&mut state, op, revision, i, &Check(&tx), &mut held) {
                Ok(done) => done,
                // Asks for what is so already: left out. A refused op may have begun
                // its change, so the state is made again from what came before it.
                Err(e) if step.partner.is_none() && state::unchanged(&e) => {
                    state = base.clone();
                    for (k, op) in stored.iter().enumerate() {
                        state::apply(&mut state, op, revision, k, None)?;
                    }
                    notes.push(format!("ops[{i}] was left out: {}", e.message));
                    nothing.get_or_insert(refused(e));
                    continue;
                }
                Err(e) => {
                    let later = ops.iter().enumerate().skip(k).map(|(k, op)| (measured.map_or(k, |m| m.of[k]), op));
                    return Err(refused(step.refused(crate::unwritten::with_later(e, &tx, &state, later))));
                }
            };
            if let (Op::TrimClip { id, .. }, Some(before)) = (op, &before) {
                notes.extend(state::trim_notes(before, &state, id));
            }
            if let (Op::SetCaptions { .. }, Some(before)) = (op, &before) {
                let gone = crate::footage::cues_gone(before, &state);
                told |= !gone.is_empty();
                notes.extend(gone);
            }
            if matches!(inv, Op::RestoreTransitions { .. }) {
                notes.extend(state::transition_notes(&transitions, &transitions_of(&state)));
            }
            along.extend(step.told());
            stored.push(s);
            came_of.push(i);
            inverse.push(inv);
        }
        if let Some((before, op)) = part {
            for op in crate::moments::along(base, &before, &state, &stored, &op, &heard).map_err(refused)? {
                let (s, inv) = state::apply_new(&mut state, &op, revision, i, &Check(&tx), &mut held).map_err(refused)?;
                stored.push(s);
                came_of.push(i);
                inverse.push(inv);
            }
        }
        if let Some(op) = ties.map_or(Ok(None), |old| crate::moments::retied(base, &old, &state, &stored, &heard, matches!(op, Op::TakeOut { .. }))).map_err(refused)? {
            let (s, inv) = state::apply_new(&mut state, &op, revision, i, &Check(&tx), &mut held).map_err(refused)?;
            stored.push(s);
            came_of.push(i);
            inverse.push(inv);
        }
    }
    let clock = timing::add("edit: make it", clock);
    // Last, when everything is where the edit puts it.
    // A clip put in whole can name a moment in a film that has none.
    if !stored.is_empty() && (!state.moments.is_empty() || !base.moments.is_empty() || !crate::moments::ties(&state).is_empty()) {
        let refused = |e: Error| Error::new(e.code, format!("what hangs on a moment would go along with it, and {}. Nothing was committed; branch {branch:?} is still at revision {head}", e.message));
        let (op, said) = crate::moments::follow(base, &state, &stored, &heard).map_err(refused)?;
        told |= !said.is_empty();
        notes.extend(said);
        if let Some(op) = op {
            let (s, inv) = state::apply_new(&mut state, &op, revision, ops.len(), &Check(&tx), &mut held).map_err(refused)?;
            stored.push(s);
            came_of.push(ops.len() - 1);
            inverse.push(inv);
        }
    }
    held.finish(&state).and_then(|()| crate::captions::apart(&state)).and_then(|()| crate::footage::settled(&state)).and_then(|()| crate::whole::judge(base, &state)).and_then(|()| crate::effects::stored::followed(&state)).and_then(|()| crate::hold::settled(&state)).and_then(|()| crate::sequence::settled(&state)).map_err(|e| Error::new(e.code, format!("{}. Nothing was committed; branch {branch:?} is still at revision {head}", e.message)))?;
    let clock = timing::add("edit: hold it to the rules", clock);
    let left_out = nothing.is_some();
    let mut first = links.told();
    // What was left out of a group comes before anything else, whatever the batch did first.
    first.sort_by_key(|said| !said.starts_with("LEFT OUT"));
    told |= !first.is_empty();
    notes.splice(0..0, first);
    let mut said = crate::notes::few(along);
    said.extend(crate::notes::of(base, &state));
    said.extend(crate::hold::notes(base, &state));
    said.extend(crate::notes::upside_down(base, &state, |hash| Ok(std::sync::Arc::new(asset_bytes(&tx, hash)?))));
    said.extend(crate::bare::notes(base, &state, &Check(&tx)));
    said.extend(crate::notes::few(scenes_noted(&tx, base, &state)));
    if let Some(m) = measured {
        said.extend(m.notes.iter().cloned());
    }
    told |= !said.is_empty();
    notes.extend(said);
    // A batch that changes nothing at all makes no revision, and nothing to undo.
    if let Some(e) = nothing.filter(|_| stored.is_empty()) {
        return Err(e);
    }
    // Held to again by what it came to: one of the film can take along what scenes know of.
    meet(branch, expected, head, &between, &Touched::by(&stored, sequence))?;
    if let Some(said) = came_between(&between) {
        (told, _) = (true, notes.push(said));
    }
    let clock = timing::add("edit: what to say of it", clock);
    inverse.reverse();
    let film = sequence.map(|id| {
        let mut film = whole.state.clone();
        crate::sequence::put(&mut film, id, state.clone()).map(|()| film)
    });
    let film = film.transpose()?;
    let after = film.as_ref().unwrap_or(&state);
    let hash = state_hash(after);
    let clock = timing::add("edit: hash the state", clock);
    if !write {
        // The transaction ends here, and with it whatever it held.
        return Ok((Commit { revision, parent: head, state_hash: hash, ops: stored, retried: false, notes, stayed: links.stayed }, None));
    }
    let mut silent = crate::sequence::silent(&whole.state, after);
    silent.extend(crate::sequence::parted(&whole.state, after));
    told |= !silent.is_empty();
    notes.extend(silent);
    let within = |ops: &[Op]| match sequence {
        Some(id) => serde_json::to_string(&ops.iter().map(|op| Op::Within { sequence: id.into(), edit: Box::new(op.clone()) }).collect::<Vec<_>>()).unwrap(),
        None => serde_json::to_string(ops).unwrap(),
    };
    let ops_json = within(&stored);
    tx.execute(
        "INSERT INTO revisions (id, parent, kind, batch_id, request_hash, label, ops, inverse, state_hash) VALUES (?1, ?2, 'edit', ?3, ?4, ?5, ?6, ?7, ?8)",
        params![revision, head, batch_id, request_hash, label, ops_json, within(&inverse), hash],
    )
    .map_err(db)?;
    advance(&tx, branch, head, revision)?;
    sign(&tx)?;
    record_by(&tx, revision, by)?;
    let clock = timing::add("edit: write it", clock);
    record_step(&tx, revision, &crate::history::changes(&whole.state, after))?;
    let clock = timing::add("edit: count what it changed", clock);
    if (left_out || told) && batch_id.is_some() {
        keep_notes(&tx, revision, &notes)?;
    }
    keep(&tx, &whole, revision, &ops_json, after, &hash);
    let clock = timing::add("edit: store a snapshot", clock);
    tx.commit().map_err(db)?;
    timing::add("edit: wait for the disk", clock);
    Ok((Commit { revision, parent: head, state_hash: hash, ops: stored, retried: false, notes, stayed: links.stayed }, Some(((opened.unwrap_or(whole.state), state), came_of))))
}

/// A shape given as a path: the same op with an SVG of the project in its
/// place, stored with the edit. What is kept is an op every engine knows.
fn with_file(tx: &Connection, state: &State, op: &Op) -> Result<Option<Op>> {
    let Op::AddVector { svg, path, fill, effect, params, follow, x, y, scale, .. } = op else { return Ok(None) };
    let wrong = |why: &str| Err(Error::new(Code::InvalidOp, format!("add_vector {why}")));
    if params.is_some() && effect.is_none() {
        return wrong("takes params with effect: they are the values of that effect");
    }
    if follow.is_some() && effect.is_none() {
        return wrong("takes follow with effect: it names the 3D scene whose camera that effect is given");
    }
    // Nothing but what an effect draws: an empty drawing as large as the canvas.
    if let (Some(EffectKind::File(name)), None, None, true) = (effect, path, fill, svg.is_empty()) {
        if let Some((_, m)) = Check(tx).effect(name.as_str())?.filter(|(_, m)| m.kind != crate::effects::file::Kind::Generator) {
            return wrong(&format!("has nothing for {:?} to draw on: give path or svg too. Only a generator, such as sparks, draws on an empty layer; effect_list shows the kind of each", m.name));
        }
        let Canvas { width, height } = state.canvas;
        let file = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\"><path id=\"path\" d=\"M0 0H{width}V{height}H0Z\" fill=\"none\"/></svg>\n");
        let hash = embed(tx, "empty.svg", AssetKind::Svg, file.as_bytes())?.hash;
        let mut made = op.clone();
        if let Op::AddVector { svg, .. } = &mut made {
            *svg = hash;
        }
        return Ok(Some(made));
    }
    let Some(d) = path else {
        if fill.is_some() {
            return wrong("takes fill with path; the paths of an SVG have their own, and update_path changes it");
        }
        if svg.is_empty() {
            return wrong("needs path, SVG path data such as \"M0 0H200V80H0Z\", svg, the hash of an SVG from asset_import, or effect, a generator such as sparks");
        }
        return Ok(None);
    };
    if !svg.is_empty() {
        return wrong("takes svg or path, not both");
    }
    let (file, corner) = svg::file_of(d, fill.as_deref().unwrap_or("#ffffff"))?;
    let hash = embed(tx, "shape.svg", AssetKind::Svg, file.as_bytes())?.hash;
    let mut made = op.clone();
    if let Op::AddVector { svg, path, fill, x: left, y: top, .. } = &mut made {
        (*svg, *path, *fill) = (hash, None, None);
        (*left, *top) = (x + corner.0 * scale, y + corner.1 * scale);
    }
    Ok(Some(made))
}

/// The edits a graph comes to, with its drawings in the project. `None`: the op is something else.
fn plotted(tx: &Connection, state: &State, op: &Op) -> Result<Option<Vec<crate::links::Step>>> {
    if let Op::LoadKeys { .. } = op {
        let steps = crate::keysheet::steps(state, op, &Check(tx))?;
        return Ok(Some(steps.into_iter().map(|op| crate::links::Step { op, partner: None }).collect()));
    }
    let Op::SetPlot { group, y, x, range, frame, start, draw, duration, color, ink, formula, point, value, index } = op else { return Ok(None) };
    let asked = crate::plot::Asked { y: y.clone(), x: x.clone(), range: range.clone(), frame: *frame, start: *start, draw: *draw, duration: *duration, color: color.clone(), ink: ink.clone(), formula: *formula, point: *point, value: *value };
    let embed = |file: &str| Ok(embed(tx, "graph.svg", AssetKind::Svg, file.as_bytes())?.hash);
    let ops = crate::plot::steps(state, group, &asked, *index, |hash| asset_bytes(tx, hash), embed)?;
    let steps = ops.into_iter().map(|op| {
        let op = with_file(tx, state, &op)?.unwrap_or(op);
        Ok(crate::links::Step { op: with_fonts(tx, &op)?.unwrap_or(op), partner: None })
    });
    steps.collect::<Result<_>>().map(Some)
}

/// A line of text whose fonts are given by name: the same op with their
/// hashes. A bundled font comes into the project with the edit.
fn with_fonts(tx: &Connection, op: &Op) -> Result<Option<Op>> {
    let mut made = op.clone();
    if let Op::SetScene { scene, .. } = &mut made {
        for part in scene.get_mut("parts").and_then(|p| p.as_object_mut()).into_iter().flat_map(|p| p.values_mut()) {
            let Some(serde_json::Value::String(font)) = part.get_mut("font") else { continue };
            if Check(tx).kind(font)?.is_none() {
                *font = font_named(tx, font)?;
            }
        }
        return Ok((made != *op).then_some(made));
    }
    let asked: Vec<&mut String> = match &mut made {
        Op::AddText { font, fallback, .. } => std::iter::once(font).chain(fallback).collect(),
        Op::UpdateText { font, fallback, .. } => font.iter_mut().chain(fallback.iter_mut().flatten()).collect(),
        _ => return Ok(None),
    };
    // Too many are refused as that, whatever they are.
    if asked.len() > 1 + shape::MAX_FALLBACK {
        return Ok(None);
    }
    for font in asked {
        if Check(tx).kind(font)?.is_none() {
            *font = font_named(tx, font)?;
        }
    }
    Ok((made != *op).then_some(made))
}

/// The hash of the font a person calls `asked`: one of the project by the name
/// of its file, or a bundled one, which comes into the project with it.
fn font_named(tx: &Connection, asked: &str) -> Result<String> {
    match font_meant(tx, asked)? {
        FontMeant::Kept { hash, .. } => Ok(hash),
        FontMeant::Bundled { name, bytes } => Ok(embed(tx, &name, AssetKind::Font, bytes)?.hash),
    }
}

/// The font somebody means by a hash or a name.
pub enum FontMeant {
    /// One the project has.
    Kept { hash: String, name: String },
    /// One that comes with the engine and is not in the project.
    Bundled { name: String, bytes: &'static [u8] },
}

/// The font an edit would take for `asked`. Nothing is written.
pub fn font_asked(conn: &Connection, asked: &str) -> Result<FontMeant> {
    if Check(conn).kind(asked)? == Some(AssetKind::Font) {
        let name = conn.query_row("SELECT name FROM assets WHERE hash = ?1", [asked], |r| r.get(0)).map_err(db)?;
        return Ok(FontMeant::Kept { hash: asked.to_string(), name });
    }
    font_meant(conn, asked)
}

fn font_meant(tx: &Connection, asked: &str) -> Result<FontMeant> {
    let mut q = tx.prepare("SELECT hash, name FROM assets WHERE kind = 'font' ORDER BY name, hash").map_err(db)?;
    let fonts: Vec<(String, String)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(db)?.collect::<rusqlite::Result<_>>().map_err(db)?;
    let (family, weight) = crate::captions::font_name(asked);
    // A family may itself be called after a weight, as Archivo Black is.
    let whole = crate::captions::plain_name(asked);
    let named = fonts.iter().map(|f| (f, crate::captions::font_name(&f.1)));
    let named: Vec<_> = named.filter(|(_, n)| n.0 == family || n.0 == whole).collect();
    let by_whole = !named.iter().any(|(_, n)| n.0 == family && (weight.is_none() || n.1 == weight)) && named.iter().any(|(_, n)| n.0 == whole);
    let (family, weight) = if by_whole { (whole, None) } else { (family, weight) };
    let of_family: Vec<_> = named.into_iter().filter(|(_, n)| n.0 == family).collect();
    let bundled = crate::captions::bundled_named(asked);
    let same: Vec<_> = of_family.iter().filter(|(_, n)| n.1 == weight).map(|(f, _)| *f).collect();
    // A family alone means its one font. Of a bundled one it means the weight that has always stood for it.
    let found = if same.is_empty() && weight.is_none() && bundled.is_none() { of_family.iter().map(|(f, _)| *f).collect() } else { same };
    let shown = |of: &[&(String, String)]| of.iter().map(|(hash, name)| format!("{name} ({hash})")).collect::<Vec<_>>().join(", ");
    match (found.as_slice(), bundled) {
        ([one], _) => Ok(FontMeant::Kept { hash: one.0.clone(), name: one.1.clone() }),
        ([], Some((name, bytes))) => Ok(FontMeant::Bundled { name, bytes }),
        ([], None) => {
            let here = if fonts.is_empty() { "The project has no font yet".to_string() } else { format!("The project has {}", fonts.iter().map(|f| f.1.as_str()).collect::<Vec<_>>().join(", ")) };
            Err(Error::new(Code::InvalidOp, format!("font {asked:?} is not an imported font asset; call asset_import first, or name one there is. {here}. {}", crate::captions::BUNDLED)))
        }
        (several, _) => Err(Error::new(Code::InvalidOp, format!("the project has more than one font {asked:?}; give the hash of one: {}", shown(several)))),
    }
}

/// Keep the notes of a commit for a retry of its batch, beside the history as
/// the authors are: an older engine passes the table by.
fn keep_notes(tx: &Connection, revision: i64, notes: &[String]) -> Result<()> {
    tx.execute_batch("CREATE TABLE IF NOT EXISTS commit_notes (revision INTEGER PRIMARY KEY, notes TEXT NOT NULL)").map_err(db)?;
    tx.execute("INSERT OR REPLACE INTO commit_notes VALUES (?1, ?2)", params![revision, serde_json::to_string(notes).unwrap()]).map_err(db)?;
    Ok(())
}

fn kept_notes(conn: &Connection, revision: i64) -> Option<Vec<String>> {
    let notes: String = conn.query_row("SELECT notes FROM commit_notes WHERE revision = ?1", [revision], |r| r.get(0)).ok()?;
    serde_json::from_str(&notes).ok()
}

/// The notes a retried batch's first commit gave: its stored ops replayed on
/// the state it was made from.
fn retried_notes(conn: &Connection, parent: i64, revision: i64, ops: &[Op]) -> Result<Vec<String>> {
    let mut state = rebuild(conn, Some(parent), true)?.state;
    // Notes come from shortening trims and from transitions, also ones the batch adds itself.
    if !ops.iter().any(|op| matches!(op, Op::TrimClip { shortens: true, .. } | Op::AddTransition { .. })) && transitions_of(&state).is_empty() {
        return Ok(Vec::new());
    }
    let mut notes = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let before = matches!(op, Op::TrimClip { .. }).then(|| state.clone());
        let transitions = transitions_of(&state);
        let (_, inv) = state::apply(&mut state, op, revision, i, None).map_err(|e| corrupt(format!("revision {revision} does not replay: {}", e.message)))?;
        if let (Op::TrimClip { id, .. }, Some(before)) = (op, &before) {
            notes.extend(state::trim_notes(before, &state, id));
        }
        if matches!(inv, Op::RestoreTransitions { .. }) {
            notes.extend(state::transition_notes(&transitions, &transitions_of(&state)));
        }
    }
    Ok(notes)
}

/// Longest pause between two edits of one author that an undo of the later
/// speaks of the earlier. It takes back none by that: two requests can follow
/// each other faster.
const PAUSE: i64 = 10 * 60_000;

/// What Tomada's app calls itself where a person works in it: Undo there takes
/// back what came last, whoever made it. Its agents have longer names.
const APP: &str = "tomada-desktop";

/// What an undo is about to take back, the newest first, and what to say of it.
///
/// With a `sequence` only what was done in that scene counts, whatever was done elsewhere since.
fn asked_back(conn: &Connection, all: &[Step], branch: &str, sequence: Option<&str>, head: i64, from: Option<i64>, by: By) -> Result<(Vec<i64>, Vec<String>)> {
    let there: Vec<i64> = match sequence {
        Some(id) => undoable_in(conn, all, head, id)?,
        None => undoable(all, head).collect(),
    };
    let Some(newest) = there.first().copied() else {
        return Err(Error::new(Code::NothingToUndo, match sequence {
            Some(id) => format!("there is no edit left to undo in sequence {id:?}. Leave out sequence to take back what was done last in the film"),
            None => "there is no edit left to undo".into(),
        }));
    };
    let (marks, authors) = (marked(conn), authors(conn).into_iter().collect::<HashMap<_, _>>());
    // An edit made again is still for the request it was made for, and of who made it.
    let request = |id: i64| marks.request.get(&first_made(all, id));
    let author = |id: i64| authors.get(&first_made(all, id)).map(String::as_str);
    let named = |id: i64| match &all[id as usize].label {
        Some(label) => format!("revision {id} ({label:?})"),
        None => format!("revision {id}"),
    };
    let me = as_kept(by.author);
    // With `to` it is the whole film again.
    let on_film = if branch == MAIN { String::new() } else { format!(", branch {branch:?}") };
    let on = on_film.clone() + &sequence.map_or(String::new(), |id| format!(", sequence {id:?}"));
    let (first, others): (usize, Vec<usize>) = if let Some(from) = from {
        let Some(first) = there.iter().position(|id| *id == from || first_made(all, *id) == from) else {
            return Err(Error::new(Code::InvalidRequest, format!("from is {from}, and that is no edit in the film on branch {branch:?}: it was undone, or is of another branch, or is an undo itself. history_list with a limit lists what is")));
        };
        (first, (0..first).filter(|i| author(there[*i]) != author(there[first])).collect())
    } else if by.request.is_some() && request(newest).is_some_and(|r| Some(r.as_str()) != by.request) && author(newest) == me {
        let first = there.iter().rposition(|id| request(*id) == request(newest)).unwrap_or(0);
        (first, (0..first).filter(|i| request(there[*i]) != request(newest)).collect())
    } else {
        let mut notes = Vec::new();
        match (author(newest), me) {
            // An agent asked to undo means what it did itself.
            (Some(theirs), Some(me)) if theirs != me && me != APP => {
                // What it did last, from the start of the request where that is known.
                let mine = there.iter().position(|id| author(*id) == Some(me)).map(|k| match request(there[k]) {
                    // Within a request it means the one step, as ever.
                    Some(r) if Some(r.as_str()) != by.request => there.iter().rposition(|id| request(*id) == Some(r)).unwrap_or(k),
                    _ => k,
                });
                let before = mine.map_or(String::new(), |k| {
                    let start = all[there[k] as usize].parent.unwrap_or(0);
                    format!("; edit_undo with expected_revision {head}{on_film} and to {start} makes the film as it was before what you did last, from {} on, without that and what others did since", named(there[k]))
                });
                // The other edits that call takes back too; where it did nothing here, all there are.
                let theirs_too: Vec<i64> = there[..mine.unwrap_or(there.len())].iter().skip(1).copied().filter(|id| author(*id) != Some(me)).collect();
                let some: Vec<String> = theirs_too.iter().take(3).map(|id| named(*id)).collect();
                let more = if theirs_too.len() > 3 { format!(" and {} more", theirs_too.len() - 3) } else { String::new() };
                let below = if some.is_empty() { String::new() } else { format!(". Below it others made {}{more}", some.join(", ")) };
                return Err(Error::new(Code::InvalidRequest, format!("nothing was undone: the newest edit, {}, was made by {theirs}, not by you{below}. Ask the person, or choose: edit_undo with expected_revision {head}{on} and from {newest} takes back that edit{before}. To keep it and undo your own, make an edit that sets yours back", named(newest))));
            }
            (Some(theirs), me) if me != Some(theirs) => notes.push(format!("{} was made by {theirs}, not by you", named(newest))),
            (None, Some(me)) if me != APP => notes.push(format!("the file does not say who made {}: if it was not you, tell the person", named(newest))),
            _ => {
                let mut at = noted(conn, 0, head);
                let mut when = |id: i64| at.remove(&id).and_then(|n| n.0);
                let mut last = when(newest);
                let before = there[1..].iter().take_while(|id| {
                    let now = when(**id);
                    let near = matches!((now, last), (Some(now), Some(last)) if last.saturating_sub(now) <= PAUSE);
                    last = now;
                    near && author(**id) == author(newest) && request(**id) == request(newest) && author(newest).is_some()
                });
                let before: Vec<i64> = before.copied().collect();
                if let Some(first) = before.last() {
                    let some = before.iter().take(3).map(|id| named(*id)).collect::<Vec<_>>().join(", ");
                    let more = if before.len() > 3 { format!(" and {} more", before.len() - 3) } else { String::new() };
                    let next = next_revision(conn)?;
                    notes.push(format!("only {} was taken back. You also made {some}{more} shortly before it. If the person wants more undone, edit_undo with expected_revision {next}{on} and from {first} takes back all of these; if only some were for that request, give the first of those as from", named(newest)));
                }
            }
        }
        return Ok((vec![newest], notes));
    };
    let Some(newest_other) = others.first().copied() else {
        let theirs = author(there[first]).filter(|a| Some(*a) != me);
        let notes = theirs.map(|a| format!("what was taken back was made by {a}, not by you")).into_iter().collect();
        return Ok((there[..=first].to_vec(), notes));
    };
    // Half a request undone is a film that nobody had or asked for.
    let who = |i: &usize| format!("{} by {}", named(there[*i]), author(there[*i]).unwrap_or("somebody the file does not name"));
    let more = if others.len() > 3 { format!(" and {} more", others.len() - 3) } else { String::new() };
    let between = others.iter().take(3).map(who).collect::<Vec<_>>().join(", ");
    let after = match newest_other.checked_sub(1) {
        Some(i) => format!("edit_undo with expected_revision {head}{on} and from {} takes back only what came after {}", there[i], if others.len() == 1 { "it" } else { "them" }),
        None => "there is nothing of the request after it to take back alone".into(),
    };
    let start = all[there[first] as usize].parent.unwrap_or(0);
    Err(Error::new(Code::InvalidRequest, format!("nothing was undone: since {}, where the request begins, there is also {between}{more}. Ask the person, or choose: {after}; edit_undo with expected_revision {head}{on_film} and to {start} makes the film as it was before the request, without {} too", named(there[first]), if others.len() == 1 { "that edit" } else { "those edits" })))
}

/// Undo the newest edit on `branch` that has not been undone, as a new
/// revision. Edits on other branches are not considered. An edit made again
/// by a redo counts as an edit: undo takes the redo back.
///
/// Where the call says which request it is for and the newest edit is of an
/// earlier one of the same author, all edits of that request are taken back.
/// Within a request an agent takes back a step of its own: one edit. With
/// `from`, that edit and all since. Each by a revision of its own, all of them
/// or none, and one redo makes them again. Nothing is undone when somebody
/// else's edit is among them.
///
/// With a `sequence`, of the edits in that scene alone. Those made elsewhere
/// since stay, and `expected` may be from before them.
pub fn undo(conn: &mut Connection, branch: &str, sequence: Option<&str>, expected: i64, from: Option<i64>, by: By) -> Result<Undo> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    let (head, between) = within_reach(&tx, branch, sequence, expected)?;
    let steps = steps_of(&tx)?;
    let before = rebuild(&tx, Some(head), true)?;
    if let Some(id) = sequence {
        crate::sequence::find(&before.state, id)?;
        crate::locks::scene_is_free(&before.state, id).map_err(|e| Error::new(e.code, format!("nothing was undone: {}", e.message)))?;
    }
    let (targets, mut notes) = asked_back(&tx, &steps, branch, sequence, head, from, by)?;
    if let (Some(id), Some(newest)) = (sequence, targets.first().filter(|id| moved_since(&tx, head, **id).unwrap_or(true))) {
        // It is taken back where it was made: the scene has to be as that edit left it.
        let then = rebuild(&tx, Some(*newest), true)?;
        if !crate::sequence::same(id, &then.state, &before.state) {
            return Err(Error::new(Code::InvalidRequest, format!("nothing was undone: sequence {id:?} is not as revision {newest} left it any more, for the film was changed as a whole since. Leave out sequence to take back what was done last in the film first, or make an edit that sets it back")));
        }
    }
    notes.extend(came_between(&between));
    let first = next_revision(&tx)?;
    let mut now = (head, before.hash.clone(), before.state.clone());
    for target in &targets {
        now = undo_one(&tx, branch, now.0, *target, by.author)?;
        if targets.len() > 1 {
            mark_as(&tx, now.0, None, Some(first));
        }
    }
    tx.commit().map_err(db)?;
    let (revision, state_hash, state) = now;
    let clock = timing::start();
    notes.extend(crate::notes::uncovered(&before.state, &state));
    timing::add("undo: what to say of it", clock);
    timing::report("an undo", 1);
    let named = |id: &i64| Named { revision: *id, label: steps[*id as usize].label.clone() };
    let undone = if targets.len() > 1 { targets.iter().map(named).collect() } else { Vec::new() };
    Ok(Undo { revision, undone_revision: targets[0], undone, state_hash, label: named(&targets[0]).label, changes: crate::history::changes(&before.state, &state), notes })
}

/// The tip, for an undo or a redo. Of the whole film it has to be the one that was expected.
fn within_reach(tx: &Connection, branch: &str, sequence: Option<&str>, expected: i64) -> Result<(i64, Vec<Arc<Revision>>)> {
    if let Some(id) = sequence {
        return onto(tx, branch, expected, &Touched::by(&[], Some(id)));
    }
    let head = tip(tx, branch)?;
    if expected == head { Ok((head, Vec::new())) } else { Err(stale(branch, expected, head)) }
}

/// Whether anything after revision `since`, on the line to `head`, can have changed a scene as a whole. Without that a
/// scene is as its newest step left it: whatever came after in the scene itself was taken back exactly.
fn moved_since(conn: &Connection, head: i64, since: i64) -> Result<bool> {
    let all = stored(conn)?.0;
    let line = std::iter::successors(all.get(head as usize), |r| all.get(r.parent? as usize));
    Ok(line.take_while(|r| r.revision > since).any(|r| Touched::by(&r.ops, None).reaches_scenes()))
}

/// Every edit in a scene behind `tip` that has not been undone, the newest
/// first, back to where everything was made as it was at some other revision:
/// what lies before that is not what the scene has now.
fn undoable_in(conn: &Connection, all: &[Step], tip: i64, id: &str) -> Result<Vec<i64>> {
    let revisions = stored(conn)?.0;
    let of = |r: i64| &revisions[r as usize].ops;
    let since = undoable(all, tip).take_while(|r| goes_back_to(of(*r)).is_none());
    Ok(since.filter(|r| Touched::by(of(*r), None).scenes.contains(id)).collect())
}

/// Take back the edit `target`, the newest not undone behind `head`, or the newest of its scene.
fn undo_one(tx: &Connection, branch: &str, head: i64, target: i64, author: Option<&str>) -> Result<(i64, String, State)> {
    let (original, inverse_json): (String, String) = tx.query_row("SELECT ops, inverse FROM revisions WHERE id = ?1", [target], |r| Ok((r.get(0)?, r.get(1)?))).map_err(db)?;
    // Unreadable here means a newer engine wrote it, when one has; only otherwise is it damage.
    let inverse: Vec<Op> = serde_json::from_str(&inverse_json).map_err(|e| newer(tx, format!("the inverse operations of revision {target} are unreadable: {e}")))?;
    let base = rebuild(tx, Some(head), true)?;
    let clock = timing::start();
    let mut state = base.state.clone();
    let revision = next_revision(tx)?;
    for (i, op) in inverse.iter().enumerate() {
        state::apply(&mut state, op, revision, i, None).map_err(|e| corrupt(format!("revision {target} cannot be undone: {}", e.message)))?;
    }
    crate::sequence::sound(&state).map_err(|e| corrupt(format!("revision {target} cannot be undone: {}", e.message)))?;
    let clock = timing::add("undo: make it", clock);
    let hash = state_hash(&state);
    let clock = timing::add("undo: hash the state", clock);
    restores(&inverse, &hash, revision, Some(head), &stored(tx)?.0)?;
    tx.execute(
        "INSERT INTO revisions (id, parent, kind, undoes, ops, inverse, state_hash) VALUES (?1, ?2, 'undo', ?3, ?4, ?5, ?6)",
        params![revision, head, target, inverse_json, original, hash],
    )
    .map_err(db)?;
    advance(tx, branch, head, revision)?;
    sign(tx)?;
    record_author(tx, revision, author)?;
    let clock = timing::add("undo: write it", clock);
    record_step(tx, revision, &crate::history::changes(&base.state, &state))?;
    let clock = timing::add("undo: count what it changed", clock);
    keep(tx, &base, revision, &inverse_json, &state, &hash);
    timing::add("undo: store a snapshot", clock);
    Ok((revision, hash, state))
}

/// Make again the edit that the newest undo on `branch` took back, as a new
/// revision. Only undos at the end of the branch can be redone: walking back
/// from the tip, the first undo that no redo has answered is the one, and an
/// edit met before it means there is nothing to redo. Several undos in a row
/// are redone one at a time, the last undone first; those that were made as
/// one, all at once.
///
/// With a `sequence`, of the undos in that scene alone, whatever was done elsewhere since.
pub fn redo(conn: &mut Connection, branch: &str, sequence: Option<&str>, expected: i64, by: By) -> Result<Redo> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    let (head, _) = within_reach(&tx, branch, sequence, expected)?;
    let all = stored(&tx)?.0;
    well_formed(&all)?;
    let steps = steps_of(&tx)?;
    // What was done in the film or in other scenes is not looked at, nor what lies before a step back to a revision.
    let line: Vec<i64> = match sequence {
        Some(of) => back_from(&steps, head).take_while(|id| goes_back_to(&all[*id as usize].ops).is_none()).filter(|id| Touched::by(&all[*id as usize].ops, None).scenes.contains(of)).collect(),
        None => back_from(&steps, head).collect(),
    };
    let Some((undo, edit)) = to_redo(&steps, &line) else {
        return Err(Error::new(Code::NothingToRedo, match sequence {
            Some(id) => format!("there is no undo to take back in sequence {id:?}: nothing has been undone there since the last edit in it"),
            None => "there is no undo to take back: nothing has been undone since the last edit".into(),
        }));
    };
    let together = marked(&tx).together;
    let group = together.get(&undo);
    let mut waiting: Vec<(i64, i64)> = vec![];
    // The last undone comes first. Behind it lie the others, up to an undo that is by itself.
    let mut answered = std::collections::HashSet::new();
    for id in line {
        let step = &steps[id as usize];
        match step.kind {
            RevisionKind::Redo => answered.extend(step.answers),
            RevisionKind::Undo if answered.contains(&id) => {}
            RevisionKind::Undo if waiting.is_empty() || group.is_some() && together.get(&id) == group => waiting.extend(step.answers.map(|edit| (id, edit))),
            _ => break,
        }
    }
    let before = rebuild(&tx, Some(head), true)?;
    if let Some(id) = sequence {
        crate::locks::scene_is_free(&before.state, id).map_err(|e| Error::new(e.code, format!("nothing was made again: {}", e.message)))?;
    }
    if let Some(id) = sequence.filter(|_| moved_since(&tx, head, undo).unwrap_or(true)) {
        let then = rebuild(&tx, steps[edit as usize].parent, true)?;
        if !crate::sequence::same(id, &then.state, &before.state) {
            return Err(Error::new(Code::InvalidRequest, format!("nothing was made again: sequence {id:?} is not as it was when revision {edit} was made in it, for the film was changed as a whole since. Leave out sequence to go through the film's own steps")));
        }
    }
    let mut now = (head, before.hash.clone(), before.state.clone());
    for (undo, target) in &waiting {
        now = redo_one(&tx, branch, now.0, *undo, *target, by.author)?;
    }
    tx.commit().map_err(db)?;
    let (revision, state_hash, state) = now;
    let named = |(_, id): &(i64, i64)| Named { revision: *id, label: steps[*id as usize].label.clone() };
    let last = waiting.last().map(named).ok_or_else(|| corrupt("an undo that names no edit"))?;
    let redone = if waiting.len() > 1 { waiting.iter().map(named).collect() } else { Vec::new() };
    Ok(Redo { revision, redone_revision: last.revision, redone, state_hash, label: last.label, changes: crate::history::changes(&before.state, &state) })
}

fn redo_one(tx: &Connection, branch: &str, head: i64, undo: i64, target: i64, author: Option<&str>) -> Result<(i64, String, State)> {
    let all = stored(tx)?.0;
    let again = &all[target as usize];
    let (ops_json, inverse_json): (String, String) = tx.query_row("SELECT ops, inverse FROM revisions WHERE id = ?1", [target], |r| Ok((r.get(0)?, r.get(1)?))).map_err(db)?;
    let base = rebuild(tx, Some(head), true)?;
    let mut state = base.state.clone();
    let revision = next_revision(tx)?;
    for (i, op) in again.ops.iter().enumerate() {
        state::apply(&mut state, op, revision, i, None).map_err(|e| corrupt(format!("revision {target} cannot be redone: {}", e.message)))?;
    }
    crate::sequence::sound(&state).map_err(|e| corrupt(format!("revision {target} cannot be redone: {}", e.message)))?;
    let hash = state_hash(&state);
    // The undo put the project where it was before the edit, so the edit must lead where it led. Where the film has
    // scenes, others can have been changed or taken back meanwhile: then what it touches must.
    if hash != again.state_hash && !crate::sequence::led_to(&Touched::by(&again.ops, None), &rebuild(tx, Some(target), true)?.state, &state) {
        return Err(corrupt(format!("revision {target} cannot be redone: it leads to a different state than it did")));
    }
    restores(&again.ops, &hash, revision, Some(head), &all)?;
    tx.execute(
        "INSERT INTO revisions (id, parent, kind, undoes, label, ops, inverse, state_hash) VALUES (?1, ?2, 'redo', ?3, ?4, ?5, ?6, ?7)",
        params![revision, head, undo, again.label, ops_json, inverse_json, hash],
    )
    .map_err(db)?;
    advance(tx, branch, head, revision)?;
    sign(tx)?;
    record_author(tx, revision, author)?;
    record_step(tx, revision, &crate::history::changes(&base.state, &state))?;
    keep(tx, &base, revision, &ops_json, &state, &hash);
    Ok((revision, hash, state))
}

/// How engines before contract 0.50.0 began to tell of a video with
/// transparency, which they did not draw.
const NOT_DRAWN: &str = "this video has transparency, which is not drawn";

/// Said of a video with transparency in a project that knew it before clips
/// showed that.
const ADD_AGAIN: &str = "this video has transparency. A clip of it that an older Tomada added shows as a whole rectangle: remove it and add it again to show the transparency, and leave out a matte made of it";

/// A media record. In one 0.4.0 or 0.4.1 made only a warning says that a video
/// has transparency; in an older one nothing does.
///
/// `hash`: what the project finds it under. The record has to say the same, or a
/// clip would play another file than the one that is listed.
fn media_info(hash: &str, record: &str) -> Result<MediaInfo> {
    let mut info: MediaInfo = json(record, "media record")?;
    if info.hash != hash {
        return Err(corrupt(format!("the media record of {hash:?} is that of {:?}", info.hash)));
    }
    if let (Some(video), Some(told)) = (info.video.as_mut(), info.warnings.iter_mut().find(|w| w.starts_with(NOT_DRAWN))) {
        video.clear = Some(true);
        *told = ADD_AGAIN.to_string();
    }
    Ok(info)
}

/// Whether nobody asked the file of this record for transparency: it is from
/// an engine that did not look for it.
pub fn unasked(info: &MediaInfo) -> bool {
    info.video.as_ref().is_some_and(|v| v.still.is_none() && v.clear.is_none())
}

/// Tell in `info`, just read from the file, of older clips that do not show the
/// transparency it has, when the project knew the media from before.
pub fn tell_of_older_clips(conn: &Connection, info: &mut MediaInfo) -> Result<()> {
    if info.video.as_ref().and_then(|v| v.clear) != Some(true) {
        return Ok(());
    }
    let known: Option<String> = conn.query_row("SELECT info FROM media WHERE hash = ?1", [&info.hash], |r| r.get(0)).optional().map_err(db)?;
    let known = known.map(|k| media_info(&info.hash, &k)).transpose()?;
    if known.is_some_and(|k| unasked(&k) || k.warnings.iter().any(|w| w == ADD_AGAIN)) {
        info.warnings.push(ADD_AGAIN.to_string());
    }
    Ok(())
}

fn media_row(hash: &str, info: &str, index: &str) -> Result<Media> {
    Ok(Media { info: media_info(hash, info)?, index: Arc::new(json(index, "media index")?) })
}

fn media_one(conn: &Connection, hash: &str) -> Result<Option<Media>> {
    let row: Option<(String, String)> = conn.query_row("SELECT info, video_index FROM media WHERE hash = ?1", [hash], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(db)?;
    row.map(|(info, index)| media_row(hash, &info, &index)).transpose()
}

/// Every linked media file's record, without its frame index: cheap to
/// read however long the media are.
pub fn media_infos(conn: &Connection) -> Result<Vec<MediaInfo>> {
    let mut q = conn.prepare("SELECT hash, info FROM media ORDER BY hash").map_err(db)?;
    let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(db)?;
    let mut out = Vec::new();
    for row in rows {
        let (hash, info) = row.map_err(db)?;
        out.push(media_info(&hash, &info)?);
    }
    Ok(out)
}

/// Write a consistent copy of the whole project, as it is now, to a new
/// file. It is written from the records alone, so it holds nothing that was
/// deleted or replaced before.
pub fn copy_to(conn: &Connection, file: &Path) -> Result<()> {
    conn.execute("VACUUM INTO ?1", [file.to_string_lossy()]).map_err(db)?;
    Ok(())
}

/// Give every media record a new path, and forget every stamp: the files
/// are elsewhere now. The old paths stay legible in unused parts of this
/// file, where SQLite leaves them when it splits a page, whatever
/// `secure_delete` says. A file for someone else is a [`copy_to`] of it.
pub fn move_media(conn: &mut Connection, paths: &HashMap<String, String>) -> Result<()> {
    let infos = media_infos(conn)?;
    let tx = conn.transaction().map_err(db)?;
    tx.execute_batch(STAMPS).map_err(db)?;
    tx.execute("DELETE FROM media_stamps", []).map_err(db)?;
    for mut info in infos {
        if let Some(path) = paths.get(&info.hash) {
            info.path = path.clone();
            tx.execute("UPDATE media SET info = ?2 WHERE hash = ?1", params![info.hash, serde_json::to_string(&info).unwrap()]).map_err(db)?;
        }
    }
    tx.commit().map_err(db)?;
    Ok(())
}

/// A media row as the file holds it, and what was made of it.
struct MediaRow {
    hash: String,
    info: String,
    index: String,
    media: Arc<Media>,
}

/// The media rows of the projects read last, newest first. As with [`ROWS`],
/// each read reads them all and parses only those that are not as held.
static MEDIA: std::sync::Mutex<Vec<(String, Vec<Arc<MediaRow>>)>> = std::sync::Mutex::new(Vec::new());

/// A number that is another one once any other connection has committed to
/// the project since, and only then.
pub fn data_version(conn: &Connection) -> Result<i64> {
    conn.query_row("PRAGMA data_version", [], |r| r.get(0)).map_err(db)
}

/// Every linked media file with its index, by hash.
pub fn media_library(conn: &Connection) -> Result<Library> {
    let file = file_of(conn);
    let before = MEDIA.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(of, _)| Some(of) == file.as_ref()).map(|(_, rows)| rows.clone()).unwrap_or_default();
    let mut q = conn.prepare("SELECT hash, info, video_index FROM media ORDER BY hash").map_err(db)?;
    let mut rows = q.query([]).map_err(db)?;
    let (mut now, mut held) = (Vec::with_capacity(before.len()), before.iter().peekable());
    while let Some(r) = rows.next().map_err(db)? {
        let text = |i: usize| r.get_ref(i).map_err(db)?.as_str().map_err(|e| corrupt(format!("a media record is unreadable: {e}")));
        let (hash, info, index) = (text(0)?, text(1)?, text(2)?);
        // Both lists are in the order of their hashes.
        while held.next_if(|was| was.hash.as_str() < hash).is_some() {}
        now.push(match held.next_if(|was| was.hash == hash) {
            Some(was) if was.info == info && was.index == index => was.clone(),
            _ => Arc::new(MediaRow { hash: hash.into(), info: info.into(), index: index.into(), media: Arc::new(media_row(hash, info, index)?) }),
        });
    }
    let out = now.iter().map(|row| (row.hash.clone(), row.media.clone())).collect();
    let bytes: usize = now.iter().map(|row| row.info.len() + row.index.len()).sum();
    if let Some(file) = file.filter(|_| bytes <= MOST_ROWS) {
        let mut kept = MEDIA.lock().unwrap_or_else(|e| e.into_inner());
        kept.retain(|(of, _)| *of != file);
        kept.insert(0, (file, now));
        kept.truncate(PROJECTS);
    }
    Ok(out)
}

/// What a media file looked like when its content was last checked: its
/// size, modified time and a sampled fingerprint (decision 0044). Kept in a
/// side table outside the state and its hash, which engines that predate it
/// never read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub modified_ns: i64,
    pub sample: String,
}

const STAMPS: &str = "CREATE TABLE IF NOT EXISTS media_stamps (hash TEXT PRIMARY KEY, size INTEGER NOT NULL, modified_ns INTEGER NOT NULL, sample TEXT NOT NULL)";

/// The stamps of a project's media, by hash. A project without the table has none.
pub fn media_stamps(conn: &Connection) -> Result<HashMap<String, Stamp>> {
    let mut out = HashMap::new();
    let Ok(mut q) = conn.prepare("SELECT hash, size, modified_ns, sample FROM media_stamps") else {
        return Ok(out);
    };
    let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, Stamp { size: r.get::<_, i64>(1)? as u64, modified_ns: r.get(2)?, sample: r.get(3)? }))).map_err(db)?;
    for row in rows {
        let (hash, stamp) = row.map_err(db)?;
        out.insert(hash, stamp);
    }
    Ok(out)
}

/// Forget a media file's stamp, so its next use reads it whole.
pub fn clear_media_stamp(conn: &Connection, hash: &str) -> Result<()> {
    conn.execute_batch(STAMPS).map_err(db)?;
    conn.execute("DELETE FROM media_stamps WHERE hash = ?1", [hash]).map_err(db)?;
    Ok(())
}

/// Record a media file's stamp after its content was checked.
pub fn set_media_stamp(conn: &Connection, hash: &str, stamp: &Stamp) -> Result<()> {
    conn.execute_batch(STAMPS).map_err(db)?;
    conn.execute(
        "INSERT INTO media_stamps VALUES (?1, ?2, ?3, ?4) ON CONFLICT(hash) DO UPDATE SET size = excluded.size, modified_ns = excluded.modified_ns, sample = excluded.sample",
        params![hash, stamp.size as i64, stamp.modified_ns, stamp.sample],
    )
    .map_err(db)?;
    Ok(())
}

/// Add what media files say of their colours, by hash, to indexes made
/// before that was kept: all of them in one commit.
pub fn set_media_matrices(conn: &mut Connection, said: &[(String, String)]) -> Result<()> {
    let tx = conn.transaction().map_err(db)?;
    for (hash, matrix) in said {
        tx.execute("UPDATE media SET video_index = json_set(video_index, '$.matrix', ?2) WHERE hash = ?1", params![hash, matrix]).map_err(db)?;
    }
    tx.commit().map_err(db)
}

/// Record a linked media file under its content hash. Importing the same
/// bytes again only updates where the file was last seen. Like assets, media
/// records are not part of the edit history.
pub fn import_media(conn: &mut Connection, info: &MediaInfo, index: &media::Index) -> Result<()> {
    conn.execute(
        "INSERT INTO media VALUES (?1, ?2, ?3) ON CONFLICT(hash) DO UPDATE SET info = excluded.info, video_index = excluded.video_index",
        params![info.hash, serde_json::to_string(info).unwrap(), serde_json::to_string(index).unwrap()],
    )
    .map_err(db)?;
    Ok(())
}

/// Link media files with their frame indexes as they are stored. What is linked already stays.
pub(crate) fn link_media(conn: &mut Connection, media: &[(MediaInfo, String)]) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    for (info, index) in media {
        tx.execute("INSERT OR IGNORE INTO media VALUES (?1, ?2, ?3)", params![info.hash, serde_json::to_string(info).expect("a record serialises"), index]).map_err(db)?;
    }
    tx.commit().map_err(db)
}

/// Unlink those of `media`, hash and stored path, that no revision names. Of those that are linked by that path: the
/// hashes of the ones that were unlinked, and of the ones that are used.
pub(crate) fn unlink_unused(conn: &mut Connection, media: &[(String, String)]) -> Result<(Vec<String>, Vec<String>)> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    let linked: Vec<String> = media_infos(&tx)?.into_iter().filter(|info| media.iter().any(|(hash, path)| (hash, path) == (&info.hash, &info.path))).map(|info| info.hash).collect();
    if linked.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let named = named_in_history(&tx)?;
    let (used, unused): (Vec<String>, Vec<String>) = linked.into_iter().partition(|hash| named.contains(hash.as_bytes()));
    tx.execute_batch(STAMPS).map_err(db)?;
    for hash in &unused {
        tx.execute("DELETE FROM media WHERE hash = ?1", [hash]).map_err(db)?;
        tx.execute("DELETE FROM media_stamps WHERE hash = ?1", [hash]).map_err(db)?;
    }
    tx.commit().map_err(db)?;
    Ok((unused, used))
}

/// Every look-up of an asset goes through the table (`+hash`): SQLite would compare the key with whole rows on its way
/// down the tree, and read a few pictures of megabytes for each it is asked for. The table is a page for each,
/// in which thousands of small drawings are looked through in under a millisecond.
const ASSET_KIND: &str = "SELECT kind FROM assets WHERE +hash = ?1";

/// How much is embedded in the project.
fn embedded(conn: &Connection) -> Result<u64> {
    conn.query_row("SELECT coalesce(sum(length(bytes)), 0) FROM assets", [], |r| r.get::<_, i64>(0)).map(|n| n as u64).map_err(db)
}

/// Every hash that a revision names, in what it did or in what takes it back.
fn named_in_history(conn: &Connection) -> Result<std::collections::HashSet<Vec<u8>>> {
    let mut named = std::collections::HashSet::new();
    let mut q = conn.prepare("SELECT ops, inverse FROM revisions").map_err(db)?;
    let mut rows = q.query([]).map_err(db)?;
    while let Some(row) = rows.next().map_err(db)? {
        for column in 0..2 {
            // Whatever the operation, also of an engine that is newer: a hash stands in it as its 64 digits.
            let text = row.get_ref(column).map_err(db)?.as_bytes().map_err(|e| corrupt(format!("history is unreadable: {e}")))?;
            brought::hashes_in(text, &mut named);
        }
    }
    Ok(named)
}

/// The assets that no revision has ever named, so that no version, undo or step of the history can ask for one: hash,
/// name and size, the largest first.
fn never_placed(conn: &Connection) -> Result<Vec<AssetInfo>> {
    let named = named_in_history(conn)?;
    let mut all = infos(conn, None, false)?;
    all.retain(|a| !named.contains(a.hash.as_bytes()));
    all.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.hash.cmp(&b.hash)));
    Ok(all)
}

/// The sizes of pictures and drawings, beside them. In their own rows they stand behind the bytes, and all of those are
/// read on the way there. Optional: an engine before this one knows neither the table nor needs it.
const SIZES: &str = "CREATE TABLE IF NOT EXISTS asset_sizes (hash TEXT PRIMARY KEY, width INTEGER, height INTEGER) WITHOUT ROWID";

type Size = (Option<u32>, Option<u32>);

/// Those of `hashes`. What the table does not say, or not in a way this engine reads, is read from their rows, once in
/// this process for a project.
fn sizes(conn: &Connection, hashes: &[&str]) -> Result<Vec<Size>> {
    static READ: std::sync::Mutex<Option<std::collections::HashMap<(String, String), Size>>> = std::sync::Mutex::new(None);
    let whose = file_of(conn).unwrap_or_default();
    // Not held while anything is read.
    let read = || READ.lock().unwrap_or_else(|e| e.into_inner());
    let noted = |hash: &str| conn.prepare_cached("SELECT width, height FROM asset_sizes WHERE hash = ?1")?.query_row([hash], |r| Ok((r.get(0)?, r.get(1)?)));
    hashes.iter().map(|hash| {
        if let Ok(size) = noted(hash) {
            return Ok(size);
        }
        let key = (whose.clone(), hash.to_string());
        if let Some(size) = read().as_ref().and_then(|read| read.get(&key)) {
            return Ok(*size);
        }
        let size = conn.query_row("SELECT width, height FROM assets WHERE +hash = ?1", [hash], |r| Ok((r.get(0)?, r.get(1)?))).map_err(db)?;
        read().get_or_insert_default().insert(key, size);
        Ok(size)
    }).collect()
}

/// `only`: that one, or all of them. `measured`: with their sizes.
fn infos(conn: &Connection, only: Option<&str>, measured: bool) -> Result<Vec<AssetInfo>> {
    let mut q = conn.prepare("SELECT hash, kind, name, length(bytes) FROM assets WHERE ?1 IS NULL OR +hash = ?1 ORDER BY hash").map_err(db)?;
    let rows = q.query_map([only], |r| {
        let (hash, kind, name, bytes) = (r.get(0)?, kind_of(&r.get::<_, String>(1)?), r.get(2)?, r.get::<_, i64>(3)? as u64);
        Ok(AssetInfo { hash, kind, name, bytes, width: None, height: None, materials: Vec::new(), clear_materials: Vec::new(), project_bytes: None, project_bytes_left: None, taken_out: Vec::new() })
    });
    let mut all = rows.map_err(db)?.collect::<rusqlite::Result<Vec<_>>>().map_err(db)?;
    if !measured {
        return Ok(all);
    }
    // The others have none.
    let sized: Vec<usize> = (0..all.len()).filter(|i| matches!(all[*i].kind, AssetKind::Image | AssetKind::Svg)).collect();
    let found = sizes(conn, &sized.iter().map(|i| all[*i].hash.as_str()).collect::<Vec<_>>())?;
    for (i, (width, height)) in sized.into_iter().zip(found) {
        (all[i].width, all[i].height) = (width, height);
    }
    Ok(all)
}

pub fn assets(conn: &Connection) -> Result<Vec<AssetInfo>> {
    infos(conn, None, true)
}

/// What an embedded asset is, without its bytes.
pub fn asset_info(conn: &Connection, hash: &str) -> Result<AssetInfo> {
    infos(conn, Some(hash), true)?.pop().ok_or_else(|| Error::new(Code::NotFound, format!("this project has no asset {hash}")))
}

pub fn asset_bytes(conn: &Connection, hash: &str) -> Result<Vec<u8>> {
    let bytes: Option<Vec<u8>> = conn.query_row("SELECT bytes FROM assets WHERE +hash = ?1", [hash], |r| r.get(0)).optional().map_err(db)?;
    let bytes = bytes.ok_or_else(|| Error::new(Code::NotFound, format!("no embedded asset {hash}")))?;
    if sha256_hex(&bytes) != hash {
        return Err(corrupt(format!("embedded asset {hash} does not match its hash")));
    }
    Ok(bytes)
}

/// The first `most` bytes of an SVG of the project, and how large all of it is.
/// Only to look at: nothing says that they are what the hash is of. `None`:
/// there is none, or it is larger than an SVG may be.
pub(crate) fn svg_head(conn: &Connection, hash: &str, most: usize) -> Option<(Vec<u8>, usize)> {
    let mut read = conn.prepare_cached("SELECT substr(bytes, 1, ?2), length(bytes) FROM assets WHERE +hash = ?1 AND kind = 'svg' AND length(bytes) <= ?3").ok()?;
    let (head, all): (Vec<u8>, i64) = read.query_row(params![hash, most as i64, svg::MAX_SVG_BYTES as i64], |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
    Some((head, all as usize))
}

/// Validate and embed an asset under its content hash. Importing the same
/// bytes twice is a no-op. Assets are not part of the edit history.
///
/// `make_room`: when it does not fit, the assets that were never placed go first, and the reply names them.
pub fn import_asset(conn: &mut Connection, name: &str, kind: AssetKind, bytes: &[u8], make_room: bool) -> Result<AssetInfo> {
    if bytes.len() as u64 > MAX_ASSET_BYTES {
        return Err(Error::new(Code::InvalidRequest, format!("asset is {} bytes; the limit for an embedded asset is {MAX_ASSET_BYTES}", bytes.len())));
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(db)?;
    let mut taken_out = Vec::new();
    let over = (embedded(&tx)? + bytes.len() as u64).saturating_sub(MAX_EMBEDDED_BYTES);
    if over > 0 && tx.query_row(ASSET_KIND, [sha256_hex(bytes)], |_| Ok(())).optional().map_err(db)?.is_none() {
        // Decided before anything goes: all of it would not be enough, or no more than it takes, the largest first.
        let idle = never_placed(&tx)?;
        if !make_room || idle.iter().map(|a| a.bytes).sum::<u64>() < over {
            return Err(full(&tx, &idle, bytes.len() as u64)?);
        }
        let mut freed = 0;
        for asset in idle {
            if freed >= over {
                break;
            }
            tx.execute("DELETE FROM assets WHERE +hash = ?1", [&asset.hash]).map_err(db)?;
            freed += asset.bytes;
            taken_out.push(TakenOut { hash: asset.hash, name: asset.name });
        }
    }
    let info = embed(&tx, name, kind, bytes)?;
    let used = embedded(&tx)?;
    tx.commit().map_err(db)?;
    Ok(AssetInfo { project_bytes: Some(used), project_bytes_left: Some(MAX_EMBEDDED_BYTES.saturating_sub(used)), taken_out, ..info })
}

/// [`import_asset`] as part of a larger change.
fn embed(tx: &Connection, name: &str, kind: AssetKind, bytes: &[u8]) -> Result<AssetInfo> {
    let mut materials = Vec::new();
    let mut clear_materials = Vec::new();
    let (width, height) = match kind {
        AssetKind::Image => {
            let img = image::decode_png(bytes)?;
            (Some(img.width), Some(img.height))
        }
        AssetKind::Font => {
            text::validate_font(bytes)?;
            (None, None)
        }
        AssetKind::Svg => {
            let doc = svg::parse(bytes)?;
            (Some(doc.view[2].ceil() as u32), Some(doc.view[3].ceil() as u32))
        }
        AssetKind::Model => {
            let (parts, pics) = crate::solid::glb::read(bytes, &mut Default::default()).map_err(|e| Error::new(Code::InvalidRequest, format!("the model cannot be used: {e}")))?;
            materials = crate::solid::materials(&parts);
            clear_materials = crate::solid::clear_materials(&parts, &pics);
            (None, None)
        }
    };
    let hash = sha256_hex(bytes);
    let known: Option<String> = tx.query_row(ASSET_KIND, [&hash], |r| r.get(0)).optional().map_err(db)?;
    let kind_name = match kind {
        AssetKind::Font => "font",
        AssetKind::Svg => "svg",
        AssetKind::Model => "model",
        AssetKind::Image => "image",
    };
    if known.is_none() {
        let used = embedded(tx)?;
        if used + bytes.len() as u64 > MAX_EMBEDDED_BYTES + RESERVE {
            return Err(full(tx, &never_placed(tx)?, bytes.len() as u64)?);
        }
        tx.execute("INSERT INTO assets VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![hash, kind_name, name, bytes, width, height]).map_err(db)?;
        if width.is_some() {
            // Only so that it need not be read: where it cannot be noted, all else goes on.
            let _ = tx.execute_batch(SIZES).and_then(|()| tx.execute("INSERT OR IGNORE INTO asset_sizes (hash, width, height) VALUES (?1, ?2, ?3)", params![hash, width, height]));
        }
    } else if known.as_deref() != Some(kind_name) {
        return Err(Error::new(Code::InvalidRequest, "these bytes are already embedded as a different kind"));
    }
    Ok(AssetInfo { hash, kind, name: name.to_string(), bytes: bytes.len() as u64, width, height, materials, clear_materials, project_bytes: None, project_bytes_left: None, taken_out: Vec::new() })
}

/// Why there is no room for `more` bytes, and what helps. `idle`: what was imported and never placed.
fn full(tx: &Connection, idle: &[AssetInfo], more: u64) -> Result<Error> {
    let mb = |n: u64| format!("{:.1} MB", n as f64 / 1e6);
    let (used, free) = (embedded(tx)?, idle.iter().map(|a| a.bytes).sum::<u64>());
    let anew = "Go on in a new project, with only what the film needs now; the same file twice counts once, and smaller pictures in a model take less";
    let helps = if idle.is_empty() {
        format!("All that is in it can still be asked for by a version, an undo or the history. {anew}")
    } else {
        let names: Vec<&str> = idle.iter().take(5).map(|a| a.name.as_str()).collect();
        let there = format!("{} files of {} together were imported and never placed ({}{})", idle.len(), mb(free), names.join(", "), if idle.len() > 5 { " and more" } else { "" });
        match used - free + more <= MAX_EMBEDDED_BYTES {
            true => format!("{there}: an asset_import with make_room: true takes out as many of them as are in the way"),
            false => format!("{there}, but without them it would not fit either. {anew}"),
        }
    };
    let left = MAX_EMBEDDED_BYTES.saturating_sub(used);
    Ok(Error::new(Code::InvalidRequest, format!("this project holds {} of pictures, models, fonts and drawings, of at most {}: {} are left, and this one has {}. {helps}", mb(used), mb(MAX_EMBEDDED_BYTES), mb(left), mb(more))))
}

fn transitions_of(state: &State) -> Vec<crate::contract::Transition> {
    state.timeline.as_ref().map(|t| t.transitions.clone()).unwrap_or_default()
}

#[cfg(test)]
mod move_media_tests {
    use super::*;

    /// Whatever its length and form, no part of an old path is left in the
    /// file, also not in space no record uses.
    #[test]
    fn old_paths_leave_no_trace() {
        let dir = std::env::temp_dir().join(format!("tomada-move-media-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut left = Vec::new();
        for length in [0, 60, 130, 300] {
            for count in [6, 40] {
                for index in [0, 3000] {
                    let (from, to) = (dir.join("from.toma"), dir.join("to.toma"));
                    let _ = (std::fs::remove_file(&from), std::fs::remove_file(&to));
                    let conn = create(&from, Canvas { width: 160, height: 90 }, None).unwrap();
                    let mut paths = HashMap::new();
                    for n in 0..count {
                        let hash = sha256_hex(format!("{n}").as_bytes());
                        let path = format!("\\\\?\\C:\\Users\\someone\\{}private-card\\day {n}\\take{n}.mp4", "x".repeat(length));
                        let info = serde_json::json!({ "hash": hash, "name": format!("take{n}.mp4"), "path": path, "bytes": 1 });
                        conn.execute("INSERT INTO media VALUES (?1, ?2, ?3)", params![hash, info.to_string(), "7".repeat(index)]).unwrap();
                        paths.insert(hash, format!("./media/take{n}.mp4"));
                    }
                    copy_to(&conn, &to).unwrap();
                    let mut draft = open(&to).unwrap();
                    move_media(&mut draft, &paths).unwrap();
                    let last = dir.join("last.toma");
                    let _ = std::fs::remove_file(&last);
                    copy_to(&draft, &last).unwrap();
                    let bytes = std::fs::read(&last).unwrap();
                    for text in ["private-card", "someone", "day 0"] {
                        if bytes.windows(text.len()).any(|w| w == text.as_bytes()) {
                            left.push((length, count, index, text));
                        }
                    }
                }
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(left.is_empty(), "{} left: {:?}", left.len(), &left[..left.len().min(12)]);
    }
}

#[cfg(test)]
mod beside_tests {
    use super::*;

    /// What came beside a project is looked at before SQLite opens it: a link is not
    /// followed and a journal cannot send it looking for a further file. One that an
    /// interrupted save left is rolled back as always.
    #[test]
    fn files_beside_a_project_lead_nowhere() {
        let dir = std::env::temp_dir().join(format!("tomada-beside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("cut")).unwrap();
        let project = dir.join("p.toma");
        let conn = create(&project, Canvas { width: 160, height: 90 }, None).unwrap();

        // Copied in the middle of a save, as a crash leaves it.
        conn.execute_batch("PRAGMA cache_size = 1; BEGIN IMMEDIATE; UPDATE meta SET value = 'gone' WHERE key = 'canvas';").unwrap();
        conn.execute("INSERT INTO meta VALUES ('big', ?1)", [format!("{:?}", vec![7u8; 200_000])]).unwrap();
        let (cut, journal) = (dir.join("cut/p.toma"), dir.join("cut/p.toma-journal"));
        std::fs::copy(dir.join("p.toma-journal"), &journal).unwrap();
        std::fs::copy(&project, &cut).unwrap();
        conn.execute_batch("ROLLBACK").unwrap();
        drop(conn);
        assert!(std::fs::metadata(&journal).unwrap().len() > 512);
        assert_eq!(replay(&open(&cut).unwrap(), None).unwrap().1.canvas, Canvas { width: 160, height: 90 });
        assert!(!journal.exists(), "used, and gone");

        // One that names a further file is refused, and left as it is.
        let name = br"\\server\share\x-mj";
        let sum: u32 = name.iter().map(|b| *b as u32).sum();
        let named = [&[0u8; 512][..], &1u32.to_be_bytes(), name, &(name.len() as u32).to_be_bytes(), &sum.to_be_bytes(), &[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]].concat();
        std::fs::write(&journal, &named).unwrap();
        let e = open(&cut).err().unwrap();
        assert!(e.code == Code::UnsafePath && e.message.contains("names another file"), "{e}");
        assert_eq!(std::fs::read(&journal).unwrap(), named);
        std::fs::remove_file(&journal).unwrap();
        #[cfg(unix)]
        for ending in ["-journal", "-wal", "-shm"] {
            let beside = dir.join(format!("cut/p.toma{ending}"));
            std::os::unix::fs::symlink(dir.join("elsewhere"), &beside).unwrap();
            let e = open(&cut).err().unwrap();
            assert!(e.code == Code::UnsafePath && e.message.contains("is a link"), "{ending}: {e}");
            std::fs::remove_file(&beside).unwrap();
        }
        open(&cut).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
