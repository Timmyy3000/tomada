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

#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    installed: bool,
    /// Null when it didn't say.
    signed_in: Option<bool>,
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

/// `env` with the folders the providers' installers use at the end of its PATH. They change the PATH of programs started
/// after them, and Tomada runs already. (On a Mac `with_shell` in mac.rs does it.)
#[cfg(any(windows, test))]
pub fn with_their_folders(mut env: Env) -> Env {
    let theirs = [("USERPROFILE", r".local\bin"), ("LOCALAPPDATA", r"Programs\OpenAI\Codex\bin"), ("APPDATA", "npm"), ("LOCALAPPDATA", r"Microsoft\WinGet\Links")];
    let mut folders: Vec<PathBuf> = var(&env, "PATH").map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    for (base, below) in theirs {
        if let Some(folder) = var(&env, base).map(|b| Path::new(b).join(below)) {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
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
    let mut child = command.spawn().ok()?;
    let until = Instant::now() + patience;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.code(),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(40)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn look(provider: &str, env: &[(OsString, OsString)], patience: Duration) -> Result<Program, String> {
    let (names, status) = known(provider).ok_or("no such provider")?;
    let Some(program) = find(env, names) else { return Ok(Program { installed: false, signed_in: None }) };
    let signed_in = match asked(&program, status, env, patience) {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    };
    Ok(Program { installed: true, signed_in })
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
        assert_eq!(ask("claude"), Program { installed: false, signed_in: None });
        for (code, signed_in) in [(0, Some(true)), (1, Some(false)), (3, None)] {
            program(&dir, "claude", "auth status", code, "");
            program(&dir, "codex", "login status", code, "");
            assert_eq!((ask("claude"), ask("codex")), (Program { installed: true, signed_in }, Program { installed: true, signed_in }), "{code}");
        }
        assert!(look("other", &only(&dir), PATIENCE).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_program_that_never_answers_is_stopped() {
        let dir = temp("silent");
        program(&dir, "claude", "auth status", 0, if cfg!(windows) { "ping -n 30 127.0.0.1 >nul" } else { "exec sleep 30" });
        let began = Instant::now();
        assert_eq!(look("claude", &only(&dir), Duration::from_millis(600)).unwrap(), Program { installed: true, signed_in: None });
        assert!(began.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_installers_folders_count_though_the_path_is_an_old_one() {
        let home = temp("folders");
        let env: Env = vec![("USERPROFILE".into(), home.clone().into()), ("LOCALAPPDATA".into(), home.join("Local").into()), ("APPDATA".into(), home.join("Roaming").into()), ("PATH".into(), home.join("tools").into())];
        let folders: Vec<PathBuf> = std::env::split_paths(var(&with_their_folders(env), "PATH").unwrap()).collect();
        assert_eq!(folders[0], home.join("tools"));
        assert_eq!(folders[1], home.join(r".local\bin"));
        assert_eq!(folders.len(), 5);
        // Without a home there is nothing to add.
        assert_eq!(with_their_folders(vec![("PATH".into(), home.join("tools").into())]).len(), 1);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn opens_only_the_pages_it_knows() {
        for name in ["claude-plans", "claude-help", "codex-plans", "codex-help"] {
            assert!(page(name).unwrap().starts_with("https://"), "{name}");
        }
        assert!(page("https://example.com").is_none());
    }
}
