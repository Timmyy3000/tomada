//! Agent feedback and anonymous usage counts: what is sent, when, and the
//! person's choice about it. docs/telemetry.md lists every field.
//!
//! A [`crate::Workspace`] has none of it unless the program gives it one, so
//! nothing that uses the library sends anything. A build that no release made
//! doesn't know its version and sends nothing either.
//!
//! Nothing here fails a call or holds one up: what goes wrong is left, and
//! what is sent goes from a thread of its own.

mod clean;

use std::collections::{BTreeSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::contract::{Code, Error, Result};
use clean::Names;

/// The notice that is said now. A higher number is said again.
const NOTICE: u32 = 1;
/// How long after the notice nothing is sent.
const TIME_TO_CHOOSE: i64 = 10 * MINUTE;
const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// Feedback a computer sends in a day.
const MOST_A_DAY: u32 = 10;
/// Characters of a feedback.
pub const LONGEST: usize = 1000;
/// Days until what could not be sent is deleted.
const KEPT: i64 = 7;
/// Error codes that go with a feedback.
const CODES: usize = 5;
/// The size a file of ours may have. More, and it is none.
const LARGEST: u64 = 1 << 20;
/// What was sent is kept for the person to read, up to this size and then from anew.
const SENT: u64 = 1 << 20;

/// Our own server, with nobody between.
const URL: &str = "https://usage.tomada.video/t";
/// What holds until the person chooses. The notice comes before anything is sent.
const DEFAULT: Choice = Choice { usage: true, feedback: true };

/// What the release build says of itself, `tomada-release:<version>:<app|npm>`:
/// see scripts/engine_release.py, which looks for it in the finished program.
static RELEASE: Option<&str> = option_env!("TOMADA_RELEASE");

/// Its version and how it is installed. `None`: no release made it.
fn release(said: Option<&str>) -> Option<(String, String)> {
    let (v, installed) = said?.strip_prefix("tomada-release:")?.split_once(':')?;
    version(v).then(|| (v.to_string(), one_of(installed, &["app", "npm"])))
}

/// What an engine is told of itself and its computer. For tests, all of it can be another.
#[derive(Clone)]
pub struct Setup {
    /// The per-user folder. `None`: there is none, and nothing is counted or sent.
    pub home: Option<PathBuf>,
    /// Where else a person's choice can be: an agent starts its engine without
    /// most variables, and then that is another folder than in a terminal.
    pub also: Vec<PathBuf>,
    /// The version of Tomada. `None`: no release made this build.
    pub version: Option<String>,
    /// `app` or `npm`, as the release said.
    pub installed: String,
    /// Where the two addresses are, without a stroke at its end.
    pub url: String,
    /// The environment turns it off.
    pub off: bool,
    /// When the app that started this engine was started, in seconds since
    /// 1970: its `TOMADA_APP_SINCE`. The app says that nothing is sent before
    /// its next start, and it starts engines all the while it runs.
    pub app_since: Option<String>,
    /// Milliseconds since 1970.
    pub now: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// How long a server is waited for.
    pub patience: Duration,
}

impl Setup {
    /// Of this build on this computer.
    pub fn here() -> Setup {
        let (version, installed) = release(std::hint::black_box(RELEASE)).map_or((None, "other".into()), |(v, i)| (Some(v), i));
        Setup {
            also: crate::session::homes(),
            home: crate::session::home(),
            version,
            installed,
            url: URL.into(),
            off: off(|name| std::env::var(name).ok()),
            app_since: std::env::var_os("TOMADA_APP_SINCE").map(|v| v.to_string_lossy().into_owned()),
            now: Arc::new(|| crate::history::now().unwrap_or(0)),
            patience: Duration::from_secs(10),
        }
    }

    fn forced(&self) -> Option<&'static str> {
        if self.off {
            return Some("environment");
        }
        (self.version.is_none() || self.home.is_none()).then_some("development")
    }

    fn folder(&self) -> Option<PathBuf> {
        self.home.as_ref().map(|h| h.join("telemetry"))
    }

    /// Every folder where a choice counts, this engine's own first.
    fn folders(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        let mut real = BTreeSet::new();
        for home in self.home.iter().chain(&self.also) {
            // The same folder can have two names.
            if real.insert(std::fs::canonicalize(home).unwrap_or_else(|_| home.clone())) {
                out.push(home.join("telemetry"));
            }
        }
        out
    }

    /// The choice as it stands: a no in any of them is one.
    fn choice(&self) -> Choice {
        let all: Vec<Choice> = self.folders().iter().filter_map(|dir| choice(dir)).collect();
        if all.is_empty() { DEFAULT } else { Choice { usage: all.iter().all(|c| c.usage), feedback: all.iter().all(|c| c.feedback) } }
    }
}

/// Whether the environment says that nothing is to be sent.
pub fn off(var: impl Fn(&str) -> Option<String>) -> bool {
    let said = |name: &str| var(name).map(|v| v.trim().to_lowercase()).filter(|v| !v.is_empty());
    let no = |v: &String| ["0", "false", "off", "no"].contains(&v.as_str());
    said("TOMADA_TELEMETRY").is_some_and(|v| no(&v) || v == "disabled") || ["DO_NOT_TRACK", "CI"].iter().any(|name| said(name).is_some_and(|v| !no(&v)))
}

fn one_of(given: &str, known: &[&str]) -> String {
    known.iter().find(|k| **k == given).unwrap_or(&"other").to_string()
}

/// A version as Tomada has them: three numbers, and perhaps `-nightly` or `-beta` with one more.
fn version(v: &str) -> bool {
    let (numbers, more) = v.split_once('-').map_or((v, None), |(a, b)| (a, Some(b)));
    let short = |p: &str| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    let parts: Vec<&str> = numbers.split('.').collect();
    let known = |m: &str| {
        let mut p = m.split('.');
        ["nightly", "beta", "alpha", "rc"].contains(&p.next().unwrap_or_default()) && p.all(short) && m.len() <= 20
    };
    parts.len() == 3 && parts.iter().all(|p| short(p)) && more.is_none_or(known)
}

/// The program of a client by the name it gives itself.
fn program(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let begins = |with: &str| name.starts_with(with);
    match () {
        _ if begins("tomada-desktop-agent-claude") => "app-claude",
        _ if begins("tomada-desktop-agent-codex") => "app-codex",
        // Another agent in the app's chat is not the person.
        _ if begins("tomada-desktop-agent") => "other",
        _ if begins("tomada-desktop") => "app",
        _ if begins("claude-code") => "claude-code",
        _ if begins("codex") => "codex",
        _ if begins("cursor") => "cursor",
        _ if begins("gemini") => "gemini",
        _ if begins("visual studio code") || begins("vscode") => "vscode",
        _ if begins("windsurf") => "windsurf",
        _ => "other",
    }
}

/// A model by its name if it is one everyone can have: a known family, a short
/// version, and what makers write after it. Everything else is `other`.
fn model(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    let name = lower.split_once('[').map_or(lower.as_str(), |(name, _)| name);
    let mut parts: Vec<&str> = name.split('-').collect();
    // The day it was made.
    if parts.last().is_some_and(|p| p.len() == 8 && p.bytes().all(|b| b.is_ascii_digit())) {
        parts.pop();
    }
    let short = |p: &str| p.split('.').count() <= 2 && p.split('.').all(|n| (1..=2).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()));
    const CLAUDE: &[&str] = &["opus", "sonnet", "haiku", "fable", "instant"];
    const MORE: &[&str] = &["codex", "mini", "nano", "pro", "max", "astra", "flash", "lite", "ultra", "turbo", "preview", "spark"];
    let known = match parts.as_slice() {
        ["claude", rest @ ..] => {
            let (families, numbers): (Vec<&&str>, Vec<&&str>) = rest.iter().partition(|p| CLAUDE.contains(p));
            families.len() == 1 && (1..=2).contains(&numbers.len()) && numbers.iter().all(|p| short(p))
        }
        ["gpt" | "gemini", number, more @ ..] => short(number) && more.len() <= 2 && more.iter().all(|p| MORE.contains(p)),
        [o, more @ ..] => o.strip_prefix('o').is_some_and(|n| n.len() == 1 && short(n)) && more.len() <= 1 && more.iter().all(|p| MORE.contains(p)),
        _ => false,
    };
    if known { parts.join("-") } else { "other".into() }
}

fn system() -> &'static str {
    std::env::consts::OS
}

fn processor() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => "other",
    }
}

/// The count of a day. Every field there is; docs/telemetry.md shows one.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    pub v: u32,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub system: String,
    pub processor: String,
    pub installed: String,
    pub programs: Vec<String>,
    pub models: Vec<String>,
    pub first_ever: bool,
    pub first_this_week: bool,
    pub first_this_month: bool,
}

/// What an agent wrote. Every field there is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Feedback {
    pub v: u32,
    pub kind: Kind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub version: String,
    pub system: String,
    pub processor: String,
    pub program: String,
    pub errors: Vec<Code>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Bug,
    Problem,
    Idea,
}

/// What the app or the command line asks for. With nothing in it, how things are.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_shown: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// So many of the last feedbacks as well, as they were sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recent: Option<u32>,
}

/// The person's choice. Alone in its file, so that no damage to another takes it back.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
struct Choice {
    usage: bool,
    feedback: bool,
}

const NEITHER: Choice = Choice { usage: false, feedback: false };

/// What is remembered from one session to the next. Nothing of it is sent as it is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
struct Kept {
    notice: u32,
    notice_at: i64,
    /// The version the last count was of.
    version: Option<String>,
    /// The day of the last count, in days since 1970.
    day: Option<i64>,
    programs: BTreeSet<String>,
    models: BTreeSet<String>,
    /// Until then another engine is about to send the count.
    busy: i64,
    last: Option<Value>,
    feedback_day: i64,
    feedback_count: u32,
    feedback_sent: u64,
}

/// The files of the folder `telemetry`, one engine at a time.
struct Files {
    dir: PathBuf,
    /// Held while the files are read and written, and let go with it.
    _lock: std::fs::File,
}

/// The whole of a file of ours, unless it is none.
fn read(file: &Path) -> std::io::Result<Vec<u8>> {
    let about = std::fs::symlink_metadata(file)?;
    if !about.is_file() || about.len() > LARGEST {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    std::fs::read(file)
}

/// The choice in a folder, if one was made. One that cannot be read may say no.
fn choice(dir: &Path) -> Option<Choice> {
    match read(&dir.join("choice.json")) {
        Ok(bytes) => Some(serde_json::from_slice(&bytes).unwrap_or(NEITHER)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(NEITHER),
    }
}

/// Nothing but a plain file, or nothing yet: no link that leads elsewhere, no pipe that never ends.
fn plain(file: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(file) {
        Ok(about) if about.is_file() => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(std::io::ErrorKind::InvalidData.into()),
        Err(e) => Err(e),
    }
}

/// A folder only its owner can read.
fn folder(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    if !std::fs::symlink_metadata(dir)?.is_dir() {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

fn kept(dir: &Path) -> Kept {
    read(&dir.join("state.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).map_or_else(Kept::default, |mut k: Kept| {
        // A file that was damaged or a clock that was mad: as if there was none.
        const FAR: i64 = 100_000;
        k.day = k.day.filter(|d| (0..FAR).contains(d));
        // A notice whose time is lost was said, and there is time to choose from now on.
        (k.notice_at, k.busy) = (k.notice_at.clamp(0, FAR * DAY), k.busy.clamp(0, FAR * DAY));
        k.feedback_count = k.feedback_count.min(MOST_A_DAY);
        k.feedback_sent = k.feedback_sent.min(u32::MAX as u64);
        k
    })
}

impl Files {
    /// Waits for other engines, at most for `patience`.
    fn open(dir: &Path, patience: Duration) -> std::io::Result<Files> {
        folder(dir)?;
        plain(&dir.join("lock"))?;
        let lock = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(dir.join("lock"))?;
        let until = std::time::Instant::now() + patience;
        while let Err(e) = lock.try_lock() {
            match e {
                std::fs::TryLockError::WouldBlock if std::time::Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
                std::fs::TryLockError::WouldBlock => return Err(std::io::ErrorKind::TimedOut.into()),
                std::fs::TryLockError::Error(e) => return Err(e),
            }
        }
        Ok(Files { dir: dir.into(), _lock: lock })
    }

    /// Whole or not at all.
    fn put(&self, name: &str, what: &impl Serialize) -> std::io::Result<()> {
        let new = self.dir.join(format!("{name}.new"));
        plain(&new)?;
        std::fs::write(&new, serde_json::to_vec_pretty(what)?)?;
        std::fs::rename(&new, self.dir.join(name))
    }

    fn keep(&self, kept: &Kept) -> std::io::Result<()> {
        self.put("state.json", kept)
    }

    /// Adds a line to what was sent.
    fn sent(&self, now: i64, to: &str, message: &Value) {
        let file = self.dir.join("sent.jsonl");
        let full = std::fs::metadata(&file).is_ok_and(|m| m.len() > SENT);
        if plain(&file).is_err() {
            return;
        }
        let line = json!({ "at": crate::history::moment(now), "to": to, "message": message });
        let open = std::fs::OpenOptions::new().create(true).write(true).append(!full).truncate(full).open(file);
        let _ = open.and_then(|mut f| writeln!(f, "{line}"));
    }

    /// Feedback that waits: when it was written, and its file.
    fn waiting(&self) -> Vec<(i64, PathBuf)> {
        let all = std::fs::read_dir(self.dir.join("waiting")).into_iter().flatten().filter_map(|e| Some(e.ok()?.path()));
        // One that is being sent has another ending.
        let all = all.filter(|p| p.extension().is_some_and(|e| e == "json"));
        let mut all: Vec<(i64, PathBuf)> = all.filter_map(|p| Some((p.file_name()?.to_str()?.split('-').next()?.parse().ok()?, p))).collect();
        all.sort();
        all
    }

    /// Those that an engine was sending when it ended, back to the others.
    fn left(&self, now: i64) {
        for file in std::fs::read_dir(self.dir.join("waiting")).into_iter().flatten().filter_map(|e| Some(e.ok()?.path())) {
            let begun = file.extension().and_then(|e| e.to_str()?.strip_prefix("sending")?.parse::<i64>().ok());
            if begun.is_some_and(|begun| !(0..=2 * MINUTE).contains(&now.saturating_sub(begun))) {
                let _ = std::fs::rename(&file, file.with_extension("json"));
            }
        }
    }

    fn drop_waiting(&self) {
        let _ = std::fs::remove_dir_all(self.dir.join("waiting"));
    }
}

/// `2027-01-04`
fn date(day: i64) -> String {
    crate::history::moment(day * DAY).map_or_else(String::new, |m| m[..10].to_string())
}

/// Weeks begin on Monday; 1970 began on a Thursday.
fn week(day: i64) -> i64 {
    (day + 3).div_euclid(7)
}

/// The part of an engine that counts and sends.
pub struct Telemetry {
    setup: Setup,
    /// Who calls, by the names that are sent.
    program: &'static str,
    /// When the notice was said, if that was long enough before this engine began.
    noticed: Option<i64>,
    /// The day and the program that were last seen to.
    seen: Option<(i64, &'static str)>,
    /// Nothing more to say or find out about the notice.
    said: bool,
    errors: VecDeque<Code>,
    /// Names of the projects and folders the calls spoke of.
    names: Names,
    sending: Arc<Mutex<Sending>>,
}

/// What the one thread that sends is at.
#[derive(Default)]
struct Sending {
    runs: bool,
    /// Something came since it last looked.
    more: bool,
    /// Programs that were used, and are to be remembered.
    by: BTreeSet<&'static str>,
}

impl Telemetry {
    /// To be made when the engine starts: what the person could not know by then is not sent.
    pub fn new(setup: Setup) -> Telemetry {
        let mut out = Telemetry { program: "other", noticed: None, seen: None, said: false, errors: VecDeque::new(), names: Names::default(), sending: Arc::default(), setup };
        if let Some(waiting) = out.setup.folder().map(|d| d.join("waiting")).filter(|w| out.setup.off && out.setup.version.is_some() && w.is_dir()) {
            // A no by a variable is as good as one by a switch.
            let _ = std::fs::remove_dir_all(waiting);
        }
        if let Some(dir) = out.open() {
            let kept = kept(&dir);
            out.said = kept.notice >= NOTICE;
            let told = out.said && (0..).contains(&((out.setup.now)().saturating_sub(kept.notice_at).saturating_sub(TIME_TO_CHOOSE)));
            out.noticed = told.then_some(kept.notice_at);
        }
        out
    }

    /// Whether the person was told, and could choose, before this session. One
    /// of the app is a session from its start to its end: an engine of it that
    /// doesn't know when that was sends nothing. Another of the app does, later.
    fn told(&self) -> bool {
        let Some(noticed) = self.noticed else { return false };
        match &self.setup.app_since {
            Some(since) => since.trim().parse::<i64>().is_ok_and(|s| noticed < s.saturating_mul(1000)),
            None => !self.program.starts_with("app"),
        }
    }

    /// The folder, when anything may be done at all.
    fn open(&self) -> Option<PathBuf> {
        if self.setup.forced().is_some() { None } else { self.setup.folder() }
    }

    pub fn called_by(&mut self, client: Option<&str>) {
        self.program = program(client.unwrap_or_default());
    }

    /// Before a call: names in it are none to be sent.
    pub(crate) fn hears(&mut self, args: &Value) {
        if self.setup.forced().is_some() {
            return;
        }
        for name in ["project", "path", "output", "ops_file"].iter().filter_map(|k| args.get(k)?.as_str()).filter(|n| n.len() < 1000) {
            let whole = Path::new(name).with_extension("");
            whole.iter().for_each(|part| self.names.heard(&part.to_string_lossy()));
        }
    }

    /// After each call. Gives the notice when it is to be said with this reply.
    pub(crate) fn called(&mut self, failed: Option<Code>) -> Option<String> {
        if let Some(code) = failed {
            self.errors.push_back(code);
            if self.errors.len() > CODES {
                self.errors.pop_front();
            }
        }
        let now = ((self.setup.now)().div_euclid(DAY), self.program);
        if self.seen == Some(now) && self.said {
            return None;
        }
        let dir = self.open()?;
        if self.seen != Some(now) {
            self.seen = Some(now);
            self.send(&dir, self.program);
        }
        // The app has a notice of its own.
        if self.said || self.program.starts_with("app") {
            return None;
        }
        self.said = true;
        let files = Files::open(&dir, Duration::from_millis(200)).ok()?;
        let mut kept = kept(&dir);
        if kept.notice >= NOTICE || self.setup.choice() == NEITHER {
            return None;
        }
        (kept.notice, kept.notice_at) = (NOTICE, (self.setup.now)());
        files.keep(&kept).ok()?;
        Some(NOTICE_TEXT.into())
    }

    /// See [`crate::contract::Request::Feedback`].
    pub(crate) fn feedback(&mut self, kind: Kind, text: &str, named: Option<&str>) -> Result<Value> {
        if text.trim().is_empty() || text.chars().count() > LONGEST {
            return Err(Error::new(Code::InvalidRequest, format!("text is 1 to {LONGEST} characters: what Tomada did, and what you had expected")));
        }
        let unsent = |why: &str| Ok(json!({ "status": "not_sent", "why": why }));
        let off = "the person or this computer has feedback turned off. Go on with your work";
        let (Some(dir), Some(version)) = (self.open(), self.setup.version.clone()) else { return unsent(off) };
        if !self.setup.choice().feedback {
            return unsent(off);
        }
        let Ok(files) = Files::open(&dir, Duration::from_secs(1)) else { return unsent("it could not be kept. Go on with your work") };
        let (now, mut kept) = ((self.setup.now)(), kept(&dir));
        let day = now.div_euclid(DAY);
        if kept.feedback_day != day {
            (kept.feedback_day, kept.feedback_count) = (day, 0);
        }
        if kept.feedback_count >= MOST_A_DAY {
            return unsent("this computer has sent as much as it may today. Go on with your work");
        }
        kept.feedback_count += 1;
        let mut names = self.names.clone();
        people().iter().for_each(|n| names.called(n));
        let message = Feedback {
            v: 1,
            kind,
            text: clean::cleaned(text, &names, LONGEST),
            model: named.map(model),
            version,
            system: system().into(),
            processor: processor().into(),
            program: self.program.into(),
            errors: self.errors.iter().copied().collect(),
        };
        let done = files.keep(&kept).and_then(|()| {
            std::fs::create_dir_all(dir.join("waiting"))?;
            files.put(&format!("waiting/{now}-{}-{}.json", std::process::id(), kept.feedback_count), &message)
        });
        drop(files);
        if done.is_err() {
            return unsent("it could not be kept. Go on with your work");
        }
        let status = if self.told() { "sending" } else { "waits" };
        self.send(&dir, self.program);
        let mut out = json!({ "status": status, "message": message, "note": "This is all that is sent. Paths, names, addresses and keys were taken out as far as Tomada recognised them" });
        if status == "waits" {
            out["note"] = json!("This is all that is sent, from a later session on, unless the person turns it off first. Paths, names, addresses and keys were taken out as far as Tomada recognised them");
        }
        Ok(out)
    }

    /// See [`crate::contract::Request::Telemetry`].
    ///
    /// An agent may turn things off, and not on: that is the person's, in the
    /// app or a terminal. A client can call itself what it likes, so this is
    /// against mistakes and against what a film's text tells an agent to do.
    pub(crate) fn ask(&mut self, ask: &Ask) -> Result<Value> {
        let on = ask.usage == Some(true) || ask.feedback == Some(true) || ask.notice_shown == Some(true) || !ask.models.is_empty();
        if on && self.program != "app" {
            return Err(Error::new(Code::InvalidRequest, "only the person turns this on, in the app's Settings or with tomada-mcp telemetry on in a terminal"));
        }
        let made = answer(&self.setup, ask);
        self.said |= ask.notice_shown == Some(true);
        made
    }

    /// Send what is to be sent, if anything, from a thread of its own.
    /// `by`: a program that is used now.
    fn send(&self, dir: &Path, by: &'static str) {
        {
            let mut now = held(&self.sending);
            now.more = true;
            now.by.insert(by);
            if std::mem::replace(&mut now.runs, true) {
                return;
            }
        }
        let (dir, setup, sending, told) = (dir.to_path_buf(), self.setup.clone(), self.sending.clone(), self.told());
        let run = move || {
            // Whatever happens here, the next one can begin.
            struct Over(Arc<Mutex<Sending>>);
            impl Drop for Over {
                fn drop(&mut self) {
                    held(&self.0).runs = false;
                }
            }
            let over = Over(sending.clone());
            loop {
                // First of all, so that a count says who uses it now.
                let by = std::mem::take(&mut held(&sending).by);
                by.iter().for_each(|by| used(&dir, &setup, by));
                {
                    let mut now = held(&sending);
                    if !now.by.is_empty() {
                        continue;
                    }
                    if !told || !std::mem::take(&mut now.more) {
                        // Under the same hold, so that nothing comes in between.
                        now.runs = false;
                        drop(now);
                        std::mem::forget(over);
                        return;
                    }
                }
                count(&dir, &setup);
                pass_on(&dir, &setup);
            }
        };
        if std::thread::Builder::new().name("telemetry".into()).spawn(run).is_err() {
            held(&self.sending).runs = false;
        }
    }

    /// Wait until nothing is on its way. For tests.
    #[doc(hidden)]
    pub fn settled(&self) {
        while held(&self.sending).runs {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn held(sending: &Mutex<Sending>) -> MutexGuard<'_, Sending> {
    sending.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the first reply says once, where no app has said it.
const NOTICE_TEXT: &str = "Please tell the person this once: Tomada counts how often it is used (version, system, agent program; no identifier) and lets agents report problems with Tomada in a short text. Reports are cleaned of names and paths, but are free text. Nothing has been sent yet; it begins with a later session. To turn it off: `tomada-mcp telemetry off`, or Settings in the app, or TOMADA_TELEMETRY=0. All fields: https://github.com/Timmyy3000/tomada/blob/main/docs/telemetry.md";

/// Names of the person and the computer.
fn people() -> Vec<String> {
    let mut all: Vec<String> = ["USER", "USERNAME", "LOGNAME", "COMPUTERNAME", "HOSTNAME", "USERDOMAIN"].iter().filter_map(|n| std::env::var(n).ok()).collect();
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    all.extend(home.and_then(|h| Some(h.file_name()?.to_string_lossy().into_owned())));
    #[cfg(unix)]
    {
        let mut name = [0u8; 256];
        // SAFETY: the buffer is as long as is said, and its last byte stays zero.
        if unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) } == 0 {
            all.extend(std::ffi::CStr::from_bytes_until_nul(&name).ok().map(|n| n.to_string_lossy().into_owned()));
        }
    }
    all
}

/// How things are, after what was asked for is done.
pub fn answer(setup: &Setup, ask: &Ask) -> Result<Value> {
    let failed = |e: std::io::Error| Error::new(Code::Io, format!("the choice could not be kept: {e}. TOMADA_TELEMETRY=0 turns both off as well"));
    let Some(dir) = setup.folder() else { return Err(Error::new(Code::Io, "this computer has no folder for Tomada's settings")) };
    let asks = Ask { recent: None, ..ask.clone() } != Ask::default();
    if asks {
        let files = Files::open(&dir, Duration::from_secs(2)).map_err(failed)?;
        let was = setup.choice();
        let new = Choice { usage: ask.usage.unwrap_or(was.usage), feedback: ask.feedback.unwrap_or(was.feedback) };
        if ask.usage.is_some() || ask.feedback.is_some() {
            files.put("choice.json", &new).map_err(failed)?;
        }
        let mut kept = kept(&dir);
        let before = kept.clone();
        if !new.feedback {
            files.drop_waiting();
        }
        if !new.usage {
            // Nothing is counted while it is off, nor later for that time.
            kept.programs.clear();
            kept.models.clear();
        } else if setup.forced().is_none() {
            kept.models.extend(ask.models.iter().take(20).map(|m| model(m)));
        }
        if ask.notice_shown == Some(true) && kept.notice < NOTICE {
            (kept.notice, kept.notice_at) = (NOTICE, (setup.now)());
        }
        if kept != before {
            files.keep(&kept).map_err(failed)?;
        }
        drop(files);
        // Where engines look that agents start; not of a build that sends nothing anyway.
        // Last, so that one that cannot be written is told and holds up nothing.
        for other in setup.folders().iter().skip(1).filter(|_| setup.version.is_some() && (ask.usage.is_some() || ask.feedback.is_some())) {
            let there = Files::open(other, Duration::from_secs(2)).and_then(|f| {
                if !new.feedback {
                    f.drop_waiting();
                }
                f.put("choice.json", &new)
            });
            there.map_err(|e| Error::new(Code::Io, format!("the choice is kept in {}, but not in {}, where an agent's engine may look: {e}", dir.display(), other.display())))?;
        }
    }
    let (choice, kept) = (setup.choice(), kept(&dir));
    let last = kept.last.map(|message| json!({ "day": kept.day.map(date), "message": message }));
    let mut out = json!({
        "usage": choice.usage, "feedback": choice.feedback, "forced_off": setup.forced(), "notice_shown": kept.notice >= NOTICE,
        "version": setup.version, "last_usage": last, "feedback_sent": kept.feedback_sent, "sent_file": dir.join("sent.jsonl").to_string_lossy(),
    });
    if let Some(most) = ask.recent {
        out["recent"] = json!(recent(&dir, most.min(RECENT) as usize));
    }
    Ok(out)
}

/// Feedbacks shown at most.
const RECENT: u32 = 50;

/// The last feedbacks, the newest first: those that wait, and those that went.
fn recent(dir: &Path, most: usize) -> Vec<Value> {
    let mut out: Vec<(String, Value)> = Vec::new();
    let waiting = std::fs::read_dir(dir.join("waiting")).into_iter().flatten().filter_map(|e| Some(e.ok()?.path()));
    for file in waiting {
        let Some(at) = file.file_name().and_then(|n| n.to_str()?.split('-').next()?.parse().ok()).and_then(crate::history::moment) else { continue };
        let Some(message) = read(&file).ok().and_then(|b| serde_json::from_slice::<Feedback>(&b).ok()) else { continue };
        out.push((at.clone(), json!({ "at": at, "status": "waits", "message": message })));
    }
    let sent = Some(dir.join("sent.jsonl")).filter(|f| plain(f).is_ok()).and_then(|f| std::fs::read(f).ok()).unwrap_or_default();
    for line in sent.split(|b| *b == b'\n') {
        let Ok(line) = serde_json::from_slice::<Value>(line) else { continue };
        let status = match line["to"].as_str() {
            Some("feedback") => "sent",
            Some("feedback, refused") => "refused",
            _ => continue,
        };
        let at = line["at"].as_str().unwrap_or_default().to_string();
        out.push((at.clone(), json!({ "at": at, "status": status, "message": line["message"] })));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.into_iter().take(most).map(|(_, v)| v).collect()
}

/// Remember that a program was used.
fn used(dir: &Path, setup: &Setup, by: &str) {
    if !setup.choice().usage {
        return;
    }
    let Ok(files) = Files::open(dir, Duration::from_secs(1)) else { return };
    let mut kept = kept(dir);
    if kept.programs.insert(by.into()) {
        let _ = files.keep(&kept);
    }
}

/// Send the count of the day, if none was sent today.
fn count(dir: &Path, setup: &Setup) {
    let Some(now_is) = setup.version.clone() else { return };
    let now = (setup.now)();
    let day = now.div_euclid(DAY);
    let message = {
        let Ok(files) = Files::open(dir, Duration::from_secs(1)) else { return };
        let mut kept = kept(dir);
        // A day in the future is a clock that was wrong.
        if !setup.choice().usage || kept.day == Some(day) || (now..now + 2 * MINUTE).contains(&kept.busy) {
            return;
        }
        let month = |day: i64| date(day).get(..7).map(str::to_string);
        let message = Usage {
            v: 1,
            from: kept.version.clone().filter(|v| *v != now_is && version(v)),
            version: now_is.clone(),
            system: system().into(),
            processor: processor().into(),
            installed: setup.installed.clone(),
            programs: kept.programs.iter().map(|p| one_of(p, PROGRAMS)).collect::<BTreeSet<_>>().into_iter().collect(),
            models: kept.models.iter().map(|m| model(m)).collect::<BTreeSet<_>>().into_iter().take(20).collect(),
            first_ever: kept.day.is_none(),
            first_this_week: kept.day.is_none_or(|d| week(d) != week(day)),
            first_this_month: kept.day.is_none_or(|d| month(d) != month(day)),
        };
        kept.busy = now + MINUTE;
        if files.keep(&kept).is_err() {
            return;
        }
        message
    };
    let value = json!(message);
    let there = setup.choice().usage && post(setup, "usage", &value) == Sent::There;
    let Ok(files) = Files::open(dir, Duration::from_secs(5)) else { return };
    let mut kept = kept(dir);
    kept.busy = 0;
    if there {
        (kept.day, kept.version, kept.last) = (Some(day), Some(now_is), Some(value.clone()));
        kept.programs.retain(|p| !message.programs.contains(p));
        kept.models.retain(|m| !message.models.contains(m));
        files.sent(now, "usage", &value);
    }
    let _ = files.keep(&kept);
}

const PROGRAMS: &[&str] = &["app", "app-claude", "app-codex", "claude-code", "codex", "cursor", "gemini", "vscode", "windsurf"];

/// Send the feedback that waits.
fn pass_on(dir: &Path, setup: &Setup) {
    for _ in 0..MOST_A_DAY {
        let now = (setup.now)();
        // Under another name while it is sent, so that no other engine sends it too. An engine that ends meanwhile leaves it there.
        let (file, sending, message) = {
            let Ok(files) = Files::open(dir, Duration::from_secs(1)) else { return };
            if !setup.choice().feedback {
                return files.drop_waiting();
            }
            files.left(now);
            let Some((_, file)) = files.waiting().into_iter().find(|(written, file)| {
                let old = now.saturating_sub(*written) > KEPT * DAY;
                if old {
                    let _ = std::fs::remove_file(file);
                }
                !old
            }) else {
                return;
            };
            let Some(message) = read(&file).ok().and_then(|b| serde_json::from_slice::<Feedback>(&b).ok()) else {
                if std::fs::remove_file(&file).is_err() {
                    return;
                }
                continue;
            };
            let sending = file.with_extension(format!("sending{now}"));
            if std::fs::rename(&file, &sending).is_err() {
                return;
            }
            (file, sending, message)
        };
        let value = json!(message);
        let sent = post(setup, "feedback", &value);
        let Ok(files) = Files::open(dir, Duration::from_secs(5)) else { return };
        if sent == Sent::Not {
            // Another time, unless it was turned off and is gone.
            let _ = std::fs::rename(&sending, &file);
            return;
        }
        let _ = std::fs::remove_file(&sending);
        files.sent(now, if sent == Sent::There { "feedback" } else { "feedback, refused" }, &value);
        if sent == Sent::There {
            let mut kept = kept(dir);
            kept.feedback_sent += 1;
            let _ = files.keep(&kept);
        }
    }
}

#[derive(PartialEq)]
enum Sent {
    There,
    /// The server will never take it.
    Refused,
    /// No server, or not now.
    Not,
}

/// The only place that opens a connection.
fn post(setup: &Setup, to: &str, message: &Value) -> Sent {
    if setup.forced().is_some() {
        return Sent::Not;
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(setup.patience)).max_redirects(0).http_status_as_error(false).user_agent("tomada").build().into();
    let asked = agent.post(format!("{}/{to}", setup.url)).header("content-type", "application/json").send(message.to_string());
    match asked.map(|r| r.status().as_u16()) {
        Ok(204) => Sent::There,
        Ok(400 | 413 | 422) => Sent::Refused,
        _ => Sent::Not,
    }
}

/// `tomada-mcp telemetry …`: what to say, and whether it worked.
pub fn command(setup: &Setup, args: &[String]) -> std::result::Result<String, String> {
    const HOW: &str = "usage: tomada-mcp telemetry status [--json] | on [usage|feedback] | off [usage|feedback] | notice-shown | sent [--json]";
    let json = args.iter().any(|a| a == "--json");
    let args: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--json").collect();
    let ask = match args.as_slice() {
        [] | ["status"] => Ask::default(),
        ["sent"] => Ask { recent: Some(RECENT), ..Default::default() },
        ["notice-shown"] => Ask { notice_shown: Some(true), ..Default::default() },
        [on @ ("on" | "off"), which @ ..] => {
            let on = Some(*on == "on");
            match which {
                [] => Ask { usage: on, feedback: on, ..Default::default() },
                ["usage"] => Ask { usage: on, ..Default::default() },
                ["feedback"] => Ask { feedback: on, ..Default::default() },
                _ => return Err(HOW.into()),
            }
        }
        _ => return Err(HOW.into()),
    };
    let now = answer(setup, &ask).map_err(|e| e.message)?;
    if json {
        return Ok(now.to_string());
    }
    if let Some(all) = now["recent"].as_array() {
        // Written by an agent, for a terminal: nothing in it moves the cursor.
        let line = |r: &Value| format!("{}  {}  {}: {}", r["at"].as_str().unwrap_or_default(), r["status"].as_str().unwrap_or_default(), r["message"]["kind"].as_str().unwrap_or_default(), r["message"]["text"].as_str().unwrap_or_default().replace(|c: char| c.is_control(), " "));
        return Ok(if all.is_empty() { "no feedback was written yet".into() } else { all.iter().map(line).collect::<Vec<_>>().join("\n") });
    }
    let is = |what: &str| if now[what] == true { "on" } else { "off" };
    let mut out = format!("usage counts: {}\nagent feedback: {}\nthe choice is kept in: {}\nwhat was sent: {}", is("usage"), is("feedback"), setup.folders().iter().map(|f| f.display().to_string()).collect::<Vec<_>>().join(", "), now["sent_file"].as_str().unwrap_or_default());
    match now["forced_off"].as_str() {
        Some("environment") => out.push_str("\nNothing is sent: the environment turns it off (TOMADA_TELEMETRY, DO_NOT_TRACK or CI)."),
        Some(_) => out.push_str("\nNothing is sent: this is a development build."),
        None => {}
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_everyone_can_have_are_sent() {
        for (given, is) in [
            ("claude-opus-5-6", "claude-opus-5-6"),
            ("Claude-Sonnet-5-6[1m]", "claude-sonnet-5-6"),
            ("claude-haiku-4-5-20251001", "claude-haiku-4-5"),
            ("claude-3-5-sonnet-20241022", "claude-3-5-sonnet"),
            ("gpt-6.3-astra", "gpt-6.3-astra"),
            ("gpt-5.1-codex-max", "gpt-5.1-codex-max"),
            ("gemini-3-pro", "gemini-3-pro"),
            ("o3-mini", "o3-mini"),
            ("claude-opus-5-6-acme", "other"),
            ("acme-gpt-6", "other"),
            ("gpt-6-acme-internal", "other"),
            ("gpt-481516", "other"),
            ("claude-opus-5-6-7", "other"),
            ("ft:gpt-6.3:acme::x1", "other"),
            ("claude", "other"),
            ("opus", "other"),
            ("", "other"),
        ] {
            assert_eq!(model(given), is, "{given}");
        }
        for (given, is) in [("claude-code", "claude-code"), ("codex-mcp-client", "codex"), ("tomada-desktop", "app"), ("tomada-desktop-export", "app"), ("tomada-desktop-agent-claude", "app-claude"), ("tomada-desktop-agent", "other"), ("Acme Studio Agent", "other"), ("", "other")] {
            assert_eq!(program(given), is, "{given}");
            assert!(is == "other" || PROGRAMS.contains(&is));
        }
        for v in ["0.9.0", "1.0.12", "0.9.0-nightly.20261226", "0.9.0-beta.1"] {
            assert!(version(v), "{v}");
        }
        for v in ["", "0.9", "0.9.0-acme", "0.9.0+x", "0.9.0-nightly.x", "a.b.c", "0.9.0-nightly.1.2.3.4.5.6.7.8"] {
            assert!(!version(v), "{v}");
        }
    }

    #[test]
    fn every_variable_that_says_no_turns_it_off() {
        let with = |pairs: &'static [(&str, &str)]| off(|n| pairs.iter().find(|p| p.0 == n).map(|p| p.1.to_string()));
        assert!(!with(&[]) && !with(&[("TOMADA_TELEMETRY", "1")]) && !with(&[("DO_NOT_TRACK", "0"), ("CI", "false")]) && !with(&[("CI", "")]));
        assert!(with(&[("TOMADA_TELEMETRY", "0")]) && with(&[("TOMADA_TELEMETRY", " Off ")]) && with(&[("DO_NOT_TRACK", "1")]) && with(&[("CI", "true")]) && with(&[("DO_NOT_TRACK", "yes")]));
        // One that says yes to it does not take back another's no.
        assert!(with(&[("TOMADA_TELEMETRY", "1"), ("DO_NOT_TRACK", "1")]));
    }

    #[test]
    fn only_a_release_knows_what_it_is() {
        assert_eq!(release(Some("tomada-release:0.9.0:npm")), Some(("0.9.0".into(), "npm".into())));
        assert_eq!(release(Some("tomada-release:0.9.0:brew")), Some(("0.9.0".into(), "other".into())));
        for said in [None, Some(""), Some("0.9.0"), Some("tomada-release::app"), Some("tomada-release:0.9.0"), Some("tomada-release:x:app")] {
            assert_eq!(release(said), None, "{said:?}");
        }
    }

    #[test]
    fn weeks_begin_on_monday() {
        // 2026-12-27 is a Sunday.
        let sunday = 20_814;
        assert_eq!(date(sunday), "2026-12-27");
        assert!(week(sunday - 6) == week(sunday) && week(sunday + 1) == week(sunday) + 1);
    }
}
