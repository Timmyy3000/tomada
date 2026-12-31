//! The journal of a save that was cut off, and whether it is this film's.
//!
//! While SQLite saves, `film.toma-journal` holds the pages as they were. After
//! a crash it lies there still, and the next one who opens the film plays it
//! back. SQLite goes by the name alone: where another film was put in the
//! place of the one that crashed, its pages are overwritten with those of a
//! film that is gone, and it is cut or drawn out to that one's length.
//!
//! Nothing in a journal says whose it is. But a film needs one only when it is
//! not whole without it, and that can be told: SQLite checks its pages, and
//! every step of the history has a hash of the film it leads to. So before
//! SQLite may play one back, both are looked at on a copy, the film as it lies
//! there and the film with the journal:
//!
//! - whole without it, and not the same with it: the film stays as it is and
//!   the journal goes aside, under another name. That is also what becomes of
//!   the film's own when the crash came after the last page: the save is kept.
//! - whole only with it, or no other with it: SQLite does as ever. Whole only with it, but by the count of its saves not
//!   the film it was made for: as the next.
//! - whole in neither way: nothing is opened and nothing changed.
//!
//! All this under SQLite's own lock, so that the journal of a save that is
//! under way is never taken for one that was left.

use std::ffi::{c_int, c_void};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{ffi, Connection, OpenFlags};

use super::{corrupt, db, only_tables, stored, well_formed};
use crate::contract::{Code, Error, Result};

/// How much of a film is copied at once.
const PIECE: usize = 4 << 20;

/// Decide about `journal`, which lies beside the film at `path`. Afterwards the film may be opened.
pub(super) fn settle(path: &Path, journal: &Path, patience: Duration) -> Result<()> {
    let mut film = Held::open(path)?;
    if !film.alone(patience)? || !hot(journal) {
        // Somebody saves, or has just saved.
        return Ok(());
    }
    let size = film.size()?;
    if size == 0 {
        // SQLite would delete it. The film it belongs to may only have been moved away.
        return aside(journal);
    }
    let look = Look::new()?;
    let (lone, both) = (look.0.join("lone.toma"), look.0.join("both.toma"));
    film.copy(&lone, size)?;
    let alone = whole(&lone);
    if let Err(e) = &alone {
        // This engine can't judge it, nor the journal.
        if e.code == Code::NewerFormat {
            return Err(e.clone());
        }
    }
    copied(std::fs::copy(&lone, &both))?;
    copied(std::fs::copy(journal, look.0.join("both.toma-journal")))?;
    // Reading it plays the journal back, as it would there.
    let with = whole(&both);
    match (alone, with) {
        (Ok(()), Ok(())) if same(&lone, &both)? => Ok(()),
        (Ok(()), _) => aside(journal),
        // Its own is from the save after the one that the film counted last, or from that very one.
        (Err(_), Ok(())) if (0..=1).contains(&saves(&lone)?.wrapping_sub(saves(&both)?)) => Ok(()),
        (Err(why), _) => Err(Error::new(Code::Corrupt, format!(
            "{} is not whole ({}), and {}, which a save that was cut off left beside it, doesn't make it whole or is of another film. Nothing was opened or changed. \
             Keep a copy of both files first. If this film was put in the place of another, move the journal away and put the film there again, whole. \
             If it wasn't, go on from the last copy of it",
            path.display(), why.message, journal.file_name().unwrap_or_default().to_string_lossy()))),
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

/// Whether a film is all there: its pages, its history from the first step to the tip of each branch, and what is embedded.
fn whole(film: &Path) -> Result<()> {
    let conn = Connection::open_with_flags(film, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(db)?;
    let said: String = conn.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0)).map_err(db)?;
    if said != "ok" {
        return Err(corrupt(said));
    }
    only_tables(&conn)?;
    let number = |name: &str| conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0)).map_err(db);
    if number("application_id")? != super::APPLICATION_ID {
        return Err(corrupt("not a .toma project file"));
    }
    let format = number("user_version")?;
    if format > super::FORMAT {
        return Err(Error::new(Code::NewerFormat, format!("this project was saved by a newer Tomada (project format {format}; this engine reads up to {}). {}", super::FORMAT, super::UPDATE)));
    }
    if format < super::FORMAT {
        return Err(corrupt("it is of the first project format, which can't be judged"));
    }
    let (all, _) = stored(&conn)?;
    well_formed(&all)?;
    // A step that no branch leads to is half a save: the step is there, and the branch hasn't moved to it.
    let mut led_to = vec![false; all.len()];
    for (_, tip, _) in super::branch_tips(&conn)? {
        // From the last step whose state is stored with the hash of all before it, as when it is opened.
        super::replay(&conn, Some(tip))?;
        let mut at = Some(tip);
        while let Some(id) = at.filter(|id| !std::mem::replace(&mut led_to[*id as usize], true)) {
            at = all[id as usize].parent;
        }
    }
    if let Some(id) = led_to.iter().position(|there| !there) {
        return Err(corrupt(format!("no branch leads to revision {id}")));
    }
    let mut assets = conn.prepare("SELECT hash, bytes FROM assets").map_err(db)?;
    let mut rows = assets.query([]).map_err(db)?;
    while let Some(r) = rows.next().map_err(db)? {
        let (hash, bytes) = (r.get_ref(0).map_err(db)?, r.get_ref(1).map_err(db)?);
        let sound = matches!((hash.as_str(), bytes.as_blob()), (Ok(hash), Ok(bytes)) if super::sha256_hex(bytes) == hash);
        if !sound {
            return Err(corrupt("an embedded file is damaged"));
        }
    }
    let unread: i64 = conn.query_row("SELECT count(*) FROM media WHERE NOT (json_valid(info) AND json_valid(video_index))", [], |r| r.get(0)).map_err(db)?;
    if unread > 0 {
        return Err(corrupt("what is known of a linked file is damaged"));
    }
    Ok(())
}

fn copied<T>(done: std::io::Result<T>) -> Result<T> {
    done.map_err(|e| Error::new(Code::Io, format!("a save that was cut off left a journal beside this film, and there was no way to look at both on a copy: {e}. Nothing was changed")))
}

fn same(a: &Path, b: &Path) -> Result<bool> {
    if copied(std::fs::metadata(a))?.len() != copied(std::fs::metadata(b))?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (copied(std::fs::File::open(a))?, copied(std::fs::File::open(b))?);
    let (mut x, mut y) = (vec![0; PIECE], vec![0; PIECE]);
    loop {
        let n = copied(a.read(&mut x))?;
        if n == 0 {
            return Ok(true);
        }
        copied(b.read_exact(&mut y[..n]))?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

/// A folder for the copies, which goes with this.
struct Look(PathBuf);

impl Look {
    fn new() -> Result<Look> {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("tomada-journal-{}-{n}-{since:x}", std::process::id()));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut make = std::fs::DirBuilder::new();
        // The film is somebody's own, and the folder for such things may be everybody's.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        copied(make.create(&dir))?;
        Ok(Look(dir))
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The film's file by SQLite's own handle. Its locks are taken by hand, for any question put to SQLite itself would play the
/// journal back first. And its bytes are read through it: on Unix, closing the file opened any other way would take SQLite's
/// locks off it, all that this process has.
struct Held {
    file: *mut ffi::sqlite3_file,
    /// The file is this one's, and closed with it.
    _conn: Connection,
}

const SHARED: c_int = 1;
const EXCLUSIVE: c_int = 4;

impl Held {
    fn open(path: &Path) -> Result<Held> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| Error::new(Code::NotFound, format!("cannot open project: {e}")))?;
        let mut file: *mut ffi::sqlite3_file = std::ptr::null_mut();
        // SAFETY: the connection is open, and this call writes one pointer to where it is told.
        let code = unsafe { ffi::sqlite3_file_control(conn.handle(), c"main".as_ptr(), ffi::SQLITE_FCNTL_FILE_POINTER, (&raw mut file).cast()) };
        // SAFETY: a file SQLite has open says so by its methods.
        if code != ffi::SQLITE_OK || file.is_null() || unsafe { (*file).pMethods.is_null() } {
            return Err(Error::new(Code::Io, "project database: its file can't be looked at"));
        }
        Ok(Held { file, _conn: conn })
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
    fn alone(&mut self, patience: Duration) -> Result<bool> {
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

    fn copy(&self, to: &Path, size: u64) -> Result<()> {
        let mut out = copied(std::fs::File::create(to))?;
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
            copied(out.write_all(&piece[..n]))?;
            at += n as u64;
        }
        Ok(())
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
