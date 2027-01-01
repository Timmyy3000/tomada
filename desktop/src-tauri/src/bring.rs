//! Projects from anywhere that come into a film as scenes: which files outside the film's folder the engine may read for
//! it, and only while they come in.
//!
//! The engine reads nothing outside its root but what stands in the file it is started with (`--file-list`). This side
//! alone writes that file: a project gets on it by the person picking it here, or having chosen it before; what it plays,
//! by the engine's own reply (`project_fits`) naming it and the person ticking it or answering "Allow these files?". The
//! list is empty when the app starts or ends and when its page loads, and a project goes off it, with all it plays, once it
//! is in or was left out. The engines that run an agent's calls are started without it (`sidecar.rs`).

use crate::outside::{place, whole, Place};
use crate::projects::{same, Projects};
use crate::sidecar::plain;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_fs::FsExt;

#[derive(Default)]
struct Coming {
    project: PathBuf,
    /// What the engine last said it plays and would be copied.
    plays: Vec<PathBuf>,
    /// Of these, what may be read.
    allowed: Vec<PathBuf>,
}

#[derive(Default)]
struct Now {
    coming: Vec<Coming>,
    /// Picked in this run: these may be put on the list again.
    picked: Vec<PathBuf>,
    roots: HashMap<u32, PathBuf>,
    /// project_fits calls on their way: the engine, the call's id and the project asked about.
    asked: HashMap<(u32, String), PathBuf>,
}

pub struct Bringing {
    file: Option<PathBuf>,
    now: Mutex<Now>,
}

impl Bringing {
    /// `dir`: the app's own data folder. The list there is emptied; where it can't be, there is none, and nothing outside
    /// a film's folder can come in.
    pub fn start(dir: Option<PathBuf>) -> Self {
        let file = dir.map(|d| d.join("file-list.json")).filter(|f| write(f, &[]).inspect_err(|e| eprintln!("[tomada] no list of files for the engine: {e}")).is_ok());
        Bringing { file, now: Mutex::default() }
    }

    /// The list, for an engine's `--file-list`.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, now: &Now) -> Result<(), String> {
        let files: Vec<&PathBuf> = now.coming.iter().flat_map(|c| std::iter::once(&c.project).chain(&c.allowed)).collect();
        let Some(file) = &self.file else { return if files.is_empty() { Ok(()) } else { Err("Tomada can't keep the list of files to bring in.".into()) } };
        write(file, &files).map_err(|e| {
            // One that can't be written mustn't go on allowing what it did: without the file nothing is allowed.
            let _ = std::fs::remove_file(file);
            format!("Tomada can't keep the list of files to bring in: {e}")
        })
    }

    fn picked(&self, project: &Path) {
        let mut now = self.now();
        if !now.picked.iter().any(|p| same(p, project)) {
            now.picked.push(project.into());
        }
    }

    /// Let the engine read this project, which the person picked now or earlier (`known`).
    fn look(&self, project: &Path, known: bool) -> Result<(), String> {
        let mut now = self.now();
        if !known && !now.picked.iter().any(|p| same(p, project)) {
            return Err(format!("Choose {} with Choose files first.", project.file_name().unwrap_or_default().to_string_lossy()));
        }
        if now.coming.iter().any(|c| same(&c.project, project)) {
            return Ok(());
        }
        now.coming.push(Coming { project: project.into(), ..Coming::default() });
        self.save(&now)
    }

    /// Let it read `files` too, each of which the engine has said that project plays.
    fn allow(&self, project: &Path, files: &[PathBuf]) -> Result<(), String> {
        let mut now = self.now();
        let c = now.coming.iter_mut().find(|c| same(&c.project, project)).ok_or("That project isn't coming in any more.")?;
        if let Some(f) = files.iter().find(|f| place(f) == Place::Neither || !crate::has_media_extension(f) || !c.plays.iter().any(|p| same(p, f))) {
            return Err(format!("{} can't be read for that project.", f.display()));
        }
        for f in files {
            if !c.allowed.iter().any(|a| same(a, f)) {
                c.allowed.push(f.clone());
            }
        }
        self.save(&now)
    }

    /// These are in, or stay out: nothing of them may be read any more. None: nothing of any.
    pub fn done(&self, projects: Option<&[PathBuf]>) -> Result<(), String> {
        let mut now = self.now();
        now.coming.retain(|c| projects.is_some_and(|all| !all.iter().any(|p| same(p, &c.project))));
        self.save(&now)
    }

    pub fn started(&self, engine: u32, root: PathBuf) {
        self.now().roots.insert(engine, root);
    }

    pub fn ended(&self, engine: u32) {
        let mut now = self.now();
        now.roots.remove(&engine);
        now.asked.retain(|(e, _), _| *e != engine);
    }

    /// A line on its way to an engine: its answer to a project_fits names what that project plays.
    pub fn sent(&self, engine: u32, line: &str) {
        if !line.contains("project_fits") {
            return;
        }
        let Ok(call) = serde_json::from_str::<Value>(line) else { return };
        if call["params"]["name"] != "project_fits" {
            return;
        }
        let mut now = self.now();
        let (Some(root), Some(file)) = (now.roots.get(&engine), call["params"]["arguments"]["file"].as_str()) else { return };
        let project = whole(root, file);
        now.asked.insert((engine, call["id"].to_string()), project);
    }

    /// A line from an engine.
    pub fn received(&self, engine: u32, line: &str) {
        let mut now = self.now();
        if !now.asked.keys().any(|(e, _)| *e == engine) {
            return;
        }
        let Ok(said) = serde_json::from_str::<Value>(line) else { return };
        let Some(project) = now.asked.remove(&(engine, said["id"].to_string())) else { return };
        let Some(root) = now.roots.get(&engine).cloned() else { return };
        let Some(copies) = said["result"]["structuredContent"]["copies"].as_array() else { return };
        let plays = copies.iter().filter_map(|c| c["path"].as_str()).map(|p| whole(&root, p)).collect();
        if let Some(c) = now.coming.iter_mut().find(|c| same(&c.project, &project)) {
            c.plays = plays;
        }
    }
}

fn write(file: &Path, files: &[&PathBuf]) -> std::io::Result<()> {
    crate::session::write_atomic(file, &serde_json::to_vec(&serde_json::json!({ "version": 1, "files": files }))?)
}

/// Ask for projects to bring in: their paths. Picking one lets the engine look at it.
#[tauri::command]
pub async fn pick_projects(app: AppHandle, window: tauri::WebviewWindow) -> Result<Vec<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app.dialog().file().set_parent(&window).set_title("Choose projects").add_filter("Tomada project", &["toma"]).blocking_pick_files();
    let mut out = Vec::new();
    for p in picked.unwrap_or_default() {
        let path = plain(p.into_path().map_err(|e| e.to_string())?);
        out.push(path.to_str().ok_or("the file's name isn't valid text")?.to_owned());
        app.state::<Bringing>().picked(&path);
    }
    Ok(out)
}

/// Let the engine look at a project: one picked now, chosen earlier, or in a folder the app works in. False, and nothing
/// was done: it is on another computer, and the person hasn't ticked it.
#[tauri::command(async)]
pub fn look_at_project<R: Runtime>(app: AppHandle<R>, bringing: State<'_, Bringing>, projects: State<'_, Projects>, path: String, ticked: bool) -> Result<bool, String> {
    let path = plain(PathBuf::from(path));
    // By its name alone: nothing is looked at before this has said where it is.
    if !path.is_absolute() || !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("toma")) || place(&path) == Place::Neither {
        return Err("That isn't a Tomada project.".into());
    }
    if place(&path) == Place::Network && !ticked {
        return Ok(false);
    }
    bringing.look(&path, projects.remembered(&path).is_some() || app.fs_scope().is_allowed(&path))?;
    Ok(true)
}

#[tauri::command(async)]
pub fn allow_footage(bringing: State<'_, Bringing>, project: String, files: Vec<String>) -> Result<(), String> {
    let files: Vec<PathBuf> = files.into_iter().map(|f| plain(PathBuf::from(f))).collect();
    bringing.allow(&plain(PathBuf::from(project)), &files)
}

#[tauri::command(async)]
pub fn projects_done(bringing: State<'_, Bringing>, projects: Option<Vec<String>>) -> Result<(), String> {
    bringing.done(projects.map(|all| all.into_iter().map(|p| plain(PathBuf::from(p))).collect::<Vec<_>>()).as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = if cfg!(windows) { r"C:\films\a" } else { "/films/a" };
    const PART: &str = if cfg!(windows) { r"E:\Parts\one.toma" } else { "/parts/one.toma" };
    const OWN: &str = if cfg!(windows) { r"E:\Parts\media\a.mp4" } else { "/parts/media/a.mp4" };
    const AWAY: &str = if cfg!(windows) { r"D:\Sounds\b.wav" } else { "/sounds/b.wav" };
    const KEY: &str = if cfg!(windows) { r"C:\Users\me\.ssh\id_rsa" } else { "/home/me/.ssh/id_rsa" };

    /// What stands on the list now, by its file.
    fn list(b: &Bringing) -> Vec<String> {
        let said: Value = serde_json::from_slice(&std::fs::read(b.file().unwrap()).unwrap()).unwrap();
        assert_eq!(said["version"], 1);
        said["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_owned()).collect()
    }

    fn bringing(name: &str) -> Bringing {
        let dir = std::env::temp_dir().join(format!("tomada-bring-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let b = Bringing::start(Some(dir));
        b.started(1, ROOT.into());
        b
    }

    fn says(b: &Bringing, id: u32, project: &str, plays: &[&str]) {
        b.sent(1, &serde_json::json!({ "id": id, "method": "tools/call", "params": { "name": "project_fits", "arguments": { "project": "film.toma", "file": project } } }).to_string());
        let copies: Vec<Value> = plays.iter().map(|p| serde_json::json!({ "path": p })).collect();
        b.received(1, &serde_json::json!({ "id": id, "result": { "structuredContent": { "copies": copies } } }).to_string());
    }

    #[test]
    fn only_what_was_picked_and_what_the_engine_named_gets_on_the_list() {
        let b = bringing("list");
        let (part, own, away, key): (&Path, PathBuf, PathBuf, PathBuf) = (PART.as_ref(), OWN.into(), AWAY.into(), KEY.into());
        assert!(list(&b).is_empty());
        assert!(b.look(part, false).is_err());
        b.picked(part);
        b.look(part, false).unwrap();
        assert_eq!(list(&b), [PART]);
        // Nothing it plays before the engine has named it, and never what is no media.
        assert!(b.allow(part, &[own.clone()]).is_err());
        says(&b, 1, PART, &[OWN, AWAY, KEY]);
        assert!(b.allow(part, &[key]).is_err());
        assert!(b.allow(AWAY.as_ref(), &[own.clone()]).is_err());
        assert_eq!(list(&b), [PART]);
        b.allow(part, &[own.clone()]).unwrap();
        b.allow(part, &[own, away]).unwrap();
        assert_eq!(list(&b), [PART, OWN, AWAY]);
        b.done(Some(&[part.into()])).unwrap();
        assert!(list(&b).is_empty());
        // Picked in this run, it can be looked at again; what was allowed for it can't be read by that.
        b.look(part, false).unwrap();
        assert_eq!(list(&b), [PART]);
    }

    #[test]
    fn one_that_is_done_leaves_the_others_on_the_list() {
        let b = bringing("others");
        b.look(PART.as_ref(), true).unwrap();
        b.look("two.toma".as_ref(), true).unwrap();
        b.done(Some(&[PART.into()])).unwrap();
        assert_eq!(list(&b), ["two.toma"]);
        b.done(None).unwrap();
        assert!(list(&b).is_empty());
    }

    #[test]
    fn a_new_start_empties_the_list() {
        let b = bringing("start");
        b.look(PART.as_ref(), true).unwrap();
        let again = Bringing::start(b.file().unwrap().parent().map(Into::into));
        assert!(list(&again).is_empty());
    }

    #[test]
    fn a_reply_to_another_call_names_nothing() {
        let b = bringing("reply");
        b.look(PART.as_ref(), true).unwrap();
        b.received(1, &serde_json::json!({ "id": 9, "result": { "structuredContent": { "copies": [{ "path": OWN }] } } }).to_string());
        assert!(b.allow(PART.as_ref(), &[OWN.into()]).is_err());
        // Nor one of an engine that has ended.
        b.sent(1, &serde_json::json!({ "id": 2, "params": { "name": "project_fits", "arguments": { "file": PART } } }).to_string());
        b.ended(1);
        b.received(1, &serde_json::json!({ "id": 2, "result": { "structuredContent": { "copies": [{ "path": OWN }] } } }).to_string());
        assert!(b.allow(PART.as_ref(), &[OWN.into()]).is_err());
    }
}
