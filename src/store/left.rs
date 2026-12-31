//! The journal of a save that was cut off, and whether it is this film's.
//!
//! While SQLite saves, `film.toma-journal` holds the pages as they were. After
//! a crash it lies there still, and the next one who opens the film plays it
//! back. SQLite goes by the name alone: where another film was put in the
//! place of the one that crashed, its pages are overwritten with those of a
//! film that is gone, and it is cut or drawn out to that one's length.
//!
//! Nothing in a journal says whose it is. So before SQLite may play one back,
//! the film is looked at on a copy, as it lies there and with the journal, and
//! the two are held against each other. A film's own journal takes back one
//! save and no more: what it leads to has the same history but for the steps of
//! that save, a count of saves that is one less at the most, and is whole. And
//! it was written in the moment of that save, which the film notes with a step.
//!
//! - It is the film's own, or changes nothing: SQLite plays it back, as ever. A
//!   save is there as a whole or not at all, and one that only looks whole, as
//!   without the drawing it brought, is not kept.
//! - It is another film's, and this one is whole: the film stays as it is and
//!   the journal goes aside, under another name.
//! - It can't be told, or nothing makes the film whole: nothing is opened and
//!   nothing changed.
//!
//! One case is taken for the film's own and isn't: a copy of the film that
//! crashed, which was changed by one save within seconds of the crash and put
//! back in its place. It loses that save, as it always did.
//!
//! All this under SQLite's own lock, so that the journal of a save that is
//! under way is never taken for one that was left.

use std::ffi::{c_int, c_void};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::{ffi, Connection, OpenFlags};

use super::{corrupt, db, has_table, only_tables, stored, well_formed};
use crate::contract::{Code, Error, Result};
use crate::{leftovers, paths};

/// How much of a film is copied at once.
const PIECE: usize = 4 << 20;

/// What is written within one save is dated no further apart.
const MOMENT: Duration = Duration::from_secs(10);

/// Decide about `journal`, which lies beside the film at `path`. Afterwards the film may be opened.
pub(super) fn settle(path: &Path, journal: &Path, patience: Duration) -> Result<()> {
    let film = Held::open(path, patience)?;
    if !film.alone(patience)? || !hot(journal) {
        // Somebody saves, or has just saved.
        return Ok(());
    }
    if film.size()? == 0 {
        // SQLite would delete it. The film it belongs to may only have been moved away.
        return aside(journal);
    }
    match judge(&film, path, journal)? {
        Whose::Its => film.play_back(),
        Whose::Anothers => aside(journal),
    }
}

enum Whose {
    /// Of the film that lies there, or no other with it.
    Its,
    Anothers,
}

fn judge(film: &Held, path: &Path, journal: &Path) -> Result<Whose> {
    let look = Look::new(film.size()? + copied(std::fs::metadata(journal))?.len())?;
    film.copy(&look.film)?;
    let (mut alone, saved) = (whole(&look.film)?, saves(&look.film)?);
    copied(std::fs::copy(journal, &look.journal))?;
    // Reading it plays the journal back, as it would there.
    let with = whole(&look.film)?;
    // What was damaged before that save is no matter of it.
    if alone.as_ref().is_ok_and(|now| with.as_ref().is_ok_and(|then| now.flaws > then.flaws)) {
        alone = Err(corrupt("something embedded in it is damaged"));
    }
    let changes_nothing = film.holds_the_same_as(&look.film)?;
    let before = saves(&look.film)?;

    let dated = |file: &Path| std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let (cut, film_at) = (dated(journal), dated(path));
    let together = |a: Option<SystemTime>, b: Option<SystemTime>| a.zip(b).is_some_and(|(a, b)| a.duration_since(b).unwrap_or_else(|e| e.duration()) <= MOMENT);
    let one_save = (0..=1).contains(&saved.wrapping_sub(before));
    let (named, left) = (path.display(), journal.file_name().unwrap_or_default().to_string_lossy());
    let cannot_tell = || Err(Error::new(Code::Corrupt, format!(
        "a save that was cut off left {left} beside {named}, and it can't be told whether it was a save of this film. Nothing was opened or changed. \
         Keep a copy of both files first. If this film was put in the place of another, move the journal away and open it again. \
         If it is the film that crashed, that opens it as well, but part of its last change can be missing")));
    match (alone, with) {
        (Ok(_), Ok(_)) if changes_nothing => Ok(Whose::Its),
        (Ok(now), Ok(then)) if one_save && now.history.starts_with(&then.history) => match now.history.len() > then.history.len() {
            // A step of this engine has a date. Without one it is half a save.
            true if now.newest.is_none() || together(now.newest, cut) => Ok(Whose::Its),
            // Both files can have been copied since, and have the date of that.
            true if cut.is_none() || together(film_at, cut) => cannot_tell(),
            true => Ok(Whose::Anothers),
            // Only what lies beside the history changed, and that has no date of its own.
            false if together(film_at, cut) => Ok(Whose::Its),
            false => cannot_tell(),
        },
        (Ok(_), _) => Ok(Whose::Anothers),
        (Err(e), _) | (_, Err(e)) if e.code == Code::NewerFormat => Err(e),
        (Err(why), Ok(_)) if one_save => {
            // Nothing is written to a film after the save that its own journal is of, but by a mend that was cut off too.
            if film_at.zip(cut).is_some_and(|(film, cut)| film > cut + 6 * MOMENT) {
                return Err(Error::new(Code::Corrupt, format!(
                    "{named} is not whole ({}). {left}, which a save that was cut off left beside it, would make a whole film of it, but the film was written to long after that save, so it may be another one. Nothing was opened or changed. \
                     Keep a copy of both files first. If this film was copied over another, move the journal away and put the film there again, whole. \
                     If it is the film that crashed, give the journal today's date and open the film again: that mends it",
                    why.message)));
            }
            // Should this mend be cut off as well, the next one finds both of one date.
            let _ = std::fs::File::options().write(true).open(journal).and_then(|j| j.set_modified(SystemTime::now()));
            Ok(Whose::Its)
        }
        (Err(why), _) => Err(Error::new(Code::Corrupt, format!(
            "{named} is not whole ({}), and {left}, which a save that was cut off left beside it, doesn't make it whole or is of another film. Nothing was opened or changed. \
             Keep a copy of both files first. If this film was put in the place of another, move the journal away and put the film there again, whole. \
             If it wasn't, go on from the last copy of it",
            why.message))),
    }
}

/// How many saves a film has counted, in its head.
fn saves(film: &Path) -> Result<u32> {
    let mut head = [0u8; 28];
    copied(std::fs::File::open(film).and_then(|mut f| f.read_exact(&mut head)))?;
    Ok(u32::from_be_bytes([head[24], head[25], head[26], head[27]]))
}

/// As SQLite tells one that is to be played back: its first byte is not zero.
fn hot(journal: &Path) -> bool {
    let mut first = [0u8];
    std::fs::File::open(journal).and_then(|mut f| f.read_exact(&mut first)).is_ok() && first[0] != 0
}

/// Another name, which SQLite doesn't look for. Never one that is taken.
pub(super) fn aside(journal: &Path) -> Result<()> {
    for n in 1..1000 {
        let mut name = journal.as_os_str().to_owned();
        name.push(if n == 1 { "-left".to_string() } else { format!("-left-{n}") });
        let to = PathBuf::from(name);
        if std::fs::symlink_metadata(&to).is_ok() {
            continue;
        }
        std::fs::rename(journal, &to).map_err(|e| Error::new(Code::Io, format!("{} was left by a save of another film and is in the way of this one, but can't be set aside: {e}. Nothing was changed. Move that file away and open the film again", journal.display())))?;
        eprintln!("[tomada] a journal that the film beside it doesn't need was set aside");
        return Ok(());
    }
    Err(Error::new(Code::Io, format!("there is no name left to set {} aside under. Nothing was changed", journal.display())))
}

/// What a whole film is known by.
struct Film {
    /// A hash of every step, in order.
    history: Vec<[u8; 32]>,
    /// When the newest was made, where the film says.
    newest: Option<SystemTime>,
    /// How much of what it holds beside its history is damaged. It opens all the same.
    flaws: usize,
}

/// Whether a film is all there, or what is wrong with it. An error where it couldn't be looked at: that says nothing of it.
fn whole(film: &Path) -> Result<Result<Film>> {
    let unseen = |why: &dyn std::fmt::Display| Error::new(Code::Io, format!("a save that was cut off left a journal beside this film, and a copy to see whose it is couldn't be read: {why}. Nothing was changed. Try again"));
    let conn = Connection::open_with_flags(film, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| unseen(&e))?;
    let found = look_at(&conn);
    // SAFETY: the connection is open.
    let code = unsafe { ffi::sqlite3_extended_errcode(conn.handle()) };
    let trouble = [ffi::SQLITE_PERM, ffi::SQLITE_BUSY, ffi::SQLITE_LOCKED, ffi::SQLITE_NOMEM, ffi::SQLITE_READONLY, ffi::SQLITE_INTERRUPT, ffi::SQLITE_IOERR, ffi::SQLITE_FULL, ffi::SQLITE_CANTOPEN];
    match found {
        Err(e) if e.code == Code::Io && trouble.contains(&(code & 0xff)) && code != ffi::SQLITE_IOERR_SHORT_READ => Err(unseen(&e)),
        found => Ok(found),
    }
}

/// Its pages, its history to the tip of each branch, and the bytes of what is embedded.
fn look_at(conn: &Connection) -> Result<Film> {
    // Before anything else is asked of it: the film may be a stranger's.
    only_tables(conn)?;
    let said: String = conn.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0)).map_err(db)?;
    if said != "ok" {
        return Err(corrupt(said));
    }
    let number = |name: &str| conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0)).map_err(db);
    if number("application_id")? != super::APPLICATION_ID {
        return Err(corrupt("not a .toma project file"));
    }
    let format = number("user_version")?;
    if format > super::FORMAT {
        return Err(Error::new(Code::NewerFormat, format!("this project was saved by a newer Tomada (project format {format}; this engine reads up to {}). {}", super::FORMAT, super::UPDATE)));
    }
    let (all, history) = stored(conn)?;
    well_formed(&all)?;
    // The first format is one line of history, without a name.
    let tips = if format == super::FORMAT { super::branch_tips(conn)?.into_iter().map(|b| b.1).collect() } else { vec![all.len() as i64 - 1] };
    // A step that no branch leads to is half a save: the step is there, and the branch hasn't moved to it.
    let mut led_to = vec![false; all.len()];
    for tip in tips {
        // From the last step whose state is stored with the hash of all before it, as when it is opened.
        super::replay(conn, Some(tip))?;
        let mut at = Some(tip);
        while let Some(id) = at.filter(|id| !std::mem::replace(&mut led_to[*id as usize], true)) {
            at = all[id as usize].parent;
        }
    }
    if let Some(id) = led_to.iter().position(|there| !there) {
        return Err(corrupt(format!("no branch leads to revision {id}")));
    }
    let mut flaws = 0;
    let mut assets = conn.prepare("SELECT hash, bytes FROM assets").map_err(db)?;
    let mut rows = assets.query([]).map_err(db)?;
    while let Some(r) = rows.next().map_err(db)? {
        let (hash, bytes) = (r.get_ref(0).map_err(db)?, r.get_ref(1).map_err(db)?);
        let sound = matches!((hash.as_str(), bytes.as_blob()), (Ok(hash), Ok(bytes)) if super::sha256_hex(bytes) == hash);
        flaws += usize::from(!sound);
    }
    let unread: i64 = if !has_table(conn, "media")? { 0 } else { conn.query_row("SELECT count(*) FROM media WHERE NOT (json_valid(info) AND json_valid(video_index))", [], |r| r.get(0)).map_err(db)? };
    flaws += unread as usize;
    let newest = super::noted(conn, all.len() as i64 - 1, all.len() as i64 - 1).into_values().find_map(|n| n.0);
    let newest = newest.and_then(|ms| SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(ms.try_into().ok()?)));
    Ok(Film { history, newest, flaws })
}

fn copied<T>(done: std::io::Result<T>) -> Result<T> {
    done.map_err(|e| Error::new(Code::Io, format!("a save that was cut off left a journal beside this film, and there was no way to look at both on a copy: {e}. Nothing was changed")))
}

/// A copy to look at, in a folder of its own that goes with this.
struct Look {
    folder: PathBuf,
    film: PathBuf,
    journal: PathBuf,
    /// An engine that is stopped meanwhile leaves the copy, and the next one removes it.
    noted: Option<leftovers::Noted>,
}

impl Look {
    fn new(size: u64) -> Result<Look> {
        let base = std::env::temp_dir();
        paths::room_for(&base, size).map_err(|e| Error::new(e.code, format!("a save that was cut off left a journal beside this film, and to see whose it is the film is copied to {}: {}. Nothing was changed", base.display(), e.message)))?;
        let name = format!("{}-{}", std::process::id(), paths::number());
        let folder = base.join(format!("tomada-journal-{name}"));
        // As temporary files are called that may be removed later: see `leftovers`.
        let film = folder.join(format!(".film.{name}.tmp"));
        let journal = folder.join(format!(".film.{name}.tmp-journal"));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut make = std::fs::DirBuilder::new();
        // The film is somebody's own, and the folder for such things may be everybody's.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        copied(make.create(&folder))?;
        let noted = leftovers::note(&[&film, &journal]);
        Ok(Look { folder, film, journal, noted })
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        for file in [&self.film, &self.journal] {
            let _ = std::fs::remove_file(file);
        }
        // It sees that they are gone from the folder, which has to be there for that.
        self.noted = None;
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The film's file by SQLite's own handle. Its locks are taken by hand, for any question put to SQLite itself would play the
/// journal back first. And its bytes are read through it: on Unix, closing the file opened any other way would take SQLite's
/// locks off it, all that this process has.
struct Held {
    file: *mut ffi::sqlite3_file,
    /// The file is this one's, and closed with it.
    conn: Connection,
}

const SHARED: c_int = 1;
const EXCLUSIVE: c_int = 4;

impl Held {
    fn open(path: &Path, patience: Duration) -> Result<Held> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| Error::new(Code::NotFound, format!("cannot open project: {e}")))?;
        conn.busy_timeout(patience).map_err(db)?;
        let mut file: *mut ffi::sqlite3_file = std::ptr::null_mut();
        // SAFETY: the connection is open, and this call writes one pointer to where it is told.
        let code = unsafe { ffi::sqlite3_file_control(conn.handle(), c"main".as_ptr(), ffi::SQLITE_FCNTL_FILE_POINTER, (&raw mut file).cast()) };
        // SAFETY: a file SQLite has open says so by its methods.
        if code != ffi::SQLITE_OK || file.is_null() || unsafe { (*file).pMethods.is_null() } {
            return Err(Error::new(Code::Io, "project database: its file can't be looked at"));
        }
        Ok(Held { file, conn })
    }

    fn methods(&self) -> &ffi::sqlite3_io_methods {
        // SAFETY: looked at in `open`, and the file is open as long as this is.
        unsafe { &*(*self.file).pMethods }
    }

    fn lock(&self, to: c_int) -> Result<bool> {
        let lock = self.methods().xLock.expect("SQLite's files have all of version 1");
        // SAFETY: SQLite's own method on its own file, which no statement of this connection uses.
        match unsafe { lock(self.file, to) } {
            ffi::SQLITE_OK => Ok(true),
            ffi::SQLITE_BUSY => Ok(false),
            code => Err(failed(code)),
        }
    }

    fn unlock(&self) {
        if let Some(unlock) = self.methods().xUnlock {
            // SAFETY: as in `lock`. No lock at all is a state each file can be put in.
            unsafe { unlock(self.file, 0) };
        }
    }

    /// Have the film for this alone. False when somebody saves to it: then the journal is theirs.
    fn alone(&self, patience: Duration) -> Result<bool> {
        let until = Instant::now() + patience;
        loop {
            if self.lock(SHARED)? {
                let mut saving: c_int = 0;
                let check = self.methods().xCheckReservedLock.expect("SQLite's files have all of version 1");
                // SAFETY: as in `lock`.
                let code = unsafe { check(self.file, &mut saving) };
                if code != ffi::SQLITE_OK {
                    return Err(failed(code));
                }
                if saving != 0 {
                    return Ok(false);
                }
                if self.lock(EXCLUSIVE)? {
                    return Ok(true);
                }
                self.unlock();
            }
            if Instant::now() >= until {
                // In SQLite's words, by which others know that it is only for a moment.
                return Err(Error::new(Code::Io, "project database: database is locked"));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn size(&self) -> Result<u64> {
        let mut size: ffi::sqlite3_int64 = 0;
        let ask = self.methods().xFileSize.expect("SQLite's files have all of version 1");
        // SAFETY: as in `lock`.
        match unsafe { ask(self.file, &mut size) } {
            ffi::SQLITE_OK => Ok(size.max(0) as u64),
            code => Err(failed(code)),
        }
    }

    /// Each piece of the film, in order, until `with` says no more.
    fn pieces(&self, mut with: impl FnMut(&[u8]) -> Result<bool>) -> Result<bool> {
        let size = self.size()?;
        let read = self.methods().xRead.expect("SQLite's files have all of version 1");
        let mut piece = vec![0u8; PIECE];
        let mut at = 0;
        while at < size {
            let n = (size - at).min(PIECE as u64) as usize;
            // SAFETY: as in `lock`, into `n` bytes that are there.
            let code = unsafe { read(self.file, piece.as_mut_ptr().cast::<c_void>(), n as c_int, at as ffi::sqlite3_int64) };
            if code != ffi::SQLITE_OK {
                return Err(failed(code));
            }
            if !with(&piece[..n])? {
                return Ok(false);
            }
            at += n as u64;
        }
        Ok(true)
    }

    fn copy(&self, to: &Path) -> Result<()> {
        let mut out = copied(std::fs::File::create_new(to))?;
        self.pieces(|piece| copied(out.write_all(piece)).map(|()| true)).map(drop)
    }

    /// Whether `file` has the very same bytes, but for the count of saves in its head and what goes with that.
    fn holds_the_same_as(&self, file: &Path) -> Result<bool> {
        if copied(std::fs::metadata(file))?.len() != self.size()? {
            return Ok(false);
        }
        let mut other = copied(std::fs::File::open(file))?;
        let mut there = vec![0u8; PIECE];
        let mut head = true;
        self.pieces(|piece| {
            copied(other.read_exact(&mut there[..piece.len()]))?;
            if std::mem::take(&mut head) && piece.len() >= 100 {
                there[24..28].copy_from_slice(&piece[24..28]);
                there[92..100].copy_from_slice(&piece[92..100]);
            }
            Ok(there[..piece.len()] == *piece)
        })
    }

    /// Have SQLite play the journal back into this very file. Where another film has taken its place meanwhile, that one is
    /// not touched, and the journal is gone when it is opened.
    fn play_back(&self) -> Result<()> {
        self.unlock();
        self.conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())).map_err(db)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.unlock();
    }
}

fn failed(code: c_int) -> Error {
    db(rusqlite::Error::SqliteFailure(ffi::Error::new(code), None))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What can't be read is no sign that a film is damaged.
    #[test]
    fn a_film_that_can_not_be_looked_at_is_not_judged() {
        let dir = std::env::temp_dir().join(format!("tomada-looked-at-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(whole(&dir.join("none.toma")).is_err_and(|e| e.message.contains("Nothing was changed")));
        let other = dir.join("other.toma");
        std::fs::write(&other, vec![7u8; 9000]).unwrap();
        assert!(whole(&other).unwrap().is_err());
        Connection::open(dir.join("empty.toma")).unwrap().execute_batch("CREATE TABLE t (v)").unwrap();
        assert!(whole(&dir.join("empty.toma")).unwrap().is_err());
        // Somebody has it for a moment.
        let holds = Connection::open(dir.join("empty.toma")).unwrap();
        holds.execute_batch("BEGIN EXCLUSIVE").unwrap();
        assert!(whole(&dir.join("empty.toma")).is_err());
        drop(holds);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Renamed over the film that crashed after its journal was judged, another film gets none of it.
    #[cfg(unix)]
    #[test]
    fn a_film_that_comes_between_is_not_touched() {
        let dir = std::env::temp_dir().join(format!("tomada-between-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (old, new) = (dir.join("film.toma"), dir.join("new.toma"));
        let make = |path: &Path, value: &str| Connection::open(path).unwrap().execute_batch(&format!("CREATE TABLE t (v); INSERT INTO t VALUES ('{value}')")).unwrap();
        make(&old, "old");
        make(&new, "new");
        let (film, bytes) = (std::fs::read(&old).unwrap(), std::fs::read(&new).unwrap());
        let conn = Connection::open(&old).unwrap();
        conn.execute_batch("BEGIN IMMEDIATE; UPDATE t SET v = 'half'").unwrap();
        // SAFETY: the connection is open.
        assert_eq!(unsafe { ffi::sqlite3_db_cacheflush(conn.handle()) }, 0);
        let journal = std::fs::read(dir.join("film.toma-journal")).unwrap();
        conn.execute_batch("ROLLBACK").unwrap();
        drop(conn);
        std::fs::write(&old, film).unwrap();
        std::fs::write(dir.join("film.toma-journal"), journal).unwrap();

        let held = Held::open(&old, Duration::from_secs(1)).unwrap();
        assert!(held.alone(Duration::from_secs(1)).unwrap());
        std::fs::rename(&new, &old).unwrap();
        held.play_back().unwrap();
        assert!(!dir.join("film.toma-journal").exists());
        assert_eq!(std::fs::read(&old).unwrap(), bytes);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
