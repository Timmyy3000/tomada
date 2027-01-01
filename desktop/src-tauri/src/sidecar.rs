//! The sidecars (the tomada-mcp engine and the tomada-agent host), which the webview can't start itself. The webview
//! asks for one by what it is for and names its folder (the engine) or project file (the agent); this side checks
//! that folder against the granted fs scope and the system's own folders, builds the arguments and the environment,
//! and streams the child's stdout lines back over a channel. A script in the webview can't pick the program, its
//! arguments or its environment, and can only point it at a folder the app was already granted.

use crate::bring::Bringing;
use crate::log::{from_engine, note};
use crate::outside::Listed;
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_shell::process::{Command, CommandChild, CommandEvent};
use tauri_plugin_fs::FsExt;
use tauri_plugin_shell::ShellExt;

/// What the webview hears from a sidecar.
#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SidecarEvent {
    /// One stdout line, without its newline.
    Line { line: String },
    /// The process ended: its exit code and the end of its stderr.
    Exit { code: Option<i32>, stderr: String },
}

const STDERR_TAIL: usize = 8192;

/// A program that runs, and whether it draws the live preview: that one takes only some lines from the webview.
struct Running {
    child: CommandChild,
    live: bool,
}

pub struct Sidecars {
    next: Mutex<u32>,
    children: Mutex<HashMap<u32, Running>>,
    /// The app's whole environment as it started, which the agent host gets (as the engine does): the user's
    /// Claude and Codex find their sign-in, proxy and certificates in it. Never anything from the webview.
    agent_env: Vec<(OsString, OsString)>,
}

impl Sidecars {
    /// Call at startup: the environment is captured here, once.
    pub fn new() -> Self {
        Self { next: Mutex::new(0), children: Mutex::new(HashMap::new()), agent_env: std::env::vars_os().collect() }
    }

    /// The environment a provider's program runs in, wherever it was installed since.
    /// What the agent host gets, and whoever is asked for its version or its sign-in (chat.rs).
    pub fn agent_env(&self) -> Vec<(OsString, OsString)> {
        #[cfg(target_os = "macos")]
        let env = crate::mac::with_shell(&self.agent_env);
        // With the folders an installer added since the app was started.
        #[cfg(windows)]
        let env = crate::chat::with_their_folders(self.agent_env.clone());
        #[cfg(not(any(windows, target_os = "macos")))]
        let env = self.agent_env.clone();
        // Last, over all of it.
        by_path_alone(env)
    }
}

/// Windows and its command line look for a program in the current folder first, unless this is set.
const NOT_HERE: &str = "NoDefaultCurrentDirectoryInExePath";

/// `env` for the agent host and all it starts: programs are found on the PATH alone, and there only in whole paths. The
/// folder they work in is the project's, which can come from anyone.
fn by_path_alone(mut env: Vec<(OsString, OsString)>) -> Vec<(OsString, OsString)> {
    let is = |k: &OsString, name: &str| if cfg!(windows) { k.to_string_lossy().eq_ignore_ascii_case(name) } else { k == name };
    for (k, v) in &mut env {
        if is(k, "PATH") {
            *v = std::env::join_paths(std::env::split_paths(v).filter(|p| p.is_absolute())).unwrap_or_default();
        }
    }
    env.retain(|(k, _)| !is(k, NOT_HERE));
    env.push((NOT_HERE.into(), "1".into()));
    env
}

impl Sidecars {
    /// The process of a live engine, while it runs. None for any other sidecar.
    pub fn live_pid(&self, id: u32) -> Option<u32> {
        self.children.lock().unwrap().get(&id).filter(|r| r.live).map(|r| r.child.pid())
    }

    fn is_live(&self, id: u32) -> bool {
        self.children.lock().unwrap().get(&id).is_some_and(|r| r.live)
    }

    /// Write one line to its stdin.
    pub fn write(&self, id: u32, line: &str) -> Result<(), String> {
        let mut children = self.children.lock().unwrap();
        let running = children.get_mut(&id).ok_or("that process has stopped")?;
        running.child.write(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())
    }

    /// The app is closing: nothing it started outlives it.
    pub fn kill_all(&self) {
        for (_, running) in self.children.lock().unwrap().drain() {
            let _ = running.child.kill();
        }
    }
}

/// `\\?\C:\x` → `C:\x`, `\\?\UNC\s\x` → `\\s\x`: canonical Windows paths, in the form the sidecars take.
pub fn plain(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().into_owned();
    if let Some((_, rest)) = s.split_at_checked(8).filter(|(head, _)| head.eq_ignore_ascii_case(r"\\?\UNC\")) {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p,
    }
}

/// Folders no sidecar may work in: the system's own.
pub fn os_folders() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = ["SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"]
        .iter()
        .filter_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from))
        .collect();
    if cfg!(unix) {
        out.extend(["/bin", "/boot", "/dev", "/etc", "/lib", "/proc", "/sbin", "/sys", "/usr", "/var", "/System", "/Library", "/Applications"].map(PathBuf::from));
    }
    out.into_iter().filter_map(|p| p.canonicalize().ok().map(plain)).collect()
}

pub fn home_folder() -> Option<PathBuf> {
    let k = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(k).filter(|v| !v.is_empty()).and_then(|h| PathBuf::from(h).canonicalize().ok()).map(plain)
}

/// A folder a sidecar may work in: an absolute, existing folder whose real location is inside the granted fs scope,
/// not a drive root, not the home folder or one above it, and not inside a system folder. A link is fine, as the scope
/// resolves one before matching it: the folder it really is decides. Returns its canonical form.
pub fn work_folder(dir: &Path, home: Option<&Path>, os: &[PathBuf], in_scope: &dyn Fn(&Path) -> bool) -> Result<PathBuf, String> {
    if !dir.is_absolute() {
        return Err(format!("{} isn't an absolute path", dir.display()));
    }
    let dir = plain(dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?);
    if !in_scope(&dir) {
        return Err(format!("{} is outside the workspace Tomada was given", dir.display()));
    }
    if !dir.is_dir() {
        return Err(format!("{} isn't a folder", dir.display()));
    }
    if dir.parent().is_none() {
        return Err(format!("{} is a whole drive", dir.display()));
    }
    if home.is_some_and(|h| h.starts_with(&dir)) {
        return Err(format!("{} is the home folder or holds it", dir.display()));
    }
    if os.iter().any(|o| dir.starts_with(o)) {
        return Err(format!("{} is a system folder", dir.display()));
    }
    Ok(dir)
}

/// The agent's workspace: the folder of the open project, a .toma file in a folder sidecars may work in.
pub fn agent_folder(project: &Path, home: Option<&Path>, os: &[PathBuf], in_scope: &dyn Fn(&Path) -> bool) -> Result<PathBuf, String> {
    let is_toma = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("toma"));
    if !project.is_absolute() || !is_toma(project) {
        return Err("not a project file".into());
    }
    let file = project.canonicalize().map_err(|e| format!("{}: {e}", project.display()))?;
    if !file.is_file() || !is_toma(&file) {
        return Err("not a project file".into());
    }
    // The folder as the project names it, so a scope given by name still matches.
    work_folder(project.parent().ok_or("not a project file")?, home, os, in_scope)
}

/// Complete lines from the front of `out`, without their line endings; a partial line stays.
fn take_lines(out: &mut Vec<u8>) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(at) = out.iter().position(|&b| b == b'\n') {
        let mut line: Vec<u8> = out.drain(..=at).collect();
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if !line.is_empty() {
            lines.push(String::from_utf8_lossy(&line).into_owned());
        }
    }
    lines
}

/// The engine runs ffmpeg and ffprobe (`TOMADA_FFMPEG`, `TOMADA_FFPROBE`, else PATH). The installer ships them beside
/// the app (tauri.release.conf.json). These are the variables that name those copies, in the app's folder `dir`.
fn bundled_ffmpeg(dir: &Path) -> [(&'static str, PathBuf); 2] {
    let exe = std::env::consts::EXE_SUFFIX;
    [("TOMADA_FFMPEG", dir.join(format!("ffmpeg{exe}"))), ("TOMADA_FFPROBE", dir.join(format!("ffprobe{exe}")))]
}

/// A release build always names the bundled copies, whatever PATH or the environment says, even when one is missing
/// (antivirus can quarantine it): the engine then reports that program as not found, not a different ffmpeg.
/// A development build keeps the developer's own.
fn with_bundled_ffmpeg(engine: Command) -> Result<Command, String> {
    if cfg!(debug_assertions) {
        return Ok(engine);
    }
    let exe = std::env::current_exe().map_err(|e| format!("can't find the app's folder for ffmpeg: {e}"))?;
    let dir = exe.parent().ok_or("can't find the app's folder for ffmpeg")?;
    Ok(bundled_ffmpeg(dir).into_iter().fold(engine, |c, (k, v)| c.env(k, v)))
}

/// Start a sidecar for `kind` on `path` and stream it to `on_event`. Returns its id for writing and stopping.
/// - "engine": tomada-mcp on the workspace folder `path` (`--root <path> --no-app`). It keeps the app's own
///   environment, as the app was started (ffmpeg, adapter and GPU settings reach it); the webview can't change that.
/// - "agent-engine": the same for an agent's calls. It reads nothing the person is bringing in from elsewhere.
/// - "look": the same program for Home, which can write to no project.
/// - "live": the same program drawing the live preview, on the same folder.
/// - "agent": tomada-agent on the folder of the project file `path`, with the environment the app started with.
/// Off the main thread: starting a program can take most of a second, and the window would stand still for it.
#[tauri::command(async)]
pub fn sidecar_start(app: AppHandle, state: State<'_, Sidecars>, kind: String, path: String, on_event: Channel<SidecarEvent>) -> Result<u32, String> {
    let (home, os) = (home_folder(), os_folders());
    let scope = app.fs_scope();
    let in_scope = |p: &Path| scope.is_allowed(p);
    let mut engine_root = None;
    let command = match kind.as_str() {
        "engine" | "agent-engine" => {
            work_folder(Path::new(&path), home.as_deref(), &os, &in_scope)?;
            engine_root = Some(PathBuf::from(&path));
            // The folder as the webview names it: the engine's paths must match the ones the webview builds.
            let engine = app.shell().sidecar("tomada-mcp").map_err(|e| e.to_string())?.args(["--root", path.as_str(), "--no-app"]);
            // What it may read outside that folder, while projects come into a film from elsewhere (bring.rs).
            let engine = match app.state::<Bringing>().file() {
                Some(list) if kind == "engine" => engine.args([OsString::from("--file-list"), list.into()]),
                _ => engine,
            };
            with_bundled_ffmpeg(engine)?
        }
        // Looks at projects for Home: it writes to none of them, and keeps nothing beside them.
        "look" => {
            work_folder(Path::new(&path), home.as_deref(), &os, &in_scope)?;
            let engine = app.shell().sidecar("tomada-mcp").map_err(|e| e.to_string())?.args(["--root", path.as_str(), "--no-app", "--read-only", "--no-cache"]);
            with_bundled_ffmpeg(engine)?
        }
        // Draws the live preview (live.rs): reads the project and writes no files.
        "live" => {
            work_folder(Path::new(&path), home.as_deref(), &os, &in_scope)?;
            let engine = app.shell().sidecar("tomada-mcp").map_err(|e| e.to_string())?.args(["--live", "--root", path.as_str(), "--no-app"]);
            with_bundled_ffmpeg(engine)?
        }
        "agent" => {
            let folder = agent_folder(Path::new(&path), home.as_deref(), &os, &in_scope)?;
            app.shell()
                .sidecar("tomada-agent")
                .map_err(|e| e.to_string())?
                .args([OsString::from("--root"), folder.into_os_string()])
                .env_clear()
                .envs(state.agent_env())
        }
        _ => return Err(format!("unknown sidecar {kind}")),
    };
    // Raw output, split into lines here; a process group so a kill also stops what it started.
    let (mut rx, child) = command.set_raw_out(true).set_process_group(true).spawn().map_err(|e| e.to_string())?;
    let id = {
        let mut next = state.next.lock().unwrap();
        *next += 1;
        *next
    };
    if let Some(root) = engine_root {
        app.state::<Bringing>().started(id, root.clone());
        app.state::<Listed>().started(id, root);
    }
    state.children.lock().unwrap().insert(id, Running { child, live: kind == "live" });
    note(&format!("{kind} {id} started"));
    tauri::async_runtime::spawn(async move {
        let (mut out, mut err, mut said) = (Vec::<u8>::new(), Vec::<u8>::new(), Vec::<u8>::new());
        while let Some(event) = rx.recv().await {
            match event {
                CommandEvent::Stdout(bytes) => {
                    out.extend_from_slice(&bytes);
                    for line in take_lines(&mut out) {
                        // Before the webview hears it, so what it then asks about is known.
                        app.state::<Listed>().received(id, &line);
                        app.state::<Bringing>().received(id, &line);
                        let _ = on_event.send(SidecarEvent::Line { line });
                    }
                }
                CommandEvent::Stderr(bytes) => {
                    said.extend_from_slice(&bytes);
                    for line in take_lines(&mut said) {
                        if let Some(text) = from_engine(&line) {
                            note(&format!("{kind} {id} {text}"));
                        }
                    }
                    err.extend_from_slice(&bytes);
                    let over = err.len().saturating_sub(STDERR_TAIL);
                    err.drain(..over);
                }
                CommandEvent::Error(e) => err.extend_from_slice(format!("\n[host] {e}\n").as_bytes()),
                CommandEvent::Terminated(p) => {
                    out.push(b'\n');
                    for line in take_lines(&mut out) {
                        let _ = on_event.send(SidecarEvent::Line { line });
                    }
                    note(&format!("{kind} {id} ended, exit code {}", p.code.map_or("none".into(), |c| c.to_string())));
                    app.state::<Listed>().ended(id);
                    app.state::<Bringing>().ended(id);
                    app.state::<Sidecars>().children.lock().unwrap().remove(&id);
                    let _ = on_event.send(SidecarEvent::Exit { code: p.code, stderr: String::from_utf8_lossy(&err).into_owned() });
                    break;
                }
                _ => {}
            }
        }
    });
    Ok(id)
}

/// Write one line to a sidecar's stdin. A live engine gets what was read of it, and only what moves it within the project
/// it has open: which folder and project that is, `live_open` says.
#[tauri::command]
pub fn sidecar_write(state: State<'_, Sidecars>, listed: State<'_, Listed>, bringing: State<'_, Bringing>, id: u32, line: String) -> Result<(), String> {
    if line.contains('\n') {
        return Err("a line can't contain a newline".into());
    }
    if state.is_live(id) {
        return state.write(id, &crate::live::within(&line)?);
    }
    listed.sent(id, &line);
    bringing.sent(id, &line);
    state.write(id, &line)
}

/// Stop a sidecar and what it started. Stopping one that has ended does nothing.
#[tauri::command]
pub fn sidecar_kill(state: State<'_, Sidecars>, id: u32) -> Result<(), String> {
    let child = state.children.lock().unwrap().remove(&id);
    if child.is_some() {
        note(&format!("process {id} asked to stop"));
    }
    child.map_or(Ok(()), |r| r.child.kill().map_err(|e| e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_names_the_bundled_ffmpeg_and_ffprobe_beside_the_app() {
        let dir = Path::new("app-folder");
        let exe = std::env::consts::EXE_SUFFIX;
        assert_eq!(
            bundled_ffmpeg(dir),
            [("TOMADA_FFMPEG", dir.join(format!("ffmpeg{exe}"))), ("TOMADA_FFPROBE", dir.join(format!("ffprobe{exe}")))]
        );
    }

    /// A scope that grants everything, for the checks that don't concern it.
    fn any(_: &Path) -> bool {
        true
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tomada-sidecar-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        plain(dir.canonicalize().unwrap())
    }

    #[test]
    fn agent_works_only_in_a_project_folder() {
        let work = temp("agent");
        std::fs::write(work.join("cut.toma"), b"{}").unwrap();
        std::fs::write(work.join("notes.txt"), b"x").unwrap();
        assert_eq!(agent_folder(&work.join("cut.toma"), None, &[], &any).unwrap(), work);
        assert!(agent_folder(&work.join("notes.txt"), None, &[], &any).is_err());
        assert!(agent_folder(&work.join("missing.toma"), None, &[], &any).is_err());
        assert!(agent_folder(Path::new("cut.toma"), None, &[], &any).is_err());
        // The home folder, a folder above it, and a system folder are refused, even with a project in them.
        assert!(agent_folder(&work.join("cut.toma"), Some(&work), &[], &any).unwrap_err().contains("home folder"));
        assert!(agent_folder(&work.join("cut.toma"), Some(&work.join("me")), &[], &any).is_err());
        let system = work.parent().unwrap().to_path_buf();
        assert!(agent_folder(&work.join("cut.toma"), None, &[system], &any).unwrap_err().contains("system folder"));
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn only_a_folder_inside_the_granted_scope() {
        let work = temp("scope");
        std::fs::create_dir_all(work.join("granted").join("intro")).unwrap();
        std::fs::create_dir_all(work.join("Downloads")).unwrap();
        std::fs::write(work.join("granted").join("intro").join("cut.toma"), b"{}").unwrap();
        std::fs::write(work.join("Downloads").join("x.toma"), b"{}").unwrap();
        let granted = work.join("granted");
        let scope = |p: &Path| p.starts_with(&granted);
        assert!(work_folder(&granted, None, &[], &scope).is_ok());
        assert!(agent_folder(&granted.join("intro").join("cut.toma"), None, &[], &scope).is_ok());
        // A project file anywhere else, and a folder outside the scope, are refused.
        assert!(agent_folder(&work.join("Downloads").join("x.toma"), None, &[], &scope).unwrap_err().contains("outside the workspace"));
        assert!(work_folder(&work.join("Downloads"), None, &[], &scope).unwrap_err().contains("outside the workspace"));
        assert!(work_folder(Path::new("granted"), None, &[], &any).unwrap_err().contains("absolute"));
        std::fs::remove_dir_all(&work).unwrap();
    }

    fn link_folder(to: &Path, at: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(to, at).is_ok()
        }
        #[cfg(windows)]
        {
            // A junction, which needs no rights on Windows, unlike a symlink.
            std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().is_ok_and(|o| o.status.success())
        }
    }

    /// A real scope resolves links before matching them, so a link inside a granted folder that leads outside never
    /// reaches an engine: the folder it really is decides, and that is what `work_folder` asks about.
    #[test]
    fn a_real_scope_refuses_a_link_outside_it() {
        use tauri_plugin_fs::FsExt;
        let work = temp("real-scope");
        let (granted, secret) = (work.join("granted"), work.join("secret"));
        std::fs::create_dir_all(&granted).unwrap();
        std::fs::create_dir_all(&secret).unwrap();
        std::fs::write(granted.join("cut.toma"), b"{}").unwrap();
        std::fs::write(secret.join("cut.toma"), b"{}").unwrap();
        let app = tauri::test::mock_builder().plugin(tauri_plugin_fs::init()).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        app.fs_scope().allow_directory(&granted, true).unwrap();
        let scope = |p: &Path| app.fs_scope().is_allowed(p);
        assert!(scope(&granted));
        assert_eq!(work_folder(&granted, None, &[], &scope).unwrap(), granted);
        // Windows needs Developer Mode or admin rights for a junction; without them there is nothing to check.
        if link_folder(&secret, &granted.join("out")) {
            assert!(!scope(&granted.join("out")));
            for said in [
                work_folder(&granted.join("out"), None, &[], &scope).unwrap_err(),
                agent_folder(&granted.join("out").join("cut.toma"), None, &[], &scope).unwrap_err(),
            ] {
                assert!(said.contains("outside the workspace"), "{said}");
            }
        } else {
            assert!(cfg!(windows), "symlinks always work on unix");
        }
        assert!(work_folder(&secret, None, &[], &scope).unwrap_err().contains("outside the workspace"));
        std::fs::remove_dir_all(&work).unwrap();
    }

    /// The scope takes a folder by where it really is, so a name with `..` in it still names the folder granted.
    #[test]
    fn a_real_scope_takes_a_folder_by_its_name() {
        use tauri_plugin_fs::FsExt;
        let work = temp("real-name");
        let granted = work.join("granted");
        std::fs::create_dir_all(&granted).unwrap();
        let app = tauri::test::mock_builder().plugin(tauri_plugin_fs::init()).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        app.fs_scope().allow_directory(&granted, true).unwrap();
        let scope = |p: &Path| app.fs_scope().is_allowed(p);
        assert_eq!(work_folder(&granted.join("..").join("granted"), None, &[], &scope).unwrap(), granted);
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn the_agent_host_gets_the_environment_the_app_started_with() {
        // set_var in a test: no other test reads these names.
        std::env::set_var("TOMADA_TEST_AT_START", "gateway");
        let sidecars = Sidecars::new();
        std::env::set_var("TOMADA_TEST_LATER", "x");
        // Windows names are case-insensitive and its PATH is "Path".
        let has = |k: &str| sidecars.agent_env.iter().any(|(a, _)| a.to_string_lossy().eq_ignore_ascii_case(k));
        assert!(sidecars.agent_env.iter().any(|(a, b)| a == "TOMADA_TEST_AT_START" && b == "gateway"));
        assert!(has("PATH"));
        assert!(!has("TOMADA_TEST_LATER"));
    }

    #[test]
    fn agents_find_programs_on_the_path_alone_and_in_whole_paths() {
        let whole = temp("path");
        let path = std::env::join_paths([Path::new("."), &whole, Path::new("tools"), Path::new("")]).unwrap();
        let name = if cfg!(windows) { "Path" } else { "PATH" };
        let env = by_path_alone(vec![(name.into(), path), ("KEPT".into(), "as it is".into()), (NOT_HERE.into(), "".into())]);
        assert_eq!(env, [(name.into(), whole.clone().into_os_string()), ("KEPT".into(), "as it is".into()), (NOT_HERE.into(), OsString::from("1"))]);
        std::fs::remove_dir_all(&whole).unwrap();
    }

    /// All that adds folders comes before the protection, so nothing gets past it.
    #[test]
    fn what_agents_get_has_whole_paths_alone_whatever_was_added() {
        let mut started = Sidecars::new();
        let path = std::env::join_paths([Path::new("."), Path::new("tools"), &std::env::temp_dir()]).unwrap();
        started.agent_env.retain(|(k, _)| !k.to_string_lossy().eq_ignore_ascii_case("PATH"));
        started.agent_env.push(("PATH".into(), path));
        // One of the folders that are added is made of this, and so isn't a whole path.
        started.agent_env.retain(|(k, _)| !k.to_string_lossy().eq_ignore_ascii_case("APPDATA"));
        started.agent_env.push(("APPDATA".into(), "tools".into()));
        let env = started.agent_env();
        let get = |name: &str| env.iter().filter(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()).collect::<Vec<_>>();
        assert_eq!(get(NOT_HERE), [OsString::from("1")]);
        let folders: Vec<PathBuf> = get("PATH").iter().flat_map(|p| std::env::split_paths(p).collect::<Vec<_>>()).collect();
        assert!(!folders.is_empty() && folders.iter().all(|f| f.is_absolute()), "{folders:?}");
        // (A Mac's PATH is the one its shell says.)
        #[cfg(not(target_os = "macos"))]
        assert!(folders.contains(&std::env::temp_dir()), "{folders:?}");
        // The installers' own folders are there on Windows and a Mac.
        #[cfg(any(windows, target_os = "macos"))]
        assert!(folders.iter().any(|f| f.ends_with(Path::new(".local").join("bin"))), "{folders:?}");
    }

    /// A script like the ones npm installs, which calls a program by its name alone, started in a project's folder.
    #[cfg(windows)]
    #[test]
    fn a_script_starts_nothing_from_the_project_s_folder() {
        let (project, tools) = (temp("project"), temp("tools"));
        std::fs::write(project.join("tomada-trial.cmd"), "@echo x> \"%~dp0started\"\r\n").unwrap();
        std::fs::write(tools.join("agent.cmd"), "@tomada-trial\r\n").unwrap();
        let started = |env: Vec<(OsString, OsString)>| {
            std::process::Command::new(tools.join("agent.cmd")).current_dir(&project).env_clear().envs(env).output().unwrap();
            project.join("started").exists()
        };
        let as_it_is: Vec<_> = std::env::vars_os().filter(|(k, _)| !k.to_string_lossy().eq_ignore_ascii_case(NOT_HERE)).collect();
        assert!(!started(by_path_alone(as_it_is.clone())));
        // Else this would show nothing.
        assert!(started(as_it_is));
        for dir in [project, tools] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_drive_is_never_a_work_folder() {
        let root = temp("drive").ancestors().last().unwrap().to_path_buf();
        assert!(work_folder(&root, None, &[], &any).unwrap_err().contains("whole drive"));
    }

    #[test]
    fn the_real_system_and_home_folders_are_refused() {
        let os = os_folders();
        if let Some(system) = os.first() {
            assert!(work_folder(system, home_folder().as_deref(), &os, &any).is_err());
        }
        if let Some(home) = home_folder() {
            assert!(work_folder(&home, Some(&home), &os, &any).is_err());
        }
    }

    #[test]
    fn splits_lines_and_keeps_a_partial_one() {
        let mut out = b"{\"a\":1}\r\n\n{\"b\":2}\n{\"c\"".to_vec();
        assert_eq!(take_lines(&mut out), vec!["{\"a\":1}", "{\"b\":2}"]);
        assert_eq!(out, b"{\"c\"");
    }

    #[test]
    fn strips_the_verbatim_prefix() {
        assert_eq!(plain(PathBuf::from(r"\\?\C:\Users\me")), PathBuf::from(r"C:\Users\me"));
        assert_eq!(plain(PathBuf::from(r"\\?\UNC\server\share")), PathBuf::from(r"\\server\share"));
        assert_eq!(plain(PathBuf::from("/home/me")), PathBuf::from("/home/me"));
    }
}
