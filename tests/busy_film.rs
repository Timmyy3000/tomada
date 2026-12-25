//! A busy film in the live preview: up to eight videos of 1080p at once at 60 frames a
//! second, most of them small and masked, from files with one keyframe in all, and a shot
//! of 200 Mbit/s by itself. The test plays its fullest part. With `TOMADA_BUSY=1` it is the
//! whole film, which takes two minutes. Both print how many frames came in time in each second.
//! Needs ffmpeg and a graphics adapter.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tomada::{Framing, Op, Stream, Time, Workspace};

const P: &str = "film.toma";
const RATE: i32 = 60;
const VIEW: (u32, u32) = (640, 360);

/// Name, frames a second, frames and Mbit/s of each file, all of 1920x1080.
const FILES: [(&str, i32, i32, u32); 10] =
    [("a", 24, 120, 12), ("b", 60, 312, 200), ("c", 60, 96, 58), ("d", 30, 175, 8), ("e", 30, 150, 26), ("f", 30, 290, 8), ("g", 30, 150, 50), ("h", 25, 125, 47), ("i", 25, 150, 17), ("j", 30, 65, 12)];

/// A clip: its file, track, and in hundredths of a second where it starts, how long it is and
/// where in the file it begins; its scale on the canvas, and whether it has a mask.
type Shot = (&'static str, u32, i64, i64, i64, f64, bool);
#[rustfmt::skip]
const FILM: [Shot; 28] = [
    ("a", 0, 0, 250, 0, 1.0, false), ("b", 0, 250, 500, 0, 1.0, false), ("c", 0, 750, 150, 0, 1.0, false),
    // Six come in at once and leave one by one, each for another part of its file, with a mask.
    ("d", 8, 900, 90, 130, 0.3, false), ("e", 9, 900, 130, 130, 0.3, false), ("f", 10, 900, 180, 130, 0.3, false),
    ("g", 11, 900, 230, 150, 0.3, false), ("h", 12, 900, 250, 130, 0.3, false), ("i", 13, 900, 280, 130, 0.3, false),
    ("d", 2, 987, 490, 70, 0.13, true), ("e", 3, 1027, 450, 40, 0.13, true), ("f", 4, 1077, 400, 310, 0.13, true),
    ("g", 5, 1127, 350, 135, 0.2, true), ("h", 6, 1147, 330, 150, 0.15, true), ("i", 7, 1177, 300, 280, 0.2, true),
    // And a large one behind them.
    ("i", 1, 1177, 135, 170, 0.55, false), ("d", 1, 1312, 85, 30, 1.0, false), ("e", 1, 1397, 80, 100, 1.0, false),
    ("h", 1, 1600, 180, 200, 0.6, true), ("i", 2, 1600, 180, 100, 0.7, true), ("g", 0, 1780, 170, 200, 1.0, false),
    ("d", 0, 2000, 50, 60, 1.0, false), ("e", 0, 2050, 50, 120, 1.0, false), ("f", 0, 2100, 50, 240, 1.0, false),
    ("g", 0, 2150, 90, 70, 1.0, false), ("h", 0, 2240, 50, 240, 1.0, false), ("i", 0, 2290, 90, 90, 1.0, false),
    ("j", 0, 2380, 200, 0, 1.0, false),
];

/// The fullest part of it, in seconds: only its clips are in the short film.
const FULLEST: (i64, i64) = (9, 15);
/// The longest the picture may stand still there, in milliseconds. It was 3 to 4.4 s without drawing
/// anything; a card in software takes half a second for a frame of it.
const MOST: f64 = 2000.0;

struct Root(PathBuf);

impl Root {
    fn new() -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-busy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Root(dir.canonicalize().unwrap())
    }

    /// One of the files, with one keyframe in all: made unless it is there.
    fn footage(&self, name: &str) -> String {
        let (_, rate, frames, mbit) = *FILES.iter().find(|f| f.0 == name).unwrap();
        let named = format!("{name}.mp4");
        let file = self.0.join(&named);
        if file.exists() {
            return named;
        }
        // Moving noise keeps the bit rate up, as grain does.
        let source = format!("testsrc2=size=1920x1080:rate={rate}:duration={},noise=alls={}:allf=t", f64::from(frames) / f64::from(rate), if mbit > 40 { 40 } else { 12 });
        let made = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &source, "-c:v", "libx264", "-preset", "veryfast", "-profile:v", "high", "-pix_fmt", "yuv420p", "-bf", "2"])
            .args(["-g", "9999", "-sc_threshold", "0", "-b:v", &format!("{mbit}M"), "-maxrate", &format!("{mbit}M"), "-bufsize", &format!("{mbit}M")])
            .arg(&file)
            .status()
            .expect("run ffmpeg");
        assert!(made.success());
        named
    }

    /// The film, or of it what starts between these seconds.
    fn film(&self, (from, until): (i64, i64)) -> i64 {
        let mut ws = Workspace::without_cache(&self.0).unwrap();
        ws.project_create_timeline(P, 1920, 1080, Time::int(i64::from(RATE)), Some(48000)).unwrap();
        let mut ops = Vec::new();
        let hundredths = |n: i64| Time::int(n).over(Time::int(100)).unwrap();
        for (i, (name, track, start, duration, source_in, scale, masked)) in FILM.into_iter().enumerate().filter(|(_, c)| (from * 100..until * 100).contains(&c.2)) {
            let media = ws.media_import(P, &self.footage(name)).unwrap().hash;
            let id = format!("c{i}");
            ops.push(Op::AddClip { id: Some(id.clone()), media, stream: Stream::Video, track: Some(track), start: hundredths(start), source_in: hundredths(source_in), duration: hundredths(duration), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
            if masked {
                ops.push(Op::SetMask { clip: id.clone(), mask: Some(serde_json::from_value(json!({ "path": "M200 100H1720V980H200Z" })).unwrap()), keyframes: vec![] });
            }
            if scale != 1.0 {
                ops.push(Op::SetTransform { clip: id, x: Some((i % 6) as f64 * 280.0 - 700.0), y: Some((i % 4) as f64 * 200.0 - 300.0), scale: Some(scale), rotation: None, opacity: None, framing: Some(Framing::Fit), zoom: None });
            }
        }
        ws.edit_apply(P, 0, &ops, None, None).unwrap().revision
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Live {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    log: Option<std::thread::JoinHandle<String>>,
    /// Request, frame, and whether it is a soft one.
    frames: Receiver<(i32, i32, bool)>,
}

impl Live {
    fn open(root: &Path) -> Live {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .args(["--live", "--no-app", "--root"])
            .arg(root)
            .env("TOMADA_HOME", root.join("home"))
            .env("TOMADA_TIMING", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let log = std::thread::spawn(move || {
            let mut said = Vec::new();
            let _ = stderr.read_to_end(&mut said);
            String::from_utf8_lossy(&said).into_owned()
        });
        let (mut input, mut output) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        writeln!(input, "{}", json!({ "do": "open", "id": 1, "project": P, "width": VIEW.0, "height": VIEW.1 })).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let said: Value = serde_json::from_str(&line).unwrap();
        let address = said["opened"]["stream"].as_str().unwrap_or_else(|| panic!("{said}"));
        let (host, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        // As many wait as in the ring of the app.
        let (give, frames) = sync_channel(6);
        std::thread::spawn(move || {
            let mut stream = BufReader::with_capacity(1 << 20, stream);
            let mut line = String::new();
            while stream.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let mut head = [0; 64];
            while stream.read_exact(&mut head).is_ok() {
                let int = |i: usize| i32::from_le_bytes(head[i * 4..][..4].try_into().unwrap());
                let mut pixels = vec![0; (int(4) * int(5) * 4) as usize];
                if stream.read_exact(&mut pixels).is_err() || give.send((int(1), int(2), int(6) != 1)).is_err() {
                    break;
                }
            }
        });
        Live { child, input: Some(input), output, log: Some(log), frames }
    }

    fn say(&mut self, line: Value) {
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }

    /// Play the film between these frames by a clock that begins with the first picture: when each
    /// frame that was shown came on the screen, in seconds, beside its number.
    fn play(&mut self, revision: i64, (from, until): (i32, i32)) -> Vec<(f64, i32)> {
        let (width, height) = VIEW;
        self.say(json!({ "do": "show", "id": 2, "frame": from, "revision": revision, "width": width, "height": height }));
        while self.frames.recv_timeout(Duration::from_secs(60)).map(|got| got.0 != 2 || got.2).expect("a frame") {}
        std::thread::sleep(Duration::from_secs(3));
        self.say(json!({ "do": "play", "id": 3, "frame": from, "revision": revision, "width": width, "height": height }));
        let (mut waiting, mut shown): (Vec<i32>, Vec<(f64, i32)>) = (Vec::new(), Vec::new());
        let (mut began, mut at): (Option<Instant>, i32) = (None, from);
        while at < until {
            while waiting.len() < 2 {
                let Ok((3, frame, false)) = self.frames.try_recv() else { break };
                began.get_or_insert_with(Instant::now);
                waiting.push(frame);
            }
            let seconds = f64::from(from) / f64::from(RATE) + began.map_or(0.0, |began| began.elapsed().as_secs_f64());
            let now = (seconds * f64::from(RATE)) as i32;
            if now != at {
                at = now;
                self.say(json!({ "do": "at", "frame": at }));
            }
            if let Some(newest) = waiting.iter().copied().filter(|frame| *frame <= at).max() {
                waiting.retain(|frame| *frame > newest);
                shown.push((seconds, newest));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        shown
    }

    fn end(mut self) -> String {
        drop(self.input.take());
        while self.frames.recv_timeout(Duration::from_secs(20)).is_ok() {}
        let _ = self.output.read_to_string(&mut String::new());
        let _ = self.child.wait();
        self.log.take().unwrap().join().unwrap()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The longest time the picture stood still between `from` and `until`, in milliseconds.
fn stood(shown: &[(f64, i32)], from: f64, until: f64) -> f64 {
    let within = shown.iter().map(|s| s.0).filter(|at| (from..until).contains(at));
    let (mut before, mut most) = (from, 0.0f64);
    for at in within.chain([until]) {
        most = most.max(at - before);
        before = at;
    }
    most * 1e3
}

#[test]
fn a_busy_film_plays() {
    let root = Root::new();
    let whole = std::env::var_os("TOMADA_BUSY").is_some();
    let part = if whole { (0, 26) } else { FULLEST };
    let revision = root.film(part);
    let mut live = Live::open(&root.0);
    // From a moment before it, so that its clips are opened as they are in the whole film.
    let from = (part.0 as i32 * RATE - RATE / 4).max(0);
    let end = FILM.iter().filter(|c| c.2 < part.1 * 100).map(|c| c.2 + c.3).max().unwrap() as i32 * RATE / 100;
    let shown = live.play(revision, (from, end - 1));
    let log = live.end();
    let seconds: Vec<usize> = (from / RATE..=end / RATE).map(|s| shown.iter().filter(|(at, _)| *at as i32 == s).count()).collect();
    let late = shown.iter().map(|(at, frame)| (at * 1e3 - f64::from(*frame) * 1e3 / f64::from(RATE)) as i64).max().unwrap();
    let most = stood(&shown, FULLEST.0 as f64, FULLEST.1 as f64 - 0.3);
    eprintln!("busy film: frames shown of {RATE} in each second from {}: {seconds:?}", from / RATE);
    eprintln!("busy film: stood still for {most:.0} ms in its fullest part; at most {late} ms late");
    if whole {
        eprintln!("busy film: stood still for {:.0} ms in the heavy shot, {:.0} ms after the fullest part", stood(&shown, 2.5, 7.5), stood(&shown, 16.0, 25.0));
    }
    for stage in ["decode: many clips at once", "decode: read a source frame"] {
        let of: Vec<f64> = log.lines().filter_map(|line| line.split_once(stage)?.1.split_whitespace().next()?.parse().ok()).collect();
        eprintln!("busy film: {stage}: {:.0} ms in {} frames", of.iter().sum::<f64>(), of.len());
    }
    for line in log.lines().filter(|line| line.contains("no frame for") || line.contains("handed over after")).take(20) {
        eprintln!("{line}");
    }
    assert!(most < MOST, "stood still for {most:.0} ms");
}
