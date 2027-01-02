//! A film's review notes: the folder `<film>.toma.review` beside it (docs/review-notes.md).
//!
//! What stands in `notes.json` is the page's to say. Here it is read, and written whole: under a lock that every Tomada
//! takes, only when nobody else wrote since, and safely on the disk before it takes the old one's place. Of agents'
//! answers only those the page waits for are read, by name. Nothing here follows a link, as the folder can come from
//! somebody else.

use crate::projects::Projects;
use serde::Serialize;
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Runtime, State};
use tauri_plugin_fs::FsExt;

const NOTES: &str = "notes.json";
/// The version the page writes. A file of a later one is never written over.
const VERSION: u64 = 1;
const MOST: u64 = 16 << 20;
const MOST_ANSWER: u64 = 16 << 10;
const MOST_ASKED: usize = 2000;
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Serialize, Debug)]
pub struct Look {
    folder: PathBuf,
    /// Names what is in the file; none without one.
    stamp: Option<String>,
    /// The file, unless it is the one the page knows.
    text: Option<String>,
    answers: HashMap<String, String>,
}

fn folder_of(film: &Path) -> PathBuf {
    let mut name = film.file_name().unwrap_or_default().to_os_string();
    name.push(".review");
    film.with_file_name(name)
}

fn stamp(bytes: &[u8]) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    format!("{}-{:016x}", bytes.len(), h.finish())
}

/// A file in a folder that is there itself, neither being a link; none when there is no such file.
fn read(folder: &Path, name: &str, most: u64) -> std::io::Result<Option<Vec<u8>>> {
    let path = folder.join(name);
    for (at, dir) in [(folder, true), (path.as_path(), false)] {
        match std::fs::symlink_metadata(at) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
            Ok(m) if if dir { m.is_dir() } else { m.is_file() } => {}
            Ok(_) => return Err(std::io::Error::other(format!("{} is a link, or something else than it should be", at.display()))),
        }
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)?.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(std::io::Error::other(format!("{name} is too large")));
    }
    Ok(Some(bytes))
}

/// The folder, made where it isn't there; never one that is a link.
fn make(folder: &Path) -> std::io::Result<()> {
    if let Err(e) = std::fs::create_dir(folder) {
        if e.kind() != ErrorKind::AlreadyExists || !std::fs::symlink_metadata(folder)?.is_dir() {
            return Err(e);
        }
    }
    Ok(())
}

/// Whole or not at all, also when the computer stops: on the disk first, then in the old one's place. Somebody reading
/// the old one on Windows can hold that up for a moment.
fn put(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let (path, tmp) = (folder.join(name), folder.join(format!(".{name}.{}.tmp", std::process::id())));
    let written = std::fs::File::create(&tmp).and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()));
    let mut moved = written.and_then(|()| std::fs::rename(&tmp, &path));
    for _ in 0..20 {
        if !moved.as_ref().is_err_and(|e| e.kind() == ErrorKind::PermissionDenied && tmp.exists()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        moved = std::fs::rename(&tmp, &path);
    }
    moved.inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn look(folder: &Path, known: Option<&str>, waiting: &[String]) -> std::io::Result<Look> {
    let bytes = read(folder, NOTES, MOST)?;
    let stamp = bytes.as_deref().map(stamp);
    let text = bytes.filter(|_| stamp.as_deref() != known).map(|b| String::from_utf8_lossy(&b).into_owned());
    let dir = folder.join("answers");
    let answers = if stamp.is_some() { waiting } else { &[] };
    let answers = answers
        .iter()
        .take(MOST_ASKED)
        .filter(|n| n.strip_suffix(".json").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')))
        // One that can't be read is as good as none: it is looked at again next time.
        .filter_map(|n| Some((n.clone(), String::from_utf8_lossy(&read(&dir, n, MOST_ANSWER).ok()??).into_owned())))
        .collect();
    Ok(Look { folder: folder.to_path_buf(), stamp, text, answers })
}

/// The new stamp, or none when somebody else wrote since `base`.
fn write(folder: &Path, base: Option<&str>, text: &str) -> std::io::Result<Option<String>> {
    make(folder)?;
    make(&folder.join("answers"))?;
    let lock = std::fs::File::options().create(true).truncate(false).write(true).open(folder.join(".lock"))?;
    let began = Instant::now();
    // Where a disk knows no locks, looking again just before is all there is.
    while let Err(std::fs::TryLockError::WouldBlock) = lock.try_lock() {
        if began.elapsed() > PATIENCE {
            return Err(std::io::Error::other("another Tomada is writing there"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let there = read(folder, NOTES, MOST)?;
    if there.as_deref().map(stamp).as_deref() != base {
        return Ok(None);
    }
    let version = there.and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()?.get("version")?.as_u64());
    if version.is_some_and(|v| v > VERSION) {
        return Err(std::io::Error::other("a newer Tomada wrote these notes"));
    }
    put(folder, NOTES, text.as_bytes())?;
    Ok(Some(stamp(text.as_bytes())))
}

fn picture(folder: &Path, name: &str, jpeg: &[u8]) -> std::io::Result<()> {
    let plain = name.strip_suffix(".jpg").is_some_and(|n| !n.is_empty() && n.len() <= 80 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    if !plain || !jpeg.starts_with(&[0xff, 0xd8]) || jpeg.len() as u64 > MOST {
        return Err(std::io::Error::other("that isn't a picture of a note"));
    }
    let stills = folder.join("stills");
    make(folder).and_then(|()| make(&stills)).and_then(|()| put(&stills, name, jpeg))
}

/// The notes' folder of a project the app may open.
fn of<R: Runtime>(app: &AppHandle<R>, projects: &Projects, film: &Path) -> Result<PathBuf, String> {
    projects.opened(film, app.fs_scope().is_allowed(film)).map(|real| folder_of(&real))
}

/// The notes as they are, and those of the answers in `waiting` that are there. `known`: the stamp of what the page has.
#[tauri::command(async)]
pub fn review_look<R: Runtime>(app: AppHandle<R>, projects: State<'_, Projects>, film: PathBuf, known: Option<String>, waiting: Vec<String>) -> Result<Look, String> {
    look(&of(&app, &projects, &film)?, known.as_deref(), &waiting).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn review_write<R: Runtime>(app: AppHandle<R>, projects: State<'_, Projects>, film: PathBuf, base: Option<String>, text: String) -> Result<Option<String>, String> {
    write(&of(&app, &projects, &film)?, base.as_deref(), &text).map_err(|e| e.to_string())
}

// ponytail: the picture comes as a list of numbers, some 0.5 MB of text for a large one; a raw body if that is ever felt
#[tauri::command(async)]
pub fn review_picture<R: Runtime>(app: AppHandle<R>, projects: State<'_, Projects>, film: PathBuf, name: String, jpeg: Vec<u8>) -> Result<(), String> {
    picture(&of(&app, &projects, &film)?, &name, &jpeg).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tomada-review-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        folder_of(&dir.join("Film 1.toma"))
    }
    const ONE: &str = r#"{"version":1,"notes":[]}"#;

    #[test]
    fn it_is_written_only_over_what_was_read() {
        let f = folder("write");
        assert!(f.ends_with("Film 1.toma.review"));
        let none = look(&f, None, &[]).unwrap();
        assert!(none.stamp.is_none() && none.text.is_none() && !f.exists(), "looking makes nothing");
        let first = write(&f, None, ONE).unwrap().unwrap();
        assert_eq!(write(&f, None, "x").unwrap(), None, "somebody was first");
        assert_eq!(look(&f, None, &[]).unwrap().text.as_deref(), Some(ONE));
        let same = look(&f, Some(&first), &[]).unwrap();
        assert!(same.text.is_none() && same.stamp.as_deref() == Some(&*first));
        let second = write(&f, Some(&first), r#"{"version":2}"#).unwrap().unwrap();
        assert!(write(&f, Some(&second), ONE).is_err(), "a newer one is never written over");
        assert_eq!(look(&f, None, &[]).unwrap().text.as_deref(), Some(r#"{"version":2}"#));
        let left: Vec<_> = std::fs::read_dir(&f).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).filter(|n| n.ends_with(".tmp")).collect();
        assert!(left.is_empty());
        std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
    }

    #[test]
    fn of_many_writers_none_is_lost() {
        let f = folder("many");
        let writers: Vec<_> = (0..6)
            .map(|w| {
                let f = f.clone();
                std::thread::spawn(move || {
                    for i in 0..10 {
                        loop {
                            let now = look(&f, None, &[]).unwrap();
                            let mut v: serde_json::Value = now.text.as_deref().map_or_else(|| serde_json::json!({"version": 1, "notes": []}), |t| serde_json::from_str(t).unwrap());
                            v["notes"].as_array_mut().unwrap().push(serde_json::json!(w * 100 + i));
                            if write(&f, now.stamp.as_deref(), &v.to_string()).unwrap().is_some() {
                                break;
                            }
                        }
                    }
                })
            })
            .collect();
        writers.into_iter().for_each(|w| w.join().unwrap());
        let all: serde_json::Value = serde_json::from_str(&look(&f, None, &[]).unwrap().text.unwrap()).unwrap();
        assert_eq!(all["notes"].as_array().unwrap().len(), 60);
        std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_answers_that_are_waited_for_are_read() {
        let f = folder("answers");
        write(&f, None, ONE).unwrap();
        std::fs::write(f.join("answers/n-1-1.json"), "{}").unwrap();
        std::fs::write(f.join("answers/n-2-1.json"), "{}").unwrap();
        std::fs::write(f.join("answers/big-1.json"), vec![b' '; MOST_ANSWER as usize + 1]).unwrap();
        let ask = ["n-1-1.json", "n-3-1.json", "big-1.json", "../notes.json", "..json", ".json"].map(String::from);
        let got = look(&f, None, &ask).unwrap().answers;
        assert_eq!(got.keys().collect::<Vec<_>>(), ["n-1-1.json"]);
        std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_picture_goes_into_its_folder_and_nowhere_else() {
        let f = folder("picture");
        picture(&f, "n-1-drawn.jpg", &[0xff, 0xd8, 1]).unwrap();
        assert!(f.join("stills/n-1-drawn.jpg").is_file());
        for (name, bytes) in [("../n.jpg", &[0xff, 0xd8][..]), ("a/b.jpg", &[0xff, 0xd8]), (".jpg", &[0xff, 0xd8]), ("n.exe", &[0xff, 0xd8]), ("n.jpg", b"MZ")] {
            assert!(picture(&f, name, bytes).is_err(), "{name}");
        }
        std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let f = folder("links");
        let other = f.with_file_name("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join(NOTES), ONE).unwrap();
        std::os::unix::fs::symlink(&other, &f).unwrap();
        assert!(look(&f, None, &[]).is_err() && write(&f, None, ONE).is_err() && picture(&f, "n.jpg", &[0xff, 0xd8]).is_err());
        std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
    }
}
