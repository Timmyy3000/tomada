//! Watching open projects for commits made by any process.
//!
//! A look costs one `stat` of the file. When a filesystem hint arrives, the
//! stamp moves, or a second has passed, the watch asks whether anyone has
//! committed, which writes nothing. Only then are the branch tip and the media
//! list read again. The check once a second is for file systems whose modified
//! time is coarse or late; there a commit is seen within a second rather than
//! within one look.
//!
//! The file may be replaced while it is watched: another film renamed over it,
//! or copied into it. On Windows no file can be renamed over an open one, so a
//! watch holds none there between two looks, and reads SQLite's own count of
//! commits from the head of the file. Elsewhere it keeps a connection and asks
//! for `PRAGMA data_version`: a process that opens the file beside SQLite would
//! take SQLite's locks off it. There a new file at the path is told by its number.
//! A film is another one when the revision last seen is not in its history. It
//! is told of once all of it is there and sound; until then, and while no file
//! is there, the watch waits for [`GRACE`].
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
use rusqlite::{Connection, OptionalExtension};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::contract::*;
use crate::store;

/// How often a server looks at its watched files.
pub const INTERVAL: Duration = Duration::from_millis(50);
/// With no change to the file's size or time, SQLite is still asked this often.
const SURE: Duration = Duration::from_secs(1);
/// A watch's own reads give way to a writer for this long, then try again at the next look.
const PATIENCE: Duration = Duration::from_millis(20);
/// How long a file may be gone, or not be a whole project, before its watch ends: somebody is putting another in its place.
const GRACE: Duration = Duration::from_secs(10);
/// No count SQLite gives.
const UNSEEN: i64 = i64::MIN;
/// How often such a file is tried.
const RETRY: Duration = Duration::from_millis(200);
/// How many of its own commits a workspace remembers for marking notices.
const OWN_KEPT: usize = 256;

struct Watch {
    project: String,
    path: PathBuf,
    /// The first root of the workspace that watches: media are named from it.
    root: PathBuf,
    branch: String,
    hold: Hold,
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
    /// The state at `tip`: how the film is known again.
    state_hash: String,
    /// Since when there is no whole project at the path.
    gone: Option<Instant>,
    /// Another film is there than the one the workspace last read: nothing is committed to it until it reads this one.
    unread: bool,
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

    /// Whether a commit to the project in `conn`, the file at `path`, may be made: not when another film has taken the
    /// place of the one this workspace knows. The caller planned it for that one.
    pub(crate) fn same_film(&self, path: &Path, conn: &Connection) -> Result<()> {
        for w in self.watches.iter().filter(|w| w.path == path) {
            if w.unread || !has(conn, w.tip, &w.state_hash)? {
                return Err(Error::new(Code::StaleRevision, format!("another film has been put in the place of {}. Nothing was changed: read the project again, and see whether the edit is meant for this one", w.project)));
            }
        }
        Ok(())
    }

    /// The workspace has read the project at `path` as it is now.
    pub(crate) fn read(&mut self, path: &Path) {
        self.watches.iter_mut().filter(|w| w.path == path).for_each(|w| w.unread = false);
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

/// What a watch keeps of the file between two looks.
#[cfg(windows)]
struct Hold {
    path: PathBuf,
}

#[cfg(windows)]
impl Hold {
    fn new(path: &Path, _: Connection) -> Hold {
        Hold { path: path.to_path_buf() }
    }

    /// SQLite's count of the commits to the file, from its head. Opened so that others may rename and delete it meanwhile.
    fn version(&mut self) -> rusqlite::Result<i64> {
        use std::io::Read;
        let mut head = [0u8; 28];
        let read = std::fs::File::open(&self.path).and_then(|mut f| f.read_exact(&mut head));
        read.map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        Ok(i64::from(u32::from_be_bytes([head[24], head[25], head[26], head[27]])))
    }

    fn read<T>(&mut self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = store::open(&self.path)?;
        let _ = conn.busy_timeout(PATIENCE);
        read(&conn)
    }
}

#[cfg(not(windows))]
struct Hold {
    path: PathBuf,
    conn: Connection,
    file: (u64, u64),
}

#[cfg(not(windows))]
impl Hold {
    fn new(path: &Path, conn: Connection) -> Hold {
        let _ = conn.busy_timeout(PATIENCE);
        Hold { path: path.to_path_buf(), conn, file: number_of(path).unwrap_or_default() }
    }

    fn version(&mut self) -> rusqlite::Result<i64> {
        let there = number_of(&self.path).unwrap_or(self.file);
        if there != self.file {
            let conn = store::open(&self.path).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            let _ = conn.busy_timeout(PATIENCE);
            (self.conn, self.file) = (conn, there);
            // Of another file: no count of this one's.
            return Ok(-1 - self.data_version()?);
        }
        self.data_version()
    }

    fn data_version(&self) -> rusqlite::Result<i64> {
        self.conn.prepare_cached("PRAGMA data_version")?.query_row([], |r| r.get(0))
    }

    fn read<T>(&mut self, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        read(&self.conn)
    }
}

#[cfg(not(windows))]
fn number_of(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
}

/// Whether the history in `conn` has `revision` with this very state.
fn has(conn: &Connection, revision: i64, state_hash: &str) -> Result<bool> {
    let found: Option<String> = conn.query_row("SELECT state_hash FROM revisions WHERE id = ?1", [revision], |r| r.get(0)).optional().map_err(|e| Error::new(Code::Io, format!("project database: {e}")))?;
    Ok(found.as_deref() == Some(state_hash))
}

/// A film that has just been put in the place of another: all of it is there, and its newest state is what it says.
fn whole(conn: &Connection) -> Result<()> {
    let said: String = conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).map_err(|e| Error::new(Code::Io, format!("project database: {e}")))?;
    if said != "ok" {
        return Err(Error::new(Code::Corrupt, format!("the file is not whole: {said}")));
    }
    store::replay(conn, None).map(|_| ())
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
        let tip = branch_of(&tx, branch)?;
        let media = media_of(&tx)?;
        let branches = if branches { Some(branches_of(&tx)?) } else { None };
        drop(tx);
        // A commit between that read and this count is one the count has and the read lacks: the first look reads again.
        let mut hold = Hold::new(path, conn);
        hold.version().map_err(|e| Error::new(Code::Io, format!("project database: {e}")))?;
        let mut list = self.lock();
        list.watches.retain(|w| w.path != path);
        list.watches.push(Watch {
            _watcher: watcher,
            dirty,
            project: project.into(),
            path: path.to_path_buf(),
            root: root.to_path_buf(),
            branch: branch.into(),
            hold,
            version: UNSEEN,
            stamp,
            asked: Instant::now(),
            unsettled: None,
            tip: tip.tip,
            state_hash: tip.state_hash.clone(),
            gone: None,
            unread: false,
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

/// Wait a while for a whole project at the path, then end the watch.
fn wait(w: &mut Watch, why: Error) -> Result<()> {
    if w.gone.get_or_insert_with(Instant::now).elapsed() < GRACE {
        return Ok(());
    }
    Err(why)
}

fn look(w: &mut Watch, own: &mut Vec<(PathBuf, i64)>, made: &mut Vec<(PathBuf, String)>, events: &mut Vec<WatchEvent>) -> Result<()> {
    if w.gone.is_some() && w.asked.elapsed() < RETRY {
        return Ok(());
    }
    let Ok(stamp) = stamp_of(&w.path) else {
        w.asked = Instant::now();
        let gone = Error::new(Code::NotFound, format!("{} is no longer there", w.path.display()));
        return wait(w, gone);
    };
    let moved = w.stamp != Some(stamp);
    if !w.dirty.swap(false, Ordering::AcqRel) && !moved && w.gone.is_none() && w.asked.elapsed() < SURE {
        return Ok(());
    }
    w.asked = Instant::now();
    let version = match w.hold.version() {
        Ok(version) => version,
        Err(e) if busy(&e) => {
            w.dirty.store(true, Ordering::Release);
            return Ok(());
        }
        Err(e) => return wait(w, Error::new(Code::Io, format!("project database: {e}"))),
    };
    // Another file can have the same count: one that was not made from this one also has another time or size.
    if version == w.version && w.gone.is_none() && !(cfg!(windows) && moved && w.unsettled.is_none()) {
        // The file moved with no commit yet: a writer is part-way, so keep
        // asking. One that never commits stops being asked about after `SURE`.
        if moved && w.unsettled.get_or_insert_with(Instant::now).elapsed() >= SURE {
            (w.stamp, w.unsettled) = (Some(stamp), None);
        }
        return Ok(());
    }
    if version == w.version && moved {
        w.unsettled = Some(Instant::now());
    }
    // Read everything in one read transaction before taking any of it: the
    // media and the tip agree with each other, a commit cannot land between
    // two of the reads, and a writer in the way costs one look.
    let (tip, state_hash, branch, all) = (w.tip, w.state_hash.clone(), w.branch.clone(), w.branches.is_some());
    let read = w.hold.read(|conn| {
        let tx = conn.unchecked_transaction().map_err(|e| Error::new(Code::Io, format!("project database: {e}")))?;
        let replaced = !has(&tx, tip, &state_hash)?;
        if replaced {
            whole(&tx)?;
        }
        let media = media_of(&tx)?;
        // Another film need not have the branch: then its main one is what there is.
        let now = match branch_of(&tx, &branch) {
            Err(e) if replaced && e.code == Code::NotFound => branch_of(&tx, store::MAIN)?,
            now => now?,
        };
        let author = store::author(&tx, now.tip);
        let was = |name: &str, tip: i64| (store::author(&tx, tip), store::changed(&tx, tip), store::branch_note(&tx, name).1);
        let branches = if all { Some(branches_of(&tx)?.into_iter().map(|(name, at)| (name.clone(), (at.clone(), was(&name, at.0)))).collect::<BTreeMap<_, _>>()) } else { None };
        Ok((replaced, media, now, author, branches))
    });
    let (replaced, media, branch, author, branches) = match read {
        Ok(read) => read,
        Err(e) if e.code == Code::Io && (e.message.contains("database is locked") || e.message.contains("database is busy")) => {
            w.dirty.store(true, Ordering::Release);
            return Ok(());
        }
        Err(e) => return wait(w, e),
    };
    (w.version, w.stamp, w.gone) = (version, Some(stamp), None);
    if !moved || version != w.version {
        w.unsettled = None;
    }
    if replaced {
        own.retain(|(p, _)| *p != w.path);
        made.retain(|(p, _)| *p != w.path);
        w.media = media;
        w.unread = true;
        w.branch = branch.name.clone();
        w.branches = branches.map(|all| all.into_iter().map(|(name, (at, _))| (name, at)).collect());
        w.state_hash = branch.state_hash.clone();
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
            author,
            own: false,
            replaced: true,
        }));
        return Ok(());
    }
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
        w.state_hash = branch.state_hash.clone();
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
            author,
            replaced: false,
            own: own.iter().any(|(p, r)| *p == w.path && *r == branch.tip),
        }));
    }
    if let (Some(now), Some(was)) = (branches, &mut w.branches) {
        for (name, ((tip, origin, title), (author, changed, created))) in now.iter().filter(|(name, (at, _))| was.get(*name) != Some(at)) {
            // One that only got another title says nothing of who did that.
            let before = was.get(name);
            let moved = before.is_some_and(|b| b.0 != *tip);
            events.push(WatchEvent::Branch(BranchNotice {
                project: w.project.clone(),
                name: name.clone(),
                title: title.clone(),
                tip: *tip,
                origin: *origin,
                author: match before {
                    None => created.as_ref().and_then(|c| c.author.clone()),
                    Some(_) if moved => author.clone(),
                    Some(_) => None,
                },
                own: if moved { own.iter().any(|(p, r)| *p == w.path && r == tip) } else { made.iter().any(|(p, n)| *p == w.path && n == name) },
                changed: changed.clone(),
                created: created.clone(),
            }));
        }
        *was = now.into_iter().map(|(name, (at, _))| (name, at)).collect();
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
                look(w, &mut Vec::new(), &mut Vec::new(), &mut events).unwrap();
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
