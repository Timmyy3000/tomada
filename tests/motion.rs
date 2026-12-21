//! End-to-end checks of M2b, "motion": depth, squash, tracking, a camera and
//! drawn strokes on editable layers, rendered into complete sequences. The
//! agent story talks to the real `tomada-mcp` binary over stdio; the rest use
//! the SDK. Everything runs on a quarter-size canvas (480 × 270, four seconds)
//! so it stays quick on a software adapter; `scripts/motion.py` plays the same
//! story at 1920 × 1080 for ten seconds. Needs ffmpeg and a graphics adapter.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};
use tomada::{AssetKind, Code, Inspection, Op, Rect, Time, Workspace};

#[path = "../examples/make_media.rs"]
mod make_media;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
const FONT: &str = "Inter-Bold.otf";
const RULE: &str = "underline.svg";
const PLATE: &str = "plate.mp4";
const P: &str = "motion.toma";

const WIDTH: u32 = 480;
const HEIGHT: u32 = 270;
const FPS: i64 = 30;
const FRAMES: i64 = 120;
/// The headline and the rule are on screen for these output frames.
const FIRST: i64 = 8;
const END: i64 = 104;
const BASELINE: f64 = 150.0;
const VANISH: (f64, f64) = (240.0, 135.0);
const FOCAL: f64 = 250.0;

/// A fresh workspace root holding the public fixtures and a generated plate. Removed on drop.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-motion-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(format!("{FIXTURES}/fonts/{FONT}"), dir.join(FONT)).unwrap();
        for file in [RULE, "still.png", "mark.svg"] {
            std::fs::copy(format!("{FIXTURES}/{file}"), dir.join(file)).unwrap();
        }
        make_media::plate(&dir, WIDTH, HEIGHT, (FRAMES / FPS) as u32);
        Root(dir.canonicalize().unwrap())
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A minimal MCP client over a child process's stdio.
struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
}

impl Mcp {
    fn start(root: &Path) -> Mcp {
        let mut child =
            Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).arg("--no-cache").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp { child, stdin, stdout, next_id: 1 };
        let init = mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "motion", "version": "0" } }));
        assert_eq!(init["result"]["serverInfo"]["contract"], tomada::CONTRACT_VERSION);
        mcp.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        mcp
    }
    fn send(&mut self, msg: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).expect("one JSON reply per line");
        assert_eq!(reply["id"], id);
        reply
    }
    fn call_raw(&mut self, tool: &str, args: Value) -> (Value, bool) {
        let reply = self.request("tools/call", json!({ "name": tool, "arguments": args }));
        let result = &reply["result"];
        assert!(result.is_object(), "{tool}: {reply}");
        (result["structuredContent"].clone(), result["isError"].as_bool().unwrap())
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let (body, is_error) = self.call_raw(tool, args);
        assert!(!is_error, "{tool} failed: {body}");
        body
    }
    fn refused(&mut self, tool: &str, args: Value, code: &str) -> Value {
        let (body, is_error) = self.call_raw(tool, args);
        assert!(is_error, "{tool} should have been refused: {body}");
        assert_eq!(body["error"]["code"], code, "{body}");
        body["error"].clone()
    }
    fn stop(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

// ------------------------------------------------------------------ the authored motion

/// `n` frames as exact seconds.
fn fr(n: i64) -> String {
    Time::new(n, FPS).unwrap().to_string()
}

/// One authored track, in frames on the motion's own clock.
#[derive(Clone, Copy)]
struct Track {
    amount: f64,
    start: i64,
    duration: i64,
    stagger: i64,
    ease: E,
}

#[derive(Clone, Copy)]
enum E {
    Linear,
    In(i32),
    Out(i32),
    Wobble(f64),
}

impl Track {
    fn json(self) -> Value {
        let ease = match self.ease {
            E::Linear => json!("linear"),
            E::In(n) => json!({ "in": n }),
            E::Out(n) => json!({ "out": n }),
            E::Wobble(cycles) => json!({ "wobble": { "cycles": cycles } }),
        };
        json!({ "amount": self.amount, "start": fr(self.start), "duration": fr(self.duration), "stagger": fr(self.stagger), "ease": ease })
    }
    /// The test's own reading of what a track means, written from the
    /// documentation and not from the engine: progress through the track,
    /// delayed per element, shaped by the ease, times the amount.
    fn at(self, local: f64, ordinal: usize) -> f64 {
        let begin = (self.start + self.stagger * ordinal as i64) as f64;
        let p = if self.duration == 0 { f64::from(u8::from(local >= begin)) } else { ((local - begin) / self.duration as f64).clamp(0.0, 1.0) };
        let weight = match self.ease {
            E::Linear => p,
            E::In(n) => p.powi(n),
            E::Out(n) => 1.0 - (1.0 - p).powi(n),
            E::Wobble(cycles) => (std::f64::consts::TAU * cycles * p).sin() * (1.0 - p),
        };
        self.amount * weight
    }
}

const DEPTH: (f64, Track) = (300.0, Track { amount: -300.0, start: 0, duration: 12, stagger: 2, ease: E::Out(3) });
const OPACITY: (f64, Track) = (0.0, Track { amount: 1.0, start: 0, duration: 12, stagger: 2, ease: E::Linear });
const SQUASH: (f64, Track) = (1.0, Track { amount: -0.32, start: 12, duration: 9, stagger: 2, ease: E::Wobble(1.0) });
const TRACKING: (f64, Track) = (0.0, Track { amount: 6.0, start: 40, duration: 16, stagger: 0, ease: E::Linear });
const CAMERA: (f64, Track) = (1.0, Track { amount: 60.0, start: 56, duration: 32, stagger: 0, ease: E::In(3) });
const TRIM: (f64, Track) = (0.0, Track { amount: 1.0, start: 30, duration: 20, stagger: 0, ease: E::Linear });

fn channel(c: (f64, Track)) -> Value {
    json!({ "base": c.0, "tracks": [c.1.json()] })
}

fn value(c: (f64, Track), local: f64, ordinal: usize) -> f64 {
    c.0 + c.1.at(local, ordinal)
}

fn title_motion() -> Value {
    json!({
        "start": fr(FIRST), "duration": fr(END - FIRST),
        "depth": channel(DEPTH), "opacity": channel(OPACITY), "squash": channel(SQUASH), "tracking": channel(TRACKING),
        "projection": { "vanish_x": VANISH.0, "vanish_y": VANISH.1, "focal": FOCAL },
        "camera": { "scale": channel(CAMERA), "target": { "range": "o" } },
    })
}

fn rule_motion() -> Value {
    json!({ "start": fr(FIRST), "duration": fr(END - FIRST), "trim": channel(TRIM) })
}

/// The sequence as one batch: plate, rule, headline MOTION with its first O named, fixed caption.
fn sequence(plate: &str, font: &str, rule: &str) -> Value {
    json!([
        { "op": "add_clip", "id": "plate", "media": plate, "stream": "video", "start": 0, "duration": FRAMES / FPS },
        { "op": "add_clip", "id": "tone", "media": plate, "stream": "audio", "start": 0, "duration": FRAMES / FPS },
        { "op": "add_vector", "id": "rule", "svg": rule, "x": 0, "y": 0, "scale": 0.25, "motion": rule_motion() },
        { "op": "add_text", "id": "title", "text": "MOTION", "font": font, "size_px": 44, "x": 240, "y": BASELINE, "align": "center",
          "ranges": [{ "id": "o", "start": 1, "end": 2 }], "motion": title_motion() },
        { "op": "add_text", "id": "caption", "text": "TOMADA", "font": font, "size_px": 10, "x": 18, "y": 252 },
    ])
}

fn longer_headline() -> Value {
    json!([{ "op": "edit_text", "id": "title", "start": 6, "end": 6, "text": "LAB" }])
}

fn ops(v: Value) -> Vec<Op> {
    serde_json::from_value(v).expect("operations")
}

/// An SDK workspace holding the sequence: revision 1 says MOTION, revision 2 MOTIONLAB.
fn studio(root: &Root) -> Workspace {
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    ws.project_create_timeline(P, WIDTH, HEIGHT, Time::int(FPS), None).unwrap();
    let plate = ws.media_import(P, PLATE).unwrap().hash;
    let font = ws.asset_import(P, FONT, AssetKind::Font).unwrap().hash;
    let rule = ws.asset_import(P, RULE, AssetKind::Svg).unwrap().hash;
    assert_eq!(ws.edit_apply(P, 0, &ops(sequence(&plate, &font, &rule)), None, None).unwrap().revision, 1);
    assert_eq!(ws.edit_apply(P, 1, &ops(longer_headline()), None, None).unwrap().revision, 2);
    ws
}

fn commit(ws: &mut Workspace, ops: &[Op]) -> i64 {
    let head = ws.project_status(P, None).unwrap().head_revision;
    ws.edit_apply(P, head, ops, None, None).unwrap().revision
}

fn refuse(ws: &mut Workspace, v: Value, needle: &str) {
    let before = ws.project_status(P, None).unwrap();
    let error = ws.edit_apply(P, before.head_revision, &ops(v.clone()), None, None).expect_err(&format!("{v} should be refused"));
    assert_eq!(error.code, Code::InvalidOp, "{error:?}");
    assert!(error.message.contains(needle), "{:?} does not mention {needle:?}", error.message);
    let after = ws.project_status(P, None).unwrap();
    assert_eq!((after.head_revision, &after.state_hash), (before.head_revision, &before.state_hash), "a refused edit commits nothing");
}

/// A fixed shuffle: the same order on every run and every machine.
fn shuffled(mut items: Vec<i64>, seed: u64) -> Vec<i64> {
    let mut state = seed;
    for i in (1..items.len()).rev() {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        items.swap(i, ((state >> 33) % (i as u64 + 1)) as usize);
    }
    items
}

fn close(a: f64, b: f64, tolerance: f64, what: &str) {
    assert!((a - b).abs() <= tolerance, "{what}: got {a}, want {b}");
}

fn close_rect(got: Rect, want: Rect, tolerance: f64, what: &str) {
    for (edge, g, w) in [("x0", got.x0, want.x0), ("y0", got.y0, want.y0), ("x1", got.x1, want.x1), ("y1", got.y1, want.y1)] {
        close(g, w, tolerance, &format!("{what} {edge}"));
    }
}

/// A box scaled by `(sx, sy)` about a point.
fn scaled(r: Rect, sx: f64, sy: f64, about: (f64, f64)) -> Rect {
    Rect { x0: about.0 + (r.x0 - about.0) * sx, y0: about.1 + (r.y0 - about.1) * sy, x1: about.0 + (r.x1 - about.0) * sx, y1: about.1 + (r.y1 - about.1) * sy }
}

fn holds_canvas(r: Rect) -> bool {
    r.x0 <= 0.0 && r.y0 <= 0.0 && r.x1 >= f64::from(WIDTH) && r.y1 >= f64::from(HEIGHT)
}

// ------------------------------------------------------------------ the agent story

/// An agent with MCP alone builds the sequence, changes the headline, and
/// gets complete renders of both. Single frames asked for in any order are
/// the frames that played, before and after a restart, and the camera ends
/// inside the O for both headlines.
#[test]
fn an_agent_renders_both_headlines_and_every_seek_is_the_frame_that_played() {
    let root = Root::new("agent");
    let mut mcp = Mcp::start(root.path());
    mcp.call("project_create", json!({ "project": P, "width": WIDTH, "height": HEIGHT, "frame_rate": FPS }));
    let plate = mcp.call("media_import", json!({ "project": P, "path": PLATE }))["hash"].as_str().unwrap().to_string();
    let font = mcp.call("asset_import", json!({ "project": P, "path": FONT, "kind": "font" }))["hash"].as_str().unwrap().to_string();
    let rule = mcp.call("asset_import", json!({ "project": P, "path": RULE, "kind": "svg" }))["hash"].as_str().unwrap().to_string();

    let first = mcp.call("edit_apply", json!({ "project": P, "expected_revision": 0, "label": "the sequence", "ops": sequence(&plate, &font, &rule) }));
    let second = mcp.call("edit_apply", json!({ "project": P, "expected_revision": 1, "label": "MOTION becomes MOTIONLAB", "ops": longer_headline() }));
    assert_eq!((first["revision"].as_i64(), second["revision"].as_i64()), (Some(1), Some(2)));
    // A third revision without the headline, to tell what the headline adds to a frame.
    mcp.call("edit_apply", json!({ "project": P, "expected_revision": 2, "ops": [{ "op": "remove_layer", "id": "title" }] }));

    let status = mcp.call("project_status", json!({ "project": P, "detail": "full", "revision": 2 }));
    let title = status["state"]["layers"].as_array().unwrap().iter().find(|l| l["id"] == "title").unwrap();
    assert_eq!(title["text"], "MOTIONLAB");
    assert_eq!(title["ranges"], json!([{ "id": "o", "start": 1, "end": 2 }]), "the camera's range survives the edit");
    assert_eq!(title["motion"]["camera"]["target"], json!({ "range": "o" }));
    assert_eq!(title["motion"]["start"], "4/15");

    let mut hashes: Vec<Vec<String>> = Vec::new();
    let mut renders = Vec::new();
    for revision in 1..=3 {
        let r = mcp.call("render_range", json!({ "project": P, "revision": revision, "output": format!("r{revision}.mkv"), "frame_hashes": true }));
        assert_eq!((r["first_frame"].as_i64(), r["end_frame"].as_i64()), (Some(0), Some(FRAMES)));
        hashes.push(r["frame_hashes"].as_array().unwrap().iter().map(|h| h.as_str().unwrap().to_string()).collect());
        renders.push(r);
    }
    let (motion, lab, bare) = (&hashes[0], &hashes[1], &hashes[2]);
    assert_eq!(renders[0]["audio_sha256"], renders[1]["audio_sha256"], "a change of wording leaves the sound alone");
    for k in 0..FRAMES as usize {
        let on = (FIRST..END).contains(&(k as i64));
        if !on {
            assert_eq!(motion[k], lab[k], "frame {k}: the headline is off screen");
        }
    }
    for h in [motion, lab] {
        let moving: std::collections::BTreeSet<&String> = h[FIRST as usize..END as usize].iter().collect();
        assert_eq!(moving.len(), (END - FIRST) as usize, "every frame of the motion is its own picture");
    }
    // The first frame of the span: every letter is still fully transparent, but it is in the scene.
    assert_eq!(motion[FIRST as usize], lab[FIRST as usize]);
    assert_ne!(motion[FIRST as usize + 4], lab[FIRST as usize + 4]);
    assert_ne!(motion[60], lab[60]);

    // Seeks, in a fixed shuffled order and alternating between revisions.
    let mut wanted = vec![0, FIRST - 1, FIRST, FIRST + 1, 20, 29, 47, 64, 80, 95, END - 1, END, FRAMES - 1];
    wanted.extend(shuffled((0..FRAMES).collect(), 20261220).into_iter().filter(|k| !wanted.contains(k)).take(11).collect::<Vec<_>>());
    let order = shuffled(wanted, 7);
    for (step, &k) in order.iter().enumerate() {
        for revision in if step % 2 == 0 { [1, 2] } else { [2, 1] } {
            let still = mcp.call("render_png", json!({ "project": P, "revision": revision, "frame": k, "output": format!("seek-{revision}-{k}.png") }));
            assert_eq!(still["pixels_sha256"], hashes[revision - 1][k as usize], "revision {revision} frame {k}: a seek gave a different picture from playback");
            assert_eq!(still["frame"], k);
        }
    }
    // The same frame twice in a row, and a part of the range on its own.
    for _ in 0..2 {
        assert_eq!(mcp.call("render_png", json!({ "project": P, "revision": 2, "frame": 70, "output": "again.png", "overwrite": true }))["pixels_sha256"], lab[70]);
    }
    let part = mcp.call("render_range", json!({ "project": P, "revision": 2, "output": "part.mkv", "start": fr(50), "end": fr(75), "frame_hashes": true }));
    assert_eq!(part["frame_hashes"].as_array().unwrap().iter().map(|h| h.as_str().unwrap()).collect::<Vec<_>>(), lab[50..75].iter().map(String::as_str).collect::<Vec<_>>());
    mcp.refused("render_png", json!({ "project": P, "revision": 2, "frame": FRAMES, "output": "past.png" }), "invalid_request");
    mcp.refused("render_png", json!({ "project": P, "revision": 2, "frame": -1, "output": "before.png" }), "invalid_request");

    // The camera goes through the O. From some frame on, the O's outline box
    // holds the whole canvas, the headline leaves no ink, and the frame is
    // pixel for pixel the frame without a headline.
    for revision in [1usize, 2] {
        let mut through = None;
        for k in 70..END {
            let at = mcp.call("layer_inspect", json!({ "project": P, "layer": "title", "revision": revision, "frame": k }));
            let m = &at["motion"];
            let target = &m["clusters"][m["camera_target"].as_u64().unwrap() as usize];
            assert_eq!((target["text"].as_str(), target["start"].as_u64()), (Some("O"), Some(1)), "the camera stays on the first O");
            let outline: Rect = serde_json::from_value(target["outline_bounds"].clone()).unwrap();
            let inside = at["ink_pixels"] == 0 && holds_canvas(outline);
            assert_eq!(inside, hashes[revision - 1][k as usize] == bare[k as usize], "revision {revision} frame {k}: pixels and inspection disagree about being inside the O");
            if inside {
                through.get_or_insert(k);
            } else {
                assert!(through.is_none(), "revision {revision}: ink came back at frame {k}");
                assert!(at["ink_pixels"].as_u64().unwrap() > 0);
            }
        }
        let through = through.unwrap_or_else(|| panic!("revision {revision}: the camera never got through the O"));
        assert!((85..END - 1).contains(&through), "revision {revision}: through at {through}");
    }

    let replay = mcp.call("project_replay", json!({ "project": P }));
    assert_eq!(replay["revisions_verified"], 4, "the empty project and three edits");
    mcp.stop();

    // A new process: the same bytes for the whole render, the same frames for seeks in reverse order.
    let mut mcp = Mcp::start(root.path());
    for &k in order.iter().rev().take(8) {
        assert_eq!(mcp.call("render_png", json!({ "project": P, "revision": 1, "frame": k, "output": format!("restart-{k}.png") }))["pixels_sha256"], motion[k as usize]);
    }
    let again = mcp.call("render_range", json!({ "project": P, "revision": 2, "output": "r2-again.mkv", "frame_hashes": true }));
    assert_eq!(again["frames_sha256"], renders[1]["frames_sha256"]);
    assert_eq!(again["file_sha256"], renders[1]["file_sha256"], "same revision, same bytes after a restart");
    mcp.stop();
}

// ------------------------------------------------------------------ values and geometry

fn at(ws: &mut Workspace, layer: &str, revision: i64, frame: i64) -> Inspection {
    ws.layer_inspect_at(P, layer, Some(revision), frame).unwrap()
}

/// Every channel of every letter of both headlines, at every frame of the
/// span, is what the authored tracks say, and the letters are where depth,
/// squash, tracking and the camera put them.
#[test]
fn every_letter_follows_the_authored_tracks() {
    let root = Root::new("values");
    let mut ws = studio(&root);
    for (revision, word) in [(1, "MOTION"), (2, "MOTIONLAB")] {
        let n = word.chars().count();
        // Local frame 39: every letter has landed, nothing else has started. The resting line.
        let rest = at(&mut ws, "title", revision, FIRST + 39).motion.unwrap();
        let rest_boxes: Vec<Rect> = rest.clusters.iter().map(|c| c.outline_bounds.unwrap()).collect();
        assert_eq!(rest.clusters.iter().map(|c| c.text.as_str()).collect::<String>(), word);
        let plain = ws.layer_inspect(P, "title", Some(revision)).unwrap();
        assert!(plain.motion.is_none(), "without a frame an inspection is the layer at rest");
        let line = plain.outline_bounds.unwrap();
        close(rest_boxes[0].x0, line.x0, 1e-9, "rest line left");
        close(rest_boxes[n - 1].x1, line.x1, 1e-9, "rest line right");
        close((line.x0 + line.x1) / 2.0, 240.0, 2.0, "the line is centred");

        let mut fingerprints = Vec::new();
        for frame in FIRST..END {
            let seen = at(&mut ws, "title", revision, frame);
            let m = seen.motion.clone().unwrap();
            let local = (frame - FIRST) as f64;
            assert_eq!((m.frame, m.first_frame, m.end_frame, m.visible), (frame, FIRST, Some(END), true));
            close(m.local_frame, local, 1e-12, "local frame");
            let (tracking, camera) = (value(TRACKING, local, 0), value(CAMERA, local, 0));
            close(m.tracking_px.unwrap(), tracking, 1e-9, "tracking");
            close(m.camera_scale.unwrap(), camera, 1e-9, "camera scale");
            assert_eq!(m.camera_target, Some(1));
            assert_eq!(m.clusters.len(), n);
            fingerprints.push(m.fingerprint.clone());

            // The camera scales about the centre of the O's resting ink, tracking included.
            let centre_x = (rest_boxes[1].x0 + rest_boxes[1].x1) / 2.0 + tracking * (1.0 - (n as f64 - 1.0) / 2.0);
            let centre = (centre_x, (rest_boxes[1].y0 + rest_boxes[1].y1) / 2.0);
            let got = m.camera_centre.unwrap();
            close(got[0], centre.0, 1e-6, "camera centre x");
            close(got[1], centre.1, 1e-6, "camera centre y");

            for (i, c) in m.clusters.iter().enumerate() {
                let what = format!("{word} frame {frame} letter {i}");
                let (depth, opacity, squash) = (value(DEPTH, local, i), value(OPACITY, local, i).clamp(0.0, 1.0), value(SQUASH, local, i));
                close(c.depth, depth, 1e-9, &format!("{what} depth"));
                close(c.opacity, opacity, 1e-12, &format!("{what} opacity"));
                close(c.squash, squash, 1e-12, &format!("{what} squash"));
                close(c.perspective, FOCAL / (FOCAL + depth), 1e-12, &format!("{what} perspective"));
                assert_eq!((c.start, c.end), (i as u32, i as u32 + 1));

                // Tracking spreads a centred line evenly about its middle; squash is about the
                // baseline; depth pulls toward the vanishing point; the camera scales about the O.
                let shift = tracking * (i as f64 - (n as f64 - 1.0) / 2.0);
                let tracked = Rect { x0: rest_boxes[i].x0 + shift, x1: rest_boxes[i].x1 + shift, ..rest_boxes[i] };
                let squashed = scaled(tracked, 1.0, squash, (0.0, BASELINE));
                let projected = scaled(squashed, c.perspective, c.perspective, VANISH);
                let want = scaled(projected, camera, camera, centre);
                close_rect(c.outline_bounds.unwrap(), want, 1e-6 * camera.max(1.0), &what);
            }
            if camera == 1.0 {
                assert!(!seen.clipped, "{word} frame {frame}: the line fits the canvas until the camera moves");
            }
        }
        // Equal values give equal fingerprints: the line rests over local frames 38 and 39 and
        // after the camera's last frame, and is different on every frame while anything moves.
        assert_eq!(fingerprints[38], fingerprints[39], "{word}: at rest");
        assert_eq!(fingerprints[88], fingerprints[95], "{word}: after the camera");
        for moving in [0..20, 40..88] {
            let distinct: std::collections::BTreeSet<&String> = fingerprints[moving.clone()].iter().collect();
            assert_eq!(distinct.len(), moving.len(), "{word}: every moving frame evaluates to its own values");
        }

        // Off screen the values are still given, and the layer leaves no ink.
        for frame in [0, FIRST - 1, END, FRAMES - 1] {
            let seen = at(&mut ws, "title", revision, frame);
            assert!(!seen.motion.unwrap().visible);
            assert_eq!((seen.ink_pixels, seen.ink_bounds), (0, None), "frame {frame}");
        }
        // Ink is measured at full opacity, so it says where the letters are even on
        // the first frame, when every one of them is still fully transparent.
        let first = at(&mut ws, "title", revision, FIRST);
        assert!(first.ink_pixels > 0 && first.motion.unwrap().clusters.iter().all(|c| c.opacity == 0.0));
        let landed = at(&mut ws, "title", revision, FIRST + 39);
        assert!(landed.ink_pixels > 2000, "{}", landed.ink_pixels);
        let (ink, outline) = (landed.ink_bounds.unwrap(), landed.outline_bounds.unwrap());
        for (got, want) in [(ink.x0, outline.x0.floor()), (ink.y0, outline.y0.floor()), (ink.x1, outline.x1.ceil()), (ink.y1, outline.y1.ceil())] {
            assert!((f64::from(got) - want).abs() <= 1.0, "ink {ink:?} against outline {outline:?}");
        }
    }

    // The letters both headlines share move identically until tracking (which
    // spreads a longer line further) begins, but for where the line starts.
    let (a, b) = (at(&mut ws, "title", 1, FIRST + 10).motion.unwrap(), at(&mut ws, "title", 2, FIRST + 10).motion.unwrap());
    for (x, y) in a.clusters.iter().zip(&b.clusters) {
        assert_eq!((x.depth, x.opacity, x.squash, x.perspective, &x.text), (y.depth, y.opacity, y.squash, y.perspective, &y.text));
    }

    // Inspecting twice, and after other frames, gives the same bits.
    let once = at(&mut ws, "title", 2, 77);
    at(&mut ws, "title", 2, 12);
    assert_eq!(once, at(&mut ws, "title", 2, 77));
}

// ------------------------------------------------------------------ strokes

/// The rule is drawn by length: the inspection reports the trim, the ink
/// grows with it from the path's start, and a stroke at rest is whole.
#[test]
fn a_stroke_is_drawn_by_length() {
    let root = Root::new("stroke");
    let mut ws = studio(&root);
    let rest = ws.layer_inspect(P, "rule", Some(2)).unwrap();
    let path = &rest.paths[0];
    assert_eq!((path.id.as_str(), path.fill.as_str(), path.stroke.as_deref()), ("rule", "none", Some("#90eed1")));
    close(path.stroke_width.unwrap(), 3.0, 1e-12, "stroke width on the canvas");
    let length = path.length.unwrap();
    // The curve M380 710 Q960 670 1540 710 at a quarter size: a shallow arc a little longer than its 290 px chord.
    assert!(length > 290.0 && length < 291.5, "{length}");
    let whole = rest.ink_bounds.unwrap();
    assert!(whole.x0 <= 95 && whole.x1 >= 385 && whole.y0 >= 170 && whole.y1 <= 181, "{whole:?}");

    let mut last = 0;
    for frame in FIRST..END {
        let seen = at(&mut ws, "rule", 2, frame);
        let m = seen.motion.clone().unwrap();
        let fraction = value(TRIM, (frame - FIRST) as f64, 0).clamp(0.0, 1.0);
        assert_eq!(m.paths.len(), 1);
        close(m.paths[0].fraction, fraction, 1e-12, "trim");
        close(m.paths[0].length, length, 1e-9, "length");
        close(m.paths[0].drawn_length, fraction * length, 1e-9, "drawn length");
        if fraction == 0.0 {
            assert_eq!(seen.ink_pixels, 0, "frame {frame}: nothing is drawn yet");
        } else {
            let ink = seen.ink_bounds.unwrap();
            assert!(ink.x0 == whole.x0, "frame {frame}: the stroke grows from its start, {ink:?}");
            // The drawn end is where the trim puts it, give or take the curve's slack and a pixel of coverage.
            close(f64::from(ink.x1), 95.0 + fraction * 290.0, 2.5, &format!("frame {frame} drawn end"));
            assert!(seen.ink_pixels >= last, "frame {frame}: ink never shrinks while drawing");
        }
        if fraction == 1.0 {
            assert_eq!((seen.ink_bounds, seen.ink_pixels), (rest.ink_bounds, rest.ink_pixels), "frame {frame}: fully drawn is the stroke at rest");
        }
        last = seen.ink_pixels;
    }
    assert!(last > 800, "{last}");
    assert_eq!(at(&mut ws, "rule", 2, END).ink_pixels, 0, "off screen after its span");

    // The stroke's colour reaches the frame, and only once it is drawn there.
    let pixel = |ws: &mut Workspace, frame: i64, x: u32, y: u32| {
        let (canvas, rgb) = ws.render_frame_pixels(P, Some(3), frame).unwrap();
        let i = ((y * canvas.width + x) * 3) as usize;
        [rgb[i], rgb[i + 1], rgb[i + 2]]
    };
    assert_eq!(commit(&mut ws, &ops(json!([{ "op": "remove_layer", "id": "title" }]))), 3);
    let middle = (240, 173); // on the arc's crown: y = (710 + 670) / 2 / 4 = 172.5
    // Within two levels: the frame goes through the compositor's 8-bit blend.
    let mint = |p: [u8; 3]| p.iter().zip([0x90u8, 0xee, 0xd1]).all(|(a, b)| a.abs_diff(b) <= 2);
    assert!(mint(pixel(&mut ws, FIRST + 55, middle.0, middle.1)));
    assert!(!mint(pixel(&mut ws, FIRST + 35, middle.0, middle.1)), "a quarter drawn: the middle is still background");
    assert!(mint(pixel(&mut ws, FIRST + 35, 110, 177)), "{:?}", pixel(&mut ws, FIRST + 35, 110, 177));
}

// ------------------------------------------------------------------ edits, undo and limits

#[test]
fn motion_is_an_edit_like_any_other_and_its_limits_are_explicit() {
    let root = Root::new("edits");
    let mut ws = studio(&root);
    let frame = FIRST + 20;
    let before = ws.project_status(P, None).unwrap();
    let (_, moving) = ws.render_frame_pixels(P, None, frame).unwrap();

    // Taking the motion away puts the headline at rest on every frame; undo brings the motion back, bit for bit.
    assert_eq!(commit(&mut ws, &ops(json!([{ "op": "set_motion", "layer": "title", "motion": null }]))), 3);
    let (_, still) = ws.render_frame_pixels(P, None, frame).unwrap();
    assert_ne!(still, moving);
    assert!(at(&mut ws, "title", 3, frame).motion.is_none());
    let undone = ws.edit_undo(P, 3).unwrap();
    assert_eq!(ws.project_status(P, None).unwrap().state_hash, before.state_hash);
    assert_eq!(ws.render_frame_pixels(P, Some(undone.revision), frame).unwrap().1, moving);

    // A motion can be replaced: here the camera looks at the second O, found by text.
    let mut retarget = title_motion();
    retarget["camera"]["target"] = json!({ "text": "O", "nth": 1 });
    let r = commit(&mut ws, &ops(json!([{ "op": "set_motion", "layer": "title", "motion": retarget }])));
    let seen = at(&mut ws, "title", r, FIRST + 80).motion.unwrap();
    assert_eq!(seen.camera_target, Some(4));
    assert_eq!(seen.clusters[4].text, "O");
    ws.edit_undo(P, r).unwrap();

    // Changing the wording keeps the motion and the camera's letter.
    let r = commit(&mut ws, &ops(json!([{ "op": "edit_text", "id": "title", "start": 0, "end": 0, "text": "E" }])));
    let seen = at(&mut ws, "title", r, FIRST + 80).motion.unwrap();
    assert_eq!((seen.camera_target, seen.clusters[2].text.as_str(), seen.clusters.len()), (Some(2), "O", 10));
    ws.edit_undo(P, r).unwrap();
    assert_eq!(ws.project_status(P, None).unwrap().state_hash, before.state_hash);

    // Limits, each refused by name with nothing committed.
    let with = |change: &dyn Fn(&mut Value)| {
        let mut m = title_motion();
        change(&mut m);
        json!([{ "op": "set_motion", "layer": "title", "motion": m }])
    };
    refuse(&mut ws, with(&|m| m["camera"]["target"] = json!({ "range": "missing" })), "missing");
    refuse(&mut ws, with(&|m| m["camera"]["target"] = json!({ "text": "Z" })), "Z");
    refuse(&mut ws, with(&|m| m["camera"]["target"] = json!({ "cluster": 40 })), "40");
    refuse(&mut ws, with(&|m| m["camera"]["target"] = json!({ "range": "o", "cluster": 1 })), "one of");
    refuse(&mut ws, with(&|m| m["depth"]["base"] = json!(-300)), "depth");
    refuse(&mut ws, with(&|m| m["camera"]["scale"]["base"] = json!(-70)), "scale");
    refuse(&mut ws, with(&|m| m["projection"]["focal"] = json!(0)), "focal");
    refuse(&mut ws, with(&|m| m["trim"] = channel(TRIM)), "trim");
    refuse(&mut ws, with(&|m| m["duration"] = json!("-1")), "duration");
    refuse(&mut ws, with(&|m| m["squash"]["tracks"][0]["ease"] = json!({ "in": 0 })), "ease");
    refuse(&mut ws, json!([{ "op": "set_motion", "layer": "rule", "motion": title_motion() }]), "vector");
    refuse(&mut ws, json!([{ "op": "set_motion", "layer": "nobody", "motion": null }]), "nobody");
    // The camera's range cannot be removed or widened from under it.
    refuse(&mut ws, json!([{ "op": "remove_range", "layer": "title", "range": "o" }]), "o");
    refuse(&mut ws, json!([{ "op": "edit_text", "id": "title", "start": 1, "end": 2, "text": "" }]), "o");
    // An unknown field is a mistake, not something to ignore.
    assert!(serde_json::from_value::<Op>(json!({ "op": "set_motion", "layer": "title", "motion": { "rotate": { "base": 1 } } })).is_err());

    // A trim needs a stroke to draw: the public mark is filled only.
    let mark = ws.asset_import(P, "mark.svg", AssetKind::Svg).unwrap().hash;
    refuse(&mut ws, json!([{ "op": "add_vector", "id": "mark", "svg": mark, "x": 0, "y": 0, "scale": 1, "motion": rule_motion() }]), "stroke");

    // A still project has no time for a motion to live in.
    let font = ws.asset_import(P, FONT, AssetKind::Font).unwrap().hash;
    ws.project_create("still.toma", 320, 120).unwrap();
    let font_again = ws.asset_import("still.toma", FONT, AssetKind::Font).unwrap().hash;
    assert_eq!(font, font_again);
    let add = ops(json!([{ "op": "add_text", "id": "t", "text": "MOTION", "font": font, "size_px": 40, "x": 20, "y": 80, "motion": { "depth": { "base": 10 } } }]));
    let error = ws.edit_apply("still.toma", 0, &add, None, None).unwrap_err();
    assert_eq!(error.code, Code::InvalidOp);
    assert!(error.message.contains("timeline"), "{}", error.message);

    assert_eq!(ws.project_replay(P).unwrap().revisions_verified, ws.history_list(P).unwrap().len() as i64);
}
