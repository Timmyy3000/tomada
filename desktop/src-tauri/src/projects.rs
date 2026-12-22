//! Projects outside the workspace: which the user has chosen, and the folder new ones go to.
//!
//! Choosing a project is what gives the app access: in the native picker, by dropping it on the window, or by opening it
//! from Windows. Each of those happens on this side, so the webview can't grant itself anything: it can only open what is
//! remembered here. Access is to the project's own folder. It is checked again each time a project is opened, and gone
//! when it is removed from Recent (for the running app, at its next start).
//!
//! Kept in `projects.json` in the app's own data folder, written through a temporary file.

use crate::sidecar::{home_folder, os_folders, plain, work_folder};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_fs::FsExt;

/// How many projects are remembered; the longest unopened goes first.
const MOST: usize = 200;
/// How long Home waits to hear whether projects are there: a network folder that is gone can take half a minute to say so.
const LOOK: Duration = Duration::from_millis(1500);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Remembered {
    pub path: PathBuf,
    /// Milliseconds since 1970.
    pub opened: u64,
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
struct Saved {
    #[serde(default)]
    projects: Vec<Remembered>,
    /// Where new projects go; absent is the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    new_projects: Option<PathBuf>,
}

pub struct Projects {
    file: Option<PathBuf>,
    saved: Mutex<Saved>,
    /// Asked for by Windows before the webview was there to hear it.
    waiting: Mutex<Option<String>>,
    /// Removed from Recent in this run, for Undo: only these can be put back without choosing them again.
    removed: Mutex<Vec<Remembered>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The same path, whichever separators it is written with, and on Windows in whatever case.
fn same(a: &Path, b: &Path) -> bool {
    let part = |c: std::path::Component| if cfg!(windows) { c.as_os_str().to_string_lossy().to_lowercase().into() } else { c.as_os_str().to_owned() };
    a.components().map(part).eq(b.components().map(part))
}

/// Where a chosen project really is, when the app may work in its folder. In words for the user.
fn check(path: &Path) -> Result<PathBuf, String> {
    let is_toma = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("toma"));
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    if !path.is_absolute() || !is_toma(path) {
        return Err(format!("{name} isn't a Tomada project."));
    }
    let real = plain(path.canonicalize().map_err(|_| format!("{name} isn't at {} right now.", path.parent().unwrap_or(path).display()))?);
    if !is_toma(&real) || !real.is_file() {
        return Err(format!("{name} isn't a Tomada project."));
    }
    let folder = real.parent().ok_or_else(|| format!("{name} isn't in a folder."))?;
    folder_ok(folder).map_err(|_| format!("Tomada can't work in {}, because it would reach everything there. Move {name} and its media into a folder of its own, then open it from there.", folder.display()))?;
    Ok(real)
}

/// Not a whole drive, the home folder or a system folder.
fn folder_ok(folder: &Path) -> Result<PathBuf, String> {
    work_folder(folder, home_folder().as_deref(), &os_folders(), &|_| true)
}

impl Projects {
    /// `dir`: the app's own data folder. Without one, choices last until the app closes.
    pub fn load(dir: Option<PathBuf>) -> Self {
        let file = dir.map(|d| d.join("projects.json"));
        let saved = file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Projects { file, saved: Mutex::new(saved), waiting: Mutex::new(None), removed: Mutex::new(Vec::new()) }
    }

    fn change(&self, f: impl FnOnce(&mut Saved)) {
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut saved);
        saved.projects.sort_by_key(|p| std::cmp::Reverse(p.opened));
        saved.projects.truncate(MOST);
        let Some(file) = &self.file else { return };
        let bytes = serde_json::to_vec_pretty(&*saved).unwrap_or_default();
        if let Err(e) = crate::session::write_atomic(file, &bytes) {
            eprintln!("[tomada] couldn't save the recent projects: {e}");
        }
    }

    /// The user chose this project: remember it. Its real path.
    pub fn choose(&self, path: &Path) -> Result<PathBuf, String> {
        let real = check(path)?;
        self.change(|s| {
            s.projects.retain(|p| !same(&p.path, &real));
            s.projects.push(Remembered { path: real.clone(), opened: now() });
        });
        Ok(real)
    }

    fn remembered(&self, path: &Path) -> Option<PathBuf> {
        let saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        saved.projects.iter().find(|p| same(&p.path, path)).map(|p| p.path.clone())
    }

    fn forget(&self, path: &Path) {
        let mut removed = self.removed.lock().unwrap_or_else(|e| e.into_inner());
        self.change(|s| {
            let (gone, kept) = std::mem::take(&mut s.projects).into_iter().partition(|p| same(&p.path, path));
            s.projects = kept;
            removed.extend::<Vec<_>>(gone);
        });
    }

    fn restore(&self, path: &Path) {
        let mut removed = self.removed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = removed.iter().position(|p| same(&p.path, path)) {
            let back = removed.remove(i);
            self.change(|s| s.projects.push(back));
        }
    }

    pub fn list(&self) -> Vec<Remembered> {
        self.saved.lock().unwrap_or_else(|e| e.into_inner()).projects.clone()
    }

    pub fn new_projects(&self) -> Option<PathBuf> {
        self.saved.lock().unwrap_or_else(|e| e.into_inner()).new_projects.clone()
    }

    /// Whether `path` is in the folder of a remembered project, or the one new projects go to.
    pub fn holds(&self, path: &Path) -> bool {
        let saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        let folders = saved.projects.iter().filter_map(|p| p.path.parent()).chain(saved.new_projects.as_deref());
        folders.filter_map(|f| f.canonicalize().ok()).any(|f| path.starts_with(&f) && path != f)
    }
}

/// Give this run's file and media access to a folder.
fn open_up(app: &AppHandle, folder: &Path) -> Result<(), String> {
    app.fs_scope().allow_directory(folder, true).map_err(|e| e.to_string())?;
    app.asset_protocol_scope().allow_directory(folder, true).map_err(|e| e.to_string())
}

/// A project handed to the app by Windows (a double-click, "Open with"): remembered, and the webview told.
pub fn opened_from_system(app: &AppHandle, args: &[String], cwd: Option<&Path>) {
    use tauri::Emitter;
    let Some(arg) = args.iter().skip(1).find(|a| a.to_lowercase().ends_with(".toma")) else { return };
    let path = cwd.map_or_else(|| PathBuf::from(arg), |d| d.join(arg));
    let state = app.state::<Projects>();
    // One that can't be opened is passed on too: opening it says why.
    let path = state.choose(&path).unwrap_or(path);
    *state.waiting.lock().unwrap_or_else(|e| e.into_inner()) = path.to_str().map(str::to_owned);
    let _ = app.emit("tomada://open-project", ());
}

/// Files dropped on the window: projects among them are chosen by that.
pub fn dropped(app: &AppHandle, paths: &[PathBuf]) {
    if let [path] = paths {
        let _ = app.state::<Projects>().choose(path);
    }
}

/// The project Windows asked for since this was last called.
#[tauri::command]
pub fn take_opened_project(state: State<'_, Projects>) -> Option<String> {
    state.waiting.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Open project: the native picker, starting in the folder new projects go to. Picking one is choosing it.
#[tauri::command]
pub async fn pick_project(app: AppHandle, window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file().set_parent(&window).set_title("Open project").add_filter("Tomada project", &["toma"]);
    if let Some(dir) = app.state::<Projects>().new_projects().filter(|d| d.is_dir()).or_else(|| crate::workspace(&app).ok()) {
        dialog = dialog.set_directory(dir);
    }
    let Some(picked) = dialog.blocking_pick_file() else { return Ok(None) };
    let real = app.state::<Projects>().choose(&picked.into_path().map_err(|e| e.to_string())?)?;
    Ok(Some(real.to_str().ok_or("the file's name isn't valid text")?.to_owned()))
}

/// Give the app access to a project the user chose, now or in an earlier run. Its real path; any other is refused.
#[tauri::command(async)]
pub fn open_chosen_project(app: AppHandle, state: State<'_, Projects>, path: String) -> Result<String, String> {
    // First, so a missing file or an unusable folder is said as that.
    let real = check(Path::new(&path))?;
    let known = state.remembered(Path::new(&path));
    // One made in the folder for new projects is the user's own choice too.
    let mine = || state.new_projects().is_some_and(|d| Path::new(&path).parent().is_some_and(|p| same(p, &d)));
    if known.is_none() && !mine() {
        return Err(format!("Choose {} with Open project first.", Path::new(&path).file_name().unwrap_or_default().to_string_lossy()));
    }
    // A link put in its place since leads somewhere the user didn't choose.
    if known.is_some_and(|k| !same(&k, &real)) {
        return Err("That project was replaced by a link to another file. Choose it again with Open project.".into());
    }
    state.choose(&real)?;
    open_up(&app, real.parent().ok_or("not in a folder")?)?;
    Ok(real.to_str().ok_or("the file's name isn't valid text")?.to_owned())
}

#[derive(Serialize)]
pub struct Recent {
    path: String,
    opened: u64,
    /// Its file is there now.
    present: bool,
}

/// The remembered projects, newest first. One whose disk doesn't answer in time counts as away.
#[tauri::command(async)]
pub fn recent_projects(state: State<'_, Projects>) -> Vec<Recent> {
    let list = state.list();
    let (tell, hear) = std::sync::mpsc::channel();
    for (i, p) in list.iter().enumerate() {
        let (tell, path) = (tell.clone(), p.path.clone());
        std::thread::spawn(move || tell.send((i, path.is_file())));
    }
    drop(tell);
    let mut present = vec![false; list.len()];
    let until = std::time::Instant::now() + LOOK;
    while let Ok((i, there)) = hear.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
        present[i] = there;
    }
    list.into_iter().zip(present).filter_map(|(p, present)| Some(Recent { path: p.path.to_str()?.to_owned(), opened: p.opened, present })).collect()
}

#[tauri::command]
pub fn forget_project(state: State<'_, Projects>, path: String) {
    state.forget(Path::new(&path));
}

/// Undo of that, in the same run.
#[tauri::command]
pub fn restore_project(state: State<'_, Projects>, path: String) {
    state.restore(Path::new(&path));
}

/// Where new projects go: null for the workspace. Ready to use when it is there.
#[tauri::command(async)]
pub fn new_projects_folder(app: AppHandle, state: State<'_, Projects>) -> Option<String> {
    let dir = state.new_projects()?;
    if dir.is_dir() && folder_ok(&dir).is_ok() {
        let _ = open_up(&app, &dir);
    }
    dir.to_str().map(str::to_owned)
}

/// Ask for that folder. Null when cancelled.
#[tauri::command]
pub async fn pick_new_projects_folder(app: AppHandle, window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file().set_parent(&window).set_title("Folder for new projects");
    if let Some(dir) = app.state::<Projects>().new_projects().filter(|d| d.is_dir()).or_else(|| crate::workspace(&app).ok()) {
        dialog = dialog.set_directory(dir);
    }
    let Some(picked) = dialog.blocking_pick_folder() else { return Ok(None) };
    let picked = picked.into_path().map_err(|e| e.to_string())?;
    let dir = folder_ok(&picked).map_err(|_| format!("Tomada can't use {}, because it would reach everything there. Choose or make a folder inside it.", picked.display()))?;
    app.state::<Projects>().change(|s| s.new_projects = Some(dir.clone()));
    open_up(&app, &dir)?;
    Ok(Some(dir.to_str().ok_or("the folder's name isn't valid text")?.to_owned()))
}

/// New projects go to the workspace again.
#[tauri::command]
pub fn reset_new_projects_folder(state: State<'_, Projects>) {
    state.change(|s| s.new_projects = None);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder below a base the rules accept: the temporary folder can be inside the home folder, never it.
    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tomada-projects-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("film")).unwrap();
        std::fs::write(dir.join("film/cut.toma"), b"x").unwrap();
        plain(dir.canonicalize().unwrap())
    }

    #[test]
    fn remembers_what_was_chosen_across_runs_and_forgets_on_request() {
        let dir = temp("remember");
        let (cut, data) = (dir.join("film/cut.toma"), dir.join("data"));
        let p = Projects::load(Some(data.clone()));
        assert!(p.remembered(&cut).is_none());
        assert!(same(&p.choose(&cut).unwrap(), &cut));
        p.choose(&cut).unwrap();
        let again = Projects::load(Some(data.clone()));
        assert_eq!(again.list().len(), 1);
        assert!(again.remembered(&cut).is_some());
        assert!(again.holds(&dir.join("film").canonicalize().unwrap().join("media/a.mp4")));
        assert!(!again.holds(&dir.canonicalize().unwrap().join("other/a.mp4")));
        assert!(!again.holds(&dir.join("film").canonicalize().unwrap()));
        again.forget(&cut);
        assert!(Projects::load(Some(data.clone())).list().is_empty());
        again.restore(Path::new("C:/never/chosen.toma"));
        assert!(again.list().is_empty());
        again.restore(&cut);
        assert_eq!(Projects::load(Some(data)).list().len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn takes_only_projects_in_a_folder_of_their_own() {
        let dir = temp("check");
        std::fs::write(dir.join("film/notes.txt"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("film/folder.toma")).unwrap();
        assert!(check(&dir.join("film/cut.toma")).is_ok());
        for bad in ["film/notes.txt", "film/folder.toma", "film/gone.toma"] {
            assert!(check(&dir.join(bad)).is_err(), "{bad}");
        }
        assert!(check(Path::new("cut.toma")).is_err());
        // The home folder, a system folder and a whole drive are refused as folders, whatever is in them.
        for f in [home_folder(), os_folders().into_iter().next(), dir.ancestors().last().map(Path::to_path_buf)].into_iter().flatten() {
            assert!(folder_ok(&f).is_err(), "{}", f.display());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_file_is_an_empty_list() {
        let dir = temp("damaged");
        std::fs::write(dir.join("projects.json"), b"{ not json").unwrap();
        assert!(Projects::load(Some(dir.clone())).list().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
