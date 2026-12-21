//! Watching open projects for commits made by any process.
//!
//! Each watch holds its own connection to the project file. A look costs one
//! `stat` of the file. When its size or modified time has moved, or a second
//! has passed, the watch asks SQLite for `PRAGMA data_version`, which writes
//! nothing and changes when any other connection has committed. Only then
//! are the branch tip and the media list read again. The check once a second
//! is for file systems whose modified time is coarse or late; there a commit
//! is seen within a second rather than within one look.
//!
//! The list is shared: a server keeps one thread calling [`Watches::poll`]
//! every [`INTERVAL`], while its workspace commits on the main thread. A
//! commit made through the workspace is marked as its own while the list is
//! locked, so a poll never sees that commit before it is marked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::Connection;

use crate::contract::*;
use crate::store;

/// How often a server looks at its watched files.
pub const INTERVAL: Duration = Duration::from_millis(50);
/// With no change to the file's size or time, SQLite is still asked this often.
const SURE: Duration = Duration::from_secs(1);
/// A watch's own reads give way to a writer for this long, then try again at the next look.
const PATIENCE: Duration = Duration::from_millis(20);
/// How many of its own commits a workspace remembers for marking notices.
const OWN_KEPT: usize = 256;

struct Watch {
    project: String,
    path: PathBuf,
    branch: String,
    conn: Connection,
    version: i64,
    /// The file's size and modified time when `version` was last seen to move.
    stamp: Option<(u64, SystemTime)>,
    /// When SQLite was last asked.
    asked: Instant,
    /// Since when the file has looked different without a commit to show for it.
    unsettled: Option<Instant>,
    tip: i64,
    /// Hash to the stored media record, as text.
    media: BTreeMap<String, String>,
}

#[derive(Default)]
pub(crate) struct List {
    watches: Vec<Watch>,
    own: Vec<(PathBuf, i64)>,
}

impl List {
    /// Mark a revision of the file at `path` as committed here.
    pub(crate) fn own(&mut self, path: &Path, revision: i64) {
        if self.watches.iter().any(|w| w.path == path) {
            self.own.push((path.to_path_buf(), revision));
            let extra = self.own.len().saturating_sub(OWN_KEPT);
            self.own.drain(..extra);
        }
    }
}

/// The projects a workspace watches. Cloning shares the list.
#[derive(Clone, Default)]
pub struct Watches(Arc<Mutex<List>>);

fn data_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.prepare_cached("PRAGMA data_version")?.query_row([], |r| r.get(0))
}

fn stamp_of(path: &Path) -> std::io::Result<(u64, SystemTime)> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.len(), meta.modified()?))
}

/// A writer had the file for longer than a look waits: not a failure.
fn busy(e: &rusqlite::Error) -> bool {
    matches!(e.sqlite_error_code(), Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked))
}

fn media_of(conn: &Connection) -> Result<BTreeMap<String, String>> {
    let read = || -> rusqlite::Result<BTreeMap<String, String>> {
        let mut q = conn.prepare("SELECT hash, info FROM media")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    };
    read().map_err(|e| Error::new(Code::Io, format!("project database: {e}")))
}

fn branch_of(conn: &Connection, name: &str) -> Result<Branch> {
    store::branches(conn)?.into_iter().find(|b| b.name == name).ok_or_else(|| Error::new(Code::NotFound, format!("no branch {name:?}; create it with branch_create")))
}

impl Watches {
    pub(crate) fn lock(&self) -> MutexGuard<'_, List> {
        // A poll that panicked leaves the list as it was; carry on with it.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Start watching `branch` of the project file at `path`, or move an
    /// existing watch of that file to `branch`. `project` is how notices
    /// name it.
    pub(crate) fn add(&self, project: &str, path: &Path, branch: &str) -> Result<Watching> {
        let conn = store::open(path)?;
        let stamp = stamp_of(path).ok();
        let version = data_version(&conn).map_err(|e| Error::new(Code::Io, format!("project database: {e}")))?;
        let tip = branch_of(&conn, branch)?;
        let media = media_of(&conn)?;
        let _ = conn.busy_timeout(PATIENCE);
        let mut list = self.lock();
        list.watches.retain(|w| w.path != path);
        list.watches.push(Watch { project: project.into(), path: path.to_path_buf(), branch: branch.into(), conn, version, stamp, asked: Instant::now(), unsettled: None, tip: tip.tip, media });
        Ok(Watching { project: project.into(), path: path.to_string_lossy().into_owned(), branch: branch.into(), revision: tip.tip, state_hash: tip.state_hash })
    }

    pub(crate) fn remove(&self, path: &Path) -> bool {
        let mut list = self.lock();
        let before = list.watches.len();
        list.watches.retain(|w| w.path != path);
        list.own.retain(|(p, _)| p != path);
        list.watches.len() != before
    }

    /// How many projects are watched.
    pub fn len(&self) -> usize {
        self.lock().watches.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Look at every watched file once and report what moved since the last
    /// look, in the order it is found. A file that can no longer be read
    /// ends its watch with [`WatchEvent::Ended`].
    pub fn poll(&self) -> Vec<WatchEvent> {
        let mut list = self.lock();
        let List { watches, own } = &mut *list;
        let mut events = Vec::new();
        let mut ended = Vec::new();
        for (i, w) in watches.iter_mut().enumerate() {
            match look(w, own, &mut events) {
                Ok(()) => {}
                Err(e) => {
                    events.push(WatchEvent::Ended(WatchEnded { project: w.project.clone(), reason: e.message }));
                    ended.push(i);
                }
            }
        }
        for i in ended.into_iter().rev() {
            let gone = watches.remove(i);
            own.retain(|(p, _)| *p != gone.path);
        }
        events
    }
}

fn look(w: &mut Watch, own: &[(PathBuf, i64)], events: &mut Vec<WatchEvent>) -> Result<()> {
    let Ok(stamp) = stamp_of(&w.path) else {
        return Err(Error::new(Code::NotFound, format!("{} is no longer there", w.path.display())));
    };
    let moved = w.stamp != Some(stamp);
    if !moved && w.asked.elapsed() < SURE {
        return Ok(());
    }
    w.asked = Instant::now();
    let version = match data_version(&w.conn) {
        Ok(version) => version,
        Err(e) if busy(&e) => return Ok(()),
        Err(e) => return Err(Error::new(Code::Io, format!("project database: {e}"))),
    };
    if version == w.version {
        // The file moved with no commit yet: a writer is part-way, so keep
        // asking. One that never commits stops being asked about after `SURE`.
        if moved && w.unsettled.get_or_insert_with(Instant::now).elapsed() >= SURE {
            (w.stamp, w.unsettled) = (Some(stamp), None);
        }
        return Ok(());
    }
    // Read everything in one read transaction before taking any of it: the
    // media and the tip agree with each other, a commit cannot land between
    // two of the reads, and a writer in the way costs one look.
    let read = (|| {
        let tx = w.conn.unchecked_transaction().map_err(|e| Error::new(Code::Io, format!("project database: {e}")))?;
        let read = (media_of(&tx)?, branch_of(&tx, &w.branch)?);
        drop(tx);
        Ok::<_, Error>(read)
    })();
    let (media, branch) = match read {
        Ok(read) => read,
        Err(e) if e.code == Code::Io && (e.message.contains("database is locked") || e.message.contains("database is busy")) => return Ok(()),
        Err(e) => return Err(e),
    };
    (w.version, w.stamp, w.unsettled) = (version, Some(stamp), None);
    if media != w.media {
        let mut added = Vec::new();
        for (hash, info) in media.iter().filter(|(hash, info)| w.media.get(*hash) != Some(*info)) {
            added.push(serde_json::from_str::<MediaInfo>(info).map_err(|e| Error::new(Code::Corrupt, format!("stored media record {hash} is unreadable: {e}")))?);
        }
        let removed: Vec<String> = w.media.keys().filter(|hash| !media.contains_key(*hash)).cloned().collect();
        w.media = media;
        events.push(WatchEvent::Media(MediaNotice { project: w.project.clone(), added, removed }));
    }
    if branch.tip != w.tip {
        let previous = std::mem::replace(&mut w.tip, branch.tip);
        events.push(WatchEvent::Revision(RevisionNotice {
            project: w.project.clone(),
            branch: w.branch.clone(),
            revision: branch.tip,
            state_hash: branch.state_hash,
            previous_revision: previous,
            can_undo: branch.can_undo,
            can_redo: branch.can_redo,
            undo_label: branch.undo_label,
            redo_label: branch.redo_label,
            author: store::author(&w.conn, branch.tip),
            own: own.iter().any(|(p, r)| *p == w.path && *r == branch.tip),
        }));
    }
    Ok(())
}
