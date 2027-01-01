//! Footage that is copied beside a film and belongs to it only once a revision uses it. Until then it is taken back when
//! the engine is done with it: the files, their links in the film, and the folder made for them.
//!
//! An engine can be stopped by force in between. So each file is noted before it gets its name, in a record in Tomada's
//! local folder that the engine holds locked, as in [`crate::leftovers`]. The next engine that starts sees to the records
//! nobody holds. They are not kept beside the film: a folder from somebody else could bring one along.

use std::collections::HashSet;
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
/// Where records are kept. Without [`keep_in`] there are none.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Keep the records in `folder`, and see meanwhile to those of engines that ended.
pub fn keep_in(folder: PathBuf) {
    let old = folder.clone();
    if FOLDER.set(folder).is_ok() {
        // Nobody waits for it: a drive can be slow, or away.
        let _ = std::thread::Builder::new().name("tomada-copying".into()).spawn(move || clear(&old));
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
    /// The folder that was made for it.
    pub folder: Option<PathBuf>,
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

/// Take back those of `files` that no revision of their film uses: links, files and folders. The hashes come back.
fn settle(files: &[Beside]) -> Result<Vec<String>> {
    let Some(film) = files.first().map(|f| &f.film) else { return Ok(Vec::new()) };
    let asked: Vec<(String, String)> = files.iter().map(|f| (f.hash.clone(), f.path.clone())).collect();
    let (taken, used) = store::unlink_unused(&mut store::open(film)?, &asked)?;
    for file in files.iter().filter(|f| !used.contains(&f.hash)) {
        file.remove();
    }
    // One stays when anything else is in it.
    for folder in files.iter().filter_map(|f| f.folder.as_ref()).collect::<HashSet<_>>() {
        let _ = fs::remove_dir(folder);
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
    record: Option<Record>,
}

impl Copies {
    pub fn files(&self) -> &[Beside] {
        &self.files
    }

    /// Count `file` in, before it is there by its name.
    pub fn add(&mut self, file: Beside) {
        if self.record.is_none() {
            self.record = FOLDER.get().and_then(|folder| begin(folder));
        }
        // One that can't be written is no reason not to copy.
        if let (Some(record), Ok(line)) = (&mut self.record, serde_json::to_string(&file)) {
            let _ = record.file.write_all(format!("\n{line}\n").as_bytes());
        }
        self.files.push(file);
    }

    /// Remove those that `which` picks, none of which is linked yet.
    pub fn give_up(&mut self, which: impl Fn(&Beside) -> bool) {
        self.files.retain(|f| {
            let goes = which(f);
            if goes {
                f.remove();
            }
            !goes
        });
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
        let files = std::mem::take(&mut self.files);
        let taken = settle(&files)?;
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

/// See to the records in `folder` that nobody holds.
fn clear(folder: &Path) {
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
        let done = if files.is_empty() { age > YOUNG } else { settle(&files).is_ok() };
        if done || age > OLD {
            drop(file);
            let _ = fs::remove_file(entry.path());
        }
    }
    let _ = fs::remove_dir(folder);
}
