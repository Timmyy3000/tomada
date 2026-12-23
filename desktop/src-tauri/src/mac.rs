//! What only a Mac needs, in one place: its menu bar, the project Finder hands over, the environment of the user's
//! shell, and what the system says of its disks.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::menu::{Menu, MenuEvent, MenuItem, SubmenuBuilder};
use tauri::{AppHandle, Manager, Wry};

/// The menu bar. What the page does itself has the page's own keys; the rest is the system's.
pub fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, text: &str, keys: &str| MenuItem::with_id(app, id, text, true, Some(keys));
    let name = app.package_info().name.clone();
    let own = SubmenuBuilder::new(app, &name)
        .about(None)
        .separator()
        .item(&item("settings", "Settings…", "Cmd+,")?)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        // Not the system's own Quit: that ends the app without asking the page to save what is typed.
        .item(&item("quit", &format!("Quit {name}"), "Cmd+Q")?)
        .build()?;
    let file = SubmenuBuilder::new(app, "File")
        .item(&item("new", "New Project", "Cmd+N")?)
        .item(&item("open", "Open Project…", "Cmd+O")?)
        .separator()
        .close_window()
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .item(&item("undo", "Undo", "Cmd+Z")?)
        .item(&item("redo", "Redo", "Cmd+Shift+Z")?)
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let window = SubmenuBuilder::new(app, "Window").minimize().maximize().separator().fullscreen().build()?;
    Menu::with_items(app, &[&own, &file, &edit, &window])
}

/// The page hears a key first, and a menu item only when the page left the key alone. So each item does what its key does
/// in the page: Undo and Redo the writing in a text field, else the edit.
pub fn chosen(app: &AppHandle, event: MenuEvent) {
    let Some(window) = app.get_webview_window("main") else { return };
    let (key, shift, typing) = match event.id().as_ref() {
        "quit" => {
            let _ = window.close();
            return;
        }
        "settings" => (",", false, ""),
        "new" => ("n", false, ""),
        "open" => ("o", false, ""),
        "undo" => ("z", false, "undo"),
        "redo" => ("z", true, "redo"),
        _ => return,
    };
    let _ = window.eval(format!(
        "(() => {{
            const at = document.activeElement;
            if ('{typing}' && at && (at.isContentEditable || /^(INPUT|TEXTAREA)$/.test(at.tagName))) return document.execCommand('{typing}');
            document.body.dispatchEvent(new KeyboardEvent('keydown', {{ key: '{key}', metaKey: true, shiftKey: {shift}, bubbles: true, cancelable: true }}));
        }})()"
    ));
}

/// A project Finder asked for before the app was set up.
static EARLY: Mutex<Option<String>> = Mutex::new(None);

/// Finder opened files with the app: by a double click, on its icon, or with `open`.
pub fn opened(app: &AppHandle, urls: &[tauri::Url]) {
    let Some(path) = urls.iter().filter_map(|u| u.to_file_path().ok()).find_map(|p| p.to_str().map(str::to_owned)) else { return };
    if app.try_state::<crate::projects::Projects>().is_none() {
        *EARLY.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    // As a program started with it: the first word is the program's own name.
    crate::projects::opened_from_system(app, &[String::new(), path], None);
}

/// Call once the projects are there.
pub fn opened_early(app: &AppHandle) {
    let early = EARLY.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(path) = early {
        crate::projects::opened_from_system(app, &[String::new(), path], None);
    }
}

type Env = Vec<(OsString, OsString)>;

/// How long the user's shell may take to start.
const SHELL_TIME: Duration = Duration::from_secs(5);
const BEGINS: &[u8] = b"TOMADA-ENVIRONMENT-BEGINS\n";

/// The app's environment as a terminal would have it. An app that Finder starts gets a bare one: no Homebrew, no npm, no
/// `~/.local/bin`, so neither Claude nor Codex would be found, nor a gateway or certificate set for them in a profile.
/// So the user's own shell is asked, once. Whatever comes of it, the usual folders are on PATH afterwards.
pub fn with_shell(own: &[(OsString, OsString)]) -> Env {
    static WHOLE: OnceLock<Env> = OnceLock::new();
    WHOLE
        .get_or_init(|| {
            let has = |k: &str| own.iter().any(|(name, _)| name == k);
            // Started from a terminal: it is whole already.
            let said = if has("TERM") { None } else { ask_shell() };
            if said.is_none() && !has("TERM") {
                crate::log::note("the shell didn't say its environment");
            }
            with_usual_folders(over(own, said.unwrap_or_default()))
        })
        .clone()
}

fn ask_shell() -> Option<Env> {
    let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
    // Interactive and a login shell: people set PATH in either's file.
    let mut child = Command::new(shell)
        .args(["-i", "-l", "-c", "echo TOMADA-ENVIRONMENT-BEGINS; exec /usr/bin/env -0"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = out.read_to_end(&mut said);
        let _ = done.send(said);
    });
    let said = wait.recv_timeout(SHELL_TIME).ok();
    let _ = child.kill();
    let _ = child.wait();
    read(&said?)
}

/// What `env -0` wrote after the mark; a profile can print words of its own before it.
fn read(said: &[u8]) -> Option<Env> {
    let from = said.windows(BEGINS.len()).position(|w| w == BEGINS)? + BEGINS.len();
    let env: Env = said[from..]
        .split(|b| *b == 0)
        .filter_map(|pair| {
            let at = pair.iter().position(|b| *b == b'=').filter(|at| *at > 0)?;
            Some((OsString::from_vec(pair[..at].to_vec()), OsString::from_vec(pair[at + 1..].to_vec())))
        })
        // The shell's own state.
        .filter(|(name, _)| !["_", "SHLVL", "PWD", "OLDPWD"].iter().any(|own| name == own))
        .collect();
    (!env.is_empty()).then_some(env)
}

/// `more` over `own`.
fn over(own: &[(OsString, OsString)], more: Env) -> Env {
    own.iter().filter(|(name, _)| !more.iter().any(|(m, _)| m == name)).cloned().chain(more.iter().cloned()).collect()
}

/// Where Homebrew and the installers of Claude Code and Codex put programs, after everything PATH has.
fn with_usual_folders(mut env: Env) -> Env {
    let home = env.iter().find(|(name, _)| name == "HOME").map(|(_, home)| Path::new(home).join(".local/bin"));
    let usual = home.into_iter().chain(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    let path = env.iter().find(|(name, _)| name == "PATH").map(|(_, p)| p.clone()).unwrap_or_default();
    let mut folders: Vec<_> = std::env::split_paths(&path).filter(|p| !p.as_os_str().is_empty()).collect();
    for folder in usual {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    if let Ok(path) = std::env::join_paths(folders) {
        env.retain(|(name, _)| name != "PATH");
        env.push(("PATH".into(), path));
    }
    env
}

/// Whether a path lies on another computer: by the system's own list of its disks, without looking at any of them.
pub fn on_network(path: &Path) -> bool {
    let size = std::mem::size_of::<libc::statfs>();
    // SAFETY: with no room given, the call only counts.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) }.max(0) as usize + 8;
    let mut mounts: Vec<libc::statfs> = Vec::with_capacity(count);
    // SAFETY: there is room for `count` of them, and the call says how many it wrote.
    unsafe {
        let wrote = libc::getfsstat(mounts.as_mut_ptr(), (count * size) as libc::c_int, libc::MNT_NOWAIT);
        mounts.set_len((wrote.max(0) as usize).min(count));
    }
    // Names here are the same in capitals or not.
    let lower = |p: &OsStr| p.as_bytes().to_ascii_lowercase();
    let path = lower(path.as_os_str());
    mounts
        .iter()
        .map(|m| {
            // SAFETY: the system ends the name with a zero, within the array.
            let name = unsafe { CStr::from_ptr(m.f_mntonname.as_ptr()) };
            (lower(OsStr::from_bytes(name.to_bytes())), m.f_flags & libc::MNT_LOCAL as u32 != 0)
        })
        .filter(|(at, _)| Path::new(OsStr::from_bytes(&path)).starts_with(OsStr::from_bytes(at)))
        .max_by_key(|(at, _)| at.len())
        .is_some_and(|(_, local)| !local)
}

/// Free bytes for this user on the disk that holds `dir`.
pub fn free_space(dir: &Path) -> Result<u64, String> {
    let name = CString::new(dir.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: plain numbers, for which zero is a value; `name` ends with a zero and outlives the call.
    let mut said: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(name.as_ptr(), &mut said) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(said.f_bavail as u64 * said.f_frsize as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs.iter().map(|(k, v)| (k.into(), v.into())).collect()
    }

    #[test]
    fn reads_the_shells_environment_after_what_a_profile_prints() {
        let said = b"Welcome!\nTOMADA-ENVIRONMENT-BEGINS\nPATH=/opt/homebrew/bin:/usr/bin\0KEY=a=b\nc\0SHLVL=2\0_=/usr/bin/env\0";
        assert_eq!(read(said).unwrap(), env(&[("PATH", "/opt/homebrew/bin:/usr/bin"), ("KEY", "a=b\nc")]));
        assert!(read(b"no such command").is_none());
    }

    #[test]
    fn the_shell_wins_and_the_usual_folders_come_last() {
        let whole = with_usual_folders(over(&env(&[("PATH", "/usr/bin"), ("HOME", "/Users/me"), ("KEPT", "1")]), env(&[("PATH", "/usr/local/bin:/usr/bin")])));
        let get = |k: &str| whole.iter().filter(|(name, _)| name == k).map(|(_, v)| v.to_str().unwrap()).collect::<Vec<_>>();
        assert_eq!(get("PATH"), ["/usr/local/bin:/usr/bin:/Users/me/.local/bin:/opt/homebrew/bin"]);
        assert_eq!(get("KEPT"), ["1"]);
    }

    #[test]
    fn asks_the_real_shell() {
        let said = ask_shell().expect("a shell that says its environment");
        assert!(said.iter().any(|(name, _)| name == "PATH"));
    }

    #[test]
    fn this_computers_own_disk_is_local_and_has_room() {
        assert!(!on_network(Path::new("/")));
        assert!(!on_network(&std::env::temp_dir()));
        assert!(!on_network(Path::new("/Volumes/no such disk/a.mp4")));
        assert!(free_space(&std::env::temp_dir()).unwrap() > 0);
        assert!(free_space(Path::new("/no such folder here")).is_err());
    }
}
