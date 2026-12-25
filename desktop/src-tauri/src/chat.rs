//! What the chat needs on this computer: Claude Code or Codex, installed by the person and signed in with their own
//! account. The page hears two yes-or-nos of it. Signing in is asked of the program itself, by its own status command, and
//! only its exit code is read: what it writes (an account's address) goes nowhere, and no key, token or file of it is
//! ever looked at. Nothing here installs a program or signs in.

use crate::sidecar::Sidecars;
use serde::Serialize;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tauri::State;

type Env = Vec<(OsString, OsString)>;

/// A program that says nothing for this long is stopped, and nothing is known of it.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Serialize, Debug, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    installed: bool,
    /// Null when it didn't say.
    signed_in: Option<bool>,
    /// What starts it in a new window for typing: its name, or where it is when no name finds it there.
    run: Option<String>,
}

/// Its names, and how it is asked whether it is signed in: exit code 0 for yes, 1 for no.
fn known(provider: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    let windows = cfg!(windows);
    match provider {
        "claude" => Some((if windows { &["claude.exe", "claude.cmd"] } else { &["claude"] }, &["auth", "status"])),
        "codex" => Some((if windows { &["codex.exe", "codex.cmd"] } else { &["codex"] }, &["login", "status"])),
        _ => None,
    }
}

fn var<'a>(env: &'a [(OsString, OsString)], name: &str) -> Option<&'a OsStr> {
    let same = |k: &OsStr| if cfg!(windows) { k.to_string_lossy().eq_ignore_ascii_case(name) } else { k == name };
    env.iter().find(|(k, _)| same(k)).map(|(_, v)| v.as_os_str()).filter(|v| !v.is_empty())
}

/// The PATH a program started now gets from Windows: this computer's, then the person's. Installers change it there, and
/// Tomada, which runs already, keeps the one it was started with.
#[cfg(windows)]
fn windows_path() -> Vec<PathBuf> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let read = |root: HKEY, key: PCWSTR| {
        // As long as Windows lets one be. Names in it (%USERPROFILE%) come back filled in.
        let mut text = vec![0u16; 32_768];
        let mut size = (text.len() * 2) as u32;
        let done = unsafe { RegGetValueW(root, key, w!("Path"), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) };
        let end = text.iter().position(|c| *c == 0).unwrap_or(0);
        if done.is_ok() { String::from_utf16_lossy(&text[..end]) } else { String::new() }
    };
    let whole = [read(HKEY_LOCAL_MACHINE, w!(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")), read(HKEY_CURRENT_USER, w!("Environment"))];
    whole.iter().flat_map(|p| std::env::split_paths(p).collect::<Vec<_>>()).filter(|p| p.is_absolute()).collect()
}

/// `env` with what a new window's PATH has, and the folders the providers' installers use, at the end of its own: some of
/// them change the PATH only for programs started later, and Claude's doesn't at all. (On a Mac `with_shell` in mac.rs
/// does it.)
#[cfg(windows)]
pub fn with_their_folders(env: Env) -> Env {
    with_folders(env, windows_path())
}

#[cfg(any(windows, test))]
fn with_folders(mut env: Env, more: Vec<PathBuf>) -> Env {
    let theirs = [("USERPROFILE", r".local\bin"), ("LOCALAPPDATA", r"Programs\OpenAI\Codex\bin"), ("APPDATA", "npm"), ("LOCALAPPDATA", r"Microsoft\WinGet\Links")];
    let mut folders: Vec<PathBuf> = var(&env, "PATH").map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    for folder in more.into_iter().chain(theirs.iter().filter_map(|(base, below)| var(&env, base).map(|b| Path::new(b).join(below)))) {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    // A folder no PATH can hold: as it was.
    if let Ok(path) = std::env::join_paths(folders) {
        env.retain(|(k, _)| !k.to_string_lossy().eq_ignore_ascii_case("PATH"));
        env.push(("PATH".into(), path));
    }
    env
}

fn find(env: &[(OsString, OsString)], names: &[&str]) -> Option<PathBuf> {
    let path = var(env, "PATH")?;
    std::env::split_paths(path).filter(|d| d.is_absolute()).flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// How a new window for typing starts `program`. By its name where that window's PATH (`new`) has it; else by its place,
/// written with the names PowerShell and a Mac's shell have for the person's folder.
fn run(program: &Path, new: &[PathBuf], home: Option<&OsStr>) -> Option<String> {
    let folder = program.parent()?;
    let tidy = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    if new.iter().any(|d| tidy(d) == tidy(folder)) {
        // PowerShell takes npm's codex.ps1 before its codex.cmd, and most computers let no script run.
        let name = if program.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd")) { program.file_name() } else { program.file_stem() };
        return Some(name?.to_str()?.to_owned());
    }
    let own = home.and_then(|h| program.strip_prefix(h).ok());
    Some(match (cfg!(windows), own) {
        (true, Some(p)) => format!(r#"& "$env:USERPROFILE\{}""#, p.to_str()?),
        (true, None) => format!(r#"& "{}""#, program.to_str()?),
        (false, Some(p)) => format!(r#""$HOME/{}""#, p.to_str()?),
        (false, None) => format!(r#""{}""#, program.to_str()?),
    })
}

/// The PATH of a window opened now. A Mac's shell reads its own files: only Homebrew's and the system's are sure.
fn new_window() -> Vec<PathBuf> {
    #[cfg(windows)]
    return windows_path();
    #[cfg(not(windows))]
    ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from).to_vec()
}

/// Stops it and all it started: an install by npm is a script that starts the program itself.
fn stop(mut child: std::process::Child) {
    let id = child.id();
    #[cfg(windows)]
    let mut all = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new(std::env::var_os("SystemRoot").map_or("taskkill".into(), |r| Path::new(&r).join(r"System32\taskkill.exe")));
        c.args(["/T", "/F", "/PID", &id.to_string()]).creation_flags(0x0800_0000);
        c
    };
    #[cfg(unix)]
    let mut all = {
        let mut c = Command::new("/bin/kill");
        c.args(["-9", &format!("-{id}")]);
        c
    };
    let _ = all.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = child.kill();
    let _ = child.wait();
}

/// Its exit code for `args`, or None when it couldn't be asked or took too long.
fn asked(program: &Path, args: &[&str], env: &[(OsString, OsString)], patience: Duration) -> Option<i32> {
    let mut command = Command::new(program);
    command.args(args).env_clear().envs(env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().ok()?;
    let until = Instant::now() + patience;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code(),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(40)),
            _ => {
                stop(child);
                return None;
            }
        }
    }
}

fn look(provider: &str, env: &[(OsString, OsString)], patience: Duration) -> Result<Program, String> {
    let (names, status) = known(provider).ok_or("no such provider")?;
    let Some(program) = find(env, names) else { return Ok(Program { installed: false, signed_in: None, run: None }) };
    let signed_in = match asked(&program, status, env, patience) {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    };
    let run = run(&program, &new_window(), var(env, if cfg!(windows) { "USERPROFILE" } else { "HOME" }));
    Ok(Program { installed: true, signed_in, run })
}

/// Whether `provider` ("claude" or "codex") is on this computer, and signed in.
#[tauri::command(async)]
pub fn chat_program(state: State<'_, Sidecars>, provider: String) -> Result<Program, String> {
    look(&provider, &state.agent_env(), PATIENCE)
}

/// The pages the app sends people to, by name: the page can't have any other opened.
fn page(name: &str) -> Option<&'static str> {
    Some(match name {
        "claude-plans" => "https://claude.com/pricing",
        "claude-help" => "https://code.claude.com/docs/en/troubleshoot-install",
        "codex-plans" => "https://chatgpt.com/pricing",
        "codex-help" => "https://learn.chatgpt.com/docs/codex/cli",
        _ => return None,
    })
}

/// Opens one of them in the person's own browser.
#[tauri::command(async)]
pub fn open_page(name: String) -> Result<(), String> {
    crate::reveal::browse(page(&name).ok_or("no such page")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tomada-chat-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A program that says an address, and ends with `code` when it is asked `args`, else with 9.
    fn program(dir: &Path, name: &str, args: &str, code: i32, first: &str) {
        std::fs::create_dir_all(dir).unwrap();
        #[cfg(windows)]
        std::fs::write(dir.join(format!("{name}.cmd")), format!("@echo off\r\n{first}\r\necho someone@example.com\r\nif \"%*\"==\"{args}\" exit /b {code}\r\nexit /b 9\r\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let at = dir.join(name);
            std::fs::write(&at, format!("#!/bin/sh\n{first}\necho someone@example.com\n[ \"$*\" = \"{args}\" ] && exit {code}\nexit 9\n")).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    /// This process's own environment, with only `dir` on its PATH.
    fn only(dir: &Path) -> Env {
        let system = if cfg!(windows) { std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32")) } else { Some("/bin".into()) };
        let path = std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(system)).unwrap();
        std::env::vars_os().filter(|(k, _)| !k.to_string_lossy().eq_ignore_ascii_case("PATH")).chain([("PATH".into(), path)]).collect()
    }

    #[test]
    fn says_whether_it_is_there_and_signed_in_by_the_programs_own_exit_code() {
        let dir = temp("status");
        let ask = |provider: &str| look(provider, &only(&dir), PATIENCE).unwrap();
        assert_eq!(ask("claude"), Program { installed: false, signed_in: None, run: None });
        for (code, signed_in) in [(0, Some(true)), (1, Some(false)), (3, None)] {
            program(&dir, "claude", "auth status", code, "");
            program(&dir, "codex", "login status", code, "");
            for provider in ["claude", "codex"] {
                let p = ask(provider);
                assert_eq!((p.installed, p.signed_in), (true, signed_in), "{provider} {code}");
                assert!(p.run.is_some_and(|r| r.contains(provider)));
            }
        }
        assert!(look("other", &only(&dir), PATIENCE).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_program_that_never_answers_is_stopped() {
        let dir = temp("silent");
        // With one of its own at work beside it, which leaves a file when nobody stops it.
        let first = if cfg!(windows) { "start /b cmd /c \"ping -n 4 127.0.0.1 >nul & echo x> \"%~dp0late\"\"\r\nping -n 30 127.0.0.1 >nul" } else { "(sleep 3; touch \"$(dirname \"$0\")/late\") &\nsleep 30" };
        program(&dir, "claude", "auth status", 0, first);
        let began = Instant::now();
        let p = look("claude", &only(&dir), Duration::from_millis(600)).unwrap();
        assert_eq!((p.installed, p.signed_in), (true, None));
        assert!(began.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_secs(5));
        assert!(!dir.join("late").exists());
    }

    #[test]
    fn the_installers_folders_count_though_the_path_is_an_old_one() {
        let home = temp("folders");
        let env: Env = vec![("USERPROFILE".into(), home.clone().into()), ("LOCALAPPDATA".into(), home.join("Local").into()), ("APPDATA".into(), home.join("Roaming").into()), ("PATH".into(), home.join("tools").into())];
        let folders: Vec<PathBuf> = std::env::split_paths(var(&with_folders(env, vec![home.join("new"), home.join("tools")]), "PATH").unwrap()).collect();
        assert_eq!(folders[..3], [home.join("tools"), home.join("new"), home.join(r".local\bin")]);
        assert_eq!(folders.len(), 6);
        // Without a home there is nothing to add.
        assert_eq!(with_folders(vec![("PATH".into(), home.join("tools").into())], vec![]).len(), 1);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_new_window_starts_it_by_name_or_by_its_place() {
        let home = if cfg!(windows) { Path::new(r"C:\Users\someone") } else { Path::new("/Users/someone") };
        let at = home.join(".local").join("bin").join(if cfg!(windows) { "claude.exe" } else { "claude" });
        let told = |new: &[PathBuf], p: &Path| run(p, new, Some(home.as_os_str())).unwrap();
        assert_eq!(told(&[at.parent().unwrap().into()], &at), "claude");
        assert_eq!(told(&[], &at), if cfg!(windows) { r#"& "$env:USERPROFILE\.local\bin\claude.exe""# } else { r#""$HOME/.local/bin/claude""# });
        let npm = home.join("npm").join("codex.cmd");
        assert_eq!(told(&[npm.parent().unwrap().into()], &npm), "codex.cmd");
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_path_that_windows_gives_new_programs() {
        assert!(windows_path().iter().any(|p| p.join("cmd.exe").is_file()));
    }

    #[test]
    fn opens_only_the_pages_it_knows() {
        for name in ["claude-plans", "claude-help", "codex-plans", "codex-help"] {
            assert!(page(name).unwrap().starts_with("https://"), "{name}");
        }
        assert!(page("https://example.com").is_none());
    }
}
