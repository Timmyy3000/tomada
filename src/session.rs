//! What the desktop app tells an engine running beside it: where its
//! projects are kept and which of them it has open. The app writes small
//! JSON files in the per-user Tomada folder; the engine only reads them.
//!
//! - `roots.json`: `{"version": 1, "roots": ["<absolute folder>", ...]}`,
//!   the app's project folders, the first being the default.
//! - `sessions/<pid>.json`: one per running app, listing its open projects.
//!   The app rewrites it whenever something changes and at least every 30
//!   seconds. A file not written for [`STALE_SECONDS`] is passed over, which
//!   is how the record of an app that crashed stops counting.
//!
//! Any program running as the user can write these files. They widen what a
//! server that follows them may touch to the folders the user's app works in.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Deserialize;

/// A session file older than this is not a running app.
pub const STALE_SECONDS: u64 = 90;

/// The per-user Tomada folder: `TOMADA_HOME` when set, else
/// `%APPDATA%\Tomada`, `~/Library/Application Support/Tomada`, or
/// `$XDG_CONFIG_HOME/tomada` (`~/.config/tomada`).
pub fn home() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(home) = var("TOMADA_HOME") {
        return Some(home);
    }
    if cfg!(windows) {
        var("APPDATA").map(|d| d.join("Tomada"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|d| d.join("Library/Application Support/Tomada"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|d| d.join(".config"))).map(|d| d.join("tomada"))
    }
}

/// The per-user folders an engine can take for its own when it is started with
/// other variables than now: agents hand on only a few of them.
pub fn homes() -> Vec<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        var("APPDATA").or_else(|| var("USERPROFILE").map(|d| d.join("AppData").join("Roaming"))).map(|d| d.join("Tomada")).into_iter().collect()
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|d| d.join("Library/Application Support/Tomada")).into_iter().collect()
    } else {
        let config = [var("XDG_CONFIG_HOME"), var("HOME").map(|d| d.join(".config"))];
        config.into_iter().flatten().map(|d| d.join("tomada")).collect()
    }
}

/// Where the engine keeps what is large and can be made or fetched again: `TOMADA_HOME` when set, else
/// the local data folder, which does not follow the person to other computers.
pub fn local() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(home) = var("TOMADA_HOME") {
        return Some(home);
    }
    if cfg!(windows) {
        var("LOCALAPPDATA").map(|d| d.join("Tomada"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|d| d.join("Library/Application Support/Tomada"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|d| d.join(".local/share"))).map(|d| d.join("tomada"))
    }
}

#[derive(Deserialize)]
struct RootsFile {
    #[serde(default)]
    roots: Vec<PathBuf>,
}

/// The app's project folders that exist, as real paths, in the order written.
pub fn roots(home: &Path) -> Vec<PathBuf> {
    let Ok(bytes) = std::fs::read(home.join("roots.json")) else { return Vec::new() };
    let Ok(file) = serde_json::from_slice::<RootsFile>(&bytes) else { return Vec::new() };
    file.roots.iter().filter(|r| r.is_absolute()).filter_map(|r| std::fs::canonicalize(r).ok()).filter(|r| r.is_dir()).collect()
}

/// One project an app has open.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Open {
    pub path: PathBuf,
    #[serde(default)]
    pub branch: Option<String>,
    /// The revision the app is showing.
    #[serde(default)]
    pub revision: Option<i64>,
}

/// One running app, as it describes itself.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Session {
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub app_version: Option<String>,
    #[serde(default)]
    pub started: Option<String>,
    #[serde(default)]
    pub updated: Option<String>,
    #[serde(default)]
    pub projects: Vec<Open>,
    /// Single files the app lets an engine read, wherever they are, such as
    /// the media its open projects link outside their folders.
    #[serde(default)]
    pub files: Vec<PathBuf>,
}

/// The apps running now: every readable session file written within
/// [`STALE_SECONDS`], in file name order. Projects whose path is not
/// absolute are dropped.
pub fn sessions(home: &Path) -> Vec<Session> {
    let Ok(dir) = std::fs::read_dir(home.join("sessions")) else { return Vec::new() };
    let mut files: Vec<PathBuf> = dir.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    let now = SystemTime::now();
    files
        .iter()
        .filter(|file| {
            let written = std::fs::metadata(file).and_then(|m| m.modified());
            // A time in the future is a clock that moved; the file still counts.
            written.is_ok_and(|at| now.duration_since(at).unwrap_or(Duration::ZERO) <= Duration::from_secs(STALE_SECONDS))
        })
        .filter_map(|file| serde_json::from_slice::<Session>(&std::fs::read(file).ok()?).ok())
        .map(|mut s| {
            s.projects.retain(|p| p.path.is_absolute());
            s
        })
        .collect()
}

/// Where a file named in a record is, its real path and the one written: only a regular file
/// named by its absolute path. A link in the place of the file itself is
/// passed over, so a record never comes to stand for another file than the one
/// it was written about; links among its folders are followed.
fn read_only(file: &Path) -> Option<(PathBuf, PathBuf)> {
    let plain = file.is_absolute() && std::fs::symlink_metadata(file).ok()?.is_file();
    plain.then(|| Some((std::fs::canonicalize(file).ok()?, file.to_path_buf()))).flatten()
}

/// The single files the running apps let an engine read: the real path of each, and the one written.
pub fn open_files(home: &Path) -> Vec<(PathBuf, PathBuf)> {
    sessions(home).iter().flat_map(|s| &s.files).filter_map(|f| read_only(f)).collect()
}

#[derive(Deserialize)]
struct FilesFile {
    #[serde(default)]
    files: Vec<PathBuf>,
}

/// The files a list written for one server names, `{"version": 1, "files":
/// ["<absolute file>", ...]}`: the real path of each, and the one written. None while it cannot be read.
pub fn listed_files(list: &Path) -> Vec<(PathBuf, PathBuf)> {
    let Ok(bytes) = std::fs::read(list) else { return Vec::new() };
    let Ok(list) = serde_json::from_slice::<FilesFile>(&bytes) else { return Vec::new() };
    list.files.iter().filter_map(|f| read_only(f)).collect()
}

/// The folders of every project a running app has open: the real path of
/// each, and the path as the app wrote it. A project at the top of a disk
/// gives no folder: that would be the whole disk.
pub fn open_folders(home: &Path) -> Vec<(PathBuf, PathBuf)> {
    let real = |p: &Open| Some((std::fs::canonicalize(p.path.parent()?).ok()?, p.path.parent()?.to_path_buf()));
    let mut out: Vec<(PathBuf, PathBuf)> = sessions(home).iter().flat_map(|s| &s.projects).filter_map(real).filter(|(d, _)| d.is_dir() && d.parent().is_some()).collect();
    out.sort();
    out.dedup();
    out
}
