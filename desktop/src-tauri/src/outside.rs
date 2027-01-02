//! Media a project lists outside its own folder: nothing looks at such a file until the user has allowed it.
//!
//! The project file says where its media is, and it can come from anyone: it could name any file on this computer, or
//! `\\server\share\x.mp4`, which makes Windows contact that server at the first look. So the paths a project lists are
//! taken from the engine's own replies as they pass through here (`sidecar.rs`), never from the webview; the user's
//! answer is kept for exactly those paths (`projects.rs`); and only an allowed one is looked up and opened.

use crate::projects::{same, Projects, LOOK};
use crate::sidecar::plain;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;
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

/// A media path as a project gives it, made whole by its text alone: from the engine's folder, with `..` and `.` taken
/// out as Windows would, whatever is on the disk.
pub(crate) fn whole(root: &Path, path: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for c in root.join(plain(PathBuf::from(path))).components() {
        match c {
            Component::ParentDir => {
                // Never above the drive or the share.
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// The media in a reply or notice, whole. None: it says nothing about media.
fn whole_paths(root: &Path, media: &Value) -> Option<Vec<PathBuf>> {
    Some(media.as_array()?.iter().filter_map(|m| m["path"].as_str()).map(|p| whole(root, p)).collect())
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
            let more = whole_paths(&root, &said["params"]["added"]).unwrap_or_default();
            if let Some((_, paths)) = h.listed.iter_mut().find(|(p, _)| same(p, &project)) {
                paths.extend(more);
            }
        } else if let Some(project) = h.asked.remove(&(engine, said["id"].to_string())) {
            // A short status, an agent's as a rule, and a refusal say nothing about media: what was heard before stands.
            if said["result"]["isError"] == true {
                return;
            }
            let Some(paths) = whole_paths(&root, &said["result"]["structuredContent"]["media"]) else { return };
            h.listed.retain(|(p, _)| !same(p, &project));
            h.listed.push((project, paths));
        }
    }

    fn lists(&self, project: &Path, path: &Path) -> bool {
        self.heard().listed.iter().any(|(p, paths)| same(p, project) && paths.iter().any(|x| same(x, path)))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Place {
    Disk,
    /// Looking at it contacts another computer.
    Network,
    /// A device or some other name that isn't a file on a disk or a share.
    Neither,
}

/// Where a path leads, by its name alone: this must not look at it.
pub(crate) fn place(path: &Path) -> Place {
    // "a.mp4:other" names a stream inside a file.
    if cfg!(windows) && path.components().any(|c| matches!(c, Component::Normal(n) if n.to_string_lossy().contains(':'))) {
        return Place::Neither;
    }
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            // "//?/C:/x" and "//./pipe/x" are read as a server called "?" or ".": they are ways to name devices.
            Prefix::UNC(server, _) | Prefix::VerbatimUNC(server, _) if server == "?" || server == "." => Place::Neither,
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => Place::Network,
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) if path.has_root() => if mapped(d) { Place::Network } else { Place::Disk },
            _ => Place::Neither,
        },
        Some(Component::RootDir) if cfg!(unix) => if mounted(path) { Place::Network } else { Place::Disk },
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

/// Whether a path is on a network folder that is mounted here.
/// ponytail: asked on a Mac only; Linux has its list in /proc/self/mounts.
#[cfg(target_os = "macos")]
fn mounted(path: &Path) -> bool {
    crate::mac::on_network(path)
}
#[cfg(not(target_os = "macos"))]
fn mounted(_: &Path) -> bool {
    false
}

/// What the webview is told about one path.
#[derive(Serialize, Debug, PartialEq, Clone)]
pub struct Outside {
    /// "ask": not answered yet. "refused": the user said no. "blocked": it can't be allowed. "ready", "missing" or
    /// "looking": allowed, and what looking at it has said so far.
    state: &'static str,
    network: bool,
}

/// The state of `paths` in `project`. `open` looks at allowed files, and is given no others: None for one that hasn't
/// said yet.
fn states(listed: &Listed, projects: &Projects, project: &Path, paths: &[PathBuf], open: impl FnOnce(Vec<PathBuf>) -> Vec<Option<bool>>) -> Vec<Outside> {
    let (allowed, refused) = projects.answers(project);
    let has = |list: &[PathBuf], p: &Path| list.iter().any(|x| same(x, p));
    let mut out: Vec<Outside> = paths
        .iter()
        .map(|p| {
            let at = place(p);
            let state = if at == Place::Neither || !crate::has_media_extension(p) || !listed.lists(project, p) {
                "blocked"
            } else if has(&refused, p) {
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
        out[i].state = match there.get(n).copied().flatten() {
            Some(true) => "ready",
            Some(false) => "missing",
            None => "looking",
        };
    }
    out
}

/// Files being looked at, each as it is found. A disk that spins up or a server that is slow keeps what it has yet to
/// say from one ask to the next.
#[derive(Default)]
pub struct Looks(Arc<(Mutex<HashMap<PathBuf, Option<Result<PathBuf, ()>>>>, Condvar)>);

impl Looks {
    /// Where each file really is, None when it isn't there, for those that have answered by `until`.
    fn at(&self, files: &[PathBuf], until: Instant, look: impl Fn(&Path) -> Result<PathBuf, ()> + Send + Sync + 'static) -> Vec<Option<Option<PathBuf>>> {
        let (found, tell) = &*self.0;
        // One disk or server at a time, so one that doesn't answer holds up only its own.
        let mut by_disk: HashMap<String, Vec<PathBuf>> = HashMap::new();
        let mut now = found.lock().unwrap_or_else(|e| e.into_inner());
        for p in files.iter().filter(|p| !now.contains_key(*p)) {
            by_disk.entry(p.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).unwrap_or_default()).or_default().push(p.clone());
        }
        now.extend(by_disk.values().flatten().map(|p| (p.clone(), None)));
        let look = Arc::new(look);
        for group in by_disk.into_values() {
            let (shared, look) = (Arc::clone(&self.0), Arc::clone(&look));
            std::thread::spawn(move || {
                for p in group {
                    let real = look(&p);
                    shared.0.lock().unwrap_or_else(|e| e.into_inner()).insert(p, Some(real));
                    shared.1.notify_all();
                }
            });
        }
        while files.iter().any(|p| matches!(now.get(p), Some(None))) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            now = tell.wait_timeout(now, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        let said = files.iter().map(|p| now.get(p).cloned().flatten().map(Result::ok)).collect();
        // Kept while others are pending, so a slow share gets through them all. Once all have been said the next ask looks again.
        if !files.iter().any(|p| matches!(now.get(p), Some(None))) {
            files.iter().for_each(|p| drop(now.remove(p)));
        }
        said
    }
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
pub fn outside_media<R: Runtime>(app: AppHandle<R>, listed: State<'_, Listed>, projects: State<'_, Projects>, looks: State<'_, Looks>, project: String, paths: Vec<String>) -> Vec<Outside> {
    let paths = named(paths);
    states(&listed, &projects, Path::new(&project), &paths, |mine| {
        let found = looks.at(&mine, Instant::now() + LOOK, |p| crate::media_file(p).map_err(|_| ()));
        // As the project names it and where it really is: the webview asks with the first.
        let open = |p: &Path| app.asset_protocol_scope().allow_file(p).is_ok() && app.fs_scope().allow_file(p).is_ok();
        mine.iter().zip(found).map(|(p, real)| real.map(|real| real.is_some_and(|real| open(p) && open(&real)))).collect()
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
        let paths = named(paths.iter().map(|p| p.to_string()).collect());
        let out = states(l, p, project, &paths, |mine| {
            looked.borrow_mut().extend(mine.clone());
            vec![Some(true); mine.len()]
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
        assert_eq!(see(&l, &p, &cut, &[LOCAL, OTHER]), (vec!["ask", "blocked"], vec![]));
        // Nor pass it off as another project's, listed or allowed.
        answer(&l, &p, &cut, &[LOCAL.into()], true).unwrap();
        assert_eq!(see(&l, &p, &Path::new(ROOT).join("other.toma"), &[LOCAL]), (vec!["blocked"], vec![]));
        // An answer kept from before doesn't open a file the project has stopped listing.
        l.sent(1, &call(8, "cut.toma"));
        l.received(1, &status(8, &[]));
        assert_eq!(see(&l, &p, &cut, &[LOCAL]), (vec!["blocked"], vec![]));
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
    fn a_reply_that_lists_no_media_leaves_what_was_heard() {
        let (l, p, cut) = read(&[LOCAL]);
        answer(&l, &p, &cut, &[LOCAL.into()], true).unwrap();
        for (id, reply) in [
            // An agent's short status, a refusal, and an error of the protocol itself.
            (8, serde_json::json!({ "id": 8, "result": { "structuredContent": { "media_count": 1 } } })),
            (9, serde_json::json!({ "id": 9, "result": { "isError": true, "structuredContent": { "error": { "code": "not_found" }, "media": [] } } })),
            (10, serde_json::json!({ "id": 10, "error": { "code": -32603, "message": "no" } })),
        ] {
            l.sent(1, &call(id, "cut.toma"));
            l.received(1, &reply.to_string());
            assert_eq!(see(&l, &p, &cut, &[LOCAL]).0, ["ready"], "{id}");
        }
    }

    #[test]
    fn a_path_that_climbs_out_of_the_folder_can_be_allowed() {
        let (l, p, cut) = read(&["../x.mp4", "media/../../x.mp4", "media/in.mp4"]);
        let x = Path::new(ROOT).parent().unwrap().join("x.mp4");
        let x = x.to_str().unwrap();
        assert_eq!(see(&l, &p, &cut, &[x]), (vec!["ask"], vec![]));
        answer(&l, &p, &cut, &[x.into()], true).unwrap();
        assert_eq!(see(&l, &p, &cut, &[x]).0, ["ready"]);
    }

    #[test]
    fn says_each_file_as_it_is_found_and_the_rest_when_they_answer() {
        let looks = Looks::default();
        let files: Vec<PathBuf> = if cfg!(windows) { [r"D:\a.mp4", r"D:\slow.mp4", r"E:\b.mp4"] } else { ["/a.mp4", "/slow.mp4", "/b.mp4"] }.map(PathBuf::from).into();
        let asked = Arc::new(Mutex::new(0));
        let ask = |wait: u64| {
            let asked = Arc::clone(&asked);
            looks.at(&files, Instant::now() + std::time::Duration::from_millis(wait), move |p| {
                *asked.lock().unwrap() += 1;
                if p.ends_with("slow.mp4") {
                    std::thread::sleep(std::time::Duration::from_millis(600));
                    return Err(());
                }
                Ok(p.into())
            })
        };
        let first = ask(200);
        assert_eq!(first[0], Some(Some(files[0].clone())));
        assert_eq!(first[1], None, "still looking, not missing");
        // Asked again meanwhile, the slow one isn't started a second time; when it answers, it is said.
        let later = ask(3000);
        assert_eq!(later[1], Some(None));
        assert_eq!(*asked.lock().unwrap(), 3, "what was found meanwhile isn't looked for again");
        ask(3000);
        assert_eq!(*asked.lock().unwrap(), 6);
    }

    #[test]
    fn a_steadily_slow_share_gets_through_all_its_files() {
        let looks = Looks::default();
        let files: Vec<PathBuf> = (0..12).map(|i| PathBuf::from(format!("{}{i}.mp4", if cfg!(windows) { r"D:\slow" } else { "/slow" }))).collect();
        let left = || {
            let found = looks.at(&files, Instant::now() + std::time::Duration::from_millis(150), |p| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                Ok(p.into())
            });
            found.iter().filter(|f| f.is_none()).count()
        };
        let mut before = left();
        for _ in 0..20 {
            if before == 0 {
                return;
            }
            let now = left();
            // A machine that stands still for a moment gets none done in a round; twenty rounds are enough all the same.
            assert!(now <= before, "{now} of {before} left");
            before = now;
        }
        panic!("never all ready");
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
        assert_eq!(said.iter().map(|o| (o.state, o.network)).collect::<Vec<_>>(), [("ask", true), ("ask", true), ("blocked", false), ("blocked", false)]);
        assert!(answer(&l, &p, &cut, &[r"\\.\pipe\z.mp4".into()], true).is_err());
        // Other spellings of the same: the lowercase one is that share, the rest are no files.
        let (l, p, cut) = read(&[r"\\?\unc\server\share\a.mp4", r"\\?\GLOBALROOT\Device\Mup\server\share\b.mp4", "//?/UNC/server/share/c.mp4", r"C:\films\a\d.mp4:e.mp4"]);
        let said = see(&l, &p, &cut, &[r"\\?\unc\server\share\a.mp4", r"\\?\GLOBALROOT\Device\Mup\server\share\b.mp4", "//?/UNC/server/share/c.mp4", r"C:\films\a\d.mp4:e.mp4"]);
        assert_eq!(said, (vec!["ask", "blocked", "blocked", "blocked"], vec![]));
        assert_eq!(place(Path::new(r"C:\a.mp4")), Place::Disk);
        assert_eq!(place(Path::new(r"C:a.mp4")), Place::Neither);
    }
}
