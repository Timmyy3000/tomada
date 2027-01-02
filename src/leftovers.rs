//! What an engine that was stopped by force left beside its output, such as
//! half a film. Before an engine writes a temporary file it notes the path in a
//! record of its own, in Tomada's local folder, which it holds locked. A lock
//! ends with its process, however that ends. So the next engine knows which
//! records are abandoned, and removes the files they name, and no others: it
//! never looks for files in the person's folders.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::paths::number;

/// A record this young stays when all it names is gone: a file may still come.
const YOUNG: Duration = Duration::from_secs(60);
/// A record whose files cannot be reached, as on a drive that is away, is kept this long.
const OLD: Duration = Duration::from_secs(30 * 24 * 3600);
/// The records of this process. Without [`keep_in`] there are none.
static OWN: OnceLock<Records> = OnceLock::new();

/// Where records are kept, and this engine's own. There is none while it writes nothing.
struct Records {
    folder: PathBuf,
    own: Mutex<Option<Record>>,
}

struct Record {
    path: PathBuf,
    file: File,
    /// Outputs noted and not yet seen to.
    open: usize,
}

/// Keep the records in `folder`, and remove meanwhile what those of engines
/// that ended name. Without this call nothing is noted and nothing removed.
pub fn keep_in(folder: PathBuf) {
    let old = folder.clone();
    if OWN.set(Records { folder, own: Mutex::new(None) }).is_ok() {
        // Nobody waits for it: a drive can be slow, or away.
        let _ = std::thread::Builder::new().name("tomada-leftovers".into()).spawn(move || {
            clear(&old, YOUNG);
            crate::shots::tidy();
        });
    }
}

/// Note these files, before the first of them is there.
pub(crate) fn note(files: &[&Path]) -> Option<Noted> {
    OWN.get()?.note(files)
}

/// A temporary file, and what [`disk`] its folder is on.
type Named = (PathBuf, Option<u64>);

/// Temporary files that are noted. Dropped once they are gone.
pub(crate) struct Noted {
    files: Vec<Named>,
    of: &'static Records,
}

impl Records {
    /// `None`: a record that cannot be written is no reason not to write the output.
    fn note(&'static self, files: &[&Path]) -> Option<Noted> {
        let mut own = self.own.lock().unwrap_or_else(|e| e.into_inner());
        if own.is_none() {
            *own = begin(&self.folder);
        }
        let record = own.as_mut()?;
        // On a line of its own, also after one that a full disk cut short.
        let files: Vec<Named> = files.iter().map(|f| (f.to_path_buf(), f.parent().and_then(disk))).collect();
        let lines: String = files.iter().filter_map(|f| serde_json::to_string(f).ok()).map(|f| format!("\n{f}\n")).collect();
        record.file.write_all(lines.as_bytes()).ok()?;
        record.open += 1;
        Some(Noted { files, of: self })
    }
}

impl Drop for Noted {
    fn drop(&mut self) {
        // One that could not be removed, or is on a drive that went away, stays noted for an engine after this one.
        if !self.files.iter().all(|f| gone(f)) {
            return;
        }
        let mut own = self.of.own.lock().unwrap_or_else(|e| e.into_inner());
        let Some(record) = own.as_mut() else { return };
        record.open -= 1;
        if record.open == 0 {
            let _ = fs::remove_file(&record.path);
            // An empty folder would keep that of an app that is removed.
            let _ = fs::remove_dir(&self.of.folder);
            *own = None;
        }
    }
}

fn begin(folder: &Path) -> Option<Record> {
    // Another engine may look into a new one before it is locked, and has the lock then, or remove the folder while it is empty.
    (0..3).find_map(|_| {
        fs::create_dir_all(folder).ok()?;
        let path = folder.join(format!("{}-{}", std::process::id(), number()));
        let file = OpenOptions::new().write(true).create_new(true).open(&path).ok()?;
        file.try_lock().ok()?;
        Some(Record { path, file, open: 0 })
    })
}

/// Remove the files named in the records in `folder` that nobody holds, and those records.
fn clear(folder: &Path, young: Duration) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let Ok(mut file) = OpenOptions::new().read(true).write(true).open(entry.path()) else { continue };
        if file.try_lock().is_err() {
            continue;
        }
        let age = file.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).unwrap_or_default();
        let mut said = Vec::new();
        let _ = file.read_to_end(&mut said);
        // The last line may be half a one: the engine ended as it wrote it, and before it wrote that file.
        let named = said.split(|b| *b == b'\n').filter_map(|line| serde_json::from_slice::<Named>(line).ok());
        // Not `all`: each is to be seen to.
        let all = named.filter(|(f, _)| ours(f)).fold(true, |all, f| remove(&f) && all);
        if age > OLD || all && age > young {
            drop(file);
            let _ = fs::remove_file(entry.path());
        }
    }
    let _ = fs::remove_dir(folder);
}

/// Whether a path is one an engine gives a temporary file: see [`crate::paths::Root::begin`].
pub(crate) fn ours(file: &Path) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    // The journal of one that is a project: see `store::left`.
    let name = name.strip_suffix("-journal").unwrap_or(name);
    let stem = name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp"));
    let numbers = stem.and_then(|s| s.strip_suffix(".side").unwrap_or(s).rsplit_once('.')).and_then(|(_, n)| n.split_once('-'));
    file.is_absolute() && numbers.is_some_and(|(process, number)| digits(process) && digits(number))
}

/// What tells the disk a folder is on from others: where one is away, the
/// folder it is mounted on can still be there. On Windows it is not. `None`:
/// there is no such folder.
fn disk(folder: &Path) -> Option<u64> {
    let there = fs::metadata(folder).ok().filter(|m| m.is_dir())?;
    #[cfg(unix)]
    return Some(std::os::unix::fs::MetadataExt::dev(&there));
    #[cfg(not(unix))]
    Some(there).map(|_| 0)
}

/// Whether a file is not there, in a folder that is, on the disk noted. A disk
/// can have another number later: then this is never sure, and the note stays
/// until it is old.
fn gone((file, on): &Named) -> bool {
    fs::symlink_metadata(file).is_err_and(|e| e.kind() == ErrorKind::NotFound) && on.is_some() && file.parent().and_then(disk) == *on
}

/// Remove a plain file. False while it is there, or may come back with its disk.
fn remove(file: &Named) -> bool {
    match fs::symlink_metadata(&file.0) {
        Ok(m) if m.is_file() => fs::remove_file(&file.0).is_ok(),
        // Not what an engine wrote.
        Ok(_) => true,
        Err(_) => gone(file),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_an_abandoned_record_names_is_removed() {
        let dir = std::env::temp_dir().join(format!("tomada-leftovers-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (records, films) = (dir.join("records"), dir.join("films"));
        fs::create_dir_all(&records).unwrap();
        fs::create_dir_all(films.join(".a.mp4.7-4.tmp")).unwrap();
        let file = |name: &str| {
            let path = films.join(name);
            fs::write(&path, "x").unwrap();
            path
        };
        let record = |name: &str, files: &[&Path], end: &str| {
            let path = records.join(name);
            let lines: String = files.iter().map(|f| format!("{}\n", serde_json::json!([f, disk(&films)]))).collect();
            fs::write(&path, lines + end).unwrap();
            path
        };
        let (left, side, held) = (file(".a.mp4.7-1.tmp"), file(".a.mp4.7-1.side.tmp"), file(".b.mp4.8-1.tmp"));
        // Named, but by no engine: a film, one that only ends like ours, and a folder.
        let others = [file("a.mp4"), file(".a.mp4.tmp"), file(".a.mp4.x7-1.tmp"), films.join(".a.mp4.7-4.tmp")];
        let unnamed = file(".a.mp4.7-2.tmp");
        let named: Vec<&Path> = [&left, &side].into_iter().chain(&others).map(PathBuf::as_path).collect();
        let broken = serde_json::json!([unnamed, 0]).to_string();
        let ended = record("7-1", &named, &broken[..broken.len() - 3]);
        let away = record("7-2", &[&dir.join("away/.a.mp4.7-3.tmp")], "");
        // Its folder is there, but on another disk: the one it was on is away.
        let unmounted = records.join("7-3");
        let empty = films.join(".c.mp4.7-5.tmp");
        fs::write(&unmounted, serde_json::json!([empty, disk(&films).unwrap() + 1]).to_string() + "\n").unwrap();
        let running = record("8-1", &[&held], "");
        let lock = OpenOptions::new().write(true).open(&running).unwrap();
        lock.try_lock().unwrap();

        clear(&records, YOUNG);
        assert!(!left.exists() && !side.exists());
        assert!(others.iter().chain([&unnamed, &held]).all(|f| f.exists()));
        assert!(ended.exists(), "a file it names may still come");
        // One that did is removed the next time, and once nothing comes the record goes.
        fs::write(&left, "late").unwrap();
        clear(&records, Duration::ZERO);
        assert!(!left.exists() && !ended.exists());
        assert!(unmounted.exists());
        fs::write(&empty, "x").unwrap();
        clear(&records, Duration::ZERO);
        assert!(!empty.exists() && !unmounted.exists(), "the disk is back");
        assert!(away.exists() && running.exists() && held.exists(), "a drive that is away, and an engine that runs");
        drop(lock);
        clear(&records, Duration::ZERO);
        assert!(!held.exists() && !running.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_stays_noted_until_it_is_seen_to_be_gone() {
        let dir = std::env::temp_dir().join(format!("tomada-leftovers-noted-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (folder, drive, away) = (dir.join("records"), dir.join("drive"), dir.join("away"));
        fs::create_dir_all(&drive).unwrap();
        let records: &'static Records = Box::leak(Box::new(Records { folder: folder.clone(), own: Mutex::new(None) }));
        let (film, next) = (drive.join(".a.mp4.7-1.tmp"), drive.join(".b.mp4.7-2.tmp"));
        // One that went as it should leaves nothing, not even the folder.
        drop(records.note(&[&film]).unwrap());
        assert!(!folder.exists());
        let noted = records.note(&[&film]).unwrap();
        fs::write(&film, "x").unwrap();
        // Half a line, as a full disk leaves, and the next one after it.
        records.own.lock().unwrap().as_mut().unwrap().file.write_all(b"\"/ha").unwrap();
        let other = records.note(&[&next]).unwrap();
        fs::write(&next, "x").unwrap();
        // The drive goes away as the first is given up.
        fs::rename(&drive, &away).unwrap();
        drop(noted);
        fs::rename(&away, &drive).unwrap();
        // The second goes as it should: the first is noted still.
        fs::remove_file(&next).unwrap();
        drop(other);
        assert!(folder.exists());
        std::mem::forget(records.note(&[&next]));
        fs::write(&next, "x").unwrap();
        // The engine ends, and the next one starts.
        *records.own.lock().unwrap() = None;
        clear(&folder, Duration::ZERO);
        assert!(!film.exists() && !next.exists() && !folder.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_place_of_a_file_stays_as_what_it_leads_to_does() {
        let dir = std::env::temp_dir().join(format!("tomada-leftovers-link-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (film, link) = (dir.join("film.mp4"), dir.join(".a.mp4.7-1.tmp"));
        fs::write(&film, "x").unwrap();
        std::os::unix::fs::symlink(&film, &link).unwrap();
        assert!(ours(&link) && remove(&(link.clone(), None)));
        assert!(film.exists() && fs::symlink_metadata(&link).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }
}
