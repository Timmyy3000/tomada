//! Media a project lists outside its own folder: nothing looks at such a file until the user has allowed it.
//!
//! The project file says where its media is, and it can come from anyone: it could name any file on this computer, or
//! `\\server\share\x.mp4`, which makes Windows contact that server at the first look. So the paths a project lists are
//! taken from the engine's own replies as they pass through here (`sidecar.rs`), never from the webview; the user's
//! answer is kept for exactly those paths (`projects.rs`); and only an allowed one is looked up and opened.

use crate::projects::{answers_in_time, same, Projects};
use crate::sidecar::plain;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_fs::FsExt;

const MEDIA_NOTICE: &str = "notifications/tomada/media";

#[derive(Default)]
struct Heard {
    /// Each engine's folder.
    roots: HashMap<u32, PathBuf>,
    /// project_status calls on their way: the engine, the call's id and the project it is about.
    asked: HashMap<(u32, String), PathBuf>,
    /// The whole paths each project's media has, as the engine last said.
    listed: Vec<(PathBuf, Vec<PathBuf>)>,
}

/// What the engines have said about the media of the projects they read.
#[derive(Default)]
pub struct Listed(Mutex<Heard>);

/// The whole paths in a reply's or notice's media.
fn whole_paths(media: &Value) -> Vec<PathBuf> {
    let paths = media.as_array().into_iter().flatten().filter_map(|m| m["path"].as_str());
    paths.map(|p| plain(PathBuf::from(p))).filter(|p| p.is_absolute() || p.has_root()).collect()
}

impl Listed {
    fn heard(&self) -> std::sync::MutexGuard<'_, Heard> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn started(&self, engine: u32, root: PathBuf) {
        self.heard().roots.insert(engine, root);
    }

    pub fn ended(&self, engine: u32) {
        let mut h = self.heard();
        h.roots.remove(&engine);
        h.asked.retain(|(e, _), _| *e != engine);
    }

    /// A line on its way to an engine: its answer to a project_status lists that project's media.
    pub fn sent(&self, engine: u32, line: &str) {
        if !line.contains("project_status") {
            return;
        }
        let Ok(call) = serde_json::from_str::<Value>(line) else { return };
        if call["params"]["name"] != "project_status" {
            return;
        }
        let mut h = self.heard();
        let (Some(root), Some(project)) = (h.roots.get(&engine), call["params"]["arguments"]["project"].as_str()) else { return };
        let project = root.join(project);
        h.asked.insert((engine, call["id"].to_string()), project);
    }

    /// A line from an engine.
    pub fn received(&self, engine: u32, line: &str) {
        let mut h = self.heard();
        let Some(root) = h.roots.get(&engine).cloned() else { return };
        let notice = line.contains(MEDIA_NOTICE);
        if !notice && !h.asked.keys().any(|(e, _)| *e == engine) {
            return;
        }
        let Ok(said) = serde_json::from_str::<Value>(line) else { return };
        if said["method"] == MEDIA_NOTICE {
            let Some(project) = said["params"]["project"].as_str().map(|p| root.join(p)) else { return };
            let more = whole_paths(&said["params"]["added"]);
            if let Some((_, paths)) = h.listed.iter_mut().find(|(p, _)| same(p, &project)) {
                paths.extend(more);
            }
        } else if let Some(project) = h.asked.remove(&(engine, said["id"].to_string())) {
            let paths = whole_paths(&said["result"]["structuredContent"]["media"]);
            h.listed.retain(|(p, _)| !same(p, &project));
            h.listed.push((project, paths));
        }
    }

    fn lists(&self, project: &Path, path: &Path) -> bool {
        self.heard().listed.iter().any(|(p, paths)| same(p, project) && paths.iter().any(|x| same(x, path)))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Disk,
    /// Looking at it contacts another computer.
    Network,
    /// A device or some other name that isn't a file on a disk or a share.
    Neither,
}

/// Where a path leads, by its name alone: this must not look at it.
fn place(path: &Path) -> Place {
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => Place::Network,
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) if path.has_root() => if mapped(d) { Place::Network } else { Place::Disk },
            _ => Place::Neither,
        },
        Some(Component::RootDir) if cfg!(unix) => Place::Disk,
        _ => Place::Neither,
    }
}

/// Whether a drive letter stands for a network folder. Windows knows without contacting it.
#[cfg(windows)]
fn mapped(drive: u8) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
    }
    const DRIVE_REMOTE: u32 = 4;
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: `root` is nul-terminated and outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}
#[cfg(not(windows))]
fn mapped(_: u8) -> bool {
    false
}

/// What the webview is told about one path.
#[derive(Serialize, Debug, PartialEq, Clone)]
pub struct Outside {
    /// "ask": not answered yet. "refused": the user said no, or it can't be allowed. "ready" or "missing": allowed.
    state: &'static str,
    network: bool,
}

/// The state of `paths` in `project`. `open` looks at allowed files, and is given no others.
fn states(listed: &Listed, projects: &Projects, project: &Path, paths: &[PathBuf], open: impl FnOnce(Vec<PathBuf>) -> Vec<bool>) -> Vec<Outside> {
    let (allowed, refused) = projects.answers(project);
    let has = |list: &[PathBuf], p: &Path| list.iter().any(|x| same(x, p));
    let mut out: Vec<Outside> = paths
        .iter()
        .map(|p| {
            let at = place(p);
            let state = if at == Place::Neither || !crate::has_media_extension(p) || !listed.lists(project, p) || has(&refused, p) {
                "refused"
            } else if has(&allowed, p) {
                "ready"
            } else {
                "ask"
            };
            Outside { state, network: at == Place::Network }
        })
        .collect();
    let mine: Vec<usize> = (0..out.len()).filter(|&i| out[i].state == "ready").collect();
    let there = open(mine.iter().map(|&i| paths[i].clone()).collect());
    for (n, i) in mine.into_iter().enumerate() {
        if !there.get(n).copied().unwrap_or(false) {
            out[i].state = "missing";
        }
    }
    out
}

/// Remember the user's answer for `paths`, all of which `project` must list. Looks at none of them. `Some`: it holds
/// until the app closes, and why.
fn answer(listed: &Listed, projects: &Projects, project: &Path, paths: &[PathBuf], allow: bool) -> Result<Option<String>, String> {
    if let Some(p) = paths.iter().find(|p| place(p) == Place::Neither || !listed.lists(project, p)) {
        return Err(format!("{} isn't a file this project uses.", p.display()));
    }
    Ok(projects.answer(project, paths, allow).err())
}

fn named(paths: Vec<String>) -> Vec<PathBuf> {
    paths.into_iter().map(|p| plain(PathBuf::from(p))).collect()
}

/// What to do about media `project` lists outside its folder. Files the user allowed are opened to the viewer.
#[tauri::command(async)]
pub fn outside_media<R: Runtime>(app: AppHandle<R>, listed: State<'_, Listed>, projects: State<'_, Projects>, project: String, paths: Vec<String>) -> Vec<Outside> {
    let paths = named(paths);
    states(&listed, &projects, Path::new(&project), &paths, |mine| {
        // One disk or server at a time, so one that doesn't answer holds up only its own.
        let mut by_disk: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, p) in mine.iter().enumerate() {
            by_disk.entry(p.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).unwrap_or_default()).or_default().push(i);
        }
        let groups: Vec<Vec<(usize, PathBuf)>> = by_disk.into_values().map(|g| g.into_iter().map(|i| (i, mine[i].clone())).collect()).collect();
        let found = answers_in_time(groups, |g| g.into_iter().filter_map(|(i, p)| crate::media_file(&p).ok().map(|real| (i, real))).collect::<Vec<_>>());
        let mut there = vec![false; mine.len()];
        for (i, real) in found.into_iter().flatten().flatten() {
            // As the project names it and where it really is: the webview asks with the first.
            there[i] = [&mine[i], &real].into_iter().all(|p| app.asset_protocol_scope().allow_file(p).is_ok() && app.fs_scope().allow_file(p).is_ok());
        }
        there
    })
}

/// The user's answer to "Allow these files?".
#[tauri::command(async)]
pub fn answer_outside_media(listed: State<'_, Listed>, projects: State<'_, Projects>, project: String, paths: Vec<String>, allow: bool) -> Result<Option<String>, String> {
    answer(&listed, &projects, Path::new(&project), &named(paths), allow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const ROOT: &str = if cfg!(windows) { r"C:\films\a" } else { "/films/a" };
    const LOCAL: &str = if cfg!(windows) { r"D:\Footage\a.mp4" } else { "/footage/a.mp4" };
    const OTHER: &str = if cfg!(windows) { r"D:\Private\b.mp4" } else { "/private/b.mp4" };

    fn status(id: u32, paths: &[&str]) -> String {
        let media: Vec<Value> = paths.iter().map(|p| serde_json::json!({ "hash": p, "path": p })).collect();
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": { "structuredContent": { "media": media } } }).to_string()
    }

    fn call(id: u32, project: &str) -> String {
        serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": "project_status", "arguments": { "project": project } } }).to_string()
    }

    /// An engine in ROOT that has read cut.toma, which lists `paths`.
    fn read(paths: &[&str]) -> (Listed, Projects, PathBuf) {
        let listed = Listed::default();
        listed.started(1, ROOT.into());
        listed.sent(1, &call(7, "cut.toma"));
        listed.received(1, &status(7, paths));
        (listed, Projects::load(None), Path::new(ROOT).join("cut.toma"))
    }

    /// The states, and which files were looked at to know them.
    fn see(l: &Listed, p: &Projects, project: &Path, paths: &[&str]) -> (Vec<&'static str>, Vec<PathBuf>) {
        let looked = RefCell::new(Vec::new());
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let out = states(l, p, project, &paths, |mine| {
            looked.borrow_mut().extend(mine.clone());
            vec![true; mine.len()]
        });
        (out.into_iter().map(|o| o.state).collect(), looked.into_inner())
    }

    #[test]
    fn looks_at_nothing_until_it_is_allowed_and_then_only_at_that() {
        let (l, p, cut) = read(&[LOCAL, OTHER, "media/in.mp4"]);
        assert_eq!(see(&l, &p, &cut, &[LOCAL, OTHER]), (vec!["ask", "ask"], vec![]));
        answer(&l, &p, &cut, &[LOCAL.into()], true).unwrap();
        assert_eq!(see(&l, &p, &cut, &[LOCAL, OTHER]), (vec!["ready", "ask"], vec![PathBuf::from(LOCAL)]));
        answer(&l, &p, &cut, &[OTHER.into()], false).unwrap();
        assert_eq!(see(&l, &p, &cut, &[LOCAL, OTHER]).0, ["ready", "refused"]);
        // A change of mind, either way.
        answer(&l, &p, &cut, &[OTHER.into()], true).unwrap();
        answer(&l, &p, &cut, &[LOCAL.into()], false).unwrap();
        assert_eq!(see(&l, &p, &cut, &[LOCAL, OTHER]).0, ["refused", "ready"]);
    }

    #[test]
    fn the_webview_cannot_name_a_file_the_project_does_not_list() {
        let (l, p, cut) = read(&[LOCAL]);
        assert!(answer(&l, &p, &cut, &[OTHER.into()], true).is_err());
        assert!(answer(&l, &p, &cut, &[LOCAL.into(), OTHER.into()], true).is_err());
        assert_eq!(see(&l, &p, &cut, &[LOCAL, OTHER]), (vec!["ask", "refused"], vec![]));
        // Nor pass it off as another project's, listed or allowed.
        answer(&l, &p, &cut, &[LOCAL.into()], true).unwrap();
        assert_eq!(see(&l, &p, &Path::new(ROOT).join("other.toma"), &[LOCAL]), (vec!["refused"], vec![]));
        // An answer kept from before doesn't open a file the project has stopped listing.
        l.sent(1, &call(8, "cut.toma"));
        l.received(1, &status(8, &[]));
        assert_eq!(see(&l, &p, &cut, &[LOCAL]), (vec!["refused"], vec![]));
    }

    #[test]
    fn only_an_engines_own_reply_lists_media() {
        let l = Listed::default();
        l.started(1, ROOT.into());
        let cut = Path::new(ROOT).join("cut.toma");
        // A reply nobody asked for, one to another call, and a line from something that isn't an engine.
        l.received(1, &status(7, &[LOCAL]));
        l.sent(1, &call(7, "cut.toma"));
        l.received(1, &status(9, &[LOCAL]));
        l.received(2, &status(7, &[LOCAL]));
        assert!(!l.lists(&cut, Path::new(LOCAL)));
        l.received(1, &status(7, &[LOCAL]));
        assert!(l.lists(&cut, Path::new(LOCAL)));
        // Media linked later comes in a notice, and is asked about in its turn.
        l.received(1, &serde_json::json!({ "method": MEDIA_NOTICE, "params": { "project": "cut.toma", "added": [{ "path": OTHER }], "removed": [] } }).to_string());
        assert!(l.lists(&cut, Path::new(OTHER)));
    }

    #[test]
    fn answers_last_across_runs_for_that_project() {
        let dir = std::env::temp_dir().join(format!("tomada-outside-{}", std::process::id()));
        let (l, _, cut) = read(&[LOCAL, OTHER]);
        answer(&l, &Projects::load(Some(dir.clone())), &cut, &[LOCAL.into()], true).unwrap();
        assert_eq!(see(&l, &Projects::load(Some(dir.clone())), &cut, &[LOCAL, OTHER]).0, ["ready", "ask"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_answer_that_cannot_be_saved_holds_for_this_run_and_says_so() {
        let file = std::env::temp_dir().join(format!("tomada-outside-file-{}", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let (l, _, cut) = read(&[LOCAL]);
        // Its folder can't be made: a file is in the way.
        let p = Projects::load(Some(file.join("data")));
        assert!(answer(&l, &p, &cut, &[LOCAL.into()], true).unwrap().unwrap().contains("couldn't be saved"));
        assert_eq!(see(&l, &p, &cut, &[LOCAL]).0, ["ready"]);
        std::fs::remove_file(file).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn says_what_is_on_the_network_without_contacting_it() {
        let share = r"\\server\share\x.mp4";
        // The engine's own spelling, and slashes.
        let (l, p, cut) = read(&[r"\\?\UNC\server\share\x.mp4", r"//other/share/y.mp4", r"\\.\pipe\z.mp4", r"\\?\GLOBALROOT\Device\w.mp4"]);
        let said = states(&l, &p, &cut, &[share.into(), "//other/share/y.mp4".into(), r"\\.\pipe\z.mp4".into(), r"\\?\GLOBALROOT\Device\w.mp4".into()], |mine| {
            assert!(mine.is_empty(), "{mine:?}");
            vec![]
        });
        assert_eq!(said.iter().map(|o| (o.state, o.network)).collect::<Vec<_>>(), [("ask", true), ("ask", true), ("refused", false), ("refused", false)]);
        assert!(answer(&l, &p, &cut, &[r"\\.\pipe\z.mp4".into()], true).is_err());
        assert_eq!(place(Path::new(r"C:\a.mp4")), Place::Disk);
        assert_eq!(place(Path::new(r"C:a.mp4")), Place::Neither);
    }
}
