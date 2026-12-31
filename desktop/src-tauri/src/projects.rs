//! Projects outside the workspace: which the user has chosen, and the folder new ones go to.
//!
//! Choosing a project is what gives the app access: in the native picker, by dropping it on the window, or by opening it
//! from Windows. Each of those happens on this side, so the webview can't grant itself anything: it can only open what is
//! remembered here. Access is to the project's own folder. It is checked again each time a project is opened, and gone
//! when it is removed from Recent (for the running app, at its next start).
//!
//! Kept in `projects.json` in the app's own data folder, written through a temporary file.

use crate::sidecar::{home_folder, os_folders, plain, work_folder};
use crate::watch::Watch;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_fs::FsExt;

/// How many projects are remembered; the longest unopened goes first.
const MOST: usize = 200;
/// How long Home waits to hear whether projects are there: a network folder that is gone can take half a minute to say so.
pub const LOOK: Duration = Duration::from_millis(1500);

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
    /// The user's answers about media outside a project's folder (outside.rs), the newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    media: Vec<Answers>,
    /// Projects below the workspace's top whose media is found from their own folder (true) or from the workspace's
    /// (false). Kept when one is removed from Recent: its media doesn't move.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    roots: Vec<Rooted>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Rooted {
    project: PathBuf,
    own: bool,
}

#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
struct Answers {
    project: PathBuf,
    #[serde(default)]
    allowed: Vec<PathBuf>,
    #[serde(default)]
    refused: Vec<PathBuf>,
}

pub struct Projects {
    file: Option<PathBuf>,
    saved: Mutex<Saved>,
    /// Asked for by Windows before the webview was there to hear it.
    waiting: Mutex<std::collections::VecDeque<Handed>>,
    /// Removed from Recent in this run, for Undo: only these can be put back without choosing them again.
    removed: Mutex<Vec<Remembered>>,
    /// The last project dropped on the window. Opening it chooses it; a drop that was cancelled is never opened.
    dropped: Mutex<Option<PathBuf>>,
    /// Folders picked in this run for one new project each: what is made there may be opened, and is then remembered itself.
    picked: Mutex<Vec<PathBuf>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The same path, whichever separators it is written with, and on Windows in whatever case.
pub fn same(a: &Path, b: &Path) -> bool {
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
        Projects { file, saved: Mutex::new(saved), waiting: Mutex::default(), removed: Mutex::new(Vec::new()), dropped: Mutex::new(None), picked: Mutex::new(Vec::new()) }
    }

    fn change(&self, f: impl FnOnce(&mut Saved)) {
        if let Err(e) = self.try_change(f) {
            eprintln!("[tomada] couldn't save the recent projects: {e}");
        }
    }

    fn try_change(&self, f: impl FnOnce(&mut Saved)) -> std::io::Result<()> {
        let mut saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut saved);
        saved.projects.sort_by_key(|p| std::cmp::Reverse(p.opened));
        saved.projects.truncate(MOST);
        let over = saved.media.len().saturating_sub(MOST);
        saved.media.drain(..over);
        let Some(file) = &self.file else { return Ok(()) };
        crate::session::write_atomic(file, &serde_json::to_vec_pretty(&*saved)?)
    }

    /// Media of `project` outside its folder that the user allowed, and that they refused.
    pub fn answers(&self, project: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        saved.media.iter().find(|a| same(&a.project, project)).map(|a| (a.allowed.clone(), a.refused.clone())).unwrap_or_default()
    }

    /// Remember an answer about exactly these paths.
    pub fn answer(&self, project: &Path, paths: &[PathBuf], allow: bool) -> Result<(), String> {
        self.try_change(|s| {
            let at = s.media.iter().position(|a| same(&a.project, project));
            let mut a = at.map(|i| s.media.remove(i)).unwrap_or_else(|| Answers { project: project.into(), ..Answers::default() });
            for list in [&mut a.allowed, &mut a.refused] {
                list.retain(|x| !paths.iter().any(|p| same(p, x)));
            }
            if allow { &mut a.allowed } else { &mut a.refused }.extend_from_slice(paths);
            s.media.push(a);
        })
        .map_err(|e| format!("Your answer couldn't be saved, so Tomada will ask again next time. {e}"))
    }

    /// Where the project at `path` really is, when the user chose it: now or in an earlier run, by dropping it, or by
    /// having new projects go to its folder, or picking that for this one. Any other is refused by its name alone, before anything looks at it.
    fn admit(&self, path: &Path) -> Result<PathBuf, String> {
        self.choose(&self.chosen(path)?)
    }

    /// The same, and nothing is remembered by it.
    fn chosen(&self, path: &Path) -> Result<PathBuf, String> {
        let known = self.remembered(path);
        let dropped = self.dropped.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|d| same(d, path));
        // One made in the folder for new projects is the user's own choice too.
        let folder = path.parent().and_then(|p| self.given(p));
        if known.is_none() && !dropped && folder.is_none() {
            return Err(format!("Choose {} with Open project first.", path.file_name().unwrap_or_default().to_string_lossy()));
        }
        let real = check(path)?;
        // A link put in its place since leads somewhere the user didn't choose. By where the folder really is: it can
        // be a link itself.
        let own = |d: PathBuf| d.canonicalize().is_ok_and(|d| real.parent().is_some_and(|p| same(p, &plain(d))));
        if !dropped && !known.is_some_and(|k| same(&k, &real)) && !folder.is_some_and(own) {
            return Err("That project was replaced by a link to another file. Choose it again with Open project.".into());
        }
        Ok(real)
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
            s.media.retain(|a| !same(&a.project, path));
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

    /// `folder` as the user chose it: for new projects, or for one in this run.
    fn given(&self, folder: &Path) -> Option<PathBuf> {
        let picked = self.picked.lock().unwrap_or_else(|e| e.into_inner()).clone();
        self.new_projects().into_iter().chain(picked).find(|d| same(d, folder))
    }

    /// Whether `path` is in the folder of a remembered project, or the one new projects go to.
    pub fn holds(&self, path: &Path) -> bool {
        let saved = self.saved.lock().unwrap_or_else(|e| e.into_inner());
        let folders = saved.projects.iter().filter_map(|p| p.path.parent()).chain(saved.new_projects.as_deref());
        folders.filter_map(|f| f.canonicalize().ok()).any(|f| path.starts_with(&f) && path != f)
    }
}

/// Give this run's file and media access to a folder.
fn open_up<R: Runtime>(app: &AppHandle<R>, folder: &Path) -> Result<(), String> {
    app.fs_scope().allow_directory(folder, true).map_err(|e| e.to_string())?;
    app.asset_protocol_scope().allow_directory(folder, true).map_err(|e| e.to_string())
}

/// A project the system handed to the app, and whether it is only to be watched.
#[derive(Serialize)]
pub struct Handed {
    path: String,
    watch: Option<Watch>,
}

/// A project handed to the app by Windows (a double-click, "Open with"): remembered, and the webview told.
pub fn opened_from_system(app: &AppHandle, args: &[String], cwd: Option<&Path>) {
    use tauri::Emitter;
    let Some(arg) = args.iter().skip(1).find(|a| a.to_lowercase().ends_with(".toma")) else { return };
    let path = cwd.map_or_else(|| PathBuf::from(arg), |d| d.join(arg));
    let state = app.state::<Projects>();
    // One that can't be opened is passed on too: opening it says why.
    let path = state.choose(&path).unwrap_or(path);
    let watch = Watch::of(args).map(|w| Watch { alone: crate::preview::asked_quietly(app), ..w });
    state.waiting.lock().unwrap_or_else(|e| e.into_inner()).extend(path.to_str().map(|p| Handed { path: p.to_owned(), watch }));
    let _ = app.emit("tomada://open-project", ());
}

/// Files dropped on the window: a project among them may be opened by that. It isn't looked at or remembered yet: Escape
/// can have cancelled the drag, which only the webview knows.
pub fn dropped(app: &AppHandle, paths: &[PathBuf]) {
    if let [path] = paths {
        *app.state::<Projects>().dropped.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
    }
}

/// The next project the system asked for, the first asked first.
#[tauri::command]
pub fn take_opened_project(state: State<'_, Projects>) -> Option<Handed> {
    state.waiting.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
}

/// Open project: the native picker, starting in the folder new projects go to. Picking one is choosing it.
#[tauri::command]
pub async fn pick_project(app: AppHandle, window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file().set_parent(&window).set_title("Open project").add_filter("Tomada project", &["toma"]);
    if let Some(dir) = there(app.state::<Projects>().new_projects(), Path::is_dir).or_else(|| crate::workspace(&app).ok()) {
        dialog = dialog.set_directory(dir);
    }
    let Some(picked) = dialog.blocking_pick_file() else { return Ok(None) };
    let real = app.state::<Projects>().choose(&picked.into_path().map_err(|e| e.to_string())?)?;
    Ok(Some(real.to_str().ok_or("the file's name isn't valid text")?.to_owned()))
}

/// Give the app access to a project the user chose, now or in an earlier run. Its real path; any other is refused.
#[tauri::command(async)]
pub fn open_chosen_project<R: Runtime>(app: AppHandle<R>, state: State<'_, Projects>, path: String) -> Result<String, String> {
    let real = state.admit(Path::new(&path))?;
    open_up(&app, real.parent().ok_or("not in a folder")?)?;
    Ok(real.to_str().ok_or("the file's name isn't valid text")?.to_owned())
}

/// The same access for Home, which shows a picture of a project chosen before. It isn't opened by that, and keeps its
/// place in Recent.
#[tauri::command(async)]
pub fn look_at_chosen_project<R: Runtime>(app: AppHandle<R>, state: State<'_, Projects>, path: String) -> Result<String, String> {
    let real = state.chosen(Path::new(&path))?;
    open_up(&app, real.parent().ok_or("not in a folder")?)?;
    Ok(real.to_str().ok_or("the file's name isn't valid text")?.to_owned())
}

/// A project's file as Home sees it.
#[derive(Serialize, Debug, PartialEq)]
pub struct ProjectFile {
    /// Milliseconds since 1970.
    modified: u64,
    /// The engine only reads it when it is looked at.
    settled: bool,
}

/// Each of `paths`, projects in the workspace or chosen before; None for any other, and for one that doesn't say in time.
#[tauri::command(async)]
pub fn project_files<R: Runtime>(app: AppHandle<R>, state: State<'_, Projects>, paths: Vec<PathBuf>) -> Vec<Option<ProjectFile>> {
    let scope = app.fs_scope();
    let asked = paths.into_iter().map(|p| (scope.is_allowed(&p) || state.remembered(&p).is_some()).then_some(p)).collect();
    answers_in_time(asked, |p: Option<PathBuf>| p.and_then(|p| project_file(&p))).into_iter().map(Option::flatten).collect()
}

fn project_file(path: &Path) -> Option<ProjectFile> {
    let meta = path.metadata().ok().filter(|m| m.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("toma")))?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
    Some(ProjectFile { modified, settled: !first_format(path) && !unfinished(path) })
}

/// Whether it has the format before 0.1.0, which the engine makes over when it opens one. By the head of the file, as
/// SQLite writes it: its own version number is at byte 60.
fn first_format(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 64];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head.starts_with(b"SQLite format 3\0") && head[60..] == [0, 0, 0, 1]
}

/// Whether a change to it was begun and not ended: it is being saved now, or something stopped in the middle, and then
/// whoever opens it next puts it right.
fn unfinished(path: &Path) -> bool {
    ["-journal", "-wal"].iter().any(|ending| {
        let mut name = path.as_os_str().to_owned();
        name.push(ending);
        std::fs::symlink_metadata(PathBuf::from(name)).is_ok_and(|m| m.len() > 0 || m.is_symlink())
    })
}

#[derive(Serialize)]
pub struct Recent {
    path: String,
    opened: u64,
    /// Its file is there now.
    present: bool,
}

/// `ask` of each item, each on a thread of its own; None for one that hasn't answered in `LOOK`. A disk or server that is
/// gone holds up nothing but itself.
pub fn answers_in_time<T: Send + 'static, A: Send + 'static>(items: Vec<T>, ask: impl Fn(T) -> A + Send + Sync + 'static) -> Vec<Option<A>> {
    let (tell, hear) = std::sync::mpsc::channel();
    let mut answers: Vec<Option<A>> = items.iter().map(|_| None).collect();
    let ask = std::sync::Arc::new(ask);
    for (i, item) in items.into_iter().enumerate() {
        let (tell, ask) = (tell.clone(), ask.clone());
        std::thread::spawn(move || tell.send((i, ask(item))));
    }
    drop(tell);
    let until = std::time::Instant::now() + LOOK;
    while let Ok((i, answer)) = hear.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
        answers[i] = Some(answer);
    }
    answers
}

/// The remembered projects, newest first. One whose disk doesn't answer in time counts as away.
#[tauri::command(async)]
pub fn recent_projects(state: State<'_, Projects>) -> Vec<Recent> {
    let list = state.list();
    let present = answers_in_time(list.iter().map(|p| p.path.clone()).collect(), |p| p.is_file());
    list.into_iter().zip(present).filter_map(|(p, there)| Some(Recent { path: p.path.to_str()?.to_owned(), opened: p.opened, present: there == Some(true) })).collect()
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

/// Whether a project's media is found from its own folder; null when that was never noted.
#[tauri::command]
pub fn project_rooted(state: State<'_, Projects>, path: String) -> Option<bool> {
    let saved = state.saved.lock().unwrap_or_else(|e| e.into_inner());
    saved.roots.iter().find(|r| same(&r.project, Path::new(&path))).map(|r| r.own)
}

/// Note it. A project never changes from one to the other, but one just `made` can have the name of one that is gone.
#[tauri::command(async)]
pub fn root_project(state: State<'_, Projects>, path: String, own: bool, made: bool) {
    if made || project_rooted(state.clone(), path.clone()).is_none() {
        state.change(|s| {
            s.roots.retain(|r| !same(&r.project, Path::new(&path)));
            s.roots.push(Rooted { project: path.into(), own });
        });
    }
}

/// `dir` when it is there now, as `look` says. A dead network folder counts as away, soon.
fn there(dir: Option<PathBuf>, look: impl Fn(&Path) -> bool + Send + Sync + 'static) -> Option<PathBuf> {
    dir.filter(|d| answers_in_time(vec![d.clone()], move |d| look(&d)) == [Some(true)])
}

/// Where new projects go: null for the workspace. Ready to use when it is there, so it is asked for at the start and again
/// before each new project: its drive can have been plugged in since.
#[tauri::command(async)]
pub fn new_projects_folder<R: Runtime>(app: AppHandle<R>, state: State<'_, Projects>) -> Option<String> {
    let dir = state.new_projects()?;
    if answers_in_time(vec![dir.clone()], |d| folder_ok(&d).is_ok()) == [Some(true)] {
        let _ = open_up(&app, &dir);
    }
    dir.to_str().map(str::to_owned)
}

/// The native folder picker, starting in `start` or else the workspace. None when cancelled.
fn pick_folder(app: &AppHandle, window: &tauri::WebviewWindow, title: &str, start: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file().set_parent(window).set_title(title);
    if let Some(dir) = there(start, Path::is_dir).or_else(|| crate::workspace(app).ok()) {
        dialog = dialog.set_directory(dir);
    }
    let Some(picked) = dialog.blocking_pick_folder() else { return Ok(None) };
    let picked = picked.into_path().map_err(|e| e.to_string())?;
    let dir = folder_ok(&picked).map_err(|_| format!("Tomada can't use {}, because it would reach everything there. Choose or make a folder inside it.", picked.display()))?;
    open_up(app, &dir)?;
    Ok(Some(dir))
}

fn text(dir: &Path) -> Result<String, String> {
    Ok(dir.to_str().ok_or("the folder's name isn't valid text")?.to_owned())
}

/// Ask for that folder. Null when cancelled.
#[tauri::command]
pub async fn pick_new_projects_folder(app: AppHandle, window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    let state = app.state::<Projects>();
    let Some(dir) = pick_folder(&app, &window, "Folder for new projects", state.new_projects())? else { return Ok(None) };
    let said = text(&dir)?;
    state.change(|s| s.new_projects = Some(dir));
    Ok(Some(said))
}

/// Ask for the folder of one new project, starting where the last one was picked. Null when cancelled.
#[tauri::command]
pub async fn pick_project_folder(app: AppHandle, window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    let state = app.state::<Projects>();
    let last = state.picked.lock().unwrap_or_else(|e| e.into_inner()).last().cloned();
    let Some(dir) = pick_folder(&app, &window, "Folder for this project", last.or_else(|| state.new_projects()))? else { return Ok(None) };
    let said = text(&dir)?;
    let mut picked = state.picked.lock().unwrap_or_else(|e| e.into_inner());
    picked.retain(|d| !same(d, &dir));
    picked.push(dir);
    Ok(Some(said))
}

/// New projects go to `folder` from now on: one the user picked in this run.
#[tauri::command]
pub fn use_for_new_projects(state: State<'_, Projects>, folder: String) -> Result<(), String> {
    let dir = state.given(Path::new(&folder)).ok_or("Choose that folder first.")?;
    state.change(|s| s.new_projects = Some(dir));
    Ok(())
}

/// Why a project called `name` can't be made in `folder`: "gone", "unwritable" or "taken"; null when it can. Only for the
/// workspace and folders the user chose. Nothing is written to find out.
#[tauri::command(async)]
pub fn folder_problem<R: Runtime>(app: AppHandle<R>, state: State<'_, Projects>, folder: String, name: String) -> Result<Option<&'static str>, String> {
    let dir = PathBuf::from(folder);
    if state.given(&dir).is_none() && !crate::workspace(&app).is_ok_and(|w| same(&w, &dir)) {
        return Err("Choose that folder first.".into());
    }
    Ok(answers_in_time(vec![dir], move |d| problem_in(&d, &name)).remove(0).unwrap_or(Some("gone")))
}

fn problem_in(dir: &Path, name: &str) -> Option<&'static str> {
    if !dir.is_dir() {
        return Some("gone");
    }
    if !writable(dir) {
        return Some("unwritable");
    }
    // A name with a separator in it is no file's: the page says so itself.
    let named = !name.trim().is_empty() && !name.contains(['/', '\\', ':']);
    (named && dir.join(format!("{}.toma", name.trim())).symlink_metadata().is_ok()).then_some("taken")
}

/// Whether a file may be made in `dir`, by asking for the right to: nothing is made.
#[cfg(windows)]
fn writable(dir: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_ADD_FILE: u32 = 2;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::OpenOptions::new().access_mode(FILE_ADD_FILE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir).is_ok()
}

#[cfg(target_os = "macos")]
fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: `path` is nul-terminated and outlives the call.
    std::ffi::CString::new(dir.as_os_str().as_bytes()).is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
}

/// ponytail: elsewhere it isn't asked; making the project says so.
#[cfg(not(any(windows, target_os = "macos")))]
fn writable(_: &Path) -> bool {
    true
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

    /// `open_chosen_project` in an app with nothing granted: what it answers, and whether it may read a file there after.
    fn opened(projects: Projects, path: &Path) -> (Result<String, String>, bool) {
        let app = tauri::test::mock_builder().plugin(tauri_plugin_fs::init()).manage(projects).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        let said = open_chosen_project(app.handle().clone(), app.state(), path.to_str().unwrap().into());
        let granted = app.fs_scope().is_allowed(path.parent().unwrap().join("media/a.mp4"));
        (said, granted)
    }

    /// A folder link: a junction on Windows, which needs no rights.
    fn link_folder(to: &Path, at: &Path) {
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap().status.success());
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[test]
    fn opens_a_chosen_project_and_its_folder() {
        let dir = temp("open");
        let cut = dir.join("film/cut.toma");
        let p = Projects::load(None);
        p.choose(&cut).unwrap();
        let (said, granted) = opened(p, &cut);
        assert!(same(Path::new(&said.unwrap()), &cut));
        assert!(granted);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_one_nobody_chose_before_looking_at_it() {
        let dir = temp("unchosen");
        let (said, granted) = opened(Projects::load(None), &dir.join("film/cut.toma"));
        assert_eq!(said.unwrap_err(), "Choose cut.toma with Open project first.");
        assert!(!granted);
        // Told apart from one that isn't there only by looking: the same words show nothing did.
        let gone = if cfg!(windows) { r"\\tomada-no-such-server\share\gone.toma" } else { "/no/such/gone.toma" };
        let app = tauri::test::mock_builder().plugin(tauri_plugin_fs::init()).manage(Projects::load(None)).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        // Only this call is timed: `opened` also asks the scope about the path, which does look.
        let t = std::time::Instant::now();
        let said = open_chosen_project(app.handle().clone(), app.state(), gone.into());
        let took = t.elapsed();
        assert_eq!(said.unwrap_err(), "Choose gone.toma with Open project first.");
        assert!(took < Duration::from_millis(500), "{took:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_a_chosen_project_that_became_a_link() {
        let dir = temp("replaced");
        std::fs::create_dir_all(dir.join("secret")).unwrap();
        std::fs::write(dir.join("secret/cut.toma"), b"x").unwrap();
        let p = Projects::load(None);
        p.choose(&dir.join("film/cut.toma")).unwrap();
        std::fs::remove_dir_all(dir.join("film")).unwrap();
        link_folder(&dir.join("secret"), &dir.join("film"));
        let (said, granted) = opened(p, &dir.join("film/cut.toma"));
        assert!(said.unwrap_err().contains("replaced by a link"));
        assert!(!granted);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_link_in_the_new_projects_folder_is_refused_but_the_folder_may_be_one() {
        let dir = temp("newlink");
        for d in ["real", "secret"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            std::fs::write(dir.join(d).join("cut.toma"), b"x").unwrap();
        }
        link_folder(&dir.join("real"), &dir.join("chosen"));
        let with = |folder: &str| {
            let p = Projects::load(None);
            p.change(|s| s.new_projects = Some(dir.join(folder)));
            p
        };
        assert!(opened(with("real"), &dir.join("real/cut.toma")).0.is_ok());
        assert!(opened(with("chosen"), &dir.join("chosen/cut.toma")).0.is_ok());
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(dir.join("secret/cut.toma"), dir.join("real/link.toma"));
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(dir.join("secret/cut.toma"), dir.join("real/link.toma"));
        // Windows needs Developer Mode or admin rights for a file link; CI has them.
        if linked.is_ok() {
            for folder in ["real", "chosen"] {
                let (said, _) = opened(with(folder), &dir.join(folder).join("link.toma"));
                assert!(said.unwrap_err().contains("replaced by a link"), "{folder}");
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_picked_for_one_project_opens_what_is_made_there_and_changes_nothing_else() {
        let dir = temp("picked");
        let cut = dir.join("film/cut.toma");
        let p = Projects::load(Some(dir.join("data")));
        p.picked.lock().unwrap().push(dir.join("film"));
        let (said, granted) = opened(p, &cut);
        assert!(same(Path::new(&said.unwrap()), &cut));
        assert!(granted);
        // At the next start the folder is no longer given, and the project is.
        let again = Projects::load(Some(dir.join("data")));
        assert_eq!(again.new_projects(), None);
        assert!(again.given(&dir.join("film")).is_none());
        assert!(again.admit(&cut).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn says_why_a_project_cannot_be_made_only_of_folders_that_were_chosen() {
        let dir = temp("problem");
        let p = Projects::load(None);
        p.picked.lock().unwrap().extend([dir.join("film"), dir.join("gone")]);
        let app = tauri::test::mock_builder().plugin(tauri_plugin_fs::init()).manage(p).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        let ask = |folder: &str, name: &str| folder_problem(app.handle().clone(), app.state(), dir.join(folder).to_str().unwrap().into(), name.into());
        assert_eq!(ask("film", " cut "), Ok(Some("taken")));
        assert_eq!(ask("film", "Another"), Ok(None));
        assert_eq!(ask("film", "../film/cut"), Ok(None));
        assert_eq!(ask("gone", "Another"), Ok(Some("gone")));
        assert!(ask(".", "cut").is_err());
        assert!(use_for_new_projects(app.state(), dir.to_str().unwrap().into()).is_err());
        use_for_new_projects(app.state(), dir.join("film").to_str().unwrap().into()).unwrap();
        assert!(app.state::<Projects>().new_projects().is_some_and(|d| same(&d, &dir.join("film"))));
        // Asking left nothing behind.
        assert_eq!(std::fs::read_dir(dir.join("film")).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_folder_that_takes_no_files_is_told_from_one_that_does() {
        let dir = temp("readonly");
        let film = dir.join("film");
        assert!(writable(&film));
        #[cfg(windows)]
        let rights = |a: &[&str]| assert!(std::process::Command::new("icacls").arg(&film).args(a).output().unwrap().status.success());
        #[cfg(windows)]
        rights(&["/deny", "*S-1-1-0:(WD)"]);
        #[cfg(target_os = "macos")]
        let rights = |mode: u32| std::fs::set_permissions(&film, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
        #[cfg(target_os = "macos")]
        rights(0o555);
        assert_eq!(problem_in(&film, "Another"), Some("unwritable"));
        #[cfg(windows)]
        rights(&["/remove:d", "*S-1-1-0"]);
        #[cfg(target_os = "macos")]
        rights(0o755);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_dropped_project_is_remembered_only_once_it_is_opened() {
        let dir = temp("dropped");
        let cut = dir.join("film/cut.toma");
        let p = Projects::load(None);
        *p.dropped.lock().unwrap() = Some(cut.clone());
        assert!(p.list().is_empty());
        assert!(p.admit(&cut).is_ok());
        assert_eq!(p.list().len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_projects_folder_that_comes_back_is_open_again() {
        let dir = temp("replugged");
        let p = Projects::load(None);
        p.change(|s| s.new_projects = Some(dir.join("usb")));
        let app = tauri::test::mock_builder().plugin(tauri_plugin_fs::init()).manage(p).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        let ask = || new_projects_folder(app.handle().clone(), app.state());
        assert!(ask().is_some());
        assert!(!app.fs_scope().is_allowed(dir.join("usb/a.toma")));
        std::fs::create_dir_all(dir.join("usb")).unwrap();
        ask();
        assert!(app.fs_scope().is_allowed(dir.join("usb/a.toma")));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_projects_root_is_noted_once_and_outlasts_recent() {
        let dir = temp("roots");
        let app = |p: Projects| tauri::test::mock_builder().plugin(tauri_plugin_fs::init()).manage(p).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        let path = dir.join("film/cut.toma").to_str().unwrap().to_owned();
        let a = app(Projects::load(Some(dir.join("data"))));
        assert_eq!(project_rooted(a.state(), path.clone()), None);
        root_project(a.state(), path.clone(), true, false);
        root_project(a.state(), path.clone(), false, false);
        a.state::<Projects>().choose(Path::new(&path)).unwrap();
        a.state::<Projects>().forget(Path::new(&path));
        assert_eq!(project_rooted(app(Projects::load(Some(dir.join("data")))).state(), path.clone()), Some(true));
        // Deleted in Explorer, and another made under its name.
        root_project(a.state(), path.clone(), false, true);
        assert_eq!(project_rooted(app(Projects::load(Some(dir.join("data")))).state(), path), Some(false));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_that_is_away_is_not_where_a_picker_starts() {
        let dir = temp("start");
        assert_eq!(there(Some(dir.clone()), Path::is_dir), Some(dir.clone()));
        assert_eq!(there(Some(dir.join("gone")), Path::is_dir), None);
        // One whose server is dead: Windows takes half a minute to say so, and the picker doesn't wait for it.
        let t = std::time::Instant::now();
        let dead = |_: &Path| {
            std::thread::sleep(Duration::from_secs(30));
            true
        };
        assert_eq!(there(Some(dir.clone()), dead), None);
        assert!(t.elapsed() < LOOK * 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn home_is_told_which_projects_the_engine_would_write_to() {
        let dir = temp("files");
        let project = |name: &str, format: u8| {
            let mut head = b"SQLite format 3\0".to_vec();
            head.resize(63, 0);
            head.push(format);
            std::fs::write(dir.join(name), head).unwrap();
            dir.join(name)
        };
        let settled = |p: &Path| project_file(p).map(|f| f.settled);
        let now_one = project("now.toma", 2);
        assert_eq!(settled(&now_one), Some(true));
        assert!(project_file(&now_one).unwrap().modified.abs_diff(now()) < 60_000);
        assert_eq!(settled(&project("first.toma", 1)), Some(false));
        // Somebody is saving it, or stopped in the middle.
        for ending in ["-journal", "-wal"] {
            let beside = dir.join(format!("now.toma{ending}"));
            std::fs::write(&beside, b"x").unwrap();
            assert_eq!(settled(&now_one), Some(false), "{ending}");
            std::fs::write(&beside, b"").unwrap();
            assert_eq!(settled(&now_one), Some(true), "{ending}");
        }
        // The engine says what is wrong with one that is none.
        std::fs::write(dir.join("torn.toma"), b"x").unwrap();
        assert_eq!(settled(&dir.join("torn.toma")), Some(true));
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        assert_eq!([settled(&dir.join("notes.txt")), settled(&dir.join("gone.toma")), settled(&dir)], [None, None, None]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_look_at_a_chosen_project_gives_its_folder_and_changes_nothing_in_recent() {
        let dir = temp("looked").canonicalize().map(plain).unwrap();
        let path = dir.join("film").join("a.toma");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
        let name = path.to_str().unwrap().to_owned();
        let a = tauri::test::mock_builder().plugin(tauri_plugin_fs::init()).manage(Projects::load(None)).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        let look = || look_at_chosen_project(a.handle().clone(), a.state(), name.clone());
        assert!(look().is_err());
        assert_eq!(project_files(a.handle().clone(), a.state(), vec![path.clone()]), [None]);
        a.state::<Projects>().choose(&path).unwrap();
        let before = a.state::<Projects>().list();
        assert!(project_files(a.handle().clone(), a.state(), vec![path.clone()])[0].is_some());
        assert!(!a.fs_scope().is_allowed(&path));
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(look(), Ok(name.clone()));
        assert!(a.fs_scope().is_allowed(&path));
        assert_eq!(a.state::<Projects>().list(), before);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_disk_that_does_not_answer_holds_up_nothing() {
        let t = std::time::Instant::now();
        let said = answers_in_time(vec![0, 60], |s| std::thread::sleep(Duration::from_secs(s)));
        assert_eq!(said, [Some(()), None]);
        assert!(t.elapsed() < LOOK * 2);
    }

    #[test]
    fn a_damaged_file_is_an_empty_list() {
        let dir = temp("damaged");
        std::fs::write(dir.join("projects.json"), b"{ not json").unwrap();
        assert!(Projects::load(Some(dir.clone())).list().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
