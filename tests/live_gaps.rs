//! The live preview keeps playing: the longest it may stand still, with decoders
//! that take most of a second to start, as they do on a busy computer. The page
//! here has a clock and room for a few frames, as the app's has.
//! Needs ffmpeg and a graphics adapter.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tomada::{Framing, Op, Stream, Time, Workspace};

const P: &str = "film.toma";
const W: u32 = 640;
const H: u32 = 360;
const RATE: f64 = 30.0;
/// How long each decoder takes to start, in seconds.
const START: &str = "0.8";
/// The longest the preview may stand still, in milliseconds.
const MOST: f64 = 500.0;

struct Root(PathBuf);

impl Root {
    /// A folder with a film, and a decoder that starts slowly beside it.
    fn new(name: &str, source: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-gaps-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source, "-c:v", "libx264", "-preset", "ultrafast", "-g", "30", "-pix_fmt", "yuv420p"])
            .arg(root.0.join("one.mp4"))
            .status()
            .expect("run ffmpeg");
        assert!(status.success());
        root.starts_in(START);
        // Only what gives raw pictures is slow: not the small copies, nor a question about the version.
        let program = root.0.join("slow-ffmpeg");
        std::fs::write(&program, format!("#!/bin/sh\ncase \"$*\" in *mjpeg*) if [ -e '{0}/nocopies' ]; then exit 3; fi;; *rawvideo*) sleep \"$(cat '{0}/start')\"\nif rm '{0}/broken' 2>/dev/null; then echo 'cannot read {0}/one.mp4' >&2; exit 3; fi;; esac\nexec ffmpeg \"$@\"\n", root.0.display())).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        root
    }

    /// Decoders from now on take this many seconds to start.
    fn starts_in(&self, seconds: &str) {
        std::fs::write(self.0.join("start"), seconds).unwrap();
    }

    /// A film of these clips of the one file: track, start, place in the file, length, and size on the canvas.
    fn film(&self, clips: &[(u32, Time, Time, Time, f64)]) -> i64 {
        let mut ws = Workspace::without_cache(&self.0).unwrap();
        ws.project_create_timeline(P, W, H, Time::int(30), Some(48000)).unwrap();
        let media = ws.media_import(P, "one.mp4").unwrap().hash;
        let mut ops = Vec::new();
        for (i, (track, start, source_in, duration, scale)) in clips.iter().enumerate() {
            let id = format!("c{i}");
            ops.push(Op::AddClip { id: Some(id.clone()), media: media.clone(), stream: Stream::Video, track: Some(*track), start: *start, source_in: *source_in, duration: *duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
            if *scale != 1.0 {
                ops.push(Op::SetTransform { clip: id, x: Some(i as f64 * 40.0 - 120.0), y: Some(i as f64 * 20.0 - 60.0), scale: Some(*scale), rotation: None, opacity: None, framing: Some(Framing::Fit), zoom: None });
            }
        }
        ws.edit_apply(P, 0, &ops, None, None).unwrap().revision
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_dir_all(self.0.with_extension("home"));
    }
}

/// A frame's head, as the page gets it.
struct Got {
    request: i32,
    frame: i32,
    soft: bool,
    /// When the engine had it ready, in milliseconds.
    ready: f64,
}

struct Live {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    log: Option<std::thread::JoinHandle<String>>,
    frames: Receiver<Got>,
}

impl Live {
    fn open(root: &Root) -> Live {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .args(["--live", "--no-app", "--root"])
            .arg(&root.0)
            .env("TOMADA_HOME", root.0.with_extension("home"))
            .env("TOMADA_FFMPEG", root.0.join("slow-ffmpeg"))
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
        writeln!(input, "{}", json!({ "do": "open", "id": 1, "project": P, "width": W, "height": H })).unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        let said: Value = serde_json::from_str(&line).unwrap();
        let address = said["opened"]["stream"].as_str().unwrap_or_else(|| panic!("{said}"));
        let (host, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        // One frame waits here and a few in `play`; the rest wait in the engine.
        let (give, frames) = sync_channel(1);
        std::thread::spawn(move || {
            let mut byte = [0];
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                head.push(byte[0]);
            }
            let mut head = [0; 64];
            while stream.read_exact(&mut head).is_ok() {
                let int = |i: usize| i32::from_le_bytes(head[i * 4..][..4].try_into().unwrap());
                let mut pixels = vec![0; (int(4) * int(5) * 4) as usize];
                let got = Got { request: int(1), frame: int(2), soft: int(6) != 1, ready: f64::from_le_bytes(head[32..40].try_into().unwrap()) };
                if stream.read_exact(&mut pixels).is_err() || give.send(got).is_err() {
                    break;
                }
            }
        });
        Live { child, input: Some(input), output, log: Some(log), frames }
    }

    fn say(&mut self, line: Value) {
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }

    /// Show a frame and let it rest, so that what comes next is open.
    fn rest_at(&mut self, id: i32, frame: i32, revision: i64) {
        self.say(json!({ "do": "show", "id": id, "frame": frame, "revision": revision, "width": W, "height": H }));
        while self.frames.recv_timeout(Duration::from_secs(60)).map(|got| got.request != id || got.soft).expect("a frame") {}
        std::thread::sleep(Duration::from_secs(3));
    }

    /// Play `from .. until`, with a clock that is at frame `clock(seconds since the first picture)`.
    /// The longest time between two frames handed over, and between two changes of the picture
    /// on the screen, both in milliseconds.
    fn play(&mut self, what: &str, id: i32, from: i32, until: i32, revision: i64, clock: impl Fn(f64) -> i32) -> (f64, f64) {
        self.say(json!({ "do": "play", "id": id, "frame": from, "revision": revision, "width": W, "height": H }));
        let mut waiting: Vec<Got> = Vec::new();
        let (mut began, mut ready): (Option<Instant>, Option<f64>) = (None, None);
        let (mut shown, mut since, mut at) = (-1, Instant::now(), from);
        let (mut handed, mut screen) = ((0.0f64, 0), (0.0f64, 0));
        let asked = Instant::now();
        while at < until {
            assert!(asked.elapsed() < Duration::from_secs(120), "{what}: stood still at frame {shown}, the clock at {at}");
            while waiting.len() < 4 {
                let Ok(got) = self.frames.try_recv() else { break };
                if got.request != id || got.soft {
                    continue;
                }
                if let Some(before) = ready.replace(got.ready) {
                    if got.ready - before > handed.0 {
                        handed = (got.ready - before, got.frame);
                    }
                }
                began.get_or_insert_with(Instant::now);
                waiting.push(got);
            }
            if let Some(began) = began {
                let now = clock(began.elapsed().as_secs_f64());
                if now != at {
                    at = now;
                    self.say(json!({ "do": "at", "frame": at }));
                }
            }
            if let Some(newest) = waiting.iter().map(|got| got.frame).filter(|frame| *frame <= at).max() {
                waiting.retain(|got| got.frame > newest);
                if newest != shown {
                    let stood = since.elapsed().as_secs_f64() * 1e3;
                    if shown >= 0 && stood > screen.0 {
                        screen = (stood, newest);
                    }
                    (shown, since) = (newest, Instant::now());
                }
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        eprintln!("longest gap, {what}: {:.0} ms between frames handed over (before frame {}), {:.0} ms on the screen (before frame {})", handed.0, handed.1, screen.0, screen.1);
        (handed.0, screen.0)
    }

    /// End the engine; all that it logged.
    fn end(mut self) -> String {
        drop(self.input.take());
        while self.frames.recv_timeout(Duration::from_secs(20)).is_ok() {}
        let mut rest = String::new();
        let _ = self.output.read_to_string(&mut rest);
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

fn steady(from: i32) -> impl Fn(f64) -> i32 {
    move |seconds| from + (seconds * RATE) as i32
}

/// One clip of fourteen seconds, longer than a decoder used to be opened for.
#[test]
fn a_long_clip_plays_without_a_stop() {
    let root = Root::new("long", "testsrc2=size=320x180:rate=30:duration=16");
    let head = root.film(&[(0, Time::ZERO, Time::int(1), Time::int(14), 1.0)]);
    let mut live = Live::open(&root);
    live.rest_at(2, 0, head);
    let (handed, screen) = live.play("a clip of 420 frames", 3, 0, 410, head, steady(0));
    drop(live.end());
    assert!(handed < MOST && screen < MOST, "stood still for {handed:.0} ms, {screen:.0} ms on the screen");
}

/// Six pictures in one frame, which is more than are kept between single frames.
#[test]
fn six_pictures_at_once_play_without_a_stop() {
    let root = Root::new("six", "testsrc2=size=320x180:rate=30:duration=16");
    let head = root.film(&(0..6).map(|i| (i as u32, Time::ZERO, Time::int(2 * i), Time::int(5), 0.4)).collect::<Vec<_>>());
    let mut live = Live::open(&root);
    live.rest_at(2, 0, head);
    let (handed, screen) = live.play("six pictures at once", 3, 0, 140, head, steady(0));
    drop(live.end());
    assert!(handed < MOST && screen < MOST, "stood still for {handed:.0} ms, {screen:.0} ms on the screen");
}

/// The clock runs away from the picture by more than a second, over large footage: the
/// decoder that is open reads on, and no other is started in its place.
#[test]
fn a_late_clock_over_large_footage_is_caught_up_with() {
    let root = Root::new("late", "testsrc2=size=2560x1440:rate=15:duration=12");
    let head = root.film(&[(0, Time::ZERO, Time::int(1), Time::int(10), 1.0)]);
    let mut live = Live::open(&root);
    live.rest_at(2, 0, head);
    // Twice 1.3 s are gone at once, more than the frames that wait make up for.
    let late = |seconds: f64| (seconds * RATE) as i32 + if seconds > 1.5 { 40 } else { 0 } + if seconds > 4.0 { 40 } else { 0 };
    let (handed, screen) = live.play("a clock that is late over 1440p", 3, 0, 290, head, late);
    drop(live.end());
    assert!(handed < MOST && screen < MOST, "stood still for {handed:.0} ms, {screen:.0} ms on the screen");
}

/// The clock goes back while it plays, as when a passage is repeated: the frames go on from there.
#[test]
fn playing_goes_on_from_where_the_clock_went_back_to() {
    let root = Root::new("back", "testsrc2=size=320x180:rate=30:duration=16");
    root.starts_in("0");
    let head = root.film(&[(0, Time::ZERO, Time::int(1), Time::int(14), 1.0)]);
    let mut live = Live::open(&root);
    live.say(json!({ "do": "play", "id": 2, "frame": 0, "revision": head, "width": W, "height": H }));
    let next = |live: &mut Live| live.frames.recv_timeout(Duration::from_secs(60)).expect("a frame").frame;
    live.say(json!({ "do": "at", "frame": 150 }));
    while next(&mut live) < 150 {}
    live.say(json!({ "do": "at", "frame": 20 }));
    // Those already on their way come first.
    let back = (0..200).map(|_| next(&mut live)).find(|frame| *frame < 150).expect("it goes back");
    assert_eq!(back, 20);
    assert!(next(&mut live) <= 21);
}

/// A decoder that takes seconds to start does hold the picture up, and the log says what it
/// was waiting for. A decoder that fails is started again. Neither names the person's files.
#[test]
fn a_stop_is_written_down() {
    let root = Root::new("log", "testsrc2=size=320x180:rate=30:duration=16");
    root.starts_in("0");
    // A small copy would be shown instead of waiting.
    std::fs::write(root.0.join("nocopies"), "").unwrap();
    // The second comes in after four seconds, from another place.
    let head = root.film(&[(0, Time::ZERO, Time::int(1), Time::int(4), 1.0), (0, Time::int(4), Time::int(9), Time::int(4), 1.0)]);
    let mut live = Live::open(&root);
    live.rest_at(2, 0, head);
    root.starts_in("4");
    let (handed, _) = live.play("a decoder that starts after 4 s", 3, 0, 230, head, steady(0));
    assert!(handed > 1000.0, "the gap this looks for: {handed:.0} ms");
    root.starts_in("0");
    std::fs::write(root.0.join("broken"), "").unwrap();
    // Resting lets go of the frames that are in memory, which would need no decoder.
    live.say(json!({ "do": "rest", "id": 4 }));
    // Only the newest request counts, so it needs a moment before the next.
    std::thread::sleep(Duration::from_millis(500));
    live.play("a decoder that fails once", 5, 60, 100, head, steady(60));
    let log = live.end();
    let line = log.lines().find(|line| line.contains("no frame for")).unwrap_or_else(|| panic!("{log}"));
    assert!(line.contains("request 3") && line.contains("the first frame of a decoder") && line.contains("no frame yet"), "{line}");
    assert!(log.lines().any(|line| line.contains("handed over after") && line.contains("spent on: the first frame of a decoder")), "{log}");
    assert!(log.lines().any(|line| line.contains("a decoder stopped") && line.contains("exit code 3")), "{log}");
    let folder = root.0.file_name().unwrap().to_str().unwrap();
    for line in log.lines().filter(|line| line.contains("[tomada] live:")) {
        assert!(!line.contains("one.mp4") && !line.contains(folder), "{line}");
    }
}
