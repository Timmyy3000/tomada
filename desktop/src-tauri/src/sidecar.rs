//! The sidecars (the tomada-mcp engine and the tomada-agent host), which the webview can't start itself. The webview asks for one by what it is for; this side checks the folder,
//! builds the arguments and the environment, and streams the child's stdout lines back over a channel. A script in
//! the webview can't pick the program, its arguments, its folder or its environment.

use serde::Serialize;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_shell::process::{CommandChild, CommandEvent};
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

/// Environment the agent host gets, read once when the app starts (never from the webview): enough for the user's
/// installed Claude and Codex to run and find their sign-in, and nothing that can point them elsewhere.
const AGENT_ENV: &[&str] = &["PATH", "SystemRoot", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "HOME", "TMPDIR"];

const STDERR_TAIL: usize = 8192;

pub struct Sidecars {
    next: Mutex<u32>,
    children: Mutex<HashMap<u32, CommandChild>>,
    agent_env: Vec<(OsString, OsString)>,
}

impl Sidecars {
    /// Call at startup: the environment is captured here, once.
    pub fn new() -> Self {
        Self { next: Mutex::new(0), children: Mutex::new(HashMap::new()), agent_env: captured(AGENT_ENV) }
    }
}

impl Sidecars {
    /// The app is closing: nothing it started outlives it.
    pub fn kill_all(&self) {
        for (_, child) in self.children.lock().unwrap().drain() {
            let _ = child.kill();
        }
    }
}

fn captured(keys: &[&str]) -> Vec<(OsString, OsString)> {
    keys.iter().filter_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()).map(|v| (OsString::from(k), v))).collect()
}

/// `\\?\C:\x` → `C:\x`, `\\?\UNC\s\x` → `\\s\x`: canonical Windows paths, in the form the sidecars take.
fn plain(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().into_owned();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p,
    }
}

/// Folders no sidecar may work in: the system's own.
fn os_folders() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = ["SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"]
        .iter()
        .filter_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from))
        .collect();
    if cfg!(unix) {
        out.extend(["/bin", "/boot", "/dev", "/etc", "/lib", "/proc", "/sbin", "/sys", "/usr", "/var", "/System", "/Library", "/Applications"].map(PathBuf::from));
    }
    out.into_iter().filter_map(|p| p.canonicalize().ok().map(plain)).collect()
}

fn home_folder() -> Option<PathBuf> {
    let k = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(k).filter(|v| !v.is_empty()).and_then(|h| PathBuf::from(h).canonicalize().ok()).map(plain)
}

/// A folder a sidecar may work in: an existing folder that is not a drive root, not the home folder or one above
/// it, and not inside a system folder. Returns its canonical form.
pub fn work_folder(dir: &Path, home: Option<&Path>, os: &[PathBuf]) -> Result<PathBuf, String> {
    let dir = plain(dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?);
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
pub fn agent_folder(project: &Path, home: Option<&Path>, os: &[PathBuf]) -> Result<PathBuf, String> {
    let is_toma = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("toma"));
    if !project.is_absolute() || !is_toma(project) {
        return Err("not a project file".into());
    }
    let file = project.canonicalize().map_err(|e| format!("{}: {e}", project.display()))?;
    if !file.is_file() || !is_toma(&file) {
        return Err("not a project file".into());
    }
    work_folder(file.parent().ok_or("not a project file")?, home, os)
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

/// Start a sidecar for `kind` on `path` and stream it to `on_event`. Returns its id for writing and stopping.
/// - "engine": tomada-mcp on the workspace folder `path` (`--root <path> --no-app`). It keeps the app's own
///   environment, as the app was started (ffmpeg, adapter and GPU settings reach it); the webview can't change that.
/// - "agent": tomada-agent on the folder of the project file `path`, with the allow-listed environment.
#[tauri::command]
pub fn sidecar_start(app: AppHandle, state: State<'_, Sidecars>, kind: String, path: String, on_event: Channel<SidecarEvent>) -> Result<u32, String> {
    let (home, os) = (home_folder(), os_folders());
    let command = match kind.as_str() {
        "engine" => {
            work_folder(Path::new(&path), home.as_deref(), &os)?;
            // The folder as the webview names it: the engine's paths must match the ones the webview builds.
            app.shell().sidecar("tomada-mcp").map_err(|e| e.to_string())?.args(["--root", path.as_str(), "--no-app"])
        }
        "agent" => {
            let folder = agent_folder(Path::new(&path), home.as_deref(), &os)?;
            app.shell()
                .sidecar("tomada-agent")
                .map_err(|e| e.to_string())?
                .args([OsString::from("--root"), folder.into_os_string()])
                .env_clear()
                .envs(state.agent_env.iter().cloned())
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
    state.children.lock().unwrap().insert(id, child);
    tauri::async_runtime::spawn(async move {
        let (mut out, mut err) = (Vec::<u8>::new(), Vec::<u8>::new());
        while let Some(event) = rx.recv().await {
            match event {
                CommandEvent::Stdout(bytes) => {
                    out.extend_from_slice(&bytes);
                    for line in take_lines(&mut out) {
                        let _ = on_event.send(SidecarEvent::Line { line });
                    }
                }
                CommandEvent::Stderr(bytes) => {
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

/// Write one line to a sidecar's stdin.
#[tauri::command]
pub fn sidecar_write(state: State<'_, Sidecars>, id: u32, line: String) -> Result<(), String> {
    if line.contains('\n') {
        return Err("a line can't contain a newline".into());
    }
    let mut children = state.children.lock().unwrap();
    let child = children.get_mut(&id).ok_or("that process has stopped")?;
    child.write(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())
}

/// Stop a sidecar and what it started. Stopping one that has ended does nothing.
#[tauri::command]
pub fn sidecar_kill(state: State<'_, Sidecars>, id: u32) -> Result<(), String> {
    let child = state.children.lock().unwrap().remove(&id);
    child.map_or(Ok(()), |c| c.kill().map_err(|e| e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(agent_folder(&work.join("cut.toma"), None, &[]).unwrap(), work);
        assert!(agent_folder(&work.join("notes.txt"), None, &[]).is_err());
        assert!(agent_folder(&work.join("missing.toma"), None, &[]).is_err());
        assert!(agent_folder(Path::new("cut.toma"), None, &[]).is_err());
        // The home folder, a folder above it, and a system folder are refused, even with a project in them.
        assert!(agent_folder(&work.join("cut.toma"), Some(&work), &[]).unwrap_err().contains("home folder"));
        assert!(agent_folder(&work.join("cut.toma"), Some(&work.join("me")), &[]).is_err());
        let system = work.parent().unwrap().to_path_buf();
        assert!(agent_folder(&work.join("cut.toma"), None, &[system]).unwrap_err().contains("system folder"));
        std::fs::remove_dir_all(&work).unwrap();
    }

    #[test]
    fn a_drive_is_never_a_work_folder() {
        let root = temp("drive").ancestors().last().unwrap().to_path_buf();
        assert!(work_folder(&root, None, &[]).unwrap_err().contains("whole drive"));
    }

    #[test]
    fn the_real_system_and_home_folders_are_refused() {
        let os = os_folders();
        if let Some(system) = os.first() {
            assert!(work_folder(system, home_folder().as_deref(), &os).is_err());
        }
        if let Some(home) = home_folder() {
            assert!(work_folder(&home, Some(&home), &os).is_err());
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
