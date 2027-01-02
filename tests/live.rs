//! The live preview: what it shows is the engine's own still, at any size,
//! however it is asked for. Needs ffmpeg and a graphics adapter.

mod alike;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};
use tomada::{Op, Stream, Time, Workspace};

const P: &str = "film.toma";
const W: u32 = 160;
const H: u32 = 90;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-live-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, source) in [("one.mp4", "testsrc2=size=320x180:rate=30:duration=3"), ("two.mp4", "smptebars=size=160x90:rate=30:duration=3")] {
            let status = Command::new("ffmpeg")
                .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"])
                .arg(dir.join(file))
                .status()
                .expect("run ffmpeg");
            assert!(status.success());
        }
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_dir_all(self.0.with_extension("home"));
    }
}

/// A clip that is made smaller, one of the canvas's own size after a second,
/// and words over both. Returns the revisions before and after the words.
fn build(root: &Root) -> (i64, i64) {
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, W, H, Time::int(30), Some(48000)).unwrap();
    let mut clip = |id: &str, file: &str, start: i64| Op::AddClip { id: Some(id.into()), media: ws.media_import(P, file).unwrap().hash, stream: Stream::Video, track: Some(0), start: Time::int(start), source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    let clips = [clip("a", "one.mp4", 0), clip("b", "two.mp4", 1)];
    let plain = ws.edit_apply(P, 0, &clips, None, None).unwrap().revision;
    let cue: Op = serde_json::from_value(json!({ "op": "add_cue", "id": "c", "start": "1/2", "end": "3/2", "text": "Hello" })).unwrap();
    let look: Op = serde_json::from_value(json!({ "op": "set_caption_style", "color": "#ffd400", "outline_color": "#1020ff", "outline_width": 4 })).unwrap();
    (plain, ws.edit_apply(P, plain, &[cue, look], None, None).unwrap().revision)
}

/// A live engine and the page's end of its connection.
struct Live {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    stream: Option<TcpStream>,
}

struct Got {
    request: i32,
    frame: i32,
    size: (i32, i32),
    pixels: Vec<u8>,
}

impl Live {
    fn start(root: &Root) -> Live {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .args(["--live", "--no-app", "--root"])
            .arg(&root.0)
            .env("TOMADA_HOME", root.0.with_extension("home"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (input, output) = (child.stdin.take(), BufReader::new(child.stdout.take().unwrap()));
        Live { child, input, output, stream: None }
    }

    fn say(&mut self, line: Value) {
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }

    fn hear(&mut self) -> Value {
        let mut line = String::new();
        assert!(self.output.read_line(&mut line).unwrap() > 0, "the engine ended");
        serde_json::from_str(&line).unwrap()
    }

    /// Open the film and connect as the page does.
    fn open(&mut self, id: i32) -> Value {
        self.open_with(json!({ "do": "open", "id": id, "project": P, "width": W, "height": H }))
    }

    fn open_with(&mut self, line: Value) -> Value {
        self.say(line);
        let said = self.hear();
        let address = said["opened"]["stream"].as_str().unwrap_or_else(|| panic!("{said}"));
        let (host, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
        // Somebody who does not know the address gets nothing, and does not use it up.
        let mut other = TcpStream::connect(host).unwrap();
        other.write_all(b"GET /guess HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut refused = String::new();
        other.read_to_string(&mut refused).unwrap();
        assert!(refused.starts_with("HTTP/1.1 404"), "{refused}");
        let mut stream = TcpStream::connect(host).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(60))).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let (mut head, mut byte) = (Vec::new(), [0]);
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        assert!(head.starts_with(b"HTTP/1.1 200"));
        self.stream = Some(stream);
        said
    }

    /// The next sharp frame. A soft one may come before it, for the same place.
    fn frame(&mut self) -> Got {
        let (first, soft) = self.any_frame();
        if !soft {
            return first;
        }
        let (next, soft) = self.any_frame();
        assert!(!soft || next.request > first.request, "one soft frame at the most for a request");
        assert!(next.request > first.request || next.frame >= first.frame);
        if soft { self.frame() } else { next }
    }

    fn any_frame(&mut self) -> (Got, bool) {
        let stream = self.stream.as_mut().unwrap();
        let mut head = [0; 64];
        if let Err(e) = stream.read_exact(&mut head) {
            // Why none came is what the engine has said instead.
            let _ = self.child.kill();
            let mut said = String::new();
            let _ = self.output.read_to_string(&mut said);
            panic!("no picture came: {e}; the engine has said: {said:?}");
        }
        assert_eq!(&head[..4], b"TMLV");
        let int = |i: usize| i32::from_le_bytes(head[i * 4..][..4].try_into().unwrap());
        let mut pixels = vec![0; (int(4) * int(5) * 4) as usize];
        stream.read_exact(&mut pixels).unwrap();
        (Got { request: int(1), frame: int(2), size: (int(4), int(5)), pixels }, int(6) != 1)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.wait();
    }
}

/// The pieces of footage whose small copies a live engine has left on disk.
fn copied(root: &Root) -> usize {
    std::fs::read_dir(root.0.with_extension("home").join("copies")).map_or(0, |all| all.flatten().filter(|e| e.path().extension().is_some_and(|e| e == "copies")).count())
}

fn rgb(rgba: &[u8]) -> Vec<u8> {
    assert!(rgba.chunks_exact(4).all(|p| p[3] == 255), "the picture is opaque");
    rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()
}

/// The still, each pixel the mean of the four it covers.
fn half(still: &[u8]) -> Vec<f64> {
    let (w, h) = (W as usize, H as usize);
    let at = |x: usize, y: usize, c: usize| f64::from(still[(y * w + x) * 3 + c]);
    let mut out = Vec::new();
    for y in 0..h / 2 {
        for x in 0..w / 2 {
            out.extend((0..3).map(|c| (at(2 * x, 2 * y, c) + at(2 * x + 1, 2 * y, c) + at(2 * x, 2 * y + 1, c) + at(2 * x + 1, 2 * y + 1, c)) / 4.0));
        }
    }
    out
}

#[test]
fn a_live_frame_is_the_engines_own_still() {
    let root = Root::new("still");
    let (plain, words) = build(&root);
    let mut stills = Workspace::without_cache(&root.0).unwrap();
    let mut still = |revision: i64, frame: i32| stills.render_frame_pixels_clean(P, Some(revision), i64::from(frame)).unwrap().1;
    let mut live = Live::start(&root);
    let said = live.open(1);
    assert_eq!((&said["id"], &said["opened"]["frames"], &said["opened"]["frame_rate"]), (&json!(1), &json!(60), &json!("30")));

    // Anywhere, in any order, at each revision and at two sizes.
    let mut id = 1;
    for (revision, frame) in [(words, 0), (words, 20), (plain, 20), (words, 21), (words, 45), (words, 29), (words, 30), (plain, 59), (words, 0)] {
        for (w, h) in [(W, H), (W / 2, H / 2)] {
            id += 1;
            live.say(json!({ "do": "show", "id": id, "frame": frame, "revision": revision, "width": w, "height": h }));
            let got = live.frame();
            assert_eq!((got.request, got.frame, got.size), (id, frame, (w as i32, h as i32)));
            let (seen, right) = (rgb(&got.pixels), still(revision, frame));
            if w == W {
                assert!(alike::alike(&seen, &right), "frame {frame} of revision {revision}");
            } else {
                let worst = seen.iter().zip(half(&right)).map(|(a, b)| (f64::from(*a) - b).abs()).fold(0.0, f64::max);
                assert!(worst <= 1.0, "frame {frame} of revision {revision} at half its size is off by {worst}");
            }
        }
    }
    assert!(still(plain, 20) != still(words, 20), "the words show");

    // Played over the cut from one clip to the other, to the end.
    id += 1;
    live.say(json!({ "do": "play", "id": id, "frame": 10, "revision": words, "width": W, "height": H }));
    for frame in 10..60 {
        let got = live.frame();
        assert_eq!((got.request, got.frame), (id, frame));
        assert!(alike::alike(&rgb(&got.pixels), &still(words, frame)), "frame {frame} while playing");
    }
    assert_eq!(live.hear(), json!({ "id": id, "ended": {} }));

    // Nothing of it was written beside the project.
    let mut names: Vec<_> = std::fs::read_dir(&root.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["film.toma", "one.mp4", "two.mp4"]);
}

/// A scene of the film is opened by itself, and the film again after it: the same revision, and other pictures.
#[test]
fn a_scene_is_watched_alone_and_in_its_film() {
    let root = Root::new("scene");
    let (_, words) = build(&root);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let clip = ws.project_status(P, None).unwrap().media[0].hash.clone();
    let mut edit = |head: i64, sequence: Option<&str>, ops: Value| {
        ws.set_sequence(sequence);
        ws.edit_apply(P, head, &serde_json::from_value::<Vec<Op>>(ops).unwrap(), None, None).unwrap().revision
    };
    let head = edit(words, None, json!([{ "op": "set_sequence", "id": "a" }]));
    let head = edit(head, Some("a"), json!([
        { "op": "add_clip", "id": "in", "media": clip, "stream": "video", "track": 0, "start": 0, "duration": 1 },
        { "op": "add_text", "id": "name", "text": "Scene", "font": "DM Sans 700", "size_px": 30, "x": 10, "y": 40, "color": "#ffd400", "start": "1/3", "duration": "2/3" }
    ]));
    let head = edit(head, None, json!([{ "op": "add_clip", "id": "shown", "media": "sequence:a", "stream": "video", "track": 5, "start": 1, "source_in": "1/3", "duration": "2/3" }]));
    let mut still = |sequence: Option<&str>, frame: i32| {
        ws.set_sequence(sequence);
        ws.render_frame_pixels_clean(P, Some(head), i64::from(frame)).unwrap().1
    };
    // The caption of the film has ended there.
    assert!(still(Some("a"), 28) == still(None, 48), "it shows in the film");
    let mut live = Live::start(&root);
    let mut id = 0;
    for (sequence, frames, from) in [(None, 60, 25), (Some("a"), 30, 5), (None, 60, 25)] {
        id += 1;
        let said = live.open_with(json!({ "do": "open", "id": id, "project": P, "sequence": sequence, "width": W, "height": H }));
        assert_eq!(said["opened"]["frames"], json!(frames), "{sequence:?}");
        for frame in [from, from + 10] {
            id += 1;
            live.say(json!({ "do": "show", "id": id, "frame": frame, "revision": head, "width": W, "height": H }));
            assert!(alike::alike(&rgb(&live.frame().pixels), &still(sequence, frame)), "frame {frame} of {sequence:?}");
        }
        id += 1;
        live.say(json!({ "do": "play", "id": id, "frame": from, "revision": head, "width": W, "height": H }));
        for frame in from..frames {
            let got = live.frame();
            assert!((got.request, got.frame) == (id, frame) && alike::alike(&rgb(&got.pixels), &still(sequence, frame)), "frame {frame} of {sequence:?} while playing");
        }
        assert_eq!(live.hear(), json!({ "id": id, "ended": {} }));
    }
    id += 1;
    live.say(json!({ "do": "open", "id": id, "project": P, "sequence": "b", "width": W, "height": H }));
    let said = live.hear();
    assert_eq!((&said["id"], &said["failed"]["code"]), (&json!(id), &json!("not_found")), "{said}");
}

/// The decoders that stay open let others move the clip. On Windows one that makes a small copy or looks for a place does
/// not, and is done in a moment.
fn soon(act: impl Fn() -> std::io::Result<()>) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(if cfg!(windows) { 5 } else { 0 });
    while let Err(e) = act() {
        assert!(std::time::Instant::now() < until, "the clip is still held: {e}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// A file that is gone, or is another one now, is noticed at the very next place that is asked for, at any quality, and so is its
/// return.
#[test]
fn a_file_that_changes_under_a_scrubbing_hand_is_noticed_at_once() {
    let root = Root::new("changes");
    let (plain, _) = build(&root);
    let still = |frame: i64| Workspace::without_cache(&root.0).unwrap().render_frame_pixels_clean(P, Some(plain), frame).unwrap().1;
    let right: Vec<Vec<u8>> = (0..30).map(still).collect();
    let (file, away) = (root.0.join("one.mp4"), root.0.join("away.mp4"));
    let mut live = Live::start(&root);
    live.open(1);
    let mut id = 1;
    let mut frame = 0;
    let mut show = |live: &mut Live, quality: f64| {
        (id, frame) = (id + 1, frame + 1);
        live.say(json!({ "do": "show", "id": id, "frame": frame, "revision": plain, "width": W, "height": H, "quality": quality }));
        (id, frame)
    };
    for quality in [1.0, 0.5] {
        let shown = |live: &mut Live, (id, frame): (i32, i32), when: &str| {
            let mut got = live.any_frame();
            while got.1 {
                assert_eq!(got.0.request, id, "{when}");
                got = live.any_frame();
            }
            assert!((got.0.request, got.0.frame) == (id, frame) && rgb(&got.0.pixels) == right[frame as usize], "{when}, at quality {quality}");
        };
        let refused = |live: &mut Live, (id, _): (i32, i32), when: &str| {
            let said = live.hear();
            assert!(said["id"] == json!(id) && said["failed"]["code"].is_string(), "{when}, at quality {quality}: {said}");
            eprintln!("{when}, at quality {quality}: {}", said["failed"]);
        };
        // A hand that has been going on for a while: decoders are open and pictures are in memory.
        for _ in 0..3 {
            let asked = show(&mut live, quality);
            shown(&mut live, asked, "as it was imported");
        }
        soon(|| std::fs::rename(&file, &away));
        let asked = show(&mut live, quality);
        refused(&mut live, asked, "gone");
        soon(|| std::fs::rename(&away, &file));
        let asked = show(&mut live, quality);
        shown(&mut live, asked, "back again");
        soon(|| std::fs::rename(&file, &away));
        std::fs::copy(root.0.join("two.mp4"), &file).unwrap();
        let asked = show(&mut live, quality);
        refused(&mut live, asked, "another file in its place");
        soon(|| std::fs::remove_file(&file));
        soon(|| std::fs::rename(&away, &file));
        let asked = show(&mut live, quality);
        shown(&mut live, asked, "the right one again");
    }
}

/// At half its size while it plays and at the first look; the sharp picture of a place is whole at any quality.
#[test]
fn a_quality_is_for_pictures_that_are_seen_for_a_moment() {
    let root = Root::new("quality");
    let (_, words) = build(&root);
    let still = |frame: i64| Workspace::without_cache(&root.0).unwrap().render_frame_pixels_clean(P, Some(words), frame).unwrap().1;
    let mut live = Live::start(&root);
    live.open(1);
    live.say(json!({ "do": "play", "id": 2, "frame": 10, "revision": words, "width": W, "height": H, "quality": 0.5 }));
    for frame in 10..60 {
        let got = live.frame();
        assert_eq!((got.request, got.frame, got.size), (2, frame, (80, 45)));
    }
    assert_eq!(live.hear(), json!({ "id": 2, "ended": {} }));
    // Changed as it plays: it goes on, no frame twice and none before the clock, to the end.
    live.say(json!({ "do": "play", "id": 13, "frame": 0, "revision": words, "width": W, "height": H }));
    let last = (0..5).map(|_| live.frame().frame).last().unwrap();
    live.say(json!({ "do": "play", "id": 14, "frame": last, "revision": words, "width": W, "height": H, "quality": 0.5 }));
    let mut got = live.any_frame().0;
    while got.request == 13 {
        got = live.any_frame().0;
    }
    assert!(got.request == 14 && got.size == (80, 45) && (last..=last + 60).contains(&got.frame), "{} after {last}", got.frame);
    while got.frame < 59 {
        let next = live.any_frame().0;
        assert_eq!((next.request, next.frame, next.size), (14, got.frame + 1, (80, 45)));
        got = next;
    }
    assert_eq!(live.hear(), json!({ "id": 14, "ended": {} }));
    for (id, frame) in [(23, 20), (24, 59), (25, 20)] {
        live.say(json!({ "do": "show", "id": id, "frame": frame, "revision": words, "width": W, "height": H, "quality": 0.5 }));
        let (mut got, soft) = live.any_frame();
        if soft {
            assert_eq!((got.request, got.frame, got.size.0), (id, frame, W as i32 / 2));
            got = live.any_frame().0;
        }
        assert_eq!((got.request, got.frame, got.size), (id, frame, (W as i32, H as i32)));
        assert!(rgb(&got.pixels) == still(i64::from(frame)), "frame {frame} is sharp at rest");
    }
    for (id, quality) in [(26, 0.0), (27, 1.5)] {
        live.say(json!({ "do": "show", "id": id, "frame": 20, "revision": words, "width": W, "height": H, "quality": quality }));
        assert_eq!(live.hear()["failed"]["code"], json!("invalid_request"));
    }
}

#[test]
fn only_the_newest_request_counts() {
    let root = Root::new("newest");
    let (_, head) = build(&root);
    let mut live = Live::start(&root);
    live.open(1);
    let ask = |what: &str, id: i32, frame: i32| json!({ "do": what, "id": id, "frame": frame, "revision": head, "width": W, "height": H });
    // The clock runs ahead: what it has passed is left out, and the order stays.
    live.say(ask("play", 2, 0));
    assert_eq!(live.frame().frame, 0);
    live.say(json!({ "do": "at", "frame": 40 }));
    let mut last = 0;
    while last < 59 {
        let got = live.frame();
        assert!(got.request == 2 && got.frame > last);
        last = got.frame;
    }
    assert_eq!(live.hear()["id"], 2);
    // A hand that drags over the film: the last place is what comes last, and nothing older after it.
    for id in 3..40 {
        live.say(ask("show", id, id));
    }
    let mut request = 2;
    while request < 39 {
        let got = live.frame();
        assert!(got.request > request && got.frame == got.request);
        request = got.request;
    }
    // An id that is not newer changes nothing; resting and waking does not either.
    live.say(ask("show", 38, 5));
    live.say(json!({ "do": "rest", "id": 40 }));
    live.say(ask("show", 41, 7));
    let got = live.frame();
    assert_eq!((got.request, got.frame), (41, 7));
}

#[test]
fn what_cannot_be_done_is_answered_and_the_engine_goes_on() {
    let root = Root::new("wrong");
    let (_, head) = build(&root);
    let mut live = Live::start(&root);
    let show = |id: i32, frame: i32, w: u32| json!({ "do": "show", "id": id, "frame": frame, "revision": head, "width": w, "height": H });
    let refused = |live: &mut Live, line: Value, code: &str| {
        let id = line["id"].clone();
        live.say(line);
        let said = live.hear();
        assert_eq!((&said["id"], &said["failed"]["code"]), (&id, &json!(code)), "{said}");
    };
    refused(&mut live, show(1, 0, W), "invalid_request");
    refused(&mut live, json!({ "do": "open", "id": 2, "project": "none.toma", "width": W, "height": H }), "not_found");
    refused(&mut live, json!({ "do": "open", "id": 3, "project": P, "width": 7680, "height": 4320 }), "invalid_request");
    refused(&mut live, json!({ "do": "dance", "id": 4 }), "invalid_request");
    live.open(5);
    refused(&mut live, show(6, 0, W + 1), "invalid_request");
    refused(&mut live, show(7, 60, W), "invalid_request");
    live.say(show(8, 59, W));
    assert_eq!(live.frame().frame, 59);
    // Opened again, as after the page was loaded anew.
    live.open(9);
    live.say(show(10, 3, W));
    assert_eq!(live.frame().frame, 3);
}

/// One engine serves project after project, in whichever folder: the card is started once, and nothing of a project that was left stays open.
#[test]
fn an_engine_goes_on_in_another_folder() {
    let (one, two) = (Root::new("folder-one"), Root::new("folder-two"));
    // The same names and edits, other footage: whose picture it is can be told.
    std::fs::rename(two.0.join("one.mp4"), two.0.join("was-one.mp4")).unwrap();
    std::fs::rename(two.0.join("two.mp4"), two.0.join("one.mp4")).unwrap();
    std::fs::rename(two.0.join("was-one.mp4"), two.0.join("two.mp4")).unwrap();
    let (_, first) = build(&one);
    let (plain, _) = build(&two);
    let of_one = Workspace::without_cache(&one.0).unwrap().render_frame_pixels(P, Some(plain), 40).unwrap().1;
    let mut live = Live::start(&one);
    live.open(1);
    live.say(json!({ "do": "play", "id": 2, "frame": 0, "revision": first, "width": W, "height": H }));
    assert_eq!(live.frame().request, 2);
    live.say(json!({ "do": "close", "id": 3 }));
    // The play may have come to its end before.
    let closed = std::iter::repeat_with(|| live.hear()).find(|said| said["id"] == 3).unwrap();
    assert_eq!(closed, json!({ "id": 3, "closed": {} }));
    // What was shown before is not shown again without opening it.
    live.say(json!({ "do": "show", "id": 4, "frame": 0, "revision": first, "width": W, "height": H }));
    let said = live.hear();
    assert_eq!((&said["id"], &said["failed"]["code"]), (&json!(4), &json!("invalid_request")), "{said}");
    // Windows removes no folder with an open file in it. A decoder that was told to stop takes a moment.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while let Err(e) = std::fs::remove_dir_all(&one.0) {
        assert!(std::time::Instant::now() < until, "the folder that was left is still held: {e}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    live.open_with(json!({ "do": "open", "id": 5, "project": P, "width": W, "height": H, "root": two.0 }));
    live.say(json!({ "do": "show", "id": 6, "frame": 40, "revision": plain, "width": W, "height": H }));
    let got = live.frame();
    assert_eq!((got.request, got.frame), (6, 40));
    let mut ws = Workspace::without_cache(&two.0).unwrap();
    let of_two = ws.render_frame_pixels(P, Some(plain), 40).unwrap().1;
    assert!(of_one != of_two && rgb(&got.pixels) == of_two, "the other folder's picture");
    // One that was sent before the last open and comes after it closes nothing.
    live.say(json!({ "do": "close", "id": 4 }));
    live.say(json!({ "do": "show", "id": 7, "frame": 3, "revision": plain, "width": W, "height": H }));
    assert_eq!(live.frame().request, 7);
    live.say(json!({ "do": "open", "id": 8, "project": P, "width": W, "height": H, "root": one.0 }));
    let said = live.hear();
    assert!(said["failed"].is_object(), "{said}");

    // The card goes along, started or still starting.
    ws.start_gpu_early();
    assert!(ws.live_move(&std::env::temp_dir()).unwrap() && ws.gpu_started());
    assert!(!ws.live_move(&std::env::temp_dir()).unwrap());
}

/// On Windows a film that rests goes on from a copy in memory, which has no folder of its own: footage beside the project is
/// found from there all the same, and what leads out of the project's folder is refused from there as from the file.
#[test]
fn a_film_in_memory_takes_footage_from_its_own_folder_and_no_further() {
    let root = Root::new("own-folder");
    std::fs::create_dir(root.0.join("work")).unwrap();
    std::fs::rename(root.0.join("two.mp4"), root.0.join("work/two.mp4")).unwrap();
    let project = "work/film.toma";
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(project, W, H, Time::int(30), Some(48000)).unwrap();
    let (out, beside) = (ws.media_import(project, "one.mp4").unwrap().hash, ws.media_import(project, "work/two.mp4").unwrap().hash);
    let ops: Vec<Op> = [placed(0, &out, 0, 0, 1, 1.0), placed(1, &beside, 1, 0, 1, 1.0)].into_iter().flatten().collect();
    ws.edit_apply(project, 0, &ops, None, None).unwrap();
    let right = ws.render_frame_pixels_clean(project, None, 20).unwrap().1;
    drop(ws);

    // An engine that has read nothing yet, as after the app was started.
    let start = || {
        let mut ws = Workspace::without_cache(&root.0).unwrap();
        ws.watch_live();
        ws
    };
    let from_memory = |ws: &mut Workspace| {
        let mut film = ws.live_film(project, None).unwrap();
        film.let_go(|| false);
        ws.live_keep(film);
        let film = ws.live_film(project, None).unwrap();
        assert_eq!(film.holds_file(), !cfg!(windows));
        film
    };
    let mut ws = start();
    let film = from_memory(&mut ws);
    assert!(rgb(&ws.live_frame(&film, 20, (W, H)).unwrap()) == right);
    drop((film, ws));

    let full = root.0.join("one.mp4").to_string_lossy().into_owned();
    for path in ["./../one.mp4", "./../work/two.mp4", "./sub/../../one.mp4", &format!("./{full}")] {
        let conn = rusqlite::Connection::open(root.0.join(project)).unwrap();
        assert_eq!(conn.execute("UPDATE media SET info = json_set(info, '$.path', ?1)", [path]).unwrap(), 2);
        conn.close().unwrap();
        let mut ws = start();
        let film = from_memory(&mut ws);
        let e = ws.live_frame(&film, 20, (W, H)).unwrap_err();
        assert_eq!(e.code, tomada::Code::UnsafePath, "{path}: {e}");
    }
}

/// The first look at a new place comes from small copies: the very frame that was asked for, only softer.
#[test]
fn a_soft_frame_is_the_same_frame() {
    let root = Root::new("soft");
    let (_, head) = build(&root);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.watch_live();
    let film = ws.live_film(P, Some(head)).unwrap();
    assert!(ws.live_prepare(&film, || false));
    assert!(ws.live_soft(&film, 7, (W, H)).unwrap().is_none(), "no copies yet");
    ws.live_copies(&film, 7).unwrap();
    let began = std::time::Instant::now();
    // Of each file the first sixty: the clips show thirty.
    while ws.live_copied().0 < 120 {
        assert!(began.elapsed().as_secs() < 60, "{:?}", ws.live_copied());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let off = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64;
    for frame in [7, 24, 38, 55] {
        let soft = ws.live_soft(&film, frame, (W, H)).unwrap().expect("copied");
        let own = off(&soft, &ws.live_frame(&film, frame, (W, H)).unwrap());
        assert!(own < 5.0, "frame {frame} is off by {own}");
        // The colour bars of the second clip stand still.
        if frame < 30 {
            for other in [frame - 2, frame + 2] {
                let theirs = off(&soft, &ws.live_frame(&film, other, (W, H)).unwrap());
                assert!(own < theirs, "frame {frame} looks more like {other}: {own} and {theirs}");
            }
        }
    }
    // Where the sharp one is as quick, there is no soft one.
    ws.live_frame(&film, 12, (W, H)).unwrap();
    assert!(ws.live_soft(&film, 12, (W, H)).unwrap().is_none() && ws.live_soft(&film, 13, (W, H)).unwrap().is_none());
    // Asked for again, nothing is copied twice.
    ws.live_copies(&film, 50).unwrap();
    ws.live_rest();
    assert_eq!(ws.live_copied().0, 120);
}

/// Many short clips of long files: those that have ended make room, so the next is open before every cut.
#[test]
fn every_clip_of_a_quick_edit_is_open_before_its_cut() {
    let root = Root::new("cuts");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, W, H, Time::int(30), Some(48000)).unwrap();
    let media = ["one.mp4", "two.mp4"].map(|f| ws.media_import(P, f).unwrap().hash);
    // Two thirds of a second each, from places that go to and fro in the two files.
    let length = Time::new(2, 3).unwrap();
    let clips: Vec<Op> = (0..15i64)
        .map(|i| Op::AddClip { id: Some(format!("c{i}")), media: media[i as usize % 2].clone(), stream: Stream::Video, track: Some(0), start: Time::new(2 * i, 3).unwrap(), source_in: Time::new((i * 7) % 20, 10).unwrap(), duration: length, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None })
        .collect();
    let head = ws.edit_apply(P, 0, &clips, None, None).unwrap().revision;
    ws.watch_live();
    let film = ws.live_film(P, Some(head)).unwrap();
    for frame in 0..300 {
        let opened = ws.frame_decoders_started();
        ws.live_frame(&film, frame, (W, H)).unwrap();
        assert!(frame == 0 || ws.frame_decoders_started() == opened, "frame {frame} waited for a decoder");
        if frame % 10 == 0 {
            ws.live_ahead(&film, frame, || false).unwrap();
        }
        assert!(ws.live_held().0 <= 8);
    }
}

/// The next clip is open before its first frame is due, and resting lets go of everything.
#[test]
fn clips_are_opened_ahead_and_let_go_of() {
    let root = Root::new("ahead");
    let (_, head) = build(&root);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.watch_live();
    let film = ws.live_film(P, Some(head)).unwrap();
    let first = ws.live_frame(&film, 5, (W, H)).unwrap();
    assert_eq!(ws.live_held().0, 1);
    ws.live_ahead(&film, 5, || true).unwrap();
    assert_eq!(ws.live_held().0, 1, "told to stop");
    for _ in 0..2 {
        ws.live_ahead(&film, 5, || false).unwrap();
        assert_eq!(ws.live_held().0, 2, "the clip in the picture and the one after it, once");
    }
    assert!(ws.live_held().1 > 0);
    ws.live_rest();
    assert_eq!(ws.live_held(), (0, 0));
    assert!(ws.live_frame(&film, 5, (W, H)).unwrap() == first);
}

/// A film of clips of one long file, each drawn while it plays and compared with the engine's own still at `checked`.
/// How many decoders were started for all of it.
fn decoders_while_playing(name: &str, ops: impl Fn(&str) -> Vec<Op>, frames: i64, checked: &[i64]) -> u64 {
    let root = Root::new(name);
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x90:rate=30:duration=13", "-c:v", "libx264", "-preset", "ultrafast", "-g", "30", "-pix_fmt", "yuv420p"])
        .arg(root.0.join("long.mp4"))
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, W, H, Time::int(30), Some(48000)).unwrap();
    let media = ws.media_import(P, "long.mp4").unwrap().hash;
    let head = ws.edit_apply(P, 0, &ops(&media), None, None).unwrap().revision;
    let mut stills = Workspace::without_cache(&root.0).unwrap();
    ws.watch_live();
    ws.live_playing(true);
    let film = ws.live_film(P, Some(head)).unwrap();
    for frame in 0..frames {
        let seen = ws.live_frame(&film, frame, (W, H)).unwrap();
        if checked.contains(&frame) {
            let still = stills.render_frame_pixels_clean(P, Some(head), frame).unwrap().1;
            assert!(rgb(&seen) == still[..], "frame {frame} of {name}");
        }
        if frame % 10 == 0 {
            ws.live_ahead(&film, frame, || false).unwrap();
        }
    }
    ws.frame_decoders_started()
}

fn placed(id: usize, media: &str, track: u32, source_in: i64, seconds: i64, scale: f64) -> [Op; 2] {
    let id = format!("c{id}");
    let clip = Op::AddClip { id: Some(id.clone()), media: media.into(), stream: Stream::Video, track: Some(track), start: Time::ZERO, source_in: Time::int(source_in), duration: Time::int(seconds), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    [clip, Op::SetTransform { clip: id, x: Some(track as f64 * 9.0 - 20.0), y: None, scale: Some(scale), rotation: None, opacity: None, framing: None, zoom: None }]
}

#[test]
fn one_decoder_lasts_for_a_long_clip() {
    let started = decoders_while_playing("lasts", |media| placed(0, media, 0, 1, 12, 0.9).to_vec(), 330, &[0, 239, 240, 241, 242, 329]);
    assert_eq!(started, 1);
}

#[test]
fn six_pictures_at_once_keep_six_decoders() {
    let started = decoders_while_playing("six", |media| (0..6).flat_map(|i| placed(i, media, i as u32, 2 * i as i64, 3, 0.4)).collect(), 60, &[0, 1, 30, 59]);
    assert_eq!(started, 6);
}

/// A key, sparks, light and shade laid on the film, and one look over it all: played, it is what the export draws.
#[test]
fn effects_and_blends_play_as_they_are_exported() {
    let ops = |media: &str| -> Vec<Op> {
        let shape = |id: &str, x: i64, blend: &str| {
            [
                json!({ "op": "add_vector", "id": id, "path": "M0 0H30V60H0Z", "fill": "#7050a0", "x": x, "y": 15, "opacity": 0.8 }),
                json!({ "op": "set_layer", "layer": id, "blend": blend }),
            ]
        };
        let mut all = vec![
            json!({ "op": "add_clip", "id": "under", "media": media, "stream": "video", "track": 0, "start": 0, "source_in": 1, "duration": 3 }),
            json!({ "op": "add_clip", "id": "over", "media": media, "stream": "video", "track": 1, "start": 0, "source_in": 4, "duration": 3 }),
            json!({ "op": "add_effect", "clip": "over", "effect": "green_screen", "id": "k", "params": { "key": "#00ff00", "tolerance": 0.6 } }),
            json!({ "op": "add_vector", "id": "burst", "effect": "sparks", "start": "1/3", "params": { "thickness": 15 } }),
            json!({ "op": "set_layer", "layer": "burst", "blend": "add" }),
        ];
        all.extend(shape("a", 5, "add").into_iter().chain(shape("b", 60, "screen")).chain(shape("c", 115, "multiply")));
        all.push(json!({ "op": "set_keyframes", "layer": "b", "property": "position", "keys": [{ "at": 0, "value": { "x": 40, "y": 15 } }, { "at": 2, "value": { "x": 90, "y": 20 } }] }));
        all.push(json!({ "op": "set_shutter", "layer": "b", "shutter": 360 }));
        // Once straight on the film, once in a group that is one picture.
        all.push(json!({ "op": "group_range", "group": "all", "start": 0, "end": 3 }));
        serde_json::from_value(Value::from(all)).unwrap()
    };
    decoders_while_playing("effects", ops, 60, &[0, 9, 10, 25, 59]);
    let look = json!([{ "op": "group_range", "group": "all", "layers": ["burst", "a", "b", "c"] }, { "op": "add_effect", "group": "all", "effect": "grade", "params": { "shadows": "#406080", "highlight_level": 0.3 } }]);
    let graded = |media: &str| [ops(media), serde_json::from_value(look.clone()).unwrap()].concat();
    decoders_while_playing("effects-graded", graded, 60, &[0, 9, 10, 25, 59]);
}

/// A picture over its own larger copy is read once for both.
#[test]
fn the_same_frame_twice_is_read_once() {
    let started = decoders_while_playing("twice", |media| [placed(0, media, 0, 1, 3, 0.9), placed(1, media, 1, 1, 3, 0.4)].concat(), 60, &[0, 1, 30, 59]);
    assert_eq!(started, 1);
}

/// The same, and copies of their footage are there: they are shown from those, and nothing is decoded.
#[test]
fn very_many_pictures_play_from_small_copies() {
    let root = Root::new("copies");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 640, 360, Time::int(30), Some(48000)).unwrap();
    let media = ws.media_import(P, "one.mp4").unwrap().hash;
    let ops: Vec<Op> = (0..20).flat_map(|i| placed(i, &media, i as u32, 0, 2, 0.2 + i as f64 * 0.01).into_iter().map(move |op| shifted(op, i))).collect();
    let head = ws.edit_apply(P, 0, &ops, None, None).unwrap().revision;
    let mut stills = Workspace::without_cache(&root.0).unwrap();
    ws.watch_live();
    let film = ws.live_film(P, Some(head)).unwrap();
    ws.live_playing(true);
    // Before any of them is made: the first picture is waited for and has every clip, from its original.
    let still = stills.render_frame_pixels_clean(P, Some(head), 0).unwrap().1;
    ws.live_copies(&film, 0).unwrap();
    let seen = rgb(&ws.live_frame(&film, 0, (640, 360)).unwrap());
    let off = seen.iter().zip(still.iter()).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / seen.len() as f64;
    assert!(off < 5.0, "the first picture is off by {off}");
    ws.live_ahead(&film, 0, || false).unwrap();
    let started = ws.frame_decoders_started();
    // The next is not waited for, and no clip has gone.
    let seen = rgb(&ws.live_frame(&film, 1, (640, 360)).unwrap());
    let off = seen.iter().zip(still.iter()).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / seen.len() as f64;
    assert!(off < 5.0, "the second picture is off by {off}");
    let began = std::time::Instant::now();
    while ws.live_copied().0 < 90 {
        assert!(began.elapsed().as_secs() < 60, "{:?}", ws.live_copied());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    for frame in [0, 1, 30, 59] {
        let seen = rgb(&ws.live_frame(&film, frame, (640, 360)).unwrap());
        ws.live_ahead(&film, frame, || false).unwrap();
        let still = stills.render_frame_pixels_clean(P, Some(head), frame).unwrap().1;
        let off = seen.iter().zip(still.iter()).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / seen.len() as f64;
        assert!(off < 5.0, "frame {frame} is off by {off}");
    }
    assert_eq!((ws.frame_decoders_started(), ws.live_held().0), (started, 0));
    // Paused it is the original, to the bit.
    ws.live_playing(false);
    let still = stills.render_frame_pixels_clean(P, Some(head), 30).unwrap().1;
    assert!(rgb(&ws.live_frame(&film, 30, (640, 360)).unwrap()) == still[..]);
}

/// Copies made once are there when the film is opened again, also in another folder. A damaged file is made anew.
#[test]
fn copies_are_kept_for_the_next_time() {
    let root = Root::new("shelf");
    let (_, head) = build(&root);
    let shelf = root.0.join("app").join("copies");
    let copied = |found: usize| {
        let mut ws = Workspace::without_cache(&root.0).unwrap();
        ws.keep_copies(&shelf);
        ws.watch_live();
        let film = ws.live_film(P, Some(head)).unwrap();
        ws.live_copies(&film, 0).unwrap();
        let began = std::time::Instant::now();
        // The last of them is written after it is there to be shown.
        while ws.live_copied().0 < 120 || std::fs::read_dir(&shelf).map_or(0, |all| all.flatten().filter(|e| e.path().extension().is_some_and(|e| e == "copies")).count()) < 2 {
            assert!(began.elapsed().as_secs() < 60, "{:?}", ws.live_copied());
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(ws.live_copies_found(), found);
        rgb(&ws.live_soft(&film, 7, (W, H)).unwrap().expect("copied"))
    };
    let first = copied(0);
    assert!(copied(2) == first);
    let one = std::fs::read_dir(&shelf).unwrap().next().unwrap().unwrap().path();
    std::fs::write(&one, &std::fs::read(&one).unwrap()[..1000]).unwrap();
    assert!(copied(1) == first);
}

/// A film that is opened again has a first look at the next place without having rested, from the copies on disk.
#[test]
fn a_film_opened_again_shows_the_next_place_at_once() {
    let root = Root::new("opened-again");
    let (_, head) = build(&root);
    let show = |live: &mut Live, id: i32, frame: i32| live.say(json!({ "do": "show", "id": id, "frame": frame, "revision": head, "width": W, "height": H }));
    let mut live = Live::start(&root);
    live.open(1);
    show(&mut live, 2, 0);
    live.frame();
    let began = std::time::Instant::now();
    while copied(&root) < 2 {
        assert!(began.elapsed().as_secs() < 60, "no copies were made");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(live);
    let mut live = Live::start(&root);
    live.open(1);
    show(&mut live, 2, 0);
    live.frame();
    // One place after the other, far from the last: the film never rests.
    let soft = (0..25).any(|i| {
        show(&mut live, 3 + i, if i % 2 == 0 { 30 + i } else { i });
        let (_, soft) = live.any_frame();
        if soft {
            live.any_frame();
        }
        soft
    });
    assert!(soft, "every place was waited for");
}

/// More pictures than decoders are kept for, and no copies: the others are read once, and stand still from there.
#[test]
fn a_frame_of_very_many_pictures_is_still_drawn() {
    let started = decoders_while_playing("many", |media| (0..20).flat_map(|i| placed(i, media, i as u32, i as i64 % 10, 3, 0.2 + i as f64 * 0.01).into_iter().map(move |op| shifted(op, i))).collect(), 12, &[0]);
    assert!(started < 20, "{started}");
}

/// A clip that starts a little later in its file than the others from the same second.
fn shifted(op: Op, by: usize) -> Op {
    match op {
        Op::AddClip { id, media, stream, track: Some(track), start, source_in, duration, gains, resampler, framing, still, clear, sound: None, link: None } => {
            let source_in = source_in.plus(Time::new(by as i64, 30).unwrap()).unwrap();
            Op::AddClip { id, media, stream, track: Some(track), start, source_in, duration, gains, resampler, framing, still, clear, sound: None, link: None }
        }
        op => op,
    }
}

/// Somebody who connects and says nothing, or says it slowly, does not keep the page waiting.
#[test]
fn a_silent_connection_holds_nobody_up() {
    let root = Root::new("silent");
    build(&root);
    let mut live = Live::start(&root);
    live.say(json!({ "do": "open", "id": 1, "project": P, "width": W, "height": H }));
    let said = live.hear();
    let address = said["opened"]["stream"].as_str().unwrap();
    let (host, path) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
    let silent: Vec<TcpStream> = (0..3).map(|_| TcpStream::connect(host).unwrap()).collect();
    let mut slow = TcpStream::connect(host).unwrap();
    slow.write_all(b"GET /").unwrap();
    let began = std::time::Instant::now();
    let mut page = TcpStream::connect(host).unwrap();
    write!(page, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let mut head = [0; 12];
    page.read_exact(&mut head).unwrap();
    assert!(&head == b"HTTP/1.1 200" && began.elapsed().as_secs() < 3, "{:?} after {:?}", String::from_utf8_lossy(&head), began.elapsed());
    // The address works once.
    if let Ok(mut again) = TcpStream::connect(host) {
        let _ = write!(again, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let mut said = Vec::new();
        let _ = again.read_to_end(&mut said);
        assert!(!said.starts_with(b"HTTP/1.1 200"));
    }
    drop((silent, slow));
}

/// Two clips of a long file at once, playing, with memory for so many decoders.
fn two_playing(name: &str, decoders: f64) -> (Root, Workspace, tomada::Film) {
    use tomada::live::budget;
    let root = Root::new(name);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x90:rate=30:duration=13", "-c:v", "libx264", "-preset", "ultrafast", "-g", "30", "-pix_fmt", "yuv420p"])
        .arg(root.0.join("long.mp4"))
        .status()
        .expect("run ffmpeg");
    assert!(status.success());
    ws.project_create_timeline(P, W, H, Time::int(30), Some(48000)).unwrap();
    let media = ws.media_import(P, "long.mp4").unwrap().hash;
    let ops = [placed(0, &media, 0, 0, 7, 0.4), placed(1, &media, 1, 5, 7, 0.4)].concat();
    let head = ws.edit_apply(P, 0, &ops, None, None).unwrap().revision;
    let room = (budget::decoder(160 * 90, budget::THREADS[0]) as f64 * decoders) as u64;
    let limit = (100u64..2000).map(|mb| mb << 20).find(|limit| budget::shares(*limit).decoders >= room).unwrap();
    ws.watch_live();
    ws.live_limit(limit);
    ws.live_playing(true);
    let film = ws.live_film(P, Some(head)).unwrap();
    ws.live_frame(&film, 0, (W, H)).unwrap();
    ws.live_ahead(&film, 0, || false).unwrap();
    assert_eq!((ws.live_held().0, ws.frame_decoders_started()), (2, 2));
    (root, ws, film)
}

/// Going on further ahead is for all clips or for none: with room for one of two, nothing is started, however often it is tried.
#[test]
fn a_leap_there_is_no_room_for_starts_nothing() {
    let (_root, mut ws, film) = two_playing("leap", 3.3);
    for frame in 1..12 {
        assert!(!ws.live_leap(&film, 60 + frame).unwrap());
        ws.live_frame(&film, frame, (W, H)).unwrap();
        ws.live_ahead(&film, frame, || false).unwrap();
    }
    assert_eq!((ws.live_held().0, ws.frame_decoders_started()), (2, 2));
    let (_root, mut ws, film) = two_playing("leaps", 4.3);
    let began = std::time::Instant::now();
    // It asks for the key frame before that place first.
    while !ws.live_leap(&film, 60).unwrap() {
        assert!(ws.live_asks() && began.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // Just opened, they have no picture yet: neither for that place nor for one some frames further on.
    assert!(!ws.live_there(&film, 60) && !ws.live_ready(&film, 66));
    while !ws.live_there(&film, 60) {
        assert!(began.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!((ws.live_held().0, ws.frame_decoders_started()), (4, 4));
    assert!(ws.live_ready(&film, 66));
    ws.live_frame(&film, 60, (W, H)).unwrap();
    assert_eq!(ws.frame_decoders_started(), 4, "those are the ones it goes on with");
}

/// A click on another place while it plays opens that place anew; a picture that is late reads on.
#[test]
fn a_new_place_far_ahead_is_not_read_up_to() {
    let (_root, mut ws, film) = two_playing("click", 10.0);
    ws.live_frame(&film, 40, (W, H)).unwrap();
    assert_eq!(ws.frame_decoders_started(), 2, "late: read on");
    ws.live_playing(false);
    ws.live_playing(true);
    ws.live_arrive(&film, 149).unwrap();
    ws.live_frame(&film, 149, (W, H)).unwrap();
    assert_eq!(ws.frame_decoders_started(), 4, "asked for: opened there");
}

/// A sheet of frames reads each clip once, for the frames it shows alone, beside the decoders
/// a live preview keeps, and takes none of them away.
#[test]
fn a_sheet_reads_each_clip_in_one_pass_beside_a_live_preview() {
    let (root, mut ws, film) = two_playing("sheet", 10.0);
    let sheet = |ws: &mut Workspace| ws.render_sheet(P, None, false, None, &tomada::Moments::default(), None, false, true).unwrap();
    let seen = sheet(&mut ws);
    assert_eq!((seen.frames.len(), ws.frame_decoders_started(), ws.live_held().0), (12, 4, 2));
    ws.live_frame(&film, 1, (W, H)).unwrap();
    assert_eq!(ws.frame_decoders_started(), 4, "the preview reads on");
    // The same sheet as one from an engine that serves no preview.
    let mut other = Workspace::without_cache(&root.0).unwrap();
    assert_eq!(sheet(&mut other).pixels_sha256, seen.pixels_sha256);
}

/// A film of `size` with light and a shadow round graphics, a shadow behind a
/// small clip, and blocks that open over the cut at one second.
fn with_effects(ws: &mut Workspace, root: &Root, name: &str, (w, h): (u32, u32)) -> i64 {
    ws.project_create_timeline(name, w, h, Time::int(30), Some(48000)).unwrap();
    std::fs::write(root.0.join("mark.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 20"><path d="M0 0h60v20h-60z" fill="#ffd070"/></svg>"##).unwrap();
    let svg = ws.asset_import(name, "mark.svg", tomada::AssetKind::Svg).unwrap().hash;
    let (one, two) = (ws.media_import(name, "one.mp4").unwrap().hash, ws.media_import(name, "two.mp4").unwrap().hash);
    let clip = |id: &str, media: &str, start: i64, track: u32| json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": start, "source_in": 0, "duration": 1 });
    let by = w as f64 / 160.0;
    let ops: Vec<Op> = serde_json::from_value(json!([
        clip("a", &one, 0, 0),
        clip("b", &two, 1, 0),
        clip("small", &one, 1, 1),
        { "op": "set_transform", "clip": "small", "scale": 0.3, "x": 40.0 * by, "y": 20.0 * by },
        { "op": "add_effect", "clip": "small", "effect": "soft_shadow", "params": { "radius": 30, "offset": { "x": 0, "y": 20 } } },
        { "op": "add_vector", "id": "still", "svg": svg, "x": 20.0 * by, "y": 12.0 * by, "scale": by },
        { "op": "add_effect", "layer": "still", "effect": "glow", "params": { "radius": 12.0 * by } },
        { "op": "add_vector", "id": "moving", "svg": svg, "x": 20.0 * by, "y": 60.0 * by, "scale": by },
        { "op": "add_effect", "layer": "moving", "effect": "soft_shadow" },
        { "op": "set_keyframes", "layer": "moving", "property": "position", "keys": [{ "at": 0, "value": { "x": 20.0 * by, "y": 60.0 * by } }, { "at": 2, "value": { "x": 90.0 * by, "y": 50.0 * by }, "ease": "linear" }] },
        { "op": "add_transition", "transition": "block_wipe", "from": "a", "to": "b", "before": "1/2", "after": "1/2" }
    ]))
    .unwrap();
    ws.edit_apply(name, 0, &ops, None, None).unwrap().revision
}

/// Effects and transitions show in the preview as in a still, frame by frame
/// and in any order, and what the card holds for them stays as it was after
/// the first time through.
#[test]
fn effects_and_transitions_play_as_they_are_drawn() {
    let root = Root::new("effects-drawn");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let head = with_effects(&mut ws, &root, P, (W, H));
    let mut live = Workspace::without_cache(&root.0).unwrap();
    live.watch_live();
    let film = live.live_film(P, Some(head)).unwrap();
    assert!(live.live_effects(&film, || false).unwrap());
    let stills: Vec<Vec<u8>> = (12..50).map(|k| ws.render_frame_pixels_clean(P, Some(head), k).unwrap().1).collect();
    let mut held = [0, 0];
    for pass in 0..2 {
        let frames: Vec<i64> = if pass == 0 { (12..50).collect() } else { (12..50).rev().step_by(3).chain(12..50).collect() };
        for k in frames {
            let shown = live.live_frame(&film, k, (W, H)).unwrap();
            let still = &stills[(k - 12) as usize];
            assert!(shown.chunks_exact(4).map(|p| &p[..3]).eq(still.chunks_exact(3)), "frame {k}, pass {pass}");
            held[pass] = live.live_card().max(held[pass]);
        }
    }
    assert!(held[1] <= held[0] * 5 / 4, "{held:?}");
    live.live_rest();
    assert_eq!(live.live_card(), 0);

    // At full size: what a frame with all of it holds on the card.
    let head = with_effects(&mut ws, &root, "large.toma", (1920, 1080));
    let film = live.live_film("large.toma", Some(head)).unwrap();
    let most = [28, 29, 30, 31].map(|k| {
        live.live_frame(&film, k, (960, 540)).unwrap();
        live.live_card()
    });
    let most = most.iter().max().unwrap() >> 20;
    eprintln!("memory of the card, 1080p with a glow, two shadows and a transition: {most} MB");
    assert!(most < 400, "{most} MB");
}

/// Nothing holds the film's file while its picture stands or plays: another file can take its place, on Windows too.
#[test]
fn a_film_can_be_replaced_while_its_picture_is_shown() {
    let root = Root::new("replaced");
    let (plain, words) = build(&root);
    let (film, new) = (root.0.join(P), root.0.join("new.toma"));
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.watch_live();
    let right = ws.render_frame_pixels_clean(P, Some(words), 20).unwrap().1;
    let mut of = ws.live_film(P, Some(words)).unwrap();
    assert!(of.holds_file());
    of.let_go(|| true);
    assert!(of.holds_file(), "told to stop");
    of.let_go(|| false);
    // Elsewhere an open file can be replaced, and there is no copy.
    let holds = !cfg!(windows);
    assert_eq!(of.holds_file(), holds);
    std::fs::write(&new, std::fs::read(&film).unwrap()).unwrap();
    std::fs::rename(&new, &film).expect("nothing holds it");
    // It goes on from what it has, its words and pictures too.
    assert!(alike::alike(&rgb(&ws.live_frame(&of, 20, (W, H)).unwrap()), &right));
    // Of a file that has changed nothing is kept.
    ws.live_keep(of);
    let mut of = ws.live_film(P, Some(words)).unwrap();
    assert!(of.holds_file());
    of.let_go(|| false);
    ws.live_keep(of);
    let of = ws.live_film(P, Some(plain)).unwrap();
    assert_eq!(of.holds_file(), holds, "the next request has it in memory");
    // Footage beside the project is found from there as well: this clip has not been read yet.
    let other = ws.render_frame_pixels_clean(P, Some(plain), 40).unwrap().1;
    assert!(rgb(&ws.live_frame(&of, 40, (W, H)).expect("the clip beside the project")) == other);
    ws.live_keep(of);
    let more: Op = serde_json::from_value(json!({ "op": "update_cue", "id": "c", "text": "Bye" })).unwrap();
    let next = ws.edit_apply(P, words, &[more], None, None).unwrap().revision;
    let of = ws.live_film(P, Some(next)).unwrap();
    assert!(of.holds_file() && rgb(&ws.live_frame(&of, 20, (W, H)).unwrap()) != right);
    ws.live_keep(of);

    // And in the engine the app starts, while it plays.
    let replace = || {
        std::fs::write(&new, std::fs::read(&film).unwrap()).unwrap();
        let began = std::time::Instant::now();
        while let Err(e) = std::fs::rename(&new, &film) {
            assert!(began.elapsed().as_secs() < 5, "{e}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    let mut live = Live::start(&root);
    live.open(1);
    live.say(json!({ "do": "show", "id": 2, "frame": 20, "revision": words, "width": W, "height": H }));
    assert!(rgb(&live.frame().pixels) == right);
    replace();
    live.say(json!({ "do": "play", "id": 3, "frame": 0, "revision": plain, "width": W, "height": H }));
    assert_eq!(live.frame().frame, 0);
    replace();
    for frame in 1..60 {
        assert_eq!(live.frame().frame, frame);
    }
    assert_eq!(live.hear(), json!({ "id": 3, "ended": {} }));
}

/// What a live preview has read and checked of a project it does not read again for each picture it is asked for, also
/// where it goes on from a copy of the file in memory.
#[test]
fn the_history_is_not_gone_through_again_for_each_picture() {
    let root = Root::new("again");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 160, 90, Time::int(10), None).unwrap();
    let mut head = 0;
    let mut edit = |ws: &mut Workspace, ops: Value| {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        head = ws.edit_apply(P, head, &ops, None, None).unwrap().revision;
        head
    };
    edit(&mut ws, json!([{ "op": "add_text", "id": "t", "text": "A film", "font": "DM Sans", "size_px": 20, "x": 9, "y": 40, "start": 0, "duration": 9 }]));
    let last = (0..40).map(|k| edit(&mut ws, json!([{ "op": "update_text", "id": "t", "text": format!("A film {k}") }]))).last().unwrap();

    ws.watch_live();
    ws.live_limit(1 << 30);
    let mut film = ws.live_film(P, Some(last)).unwrap();
    let seen = ws.live_frame(&film, 3, (160, 90)).unwrap();
    // It rests, and Windows has it in memory from then on. Then asked for again and again.
    film.let_go(|| false);
    assert_eq!(film.holds_file(), !cfg!(windows));
    if film.holds_file() {
        film.let_go_anyway();
    }
    ws.live_keep(film);
    let (steps, rows) = (tomada::store::steps(), tomada::store::rows_read());
    for _ in 0..5 {
        let film = ws.live_film(P, Some(last)).unwrap();
        assert!(!film.holds_file());
        assert!(ws.live_frame(&film, 3, (160, 90)).unwrap() == seen);
        ws.live_keep(film);
    }
    assert_eq!((tomada::store::steps() - steps, tomada::store::rows_read() - rows), (0, 0), "steps made again, rows parsed again");
    // One more step in the file: that one is read, and it is seen.
    let last = edit(&mut ws, json!([{ "op": "update_text", "id": "t", "text": "Another" }]));
    let film = ws.live_film(P, Some(last)).unwrap();
    assert!(film.holds_file() && ws.live_frame(&film, 3, (160, 90)).unwrap() != seen);
}
