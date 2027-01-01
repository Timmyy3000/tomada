//! Footage that is copied beside a film and belongs to it only once a revision uses it. Until then it is taken back when
//! the engine is done with it: the files, their links in the film, and the folder made for them.
//!
//! An engine can be stopped by force in between. So each file is noted before it gets its name, and the folder as soon as
//! it is made, in a record in Tomada's local folder that the engine holds locked, as in [`crate::leftovers`]. The next
//! engine that starts sees to the records nobody holds. They are not kept beside the film: a folder from somebody else
//! could bring one along.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::contract::Result;
use crate::paths::number;
use crate::store::{self, Stamp};

/// An empty record this young can be one that an engine just begins.
const YOUNG: Duration = Duration::from_secs(60);
/// A record whose film can't be reached, as on a drive that is away, is kept this long.
const OLD: Duration = Duration::from_secs(30 * 24 * 3600);
/// After how many seconds each the records are looked at again while a folder waits for the unfinished file in it to go:
/// that is removed by [`crate::leftovers`] at the same time, and on Windows perhaps not at once.
const AGAIN: [u64; 4] = [1, 2, 5, 15];
/// Where records are kept. Without [`keep_in`] there are none.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Keep the records in `folder`, and see meanwhile to those of engines that ended.
pub fn keep_in(folder: PathBuf) {
    let old = folder.clone();
    if FOLDER.set(folder).is_ok() {
        // Nobody waits for it: a drive can be slow, or away.
        let _ = std::thread::Builder::new().name("tomada-copying".into()).spawn(move || {
            for wait in AGAIN {
                if clear(&old) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(wait));
            }
            clear(&old);
        });
    }
}

/// A file that is there for the film.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct Beside {
    pub film: PathBuf,
    pub hash: String,
    /// Its path as the film stores it.
    pub path: String,
    pub file: PathBuf,
    /// It was copied there, and is not one that was there before.
    pub made: bool,
    pub size: u64,
    pub modified_ns: i64,
    pub sample: String,
}

impl Beside {
    pub fn stamp(&self) -> Stamp {
        Stamp { size: self.size, modified_ns: self.modified_ns, sample: self.sample.clone() }
    }

    /// Remove the file if it was made here and is as it was left.
    fn remove(&self) {
        let same = fs::symlink_metadata(&self.file).is_ok_and(|m| m.is_file() && m.len() == self.size && m.modified().is_ok_and(|t| crate::workspace::nanos(t) == self.modified_ns));
        if self.made && same {
            let _ = fs::remove_file(&self.file);
        }
    }
}

/// A folder that was made to copy into.
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Made {
    folder: PathBuf,
    /// When it came to be, which tells it from one that somebody made there since. Not every disk says so.
    born: Option<i64>,
}

fn born(folder: &fs::Metadata) -> Option<i64> {
    folder.created().ok().map(crate::workspace::nanos)
}

impl Made {
    /// Remove it if it is still the one and nothing is in it. False while that can still come: an unfinished file
    /// is in it, or its disk is away.
    fn remove(&self) -> bool {
        let Ok(there) = fs::symlink_metadata(&self.folder) else { return self.folder.parent().is_some_and(Path::is_dir) };
        if !there.is_dir() || born(&there) != self.born || fs::remove_dir(&self.folder).is_ok() {
            return true;
        }
        // Empty and still there: Windows may hold it for a moment.
        let inside: Vec<_> = fs::read_dir(&self.folder).into_iter().flatten().flatten().collect();
        !inside.is_empty() && !inside.iter().any(|e| crate::leftovers::ours(&e.path()))
    }
}

/// Take back those of `files` that no revision of their film uses, links and files. The hashes come back.
fn settle(files: &[Beside]) -> Result<Vec<String>> {
    let Some(film) = files.first().map(|f| &f.film) else { return Ok(Vec::new()) };
    let asked: Vec<(String, String)> = files.iter().map(|f| (f.hash.clone(), f.path.clone())).collect();
    let (taken, used) = store::unlink_unused(&mut store::open(film)?, &asked)?;
    for file in files.iter().filter(|f| !used.contains(&f.hash)) {
        file.remove();
    }
    Ok(taken)
}

struct Record {
    path: PathBuf,
    file: File,
}

fn begin(folder: &Path) -> Option<Record> {
    // An engine that starts may look into a new one before it is locked, or remove the folder while it is empty.
    (0..3).find_map(|_| {
        fs::create_dir_all(folder).ok()?;
        let path = folder.join(format!("{}-{}", std::process::id(), number()));
        let file = OpenOptions::new().write(true).create_new(true).open(&path).ok()?;
        file.try_lock().ok()?;
        Some(Record { path, file })
    })
}

/// What was copied beside one film, or found there. Dropped, what no revision uses goes again.
#[derive(Default)]
pub(crate) struct Copies {
    files: Vec<Beside>,
    folder: Option<Made>,
    record: Option<Record>,
}

impl Copies {
    pub fn files(&self) -> &[Beside] {
        &self.files
    }

    /// Note a line. One that can't be written is no reason not to copy.
    fn note(&mut self, line: &impl Serialize) {
        if let (Some(record), Ok(line)) = (self.record(), serde_json::to_string(line)) {
            let _ = record.file.write_all(format!("\n{line}\n").as_bytes());
        }
    }

    fn record(&mut self) -> Option<&mut Record> {
        if self.record.is_none() {
            self.record = FOLDER.get().and_then(|folder| begin(folder));
        }
        self.record.as_mut()
    }

    /// Make `folder` for them. It goes with the last of them if nothing else is in it.
    pub fn make(&mut self, folder: &Path) -> std::io::Result<()> {
        // Noted once it is there and not before: then nobody else's can be taken for it. The record is ready by then, so
        // that there is next to no time in between.
        self.record();
        fs::create_dir(folder)?;
        let made = Made { folder: folder.to_path_buf(), born: fs::symlink_metadata(folder).ok().and_then(|m| born(&m)) };
        self.note(&made);
        self.folder = Some(made);
        Ok(())
    }

    /// Count `file` in, before it is there by its name.
    pub fn add(&mut self, file: Beside) {
        self.note(&file);
        self.files.push(file);
    }

    /// Remove those that `which` picks, none of which is linked yet, and the folder when none is left in it.
    pub fn give_up(&mut self, which: impl Fn(&Beside) -> bool) {
        self.files.retain(|f| {
            let goes = which(f);
            if goes {
                f.remove();
            }
            !goes
        });
        if let Some(made) = &self.folder {
            made.remove();
        }
    }

    /// An edit was made with them, so they stay without a look at the history.
    pub fn used(mut self) {
        self.files.clear();
        self.close();
    }

    /// Take back what no revision uses, now. Fails when the film can't be read; then the next engine tries again.
    pub fn settle(mut self) -> Result<Vec<String>> {
        self.end()
    }

    fn end(&mut self) -> Result<Vec<String>> {
        // Still counted in when that fails, so that the record stays for the next engine.
        let taken = settle(&self.files)?;
        self.files.clear();
        if let Some(made) = self.folder.take() {
            made.remove();
        }
        self.close();
        Ok(taken)
    }

    fn close(&mut self) {
        if let Some(Record { path, file }) = self.record.take() {
            drop(file);
            let _ = fs::remove_file(&path);
            // An empty folder would keep that of an app that is removed.
            let _ = path.parent().map(fs::remove_dir);
        }
    }
}

impl Drop for Copies {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

/// See to the records in `folder` that nobody holds. False when one of them waits for an unfinished file to go.
fn clear(folder: &Path) -> bool {
    let mut all = true;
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
        // The last line may be half a one: the engine ended as it wrote it, and before that file had its name.
        let files: Vec<Beside> = said.split(|b| *b == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect();
        // One that can't be told from another that came since stays.
        let made: Vec<Made> = said.split(|b| *b == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).filter(|m: &Made| m.born.is_some()).collect();
        let settled = if files.is_empty() && made.is_empty() { age > YOUNG } else { settle(&files).is_ok() };
        // Not `all`: each is to be seen to.
        let gone = settled && made.iter().fold(true, |gone, m| m.remove() && gone);
        all &= gone || !settled;
        if gone || age > OLD {
            drop(file);
            let _ = fs::remove_file(entry.path());
        }
    }
    let _ = fs::remove_dir(folder);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_very_folder_that_was_made_goes_and_only_when_it_is_empty() {
        let dir = std::env::temp_dir().join(format!("tomada-copying-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let records = dir.join("records");
        fs::create_dir_all(&records).unwrap();
        // A film's folder with one that was made in it, and the record an engine left.
        let left = |name: &str, other: i64| {
            let folder = dir.join(name).join("media");
            fs::create_dir_all(&folder).unwrap();
            let made = Made { born: born(&fs::symlink_metadata(&folder).unwrap()).map(|b| b - other), folder: folder.clone() };
            assert!(made.born.is_some(), "this disk says when a folder came to be");
            fs::write(records.join(name), format!("\n{}\n", serde_json::to_string(&made).unwrap())).unwrap();
            folder
        };
        let (empty, since, full, busy) = (left("empty", 0), left("since", 1), left("full", 0), left("busy", 0));
        fs::write(full.join("v.mp4"), "theirs").unwrap();
        let unfinished = busy.join(".v.mp4.7-1.tmp");
        fs::write(&unfinished, "half").unwrap();
        // One that an older note can't tell from another.
        let unsure = dir.join("unsure/media");
        fs::create_dir_all(&unsure).unwrap();
        fs::write(records.join("unsure"), serde_json::to_string(&Made { folder: unsure.clone(), born: None }).unwrap()).unwrap();

        assert!(!clear(&records), "one waits");
        assert_eq!([&empty, &since, &full, &busy, &unsure].map(|f| f.exists()), [false, true, true, true, true]);
        assert_eq!(["empty", "since", "full", "busy"].map(|r| records.join(r).exists()), [false, false, false, true]);
        fs::remove_file(&unfinished).unwrap();
        assert!(clear(&records));
        assert!(!busy.exists() && !records.join("busy").exists() && full.join("v.mp4").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
