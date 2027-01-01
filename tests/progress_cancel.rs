//! Progress and cancel for long renders, and renders of a branch's tip.
//! A job is told how far a render has got and can stop it; over MCP that is
//! `_meta.progressToken` with `notifications/progress`, and
//! `notifications/cancelled`. A cancelled render leaves no file and the
//! server carries on. Needs ffmpeg for the media.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tomada::{Code, Job, MixOptions, Op, Stream, Time, Workspace};

const P: &str = "long.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-job-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30:duration=20", "-f", "lavfi", "-i", "sine=frequency=330:sample_rate=48000:duration=20"])
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
            .arg(dir.join("clip.mp4"))
            .status()
            .expect("run ffmpeg");
        assert!(status.success());
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Twenty seconds: the clip's picture, and its sound twice over on two tracks in pieces.
fn build(ws: &mut Workspace) -> i64 {
    ws.project_create_timeline(P, 320, 180, Time::int(30), Some(48000)).unwrap();
    let media = ws.media_import(P, "clip.mp4").unwrap().hash;
    let mut ops = vec![Op::AddClip { id: Some("picture".into()), media: media.clone(), stream: Stream::Video, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(20), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }];
    for n in 0..10i64 {
        ops.push(Op::AddClip { id: Some(format!("s{n}")), media: media.clone(), stream: Stream::Audio, track: Some((n % 2) as u32), start: Time::int(2 * n), source_in: Time::int(2 * n), duration: Time::int(2), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
    }
    ws.edit_apply(P, 0, &ops, None, None).unwrap().revision
}

/// Files left in the workspace root other than the media and the project.
fn leftovers(root: &Path) -> Vec<String> {
    std::fs::read_dir(root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with("clip.mp4") && !n.starts_with(P) && !n.starts_with('.')).collect()
}

/// The next export can start as soon as one is cancelled, though FFmpeg is still letting go of the file. Of the cancelled one
/// nothing is left a moment later, and it was never there as a film.
#[test]
fn an_export_right_after_a_cancelled_one_is_whole_and_nothing_is_left() {
    let root = Root::new("again");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    build(&mut ws);
    let end = Some(Time::int(3));
    for n in 0..3 {
        let job = Job::new();
        let (stop, drawn) = (job.clone(), Mutex::new(0));
        ws.set_job(job.on_progress(move |_, doing| {
            let mut drawn = drawn.lock().unwrap();
            *drawn += i32::from(doing == "drawing frames");
            if *drawn == 20 {
                stop.cancel();
            }
        }));
        assert_eq!(ws.render_range(P, "film.mp4", None, Some(Time::ZERO), end, false, false).unwrap_err().code, Code::Cancelled, "{n}");
        assert!(!root.0.join("film.mp4").exists(), "never there as a film");
    }
    ws.set_job(Job::new());
    ws.render_range(P, "film.mp4", None, Some(Time::ZERO), end, false, false).unwrap();
    let said = Command::new("ffprobe").args(["-v", "error", "-count_frames", "-select_streams", "v", "-show_entries", "stream=nb_read_frames", "-of", "csv=p=0"]).arg(root.0.join("film.mp4")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&said.stdout).trim().trim_end_matches(','), "90");
    let parts = || std::fs::read_dir(&root.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".tmp")).collect::<Vec<_>>();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !parts().is_empty() {
        assert!(std::time::Instant::now() < until, "left: {:?}", parts());
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn a_job_follows_and_stops_a_render() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    build(&mut ws);

    // Progress: from 0 towards 1, never back, with what is being done.
    let seen: Arc<Mutex<Vec<(f64, String)>>> = Arc::default();
    let into = seen.clone();
    ws.set_job(Job::new().on_progress(move |f, doing| into.lock().unwrap().push((f, doing.to_string()))));
    let whole = ws.render_range(P, "whole.mkv", None, Some(Time::ZERO), Some(Time::int(4)), false, false).unwrap();
    let seen = std::mem::take(&mut *seen.lock().unwrap());
    assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0), "never back");
    assert_eq!(seen.last().map(|s| (s.0, s.1.as_str())), Some((1.0, "done")));
    for stage in ["mixing sound", "drawing frames", "finishing the file"] {
        assert!(seen.iter().any(|s| s.1 == stage), "{stage} in {:?}", seen.iter().map(|s| &s.1).collect::<std::collections::BTreeSet<_>>());
    }
    assert!(seen.len() > 100, "a report per frame and clip: {}", seen.len());

    // Cancel from the progress itself: a third of the way through (drawing
    // frames), early in mixing sound, before the encoder finishes, and after
    // it finishes but before the file is published. No file, the cancelled code.
    for (output, at, stage) in [("cut.mkv", 0.3, "drawing frames"), ("cut.mp4", 0.02, "mixing sound"), ("end.mkv", 0.0, "finishing the file"), ("last.mkv", 0.0, "writing the file")] {
        let job = Job::new();
        let handle = job.clone();
        let reached: Arc<Mutex<Option<String>>> = Arc::default();
        let into = reached.clone();
        ws.set_job(job.on_progress(move |f, doing| {
            if f >= at && doing == stage {
                handle.cancel();
                into.lock().unwrap().get_or_insert_with(|| doing.to_string());
            }
        }));
        let e = ws.render_range(P, output, None, None, None, false, false).unwrap_err();
        assert_eq!(e.code, Code::Cancelled, "{e:?}");
        assert_eq!(reached.lock().unwrap().as_deref(), Some(stage), "cancelled while {stage}");
        assert!(!root.0.join(output).exists());
        assert_eq!(leftovers(&root.0), ["whole.mkv"], "nothing half-written is left");
    }
    // A mix is stopped between clips.
    let job = Job::new();
    let handle = job.clone();
    ws.set_job(job.on_progress(move |f, _| {
        if f >= 0.4 {
            handle.cancel()
        }
    }));
    assert_eq!(ws.render_audio(P, "cut.wav", &MixOptions::default()).unwrap_err().code, Code::Cancelled);
    assert!(!root.0.join("cut.wav").exists());

    // A fresh job and the workspace carries on, rendering the same bits as before.
    ws.set_job(Job::new());
    let again = ws.render_range(P, "again.mkv", None, Some(Time::ZERO), Some(Time::int(4)), false, false).unwrap();
    assert_eq!((again.frames_sha256, again.audio_sha256), (whole.frames_sha256, whole.audio_sha256));
}

struct Mcp {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    stdout: BufReader<std::process::ChildStdout>,
}

impl Mcp {
    fn start(root: &Path) -> Mcp {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).args(["--no-cache", "--no-app"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take(), BufReader::new(child.stdout.take().unwrap()));
        let mut mcp = Mcp { child, stdin, stdout };
        mcp.send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "app", "version": "0" } } }));
        assert_eq!(mcp.line()["id"], 0);
        mcp
    }
    fn send(&mut self, msg: Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
    }
    fn line(&mut self) -> Value {
        let mut line = String::new();
        assert!(self.stdout.read_line(&mut line).unwrap() > 0, "the server closed its output");
        serde_json::from_str(&line).unwrap()
    }
    fn call(&mut self, id: i64, tool: &str, args: Value, meta: Option<Value>) {
        let mut params = json!({ "name": tool, "arguments": args });
        if let Some(meta) = meta {
            params["_meta"] = meta;
        }
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params }));
    }
    /// Notifications until the reply to `id`, and the reply.
    fn until(&mut self, id: i64) -> (Vec<Value>, Value) {
        let mut notes = Vec::new();
        loop {
            let m = self.line();
            if m.get("id").is_none() {
                notes.push(m);
            } else {
                assert_eq!(m["id"], id, "{m}");
                return (notes, m);
            }
        }
    }
    fn stop(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn over_mcp_progress_comes_before_the_reply_and_a_cancel_stops_the_call() {
    let root = Root::new("mcp");
    let revision = build(&mut Workspace::without_cache(&root.0).unwrap());
    let mut mcp = Mcp::start(&root.0);

    // Progress with a token: rising, out of 100, the last at 100, all before the reply.
    mcp.call(1, "render_range", json!({ "project": P, "output": "a.mkv", "start": 0, "end": 6 }), Some(json!({ "progressToken": "export-1" })));
    let (notes, reply) = mcp.until(1);
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    let progress: Vec<f64> = notes.iter().filter(|n| n["method"] == "notifications/progress").map(|n| {
        assert_eq!((&n["params"]["progressToken"], &n["params"]["total"]), (&json!("export-1"), &json!(100)));
        n["params"]["progress"].as_f64().unwrap()
    }).collect();
    assert!(!progress.is_empty() && progress.windows(2).all(|w| w[0] < w[1]) && *progress.last().unwrap() == 100.0, "{progress:?}");
    // A verification ends at 100 too, never going back.
    mcp.call(11, "render_verify", json!({ "project": P, "start": 0, "end": 2 }), Some(json!({ "progressToken": "verify" })));
    let (notes, reply) = mcp.until(11);
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    let progress: Vec<f64> = notes.iter().map(|n| n["params"]["progress"].as_f64().unwrap()).collect();
    assert!(progress.windows(2).all(|w| w[0] < w[1]) && progress.last() == Some(&100.0), "{progress:?}");
    // Without a token, none.
    mcp.call(2, "render_audio", json!({ "project": P, "output": "a.wav" }), None);
    let (notes, reply) = mcp.until(2);
    assert!(notes.is_empty() && reply["result"]["isError"] == false, "{notes:?} {reply}");

    // Cancel while it runs: the reply is the error cancelled, and no file is left.
    mcp.call(3, "render_range", json!({ "project": P, "output": "b.mp4" }), Some(json!({ "progressToken": 3 })));
    // Wait until it is under way, then cancel.
    loop {
        let m = mcp.line();
        assert!(m.get("id").is_none(), "it finished before it could be cancelled: {m}");
        if m["method"] == "notifications/progress" && m["params"]["progress"].as_f64().unwrap() > 5.0 {
            break;
        }
    }
    mcp.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 3, "reason": "the user pressed cancel" } }));
    let (_, reply) = mcp.until(3);
    assert_eq!((reply["result"]["isError"].as_bool(), reply["result"]["structuredContent"]["error"]["code"].as_str()), (Some(true), Some("cancelled")), "{reply}");
    assert!(!root.0.join("b.mp4").exists());

    // A cancel before its call: answered without running; an edit is not made.
    mcp.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": "early" } }));
    mcp.send(json!({ "jsonrpc": "2.0", "id": "early", "method": "tools/call", "params": { "name": "edit_apply", "arguments": { "project": P, "expected_revision": revision, "ops": [{ "op": "set_master_gain", "gain_db": -3 }] } } }));
    let reply = mcp.line();
    assert_eq!((reply["id"].as_str(), reply["result"]["structuredContent"]["error"]["code"].as_str()), (Some("early"), Some("cancelled")), "{reply}");
    mcp.call(4, "project_status", json!({ "project": P }), None);
    let (_, status) = mcp.until(4);
    assert_eq!(status["result"]["structuredContent"]["head_revision"].as_i64(), Some(revision), "nothing was committed");

    // A branch's tip, read once.
    mcp.call(5, "branch_create", json!({ "project": P, "name": "quiet", "revision": revision }), None);
    mcp.until(5);
    mcp.call(6, "edit_apply", json!({ "project": P, "branch": "quiet", "expected_revision": revision, "ops": [{ "op": "set_master_gain", "gain_db": -12 }] }), None);
    let (_, made) = mcp.until(6);
    let quiet = made["result"]["structuredContent"]["revision"].as_i64().unwrap();
    mcp.call(7, "render_audio", json!({ "project": P, "output": "q.wav", "branch": "quiet", "end": 1, "overwrite": true }), None);
    let (_, by_branch) = mcp.until(7);
    mcp.call(8, "render_audio", json!({ "project": P, "output": "q.wav", "revision": quiet, "end": 1, "overwrite": true }), None);
    let (_, by_revision) = mcp.until(8);
    let (b, r) = (&by_branch["result"]["structuredContent"], &by_revision["result"]["structuredContent"]);
    assert_eq!((b["revision"].as_i64(), &b["audio_sha256"]), (Some(quiet), &r["audio_sha256"]), "{by_branch}");
    mcp.call(9, "render_range", json!({ "project": P, "output": "x.mkv", "branch": "main", "revision": quiet }), None);
    let (_, both) = mcp.until(9);
    // One of another branch.
    assert_eq!(both["result"]["structuredContent"]["error"]["code"], "invalid_request", "{both}");
    mcp.call(10, "render_range", json!({ "project": P, "output": "x.mkv", "branch": "nowhere", "end": 1 }), None);
    let (_, missing) = mcp.until(10);
    assert_eq!(missing["result"]["structuredContent"]["error"]["code"], "not_found", "{missing}");
    mcp.stop();
}
