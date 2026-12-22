//! What a live preview was doing when it stood still. The drawing thread says
//! each step as it begins it. A second thread looks on while a film plays, and
//! when no frame was handed over for half a second it writes on standard error
//! where the first one is and how every open decoder stands. When the next frame
//! is there, a line says what the time went on.
//!
//! Media are named by the start of their hash. Names and folders of files are
//! taken out of what FFmpeg said. Outside a live preview nothing of this runs.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// How long no frame may come before that is written down.
const MOST: Duration = Duration::from_millis(500);
/// How often the second thread looks.
const EVERY: Duration = Duration::from_millis(50);
/// The most that is kept of what one decoder said.
const SAID: usize = 2 << 10;

static ON: AtomicBool = AtomicBool::new(false);
static DESK: Mutex<Desk> = Mutex::new(Desk { playing: None, stage: "", since: None, spent: Vec::new(), decoders: Vec::new() });
static RUNG: Condvar = Condvar::new();

struct Desk {
    playing: Option<Playing>,
    /// What the drawing thread is at, and since when.
    stage: &'static str,
    since: Option<Instant>,
    /// What the time went on since the last frame.
    spent: Vec<(&'static str, Duration)>,
    decoders: Vec<Weak<Decoder>>,
}

struct Playing {
    request: i32,
    frame: i32,
    clips: usize,
    /// When a frame was last handed over, or the request begun.
    handed: Instant,
    /// Lines written since then.
    told: u32,
}

impl Desk {
    /// The next step begins, or with the same name the one under way goes on.
    fn turn(&mut self, stage: &'static str) {
        let now = Instant::now();
        if let Some(since) = self.since.replace(now) {
            let (stage, took) = (self.stage, now - since);
            match self.spent.iter_mut().find(|(s, _)| *s == stage) {
                Some((_, sum)) => *sum += took,
                None => self.spent.push((stage, took)),
            }
        }
        self.stage = stage;
    }

    /// The steps since the last frame, the longest first.
    fn spent(&self) -> String {
        let mut spent: Vec<_> = self.spent.iter().filter(|(_, took)| took.as_millis() > 0).collect();
        spent.sort_by_key(|(_, took)| std::cmp::Reverse(*took));
        match spent.is_empty() {
            true => "nothing".to_string(),
            false => spent.iter().map(|(stage, took)| format!("{stage} {} ms", took.as_millis())).collect::<Vec<_>>().join(", "),
        }
    }

    /// The line that is due, if one is: after half a second, and again after four times as long.
    fn due(&mut self) -> Option<String> {
        let playing = self.playing.as_mut()?;
        let still = playing.handed.elapsed();
        if still < MOST * 4u32.pow(playing.told.min(6)) {
            return None;
        }
        playing.told += 1;
        let (request, frame, clips) = (playing.request, playing.frame, playing.clips);
        let here = self.since.map_or(0, |since| since.elapsed().as_millis());
        Some(format!("[tomada] live: no frame for {} ms: request {request}, frame {frame}, {clips} clips, for {here} ms at: {}; before that: {}", still.as_millis(), self.stage, self.spent()))
    }
}

fn look() -> MutexGuard<'static, Desk> {
    DESK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Look on from now on, in this process.
pub fn watch() {
    if !ON.swap(true, Ordering::SeqCst) {
        // Without a thread only the lines at the end of a gap are written.
        let _ = std::thread::Builder::new().name("tomada-live-watch".into()).spawn(attend);
    }
}

fn attend() {
    loop {
        let mut desk = look();
        while desk.playing.is_none() {
            desk = RUNG.wait(desk).unwrap_or_else(|e| e.into_inner());
        }
        let due = desk.due();
        // Looked at once the desk is free: the drawing thread may be writing in one of them.
        let decoders: Vec<Arc<Decoder>> = if due.is_some() { desk.decoders.iter().filter_map(Weak::upgrade).collect() } else { Vec::new() };
        drop(desk);
        if let Some(line) = due {
            let decoders: Vec<String> = decoders.iter().map(|d| d.told()).collect();
            eprintln!("{line}; decoders: {}", if decoders.is_empty() { "none".to_string() } else { decoders.join("; ") });
        }
        std::thread::sleep(EVERY);
    }
}

fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The drawing thread begins a step.
pub fn stage(stage: &'static str) {
    if on() {
        look().turn(stage);
    }
}

/// A film begins to play.
pub fn play(request: i32, frame: i32) {
    if on() {
        let mut desk = look();
        desk.spent.clear();
        desk.since = None;
        desk.turn("beginning");
        desk.playing = Some(Playing { request, frame, clips: 0, handed: Instant::now(), told: 0 });
        RUNG.notify_all();
    }
}

/// It plays no more.
pub fn stop() {
    if on() {
        let mut desk = look();
        desk.playing = None;
        desk.turn("resting");
    }
}

/// This frame is next.
pub fn drawing(frame: i32) {
    if let Some(playing) = on().then(look).as_mut().and_then(|desk| desk.playing.as_mut()) {
        playing.frame = frame;
    }
}

/// So many clips are in it.
pub fn clips(clips: usize) {
    if let Some(playing) = on().then(look).as_mut().and_then(|desk| desk.playing.as_mut()) {
        playing.clips = clips;
    }
}

/// A frame was handed over.
pub fn handed() {
    if !on() {
        return;
    }
    let line = {
        let mut desk = look();
        let stage = desk.stage;
        desk.turn(stage);
        let spent = desk.spent();
        desk.spent.clear();
        let Some(playing) = desk.playing.as_mut() else { return };
        let still = playing.handed.elapsed();
        (playing.handed, playing.told) = (Instant::now(), 0);
        (still >= MOST).then(|| format!("[tomada] live: request {}, frame {}, {} clips: handed over after {} ms without a frame, spent on: {spent}", playing.request, playing.frame, playing.clips, still.as_millis()))
    };
    if let Some(line) = line {
        eprintln!("{line}");
    }
}

/// What is known of one decoder of a live preview.
pub struct Decoder {
    /// The start of its media's hash.
    media: String,
    file: PathBuf,
    facts: Mutex<Facts>,
}

struct Facts {
    started: Instant,
    /// How long its first frame took to come.
    first: Option<Duration>,
    wanted: Option<i64>,
    last: Option<i64>,
    refused: Option<String>,
    ended: Option<String>,
    said: String,
    /// It says no more.
    silent: bool,
}

impl Decoder {
    pub fn new(media: &str, file: &Path) -> Arc<Decoder> {
        let facts = Facts { started: Instant::now(), first: None, wanted: None, last: None, refused: None, ended: None, said: String::new(), silent: false };
        let decoder = Arc::new(Decoder { media: media.chars().take(12).collect(), file: file.to_path_buf(), facts: Mutex::new(facts) });
        if on() {
            let mut desk = look();
            desk.decoders.retain(|d| d.strong_count() > 0);
            desk.decoders.push(Arc::downgrade(&decoder));
        }
        decoder
    }

    fn facts(&self) -> MutexGuard<'_, Facts> {
        self.facts.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Its program is started once more.
    pub fn again(&self) {
        let mut facts = self.facts();
        (facts.started, facts.first, facts.last, facts.silent) = (Instant::now(), None, None, false);
    }

    pub fn wants(&self, frame: i64) {
        self.facts().wanted = Some(frame);
    }

    pub fn gave(&self, frame: i64) {
        let mut facts = self.facts();
        if facts.first.is_none() {
            facts.first = Some(facts.started.elapsed());
        }
        facts.last = Some(frame);
    }

    /// It was open and another was started all the same.
    pub fn refused(&self, why: String) {
        self.facts().refused = Some(why);
    }

    /// Its program ended by itself.
    pub fn ended(&self, how: String) {
        // What it said last may still be on its way.
        for _ in 0..20 {
            if self.facts().silent {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        self.facts().ended = Some(how);
    }

    /// Read what it says until it ends. Always to the end: a program that nobody listens to waits.
    pub fn listen(&self, from: impl Read) {
        let (mut from, mut line) = (BufReader::new(from), Vec::new());
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let said = without_names(&String::from_utf8_lossy(&line), [self.file.as_path()]);
            line.clear();
            let mut facts = self.facts();
            if facts.said.len() + said.len() < SAID {
                if !facts.said.is_empty() {
                    facts.said.push_str(" | ");
                }
                facts.said.push_str(&said);
            }
        }
        self.facts().silent = true;
    }

    /// All of it, in a line.
    pub fn told(&self) -> String {
        let facts = self.facts();
        let frame = |frame: Option<i64>| frame.map_or("none".to_string(), |frame| frame.to_string());
        let first = facts.first.map_or("no frame yet".to_string(), |first| format!("first frame after {} ms", first.as_millis()));
        let mut out = format!("{} wanted {}, last {}, started {} ms ago, {first}", self.media, frame(facts.wanted), frame(facts.last), facts.started.elapsed().as_millis());
        if let Some(why) = &facts.refused {
            out += &format!(", not used: {why}");
        }
        if let Some(how) = &facts.ended {
            out += &format!(", ended: {how}");
        }
        if !facts.said.is_empty() {
            out += &format!(", said: {}", facts.said);
        }
        out
    }
}

/// What a program said about these files, without their names, their folders or any other path.
/// The names of all of them go first, the longest before those that are part of it: what is
/// left of a path is known by its slashes, and a folder with a space in it would be cut in two.
pub fn without_names<'a>(said: &str, files: impl IntoIterator<Item = &'a Path>) -> String {
    let names = files.into_iter().flat_map(|file| [Some(file.as_os_str()), file.parent().map(Path::as_os_str), file.file_name(), file.file_stem()]);
    let mut names: Vec<String> = names.flatten().map(|name| name.to_string_lossy().into_owned()).filter(|name| !name.is_empty()).collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    let mut out = said.trim().to_string();
    for name in names {
        out = out.replace(&name, "<file>");
    }
    out.split_whitespace().map(|word| if word.contains(['/', '\\']) { "<path>" } else { word }).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_decoder_says_names_no_file() {
        let file = Path::new("/home/ada lovelace/my films/first cut.mp4");
        let said = "[in#0 @ 0x55] Error opening input file /home/ada lovelace/my films/first cut.mp4.\n";
        assert_eq!(without_names(said, [file]), "[in#0 @ 0x55] Error opening input file <file>.");
        for said in ["first cut.mp4: Invalid data", "'first cut' is odd", "see /home/ada lovelace/my films", "tried /etc/passwd first", "C:\\Users\\ada is not there"] {
            let out = without_names(said, [file]);
            assert!(!["ada", "films", "first cut", "passwd"].iter().any(|name| out.contains(name)), "{out}");
        }
        // Of several files, in whichever order they are named and given.
        let other = Path::new("/home/ada lovelace/summer trip/a b.mp4");
        let said = "/home/ada lovelace/summer trip/a b.mp4: broken, /home/ada lovelace/my films/first cut.mp4: gone";
        for files in [[file, other], [other, file]] {
            assert_eq!(without_names(said, files), "<file>: broken, <file>: gone");
        }
    }

    #[test]
    fn a_decoder_tells_how_it_stands() {
        let decoder = Decoder::new("0123456789abcdef", Path::new("/films/cut.mp4"));
        decoder.wants(12);
        assert!(decoder.told().starts_with("0123456789ab wanted 12, last none, started "), "{}", decoder.told());
        assert!(decoder.told().ends_with("no frame yet"));
        decoder.gave(12);
        decoder.refused("90 frames behind".into());
        decoder.listen(&b"/films/cut.mp4: broken\nmore\n"[..]);
        decoder.ended("exit code 1".into());
        assert!(decoder.told().ends_with(", not used: 90 frames behind, ended: exit code 1, said: <file>: broken | more"), "{}", decoder.told());
    }

    #[test]
    fn a_gap_is_told_once_and_then_ever_later() {
        let mut desk = Desk { playing: None, stage: "", since: None, spent: Vec::new(), decoders: Vec::new() };
        desk.turn("one");
        desk.turn("two");
        assert!(desk.due().is_none(), "nothing plays");
        let ago = |ms: u64| Instant::now().checked_sub(Duration::from_millis(ms)).unwrap();
        desk.playing = Some(Playing { request: 3, frame: 41, clips: 2, handed: ago(400), told: 0 });
        assert!(desk.due().is_none());
        desk.playing.as_mut().unwrap().handed = ago(600);
        let line = desk.due().unwrap();
        assert!(line.contains("request 3, frame 41, 2 clips") && line.contains("at: two"), "{line}");
        assert!(desk.due().is_none(), "not again at once");
        desk.playing.as_mut().unwrap().handed = ago(2100);
        assert!(desk.due().is_some() && desk.due().is_none());
    }
}
