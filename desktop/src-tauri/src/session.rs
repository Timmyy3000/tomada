//! The app's session record, read by agents' `tomada-mcp` servers (`app_session`,
//! engine docs/engine-process.md "The app beside the server").
//!
//! - `<home>/roots.json`: the app's workspace folder(s), default first.
//! - `<home>/sessions/<pid>.json`: what this process shows. Rewritten when the
//!   webview reports a change, on window focus and at least every 30 s (the
//!   engine ignores a record whose file was not written for 90 s), deleted on
//!   a clean exit. Stale records of crashed runs are removed at startup.
//!
//! Every write goes to a temporary file in the same folder and is renamed over
//! the real one, so a reader never sees half a file. It lives here, not in the
//! webview: a hidden WebView2 throttles its timers to about once a minute.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How often the record is rewritten while nothing changes; the engine's cutoff is 90 s.
pub const HEARTBEAT: Duration = Duration::from_secs(20);
/// A record not written for this long belongs to a run that is gone.
pub const STALE: Duration = Duration::from_secs(90);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Project {
    pub path: String,
    pub branch: String,
    pub revision: u64,
}

/// What became of a film an agent asked to be watched (watch.rs).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Answer {
    pub ask: String,
    pub shown: bool,
    /// In a sentence, for the agent and the person.
    pub says: String,
}

#[derive(Serialize)]
struct Record<'a> {
    version: u32,
    pid: u32,
    app_version: &'a str,
    started: &'a str,
    updated: String,
    projects: &'a [Project],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    watch: Vec<Answer>,
}

pub struct Session {
    home: PathBuf,
    pid: u32,
    app_version: String,
    started: String,
    /// Held from reading the list until the file is renamed into place, so the heartbeat, a focus and a
    /// webview report never interleave: an older list can't land over a newer one.
    projects: Mutex<Vec<Project>>,
    /// The last few, the newest last.
    watch: Mutex<Vec<Answer>>,
    /// Serialises roots.json writes the same way.
    roots_lock: Mutex<()>,
}

/// The per-user Tomada folder: `TOMADA_HOME`, else the platform's config folder.
pub fn home() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("TOMADA_HOME").filter(|h| !h.is_empty()) {
        return Some(h.into());
    }
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        env("APPDATA").map(|a| a.join("Tomada"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support/Tomada"))
    } else {
        env("XDG_CONFIG_HOME").map(|c| c.join("tomada")).or_else(|| env("HOME").map(|h| h.join(".config/tomada")))
    }
}

/// UTC to the second, `2026-12-20T21:04:11Z`.
pub fn utc(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Write `bytes` to `path` through a temporary file in the same folder, its name unique to this call.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let tmp = dir.join(format!(".{}.{}.{call}.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("record"), std::process::id()));
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// A path as the engine wants it: absolute, without the Windows `\\?\` prefix.
fn plain(p: &str) -> String {
    p.strip_prefix(r"\\?\UNC\").map(|r| format!(r"\\{r}")).or_else(|| p.strip_prefix(r"\\?\").map(str::to_owned)).unwrap_or_else(|| p.to_owned())
}

impl Session {
    pub fn new(home: PathBuf, app_version: &str) -> Self {
        Session { home, pid: std::process::id(), app_version: app_version.to_owned(), started: utc(SystemTime::now()), projects: Mutex::new(Vec::new()), watch: Mutex::default(), roots_lock: Mutex::new(()) }
    }

    fn record_path(&self) -> PathBuf {
        self.home.join("sessions").join(format!("{}.json", self.pid))
    }

    /// Rewrite this process's record, even when nothing changed: the engine goes by the file's modified time.
    pub fn write(&self) -> std::io::Result<()> {
        let projects = self.projects.lock().unwrap_or_else(|e| e.into_inner());
        self.write_locked(&projects)
    }

    /// Write the record from `projects`, the list the caller holds locked until the rename.
    fn write_locked(&self, projects: &[Project]) -> std::io::Result<()> {
        let record = Record { version: 1, pid: self.pid, app_version: &self.app_version, started: &self.started, updated: utc(SystemTime::now()), projects, watch: self.watch.lock().unwrap_or_else(|e| e.into_inner()).clone() };
        write_atomic(&self.record_path(), &serde_json::to_vec_pretty(&record).map_err(std::io::Error::other)?)
    }

    /// The answer to a film asked for; written at once. Those before it stay a while: who asked may not have read them yet.
    pub fn answer(&self, answer: Answer) -> std::io::Result<()> {
        {
            let mut said = self.watch.lock().unwrap_or_else(|e| e.into_inner());
            said.push(answer);
            let old = said.len().saturating_sub(8);
            said.drain(..old);
        }
        self.write()
    }

    /// Where the app is, for `tomada-mcp watch`, and that this one can be asked to only show a film.
    pub fn set_app(&self, exe: &Path) -> std::io::Result<()> {
        let exe = exe.to_str().map(plain).ok_or_else(|| std::io::Error::other("the app's path isn't valid text"))?;
        write_atomic(&self.home.join("app.json"), &serde_json::to_vec_pretty(&serde_json::json!({ "version": 1, "app_version": self.app_version, "exe": exe, "watch": true })).map_err(std::io::Error::other)?)
    }

    /// The project the app shows, if any.
    pub fn shown(&self) -> Option<String> {
        self.projects.lock().unwrap_or_else(|e| e.into_inner()).first().map(|p| p.path.clone())
    }

    /// What the app shows now; written at once.
    pub fn set_projects(&self, projects: Vec<Project>) -> std::io::Result<()> {
        let projects = projects.into_iter().filter(|p| Path::new(&plain(&p.path)).is_absolute()).map(|p| Project { path: plain(&p.path), ..p }).collect();
        let mut held = self.projects.lock().unwrap_or_else(|e| e.into_inner());
        *held = projects;
        self.write_locked(&held)
    }

    pub fn set_roots(&self, roots: &[String]) -> std::io::Result<()> {
        let roots: Vec<String> = roots.iter().map(|r| plain(r)).filter(|r| Path::new(r).is_absolute()).collect();
        let _held = self.roots_lock.lock().unwrap_or_else(|e| e.into_inner());
        write_atomic(&self.home.join("roots.json"), &serde_json::to_vec_pretty(&serde_json::json!({ "version": 1, "roots": roots })).map_err(std::io::Error::other)?)
    }

    /// Delete this process's record (a clean exit).
    pub fn remove(&self) {
        let _ = std::fs::remove_file(self.record_path());
    }

    /// Delete other runs' records not written for `STALE`: their app is gone. Never this process's. Also
    /// temporary files left that long, by a run that stopped between writing one and renaming it.
    pub fn prune(&self, now: SystemTime) {
        let own = self.record_path();
        for (dir, records) in [(self.home.join("sessions"), true), (self.home.clone(), false)] {
            let Ok(entries) = std::fs::read_dir(dir) else { continue };
            for e in entries.flatten() {
                let path = e.path();
                let ext = path.extension().and_then(|x| x.to_str());
                if path == own || !(ext == Some("tmp") || records && ext == Some("json")) {
                    continue;
                }
                let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|m| now.duration_since(m).ok()).is_some_and(|age| age > STALE);
                if old {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tomada-session-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn answers_asked_for_at_once_are_all_there_to_read() {
        let home = temp_home("answers");
        let s = Session::new(home.clone(), "0.9.0");
        for i in 0..10 {
            s.answer(Answer { ask: i.to_string(), shown: true, says: "there".into() }).unwrap();
        }
        let rec: serde_json::Value = serde_json::from_slice(&std::fs::read(s.record_path()).unwrap()).unwrap();
        let asks: Vec<&str> = rec["watch"].as_array().unwrap().iter().map(|a| a["ask"].as_str().unwrap()).collect();
        assert_eq!(asks, ["2", "3", "4", "5", "6", "7", "8", "9"]);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn formats_utc_to_the_second() {
        assert_eq!(utc(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(utc(UNIX_EPOCH + Duration::from_secs(1_798_146_251)), "2026-12-24T21:04:11Z");
        assert_eq!(utc(UNIX_EPOCH + Duration::from_secs(951_782_400)), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn writes_the_record_and_roots_the_engine_reads_then_removes_it() {
        let home = temp_home("write");
        let s = Session::new(home.clone(), "0.1.0");
        // An older build's workspace, still in the file: the new list replaces it.
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("roots.json"), r#"{ "version": 1, "roots": ["C:\\Users\\me\\Documents\\Tomada Test"] }"#).unwrap();
        s.set_roots(&[r"\\?\C:\Users\me\Documents\Tomada".into(), "relative".into()]).unwrap();
        let roots: serde_json::Value = serde_json::from_slice(&std::fs::read(home.join("roots.json")).unwrap()).unwrap();
        if cfg!(windows) {
            assert_eq!(roots, serde_json::json!({ "version": 1, "roots": [r"C:\Users\me\Documents\Tomada"] }));
        }
        let abs = if cfg!(windows) { r"\\?\C:\Work\Cut.toma" } else { "/work/Cut.toma" };
        s.set_projects(vec![Project { path: abs.into(), branch: "main".into(), revision: 12 }, Project { path: "rel.toma".into(), branch: "main".into(), revision: 1 }]).unwrap();
        let rec: serde_json::Value = serde_json::from_slice(&std::fs::read(home.join("sessions").join(format!("{}.json", std::process::id()))).unwrap()).unwrap();
        assert_eq!(rec["version"], 1);
        assert_eq!(rec["pid"], std::process::id());
        assert_eq!(rec["app_version"], "0.1.0");
        assert_eq!(rec["projects"], serde_json::json!([{ "path": if cfg!(windows) { r"C:\Work\Cut.toma" } else { "/work/Cut.toma" }, "branch": "main", "revision": 12 }]));
        // Nothing half-written is left beside it.
        let names: Vec<String> = std::fs::read_dir(home.join("sessions")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec![format!("{}.json", std::process::id())]);
        s.remove();
        assert!(!home.join("sessions").join(format!("{}.json", std::process::id())).exists());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn concurrent_writers_never_leave_an_older_list_or_a_partial_file() {
        let home = temp_home("race");
        let s = std::sync::Arc::new(Session::new(home.clone(), "0.1.0"));
        let path = s.record_path();
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let s = std::sync::Arc::clone(&s);
                std::thread::spawn(move || {
                    for i in 0..50u64 {
                        if t % 2 == 0 {
                            s.set_projects(vec![Project { path: if cfg!(windows) { r"C:\a.toma".into() } else { "/a.toma".into() }, branch: "main".into(), revision: t * 1000 + i }]).unwrap();
                        } else {
                            s.write().unwrap();
                        }
                    }
                })
            })
            .collect();
        // Every read while they run is a whole record.
        for _ in 0..200 {
            if let Ok(bytes) = std::fs::read(&path) {
                serde_json::from_slice::<serde_json::Value>(&bytes).expect("a whole record");
            }
        }
        threads.into_iter().for_each(|t| t.join().unwrap());
        // The file holds the list set last, and no temporary file is left.
        let rec: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let last = s.projects.lock().unwrap()[0].revision;
        assert_eq!(rec["projects"][0]["revision"], last);
        assert_eq!(std::fs::read_dir(home.join("sessions")).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(home);
    }

    /// The engine reads what this writes: with TOMADA_MCP set, a real `tomada-mcp` (0.15+) started without
    /// --no-app and with TOMADA_HOME here lists the project this record shows, at the revision it shows.
    #[test]
    fn the_engine_reads_the_record() {
        use std::io::{BufRead, BufReader, Write};
        let Some(bin) = std::env::var_os("TOMADA_MCP") else { return };
        let home = temp_home("engine");
        let work = home.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let mut engine = std::process::Command::new(bin)
            .args([std::ffi::OsStr::new("--root"), work.as_os_str()])
            .env("TOMADA_HOME", &home)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut stdin = engine.stdin.take().unwrap();
        let mut lines = BufReader::new(engine.stdout.take().unwrap()).lines();
        let mut call = |id: u64, method: &str, params: serde_json::Value| -> serde_json::Value {
            writeln!(stdin, "{}", serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
            loop {
                let msg: serde_json::Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
                if msg["id"] == id {
                    return msg;
                }
            }
        };
        let tool = |r: serde_json::Value| -> serde_json::Value { serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap() };
        call(1, "initialize", serde_json::json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "session-test", "version": "0" } }));
        tool(call(2, "tools/call", serde_json::json!({ "name": "project_create", "arguments": { "project": "Cut.toma", "width": 64, "height": 64, "frame_rate": 30 } })));

        let s = Session::new(home.clone(), "0.1.0");
        let path = std::fs::canonicalize(work.join("Cut.toma")).unwrap();
        s.set_projects(vec![Project { path: path.to_string_lossy().into_owned(), branch: "main".into(), revision: 0 }]).unwrap();
        let seen = tool(call(3, "tools/call", serde_json::json!({ "name": "app_session", "arguments": {} })));
        let apps = seen["apps"].as_array().unwrap();
        let mine = apps.iter().find(|a| a["pid"] == std::process::id()).unwrap_or_else(|| panic!("no record for this pid in {seen}"));
        let project = &mine["projects"][0];
        assert_eq!(project["shown_revision"], 0, "{seen}");
        assert_eq!(project["revision"], 0, "{seen}");
        assert_eq!(project["branch"], "main", "{seen}");
        assert!(project["project"].is_string(), "{seen}");
        // A clean exit takes it off the list.
        s.remove();
        let after = tool(call(4, "tools/call", serde_json::json!({ "name": "app_session", "arguments": {} })));
        assert!(after["apps"].as_array().unwrap().iter().all(|a| a["pid"] != std::process::id()), "{after}");
        drop(stdin);
        let _ = engine.kill();
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn prunes_other_runs_records_older_than_90_s_only() {
        let home = temp_home("prune");
        let s = Session::new(home.clone(), "0.1.0");
        s.write().unwrap();
        let sessions = home.join("sessions");
        std::fs::write(sessions.join("999999.json"), b"{}").unwrap();
        // Seen from 2 minutes in the future: the other record is stale, this run's own is never touched.
        s.prune(SystemTime::now() + Duration::from_secs(120));
        assert!(!sessions.join("999999.json").exists());
        assert!(s.record_path().exists());
        std::fs::write(sessions.join("999998.json"), b"{}").unwrap();
        s.prune(SystemTime::now());
        assert!(sessions.join("999998.json").exists());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn prunes_temporary_files_a_stopped_run_left_and_never_other_files() {
        let home = temp_home("prune-tmp");
        let s = Session::new(home.clone(), "0.1.0");
        s.write().unwrap();
        s.set_roots(&[]).unwrap();
        let sessions = home.join("sessions");
        let orphans = [sessions.join(".999999.json.999999.0.tmp"), home.join(".roots.json.999999.0.tmp")];
        for o in &orphans {
            std::fs::write(o, b"{").unwrap();
        }
        s.prune(SystemTime::now());
        assert!(orphans.iter().all(|o| o.exists()), "a run may be renaming it now");
        s.prune(SystemTime::now() + Duration::from_secs(120));
        assert!(orphans.iter().all(|o| !o.exists()));
        assert!(home.join("roots.json").exists() && s.record_path().exists());
        let _ = std::fs::remove_dir_all(home);
    }

    #[test]
    fn a_failed_rename_leaves_no_temporary_file() {
        let home = temp_home("rename-fails");
        // A folder where the file should go: the rename fails after the temporary file was written.
        let target = home.join("roots.json");
        std::fs::create_dir_all(target.join("blocker")).unwrap();
        assert!(write_atomic(&target, b"{}").is_err());
        let left: Vec<_> = std::fs::read_dir(&home).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, vec![std::ffi::OsString::from("roots.json")]);
        let _ = std::fs::remove_dir_all(home);
    }
}
