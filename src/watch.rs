//! Watching open projects for commits made by any process.
//!
//! Each watch holds its own connection to the project file. A look costs one
//! `stat` of the file. When a filesystem hint arrives, the stamp moves, or a second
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
//!
//! With nothing watched the thread parks in [`Watches::wait`] and costs
//! nothing. A new watch, a commit of a watched file made here, and
//! [`Watches::wake`] wake it at once. The wake is kept until a wait takes
//! it, so one that comes while the thread is busy polling is not lost.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use rusqlite::Connection;
use std::sync::atomic::{AtomicBool, Ordering};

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
    /// The first root of the workspace that watches: media are named from it.
    root: PathBuf,
    branch: String,
    conn: Connection,
    _watcher: Option<RecommendedWatcher>,
    dirty: Arc<AtomicBool>,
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
    /// Every branch with its tip, origin and title, for a watch that tells of them.
    branches: Option<Branches>,
}

type Branches = BTreeMap<String, (i64, i64, Option<String>)>;

#[derive(Default)]
pub(crate) struct List {
    watches: Vec<Watch>,
    own: Vec<(PathBuf, i64)>,
    /// Branches made or given a title here, until a watch has told of them.
    made: Vec<(PathBuf, String)>,
}

impl List {
    /// Mark a revision of the file at `path` as committed here. True when
    /// the file is watched, so a look now would have something to say.
    pub(crate) fn own(&mut self, path: &Path, revision: i64) -> bool {
        if !self.watches.iter().any(|w| w.path == path) {
            return false;
        }
        self.own.push((path.to_path_buf(), revision));
        let extra = self.own.len().saturating_sub(OWN_KEPT);
        self.own.drain(..extra);
        true
    }

    /// Mark a branch of the file at `path` as made or given a title here. True as for [`List::own`].
    pub(crate) fn made(&mut self, path: &Path, branch: &str) -> bool {
        if !self.watches.iter().any(|w| w.path == path) {
            return false;
        }
        self.made.push((path.to_path_buf(), branch.to_string()));
        let extra = self.made.len().saturating_sub(OWN_KEPT);
        self.made.drain(..extra);
        true
    }
}

#[derive(Default)]
struct Shared {
    list: Mutex<List>,
    signal: Arc<Signal>,
}

// A callback may run during watcher teardown under the list lock. It must
// neither lock the list nor own the watcher that is being dropped.
#[derive(Default)]
struct Signal {
    /// A wake not yet taken by [`Watches::wait`].
    woken: Mutex<bool>,
    bell: Condvar,
}

impl Signal {
    fn wake(&self) {
        *self.woken.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.bell.notify_all();
    }
}

/// Directory events survive SQLite creating and deleting its journal.
/// They are only hints. Missing events and unsupported filesystems still
/// have the periodic stamp and data_version checks.
fn hints(path: &Path, dirty: Arc<AtomicBool>, signal: Arc<Signal>) -> Option<RecommendedWatcher> {
    let name = path.file_name()?.to_owned();
    let names = ["", "-journal", "-wal"].map(|suffix| {
        let mut file = name.clone();
        file.push(suffix);
        file
    });
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
        if let Ok(event) = result {
            if !event.need_rescan() && (event.kind.is_access() || !event.paths.iter().any(|p| p.file_name().is_some_and(|n| names.iter().any(|f| f == n)))) {
                return;
            }
        }
        dirty.store(true, Ordering::Release);
        signal.wake();
    })
    .ok()?;
    watcher.watch(path.parent()?, RecursiveMode::NonRecursive).ok()?;
    Some(watcher)
}

/// The projects a workspace watches. Cloning shares the list.
#[derive(Clone, Default)]
pub struct Watches(Arc<Shared>);

fn data_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.prepare_cached("PRAGMA data_version")?.query_row([], |r| r.get(0))
}

fn stamp_of(path: &Path) -> std::io::Result<(u64, SystemTime)> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.len(), meta.modified()?))
}

/// A writer had the file for longer than a look waits: not a failure.
fn busy(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    )
}

fn media_of(conn: &Connection) -> Result<BTreeMap<String, String>> {
    let read = || -> rusqlite::Result<BTreeMap<String, String>> {
        let mut q = conn.prepare("SELECT hash, info FROM media")?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    };
    read().map_err(|e| Error::new(Code::Io, format!("project database: {e}")))
}

fn branches_of(conn: &Connection) -> Result<Branches> {
    Ok(store::branch_tips(conn)?.into_iter().map(|(name, tip, origin)| {
        let title = store::branch_note(conn, &name).0;
        (name, (tip, origin, title))
    }).collect())
}

fn branch_of(conn: &Connection, name: &str) -> Result<Branch> {
    store::branches(conn)?
        .into_iter()
        .find(|b| b.name == name)
        .ok_or_else(|| Error::new(Code::NotFound, format!("no branch {name:?}; create it with branch_create")))
}

impl Watches {
    pub(crate) fn lock(&self) -> MutexGuard<'_, List> {
        // A poll that panicked leaves the list as it was; carry on with it.
        self.0.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wake the thread in [`Watches::wait`] now, or make its next wait
    /// return at once.
    pub fn wake(&self) {
        self.0.signal.wake();
    }

    /// Wait before the next [`Watches::poll`]: for `interval` while anything
    /// is watched, and until a wake while nothing is. A wake ends either wait
    /// at once. True when a wake ended it.
    pub fn wait(&self, interval: Duration) -> bool {
        let idle = self.is_empty();
        let mut woken = self.0.signal.woken.lock().unwrap_or_else(|e| e.into_inner());
        let until = Instant::now() + interval;
        while !*woken {
            if idle {
                woken = self.0.signal.bell.wait(woken).unwrap_or_else(|e| e.into_inner());
            } else {
                let Some(left) = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) else {
                    return false;
                };
                woken = self.0.signal.bell.wait_timeout(woken, left).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
        *woken = false;
        true
    }

    /// Start watching `branch` of the project file at `path`, or move an
    /// existing watch of that file to `branch`. `project` is how notices
    /// name it, and `branches` whether it tells of every branch too.
    pub(crate) fn add(&self, project: &str, path: &Path, branch: &str, branches: bool, root: &Path) -> Result<Watching> {
        let conn = store::open(path)?;
        let dirty = Arc::new(AtomicBool::new(true));
        let watcher = hints(path, dirty.clone(), self.0.signal.clone());
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| Error::new(Code::Io, format!("project database: {e}")))?;
        let stamp = stamp_of(path).ok();
        let version = data_version(&tx).map_err(|e| Error::new(Code::Io, format!("project database: {e}")))?;
        let tip = branch_of(&tx, branch)?;
        let media = media_of(&tx)?;
        let branches = if branches { Some(branches_of(&tx)?) } else { None };
        drop(tx);
        let _ = conn.busy_timeout(PATIENCE);
        let mut list = self.lock();
        list.watches.retain(|w| w.path != path);
        list.watches.push(Watch {
            _watcher: watcher,
            dirty,
            project: project.into(),
            path: path.to_path_buf(),
            root: root.to_path_buf(),
            branch: branch.into(),
            conn,
            version,
            stamp,
            asked: Instant::now(),
            unsettled: None,
            tip: tip.tip,
            media,
            branches,
        });
        drop(list);
        self.wake();
        Ok(Watching {
            project: project.into(),
            path: path.to_string_lossy().into_owned(),
            branch: branch.into(),
            revision: tip.tip,
            state_hash: tip.state_hash,
        })
    }

    pub(crate) fn remove(&self, path: &Path) -> bool {
        let mut list = self.lock();
        let before = list.watches.len();
        list.watches.retain(|w| w.path != path);
        list.own.retain(|(p, _)| p != path);
        list.made.retain(|(p, _)| p != path);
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
        let List { watches, own, made } = &mut *list;
        let mut events = Vec::new();
        let mut ended = Vec::new();
        for (i, w) in watches.iter_mut().enumerate() {
            match look(w, own, made, &mut events) {
                Ok(()) => {}
                Err(e) => {
                    events.push(WatchEvent::Ended(WatchEnded {
                        project: w.project.clone(),
                        reason: e.message,
                    }));
                    ended.push(i);
                }
            }
        }
        for i in ended.into_iter().rev() {
            let gone = watches.remove(i);
            own.retain(|(p, _)| *p != gone.path);
            made.retain(|(p, _)| *p != gone.path);
        }
        events
    }
}

fn look(w: &mut Watch, own: &[(PathBuf, i64)], made: &mut Vec<(PathBuf, String)>, events: &mut Vec<WatchEvent>) -> Result<()> {
    let Ok(stamp) = stamp_of(&w.path) else {
        return Err(Error::new(Code::NotFound, format!("{} is no longer there", w.path.display())));
    };
    let moved = w.stamp != Some(stamp);
    if !w.dirty.swap(false, Ordering::AcqRel) && !moved && w.asked.elapsed() < SURE {
        return Ok(());
    }
    w.asked = Instant::now();
    let version = match data_version(&w.conn) {
        Ok(version) => version,
        Err(e) if busy(&e) => {
            w.dirty.store(true, Ordering::Release);
            return Ok(());
        }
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
        let tx = w
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::new(Code::Io, format!("project database: {e}")))?;
        let read = (media_of(&tx)?, branch_of(&tx, &w.branch)?, w.branches.is_some().then(|| branches_of(&tx)).transpose()?);
        drop(tx);
        Ok::<_, Error>(read)
    })();
    let (media, branch, branches) = match read {
        Ok(read) => read,
        Err(e) if e.code == Code::Io && (e.message.contains("database is locked") || e.message.contains("database is busy")) => {
            w.dirty.store(true, Ordering::Release);
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    (w.version, w.stamp, w.unsettled) = (version, Some(stamp), None);
    if media != w.media {
        let mut added = Vec::new();
        for (hash, info) in media.iter().filter(|(hash, info)| w.media.get(*hash) != Some(*info)) {
            let mut info: MediaInfo = serde_json::from_str(info).map_err(|e| Error::new(Code::Corrupt, format!("stored media record {hash} is unreadable: {e}")))?;
            crate::paths::placed(&w.root, w.path.parent(), &mut info.path);
            added.push(info);
        }
        let removed: Vec<String> = w.media.keys().filter(|hash| !media.contains_key(*hash)).cloned().collect();
        w.media = media;
        events.push(WatchEvent::Media(MediaNotice {
            project: w.project.clone(),
            added,
            removed,
        }));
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
    if let (Some(now), Some(was)) = (branches, &mut w.branches) {
        for (name, (tip, origin, title)) in now.iter().filter(|(name, at)| was.get(*name) != Some(*at)) {
            // One that only got another title says nothing of who did that.
            let before = was.get(name);
            let moved = before.is_some_and(|b| b.0 != *tip);
            let created = store::branch_note(&w.conn, name).1;
            events.push(WatchEvent::Branch(BranchNotice {
                project: w.project.clone(),
                name: name.clone(),
                title: title.clone(),
                tip: *tip,
                origin: *origin,
                author: match before {
                    None => created.as_ref().and_then(|c| c.author.clone()),
                    Some(_) if moved => store::author(&w.conn, *tip),
                    Some(_) => None,
                },
                own: if moved { own.iter().any(|(p, r)| *p == w.path && r == tip) } else { made.iter().any(|(p, n)| *p == w.path && n == name) },
                changed: store::changed(&w.conn, *tip),
                created,
            }));
        }
        *was = now;
    }
    made.retain(|(p, _)| *p != w.path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_only_prompt_sqlite_and_missed_events_recover() {
        let path = std::env::temp_dir().join(format!("tomada-hints-{}.toma", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut writer = store::create(&path, Canvas { width: 64, height: 36 }, None).unwrap();
        let watches = Watches::default();
        watches.add("project", &path, store::MAIN, false, Path::new("/")).unwrap();
        // Simulate a filesystem without notifications or visible stamp changes.
        watches.lock().watches[0]._watcher.take();
        assert!(watches.poll().is_empty());
        for i in 0..2 {
            let op = Op::SetProjectName {
                name: Some(format!("name-{i}")),
            };
            store::commit(&mut writer, store::MAIN, i, &[op], None, None, store::By::default()).unwrap();
            {
                let mut list = watches.lock();
                let w = &mut list.watches[0];
                w.stamp = Some(stamp_of(&path).unwrap());
                w.asked = Instant::now();
                w.dirty.store(false, Ordering::Release);
                let mut events = Vec::new();
                look(w, &[], &mut Vec::new(), &mut events).unwrap();
                assert!(events.is_empty());
                if i == 0 {
                    w.dirty.store(true, Ordering::Release);
                } else {
                    w.asked -= SURE;
                }
            }
            assert!(matches!(watches.poll().as_slice(), [WatchEvent::Revision(n)] if n.revision == i + 1 && !n.own));
            watches.lock().watches[0].dirty.store(true, Ordering::Release);
            assert!(watches.poll().is_empty());
        }
        drop(writer);
        drop(watches);
        std::fs::remove_file(path).unwrap();
    }
}
