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
    /// Too old to be asked, or to sign in with one line: it needs an update first.
    old: bool,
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
    std::env::split_paths(path).filter(|d| d.is_absolute()).flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file() && startable(p))
}

/// Whether Tomada can start this Claude: a script of npm's only through the program it leads to, beside the script. One
/// from before Claude was a program leads to none, and is passed over for what comes after it on the PATH. The agent host
/// does the same (agent-host/shim.ts). Codex's script is started as it is.
fn startable(program: &Path) -> bool {
    if !program.file_name().is_some_and(|n| n.eq_ignore_ascii_case("claude.cmd")) {
        return true;
    }
    let (Ok(text), Some(folder)) = (std::fs::read(program), program.parent()) else { return false };
    // Read as loosely as Windows does: any letters, either slash, large or small.
    let text = String::from_utf8_lossy(&text).replace('/', "\\").to_ascii_lowercase();
    text.split('"').filter_map(|part| part.strip_prefix("%dp0%").or(part.strip_prefix("%~dp0"))).map(|p| p.trim_start_matches('\\')).any(|p| p.ends_with(".exe") && p != "node.exe" && !p.ends_with("\\node.exe") && folder.join(p).is_file())
}

/// How a new window for typing starts `program`. By its name where that window's PATH (`new`) has it, and has no other of
/// that name before it, such as an old Claude that was passed over; else by its place,
/// written with the names PowerShell and a Mac's shell have for the person's folder.
fn run(program: &Path, new: &[PathBuf], home: Option<&OsStr>) -> Option<String> {
    let folder = program.parent()?;
    let tidy = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    let another = |d: &PathBuf| program.file_stem().is_some_and(|name| if cfg!(windows) { ["exe", "cmd", "ps1"].iter().any(|e| d.join(name).with_extension(e).is_file()) } else { d.join(name).is_file() });
    if new.iter().position(|d| tidy(d) == tidy(folder)).is_some_and(|at| !new[..at].iter().any(another)) {
        // PowerShell takes npm's codex.ps1 before its codex.cmd, and most computers let no script run.
        let name = if program.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd")) { program.file_name() } else { program.file_stem() };
        return Some(name?.to_str()?.to_owned());
    }
    let own = home.and_then(|h| program.strip_prefix(h).ok());
    // Between double quotes both shells still read some signs; between single ones none.
    let plain = |p: &Path, signs: &[char], mark: char| -> Option<String> { Some(p.to_str()?.chars().flat_map(|c| signs.contains(&c).then_some(mark).into_iter().chain([c])).collect()) };
    Some(match (cfg!(windows), own) {
        // PowerShell takes the curly quotes for straight ones.
        (true, Some(p)) => format!(r#"& "$env:USERPROFILE\{}""#, plain(p, &['$', '`', '\u{201c}', '\u{201d}', '\u{201e}'], '`')?),
        (true, None) => format!("& '{}'", program.to_str()?.chars().flat_map(|c| std::iter::repeat_n(c, if "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(c) { 2 } else { 1 })).collect::<String>()),
        (false, Some(p)) => format!(r#""$HOME/{}""#, plain(p, &['$', '`', '"', '\\'], '\\')?),
        (false, None) => format!("'{}'", program.to_str()?.replace('\'', r"'\''")),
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

/// `claude auth` came with this version. An older one takes the words for a request to its model.
const CLAUDE_AUTH: [u32; 3] = [2, 1, 41];

/// Whether this Claude knows `claude auth`. Asked once of each program as it is. None when it didn't say: npm puts its
/// script there before the program itself.
fn knows_auth(program: &Path, env: &[(OsString, OsString)], patience: Duration) -> Option<bool> {
    type Seen = std::collections::HashMap<(PathBuf, Option<std::time::SystemTime>), bool>;
    static SEEN: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
    let it = (program.to_path_buf(), program.metadata().and_then(|m| m.modified()).ok());
    if let Some(known) = SEEN.lock().unwrap().as_ref().and_then(|s| s.get(&it).copied()) {
        return Some(known);
    }
    let (_, said) = asked(program, &["--version"], env, patience, true)?;
    let version: Vec<u32> = said.split_whitespace().next().unwrap_or_default().split('.').map_while(|n| n.parse().ok()).collect();
    if version.len() != 3 {
        return None;
    }
    let known = version[..] >= CLAUDE_AUTH[..];
    SEEN.lock().unwrap().get_or_insert_default().insert(it, known);
    Some(known)
}

/// Its exit code for `args`, or None when it couldn't be asked or took too long. What it says is heard only with `hear`,
/// which is for its version alone.
fn asked(program: &Path, args: &[&str], env: &[(OsString, OsString)], patience: Duration, hear: bool) -> Option<(Option<i32>, String)> {
    let mut command = Command::new(program);
    command.args(args).env_clear().envs(env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null()).stdout(if hear { Stdio::piped() } else { Stdio::null() }).stderr(Stdio::null());
    // Its own folder, not the film's, whose settings for the program are no matter here.
    command.current_dir(program.parent()?);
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
            Ok(Some(status)) => {
                let mut said = String::new();
                if let Some(out) = child.stdout.take() {
                    // A line, not all of it: something it started could hold its end open.
                    let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(std::io::Read::take(out, 200)), &mut said);
                }
                return Some((status.code(), said));
            }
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
    let Some(program) = find(env, names) else { return Ok(Program { installed: false, signed_in: None, run: None, old: false }) };
    let knows = if provider == "claude" { knows_auth(&program, env, patience) } else { Some(true) };
    let signed_in = match (knows == Some(true)).then(|| asked(&program, status, env, patience, false)).flatten() {
        Some((Some(0), _)) => Some(true),
        Some((Some(1), _)) => Some(false),
        _ => None,
    };
    let run = run(&program, &new_window(), var(env, if cfg!(windows) { "USERPROFILE" } else { "HOME" }));
    Ok(Program { installed: true, signed_in, run, old: knows == Some(false) })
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

    /// A program that knows its version, says an address, and ends with `code` when it is asked `args`, else with 9.
    fn program(dir: &Path, name: &str, args: &str, code: i32, first: &str) {
        std::fs::create_dir_all(dir).unwrap();
        #[cfg(windows)]
        std::fs::write(dir.join("its-program.exe"), "").unwrap();
        #[cfg(windows)]
        std::fs::write(dir.join(format!("{name}.cmd")), format!("@echo off\r\nrem \"%dp0%\\its-program.exe\"\r\nif \"%*\"==\"--version\" (echo 2.1.41 ^(Claude Code^)& exit /b 0)\r\n{first}\r\necho someone@example.com\r\nif \"%*\"==\"{args}\" exit /b {code}\r\nexit /b 9\r\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let at = dir.join(name);
            std::fs::write(&at, format!("#!/bin/sh\n[ \"$*\" = --version ] && echo '2.1.41 (Claude Code)' && exit 0\n{first}\necho someone@example.com\n[ \"$*\" = \"{args}\" ] && exit {code}\nexit 9\n")).unwrap();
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
        assert_eq!(ask("claude"), Program { installed: false, signed_in: None, run: None, old: false });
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
        // One from before `claude auth` isn't asked: it would take that for a request.
        let old = temp("old");
        program(&old, "claude", "auth status", 0, "");
        for f in std::fs::read_dir(&old).unwrap().map(|f| f.unwrap().path()) {
            let text = std::fs::read_to_string(&f).unwrap().replace("2.1.41", "2.1.40");
            std::fs::write(&f, text).unwrap();
        }
        let p = look("claude", &only(&old), PATIENCE).unwrap();
        assert_eq!((p.installed, p.signed_in, p.old), (true, None, true));
        std::fs::remove_dir_all(old).unwrap();
        // One that isn't ready yet says nothing, and is asked again.
        let late = temp("late");
        let empty = if cfg!(windows) { ("claude.cmd", "@rem \"%dp0%\\its-program.exe\"\r\n@exit /b 1\r\n") } else { ("claude", "#!/bin/sh\nexit 1\n") };
        program(&late, "claude", "auth status", 0, "");
        let ready = std::fs::read(late.join(empty.0)).unwrap();
        std::fs::write(late.join(empty.0), empty.1).unwrap();
        let time = late.join(empty.0).metadata().unwrap().modified().unwrap();
        let p = look("claude", &only(&late), PATIENCE).unwrap();
        assert_eq!((p.installed, p.signed_in, p.old), (true, None, false));
        std::fs::write(late.join(empty.0), ready).unwrap();
        std::fs::File::options().write(true).open(late.join(empty.0)).unwrap().set_modified(time).unwrap();
        assert_eq!(look("claude", &only(&late), PATIENCE).unwrap().signed_in, Some(true));
        std::fs::remove_dir_all(late).unwrap();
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
        // Signs that the shells would read as theirs.
        let odd = home.join("a$b`c").join("claude");
        assert_eq!(told(&[], &odd), if cfg!(windows) { r#"& "$env:USERPROFILE\a`$b``c\claude""# } else { r#""$HOME/a\$b\`c/claude""# });
        if cfg!(windows) {
            assert_eq!(told(&[], Path::new("D:\\it\u{2019}s\\claude.exe")), "& 'D:\\it\u{2019}\u{2019}s\\claude.exe'");
        }
        let elsewhere = if cfg!(windows) { Path::new(r"D:\it's $here\claude.exe") } else { Path::new("/opt/it's $here/claude") };
        assert_eq!(told(&[], elsewhere), if cfg!(windows) { r"& 'D:\it''s $here\claude.exe'" } else { r"'/opt/it'\''s $here/claude'" });
    }

    #[cfg(windows)]
    #[test]
    fn a_claude_that_cant_be_started_is_passed_over() {
        let (old, new) = (temp("npm-old"), temp("npm-new"));
        // npm's own words, for a Claude that is a script for Node, and for one that is a program.
        std::fs::write(old.join("node.exe"), "").unwrap();
        std::fs::write(old.join("claude.cmd"), "@ECHO off\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n)\r\n\"%_prog%\"  \"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\cli.js\" %*\r\n").unwrap();
        assert!(!startable(&old.join("claude.cmd")));
        std::fs::create_dir_all(new.join("node_modules")).unwrap();
        std::fs::write(new.join("claude.cmd"), "@ECHO off\r\n\"%dp0%\\node_modules\\claude.exe\"   %*\r\n").unwrap();
        assert!(!startable(&new.join("claude.cmd")), "its program isn't there");
        std::fs::write(new.join("node_modules").join("claude.exe"), "").unwrap();
        let path = std::env::join_paths([&old, &new]).unwrap();
        assert_eq!(find(&[("PATH".into(), path)], &["claude.exe", "claude.cmd"]), Some(new.join("claude.cmd")));
        // Its name alone would start the old one in a new window.
        let told = |folders: &[&PathBuf]| run(&new.join("claude.cmd"), &folders.iter().map(|f| f.to_path_buf()).collect::<Vec<_>>(), None).unwrap();
        assert_eq!(told(&[&new, &old]), "claude.cmd");
        assert_eq!(told(&[&old, &new]), format!("& '{}'", new.join("claude.cmd").display()));
        // As the host reads them (agent-host/shim.ts): other letters, either slash, large or small. Node's own is no program.
        for (script, starts) in [(&b"@set X=Jos\xe9\r\n\"%~DP0/node_modules/Claude.exe\" %*"[..], true), (&b"\"%~dp0/bin/node.exe\" %*"[..], false)] {
            std::fs::create_dir_all(new.join("bin")).unwrap();
            std::fs::write(new.join("bin").join("node.exe"), "").unwrap();
            std::fs::write(new.join("claude.cmd"), script).unwrap();
            assert_eq!(startable(&new.join("claude.cmd")), starts);
        }
        for d in [old, new] {
            std::fs::remove_dir_all(d).unwrap();
        }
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
