//! `tomada-mcp watch <film.toma> [--at <seconds>]`: the person's Tomada app shows a film in its small window, and nothing
//! else of it opens. For an agent, which has a terminal: the engine it is connected to is the program that does this.
//!
//! The app says where it is in `app.json`, in the per-user Tomada folder, and what became of the film in its session
//! record. Nothing is taken from the film's folder: the app is started in its own.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Deserialize;

pub const WORD: &str = "watch";
pub const USAGE: &str = "usage: tomada-mcp watch <film.toma> [--at <seconds>]

  Shows the film in the Tomada app's small window, over other programs, without the editor. It follows every edit.
  --at                Go to this place in the film. For a film that is shown already: go there now.";

/// How long the app may take: it starts, opens the film and draws it.
const PATIENCE: Duration = Duration::from_secs(45);
const LOOK: Duration = Duration::from_millis(200);

/// What the app wrote of itself.
#[derive(Deserialize)]
struct App {
    exe: PathBuf,
    /// It can show a film alone, on this system.
    #[serde(default)]
    watch: bool,
}

#[derive(Deserialize)]
struct Answer {
    ask: String,
    shown: bool,
    says: String,
}

#[derive(Deserialize)]
struct Record {
    #[serde(default)]
    watch: Vec<Answer>,
}

struct Order {
    film: PathBuf,
    at: Option<f64>,
}

/// What follows `watch`. `whole` makes a path given from the folder the engine was started in a whole one.
fn order(args: impl Iterator<Item = String>, whole: impl Fn(String) -> PathBuf) -> Option<Order> {
    let (mut film, mut at) = (None, None);
    let mut args = args;
    while let Some(arg) = args.next() {
        if arg == "--at" {
            at = Some(args.next()?.parse().ok().filter(|s: &f64| s.is_finite() && *s >= 0.0)?);
        } else if arg.starts_with("--") || film.is_some() {
            return None;
        } else {
            film = Some(whole(arg));
        }
    }
    Some(Order { film: film?, at })
}

/// Show the film. The sentence for whoever asked: `Ok` when the person sees it.
pub fn run(args: impl Iterator<Item = String>, whole: impl Fn(String) -> PathBuf) -> Result<String, String> {
    let Order { film, at } = order(args, whole).ok_or_else(|| USAGE.to_string())?;
    if !film.extension().is_some_and(|e| e.eq_ignore_ascii_case("toma")) {
        return Err(format!("{} is not a .toma project.", film.display()));
    }
    if !film.is_file() {
        return Err(format!("There is no film at {}.", film.display()));
    }
    let home = crate::session::home().ok_or("This user has no folder for Tomada's settings.")?;
    let exe = app(&home)?;
    let itself = |why: &str| {
        let program = std::env::current_exe().unwrap_or_else(|_| "tomada-mcp".into());
        let at = at.map(|s| format!(" --at {s}")).unwrap_or_default();
        let (call, place) = if cfg!(windows) { ("& ", "PowerShell") } else { ("", "Terminal") };
        format!("{why} The person can do it themselves with this line in {place}:\n{call}{} {WORD} {}{at}", quoted(&program), quoted(&film))
    };
    if system::closed_in() {
        return Err(itself("The film was not opened: programs started from here run closed in, and the person would not see the window."));
    }
    let _turn = turn(&home);
    let ask = format!("{}-{}", std::process::id(), std::time::UNIX_EPOCH.elapsed().map(|t| t.as_millis()).unwrap_or_default());
    let mut words = vec![film.clone().into_os_string(), "--watch".into(), ask.clone().into()];
    if let Some(at) = at {
        words.extend(["--at".into(), at.to_string().into()]);
    }
    if let Err(e) = system::start(&exe, &words) {
        return Err(itself(&format!("Tomada did not start ({e}). Programs with a window may not be allowed from here.")));
    }
    let began = Instant::now();
    while began.elapsed() < PATIENCE {
        if let Some(answer) = answer(&home, &ask) {
            return if answer.shown { Ok(answer.says) } else { Err(answer.says) };
        }
        std::thread::sleep(LOOK);
    }
    Err(itself(&format!("Tomada was started, but did not say within {} seconds that the film is there. It may have been closing just then: try once more. Or programs with a window may not be allowed from here.", PATIENCE.as_secs())))
}

/// One film at a time, until its answer is there: started twice in the same moment, a Mac's app would run twice. One that
/// takes too long is not waited for, and where nothing can be written there is no turn to wait for.
fn turn(home: &Path) -> Option<std::fs::File> {
    let turn = std::fs::File::options().create(true).truncate(false).write(true).open(home.join("watch.lock")).ok()?;
    let began = Instant::now();
    while began.elapsed() < PATIENCE {
        match turn.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(LOOK),
            _ => break,
        }
    }
    Some(turn)
}

/// The person's app, when it can do this.
fn app(home: &Path) -> Result<PathBuf, String> {
    let said = std::fs::read(home.join("app.json")).ok().and_then(|b| serde_json::from_slice::<App>(&b).ok()).filter(|a| a.exe.is_absolute() && a.exe.is_file());
    match said {
        Some(app) if app.watch => Ok(app.exe),
        Some(_) => Err("The Tomada app here cannot show a film alone. It may come with an update. Nothing was opened.".into()),
        // One that was there before it wrote this down.
        None if usual().is_some_and(|p| p.is_file()) => Err("The Tomada app here is too old for this, or was not opened since its update. The person can update it, or open it once, and then this works. Nothing was opened.".into()),
        None => Err("The Tomada app was not found on this computer. If the person has it, they open it once, and then this works. If not: https://github.com/Timmyy3000/tomada/releases".into()),
    }
}

/// Where the installer puts the app.
fn usual() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|d| Path::new(&d).join("Tomada/tomada-desktop.exe"))
    } else {
        Some("/Applications/Tomada.app/Contents/MacOS/tomada-desktop".into())
    }
}

fn answer(home: &Path, ask: &str) -> Option<Answer> {
    let records = std::fs::read_dir(home.join("sessions")).ok()?;
    records.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).find_map(|p| serde_json::from_slice::<Record>(&std::fs::read(p).ok()?).ok()?.watch.into_iter().find(|a| a.ask == ask))
}

/// For the person's own terminal, as one word: PowerShell's on Windows, a Mac's elsewhere.
fn quoted(path: &Path) -> String {
    let path = path.display().to_string();
    if cfg!(windows) {
        // PowerShell ends such a word at a curly quote too, and a file can have one in its name.
        let twice = |c: char| std::iter::repeat_n(c, if "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(c) { 2 } else { 1 });
        return format!("'{}'", path.chars().flat_map(twice).collect::<String>());
    }
    format!("'{}'", path.replace('\'', r"'\''"))
}

/// This program's own `watch`, to be typed as it stands.
pub fn command() -> String {
    std::env::current_exe().map_or_else(|_| format!("tomada-mcp {WORD}"), |p| format!("\"{}\" {WORD}", p.display()))
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle, process::CommandExt};
    use windows_sys::Win32::Foundation::{CloseHandle, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::Security::{IsTokenRestricted, TOKEN_DUPLICATE, TOKEN_QUERY};
    use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    use windows_sys::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, OpenProcessToken, CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};

    fn with_token<T>(ask: impl FnOnce(HANDLE) -> T) -> Option<T> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: this process's own token, closed again below.
        unsafe {
            (OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) != 0).then(|| {
                let said = ask(token);
                CloseHandle(token);
                said
            })
        }
    }

    /// With fewer rights than the person has, or on a desktop nobody looks at: how agents close in what they start.
    pub fn closed_in() -> bool {
        let mut name = [0u16; 64];
        // SAFETY: the buffer is as long as said, and the desktop is this thread's own, which isn't to be closed.
        let named = unsafe { GetUserObjectInformationW(GetThreadDesktop(GetCurrentThreadId()) as _, UOI_NAME, name.as_mut_ptr().cast(), 128, std::ptr::null_mut()) } != 0;
        let desktop = String::from_utf16_lossy(&name);
        // SAFETY: a token that is open.
        let fewer = with_token(|token| unsafe { IsTokenRestricted(token) } != 0).unwrap_or(false);
        fewer || (named && !desktop.trim_end_matches('\0').eq_ignore_ascii_case("default"))
    }

    /// The environment Windows gives a program the person starts. The agent's own has words that are only for what it runs.
    fn clean() -> Option<Vec<(OsString, OsString)>> {
        let mut block: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: Windows makes the block, which ends with an empty word, and takes it back below.
        with_token(|token| unsafe {
            if CreateEnvironmentBlock(&mut block, token, 0) == 0 {
                return None;
            }
            let (mut at, mut all) = (block as *const u16, Vec::new());
            while *at != 0 {
                let long = (0..).take_while(|i| *at.add(*i) != 0).count();
                let word = std::slice::from_raw_parts(at, long);
                // Its first letter can be "=" itself, as in "=C:".
                if let Some(is) = word.iter().skip(1).position(|c| *c == u16::from(b'=')) {
                    all.push((OsString::from_wide(&word[..is + 1]), OsString::from_wide(&word[is + 2..])));
                }
                at = at.add(long + 1);
            }
            DestroyEnvironmentBlock(block);
            Some(all)
        })?
    }

    pub fn start(exe: &Path, words: &[OsString]) -> std::io::Result<()> {
        // What reads this program's words would wait for the app to end, if the app had them too.
        for own in [std::io::stdin().as_raw_handle(), std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()] {
            // SAFETY: this process's own handles, or none.
            unsafe { SetHandleInformation(own as _, HANDLE_FLAG_INHERIT, 0) };
        }
        let environment = clean();
        let begin = |more: u32| {
            let mut c = Command::new(exe);
            c.args(words).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | more);
            if let Some(dir) = exe.parent() {
                c.current_dir(dir);
            }
            if let Some(clean) = &environment {
                c.env_clear().envs(clean.iter().map(|(k, v)| (k, v))).envs(std::env::var_os("TOMADA_HOME").map(|h| ("TOMADA_HOME", h)));
            }
            c.spawn().map(drop)
        };
        // An agent can end all it started together with its command. Not every one lets a program out of that.
        begin(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| begin(0))
    }
}

#[cfg(not(windows))]
mod system {
    use super::*;
    use std::ffi::OsString;

    pub fn closed_in() -> bool {
        false
    }

    /// By the system's own `open`, as from the Dock: not in front, and not a child of the agent's. `-n` so that the words
    /// arrive when it runs already: the second one hands them over and ends.
    pub fn start(exe: &Path, words: &[OsString]) -> std::io::Result<()> {
        let app = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).ok_or_else(|| std::io::Error::other("its place is not an app's"))?;
        let mut c = Command::new("/usr/bin/open");
        c.args(["-g", "-n"]);
        // Where the app looks for its settings, and answers.
        if let Some(home) = std::env::var_os("TOMADA_HOME") {
            let mut said = OsString::from("TOMADA_HOME=");
            said.push(home);
            c.arg("--env").arg(said);
        }
        c.arg("-a").arg(app).arg("--args").args(words).stdin(Stdio::null()).env_clear().env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        c.envs(["HOME", "USER", "LOGNAME", "SHELL", "TMPDIR"].into_iter().filter_map(|k| Some((k, std::env::var_os(k)?))));
        let out = c.output()?;
        if out.status.success() {
            return Ok(());
        }
        Err(std::io::Error::other(String::from_utf8_lossy(&out.stderr).trim().replace('\n', " ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_takes_a_film_and_a_place_and_nothing_else() {
        let of = |line: &str| order(line.split(' ').map(str::to_owned), |p| Path::new("/from").join(p)).map(|o| (o.film, o.at));
        let film = Path::new("/from").join("a.toma");
        assert_eq!(of("a.toma"), Some((film.clone(), None)));
        assert_eq!(of("a.toma --at 3.5"), Some((film.clone(), Some(3.5))));
        assert_eq!(of("--at 2 a.toma"), Some((film, Some(2.0))));
        for wrong in ["--at 2", "a.toma --at", "a.toma --at -1", "a.toma --at soon", "a.toma --at inf", "a.toma b.toma", "a.toma --root x"] {
            assert_eq!(of(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn it_finds_the_app_by_its_own_word_and_reads_the_answer_to_its_own_question() {
        let home = std::env::temp_dir().join(format!("tomada-watch-{}", std::process::id()));
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        let exe = home.join("app");
        std::fs::write(&exe, "").unwrap();
        let says = |watch: bool| std::fs::write(home.join("app.json"), serde_json::json!({ "version": 1, "app_version": "0.9.0", "exe": exe, "watch": watch }).to_string()).unwrap();
        says(true);
        assert_eq!(app(&home).unwrap(), exe);
        says(false);
        assert!(app(&home).unwrap_err().contains("cannot show a film alone"));
        std::fs::remove_file(&exe).unwrap();
        assert!(app(&home).is_err());

        std::fs::write(home.join("sessions/1.json"), r#"{"version":1,"projects":[]}"#).unwrap();
        std::fs::write(home.join("sessions/2.json"), r#"{"watch":[{"ask":"7-1","shown":true,"says":"there"},{"ask":"7-3","shown":false,"says":"no"}]}"#).unwrap();
        assert!(answer(&home, "7-2").is_none());
        assert!(answer(&home, "7-1").is_some_and(|a| a.shown && a.says == "there"));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_second_one_waits_for_its_turn() {
        let home = std::env::temp_dir().join(format!("tomada-watch-turn-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let first = turn(&home).unwrap();
        let (tell, hear) = std::sync::mpsc::channel();
        let there = home.clone();
        let second = std::thread::spawn(move || {
            let turn = turn(&there).unwrap();
            tell.send(()).unwrap();
            drop(turn);
        });
        assert!(hear.recv_timeout(LOOK * 2).is_err());
        drop(first);
        hear.recv_timeout(Duration::from_secs(10)).unwrap();
        second.join().unwrap();
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_path_is_one_word_in_the_persons_terminal() {
        let quote = quoted(Path::new("/films/Ann's $(day).toma"));
        assert_eq!(quote, if cfg!(windows) { "'/films/Ann''s $(day).toma'" } else { r"'/films/Ann'\''s $(day).toma'" });
        let curly = quoted(Path::new("a\u{2019}; whoami; \u{2018}b.toma"));
        assert_eq!(curly, if cfg!(windows) { "'a\u{2019}\u{2019}; whoami; \u{2018}\u{2018}b.toma'" } else { "'a\u{2019}; whoami; \u{2018}b.toma'" });
    }
}
