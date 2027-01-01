//! A graphics card that runs out of memory, is lost or refuses a texture
//! part-way through a call: the call fails with an error that says so,
//! nothing half-made is kept, and the next call works. Needs ffmpeg and a
//! graphics adapter.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tomada::render::GpuFault;
use tomada::{Code, Op, Stream, Time, Workspace};

const P: &str = "film.toma";
const FAULTS: [(GpuFault, Code); 4] = [(GpuFault::Memory, Code::GpuMemory), (GpuFault::Lost, Code::GpuLost), (GpuFault::Refused, Code::Render), (GpuFault::LostLate, Code::GpuLost)];

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-gpu-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = Command::new("ffmpeg")
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30:duration=2"])
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"])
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

/// Two seconds on a canvas of another size than the clip, so every frame is
/// composited; the second revision captions it. Returns both revisions.
fn build(ws: &mut Workspace) -> (i64, i64) {
    ws.project_create_timeline(P, 160, 90, Time::int(30), Some(48000)).unwrap();
    let media = ws.media_import(P, "clip.mp4").unwrap().hash;
    let clip = Op::AddClip { id: Some("one".into()), media, stream: Stream::Video, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(2), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    let a = ws.edit_apply(P, 0, &[clip], None, None).unwrap().revision;
    let cue: Op = serde_json::from_value(json!({ "op": "add_cue", "id": "c", "start": "0", "end": "2", "text": "Hello" })).unwrap();
    (a, ws.edit_apply(P, a, &[cue], None, None).unwrap().revision)
}

/// Everything in the root but the cache.
fn names(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n != ".tomada-cache").collect();
    out.sort();
    out
}

/// Waits until no part file is in `dir`: an encoder that isn't wanted any more has a moment to let go of its own.
fn let_go(dir: &std::path::Path) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::fs::read_dir(dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".tmp")) {
        assert!(std::time::Instant::now() < until, "a part file is left in {dir:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn a_fault_fails_the_call_keeps_nothing_and_the_next_call_works() {
    let good = Root::new("good");
    let mut plain = Workspace::without_cache(&good.0).unwrap();
    let (_, head) = build(&mut plain);
    let whole = plain.render_range(P, "good.mkv", Some(head), None, None, false, true).unwrap();
    let (_, preview) = plain.render_frame_pixels(P, Some(head), 5).unwrap();

    for (fault, code) in FAULTS {
        let root = Root::new(&format!("{fault:?}"));
        let mut ws = Workspace::new(&root.0).unwrap();
        let (a, b) = build(&mut ws);
        let before = names(&root.0);

        // A preview: the frame that failed is not kept.
        ws.fail_gpu(0, fault);
        let e = ws.render_frame_png(P, "still.png", Some(b), 5, false).unwrap_err();
        assert_eq!(e.code, code, "{fault:?}: {}", e.message);
        if code == Code::GpuMemory {
            assert_eq!(e.message, "There isn't enough graphics memory. Close other apps that use the graphics card, then try again.");
        }
        assert_eq!(ws.cache_status().entries, 0, "{fault:?}");
        assert_eq!(names(&root.0), before);
        assert_eq!(ws.render_frame_pixels(P, Some(b), 5).unwrap().1, preview, "{fault:?}: the next preview is right");
        ws.cache_clear();

        if fault == GpuFault::Memory {
            // Two frames at once were too much for the card: from there on they are drawn one at a time.
            ws.fail_gpu(10, fault);
            let made = ws.render_range(P, "out.mkv", Some(b), None, None, false, true).unwrap();
            assert_eq!((&made.frames_sha256, &made.frame_hashes), (&whole.frames_sha256, &whole.frame_hashes));
            assert_eq!((made.reuse.reused, ws.cache_status().entries), (0, 60), "each was drawn for this file, and kept");
            ws.fail_gpu(70, fault);
            assert!(!ws.render_compare_clean(P, a, b, None, None).unwrap().differing_frames.is_empty());
            continue;
        }

        // An export that fails after ten frames: no file, and only frames fetched before it are kept.
        ws.fail_gpu(10, fault);
        assert_eq!(ws.render_range(P, "out.mkv", Some(b), None, None, false, false).unwrap_err().code, code);
        let_go(&root.0);
        assert_eq!(names(&root.0), before, "{fault:?}: no file, whole or partial");
        // The tenth was still on the card when the eleventh failed: it is not trusted.
        assert_eq!(ws.cache_status().entries, 9, "{fault:?}");
        let again = ws.render_range(P, "out.mkv", Some(b), None, None, false, true).unwrap();
        assert_eq!((&again.frames_sha256, &again.frame_hashes), (&whole.frames_sha256, &whole.frame_hashes), "{fault:?}: what was kept before the fault is right too");
        ws.cache_clear();

        // The first frame fails while it is drawn, and the next is begun: neither is kept.
        ws.fail_gpu(0, fault);
        assert_eq!(ws.render_range(P, "none.mkv", Some(b), None, None, false, false).unwrap_err().code, code);
        assert_eq!(ws.cache_status().entries, 0, "{fault:?}");
        assert!(ws.render_verify(P, Some(b), None, None).unwrap().identical);
        ws.cache_clear();

        // A comparison that fails while it draws its second revision.
        ws.fail_gpu(70, fault);
        assert_eq!(ws.render_compare_clean(P, a, b, None, None).unwrap_err().code, code);
        assert_eq!(ws.cache_status().entries, 0);
        assert!(!ws.render_compare(P, a, b, None, None).unwrap().differing_frames.is_empty());
        assert!(ws.render_verify(P, Some(b), None, None).unwrap().identical);
    }
}

/// A computer that slept while it waited for a frame has waited too long to believe the card. That
/// frame is drawn once more, and an export goes on as if nothing had been.
#[test]
fn a_frame_that_was_waited_for_too_long_is_drawn_once_more() {
    let root = Root::new("slept");
    let mut ws = Workspace::new(&root.0).unwrap();
    let (_, b) = build(&mut ws);
    let whole = ws.render_range(P, "whole.mkv", Some(b), None, None, true, true).unwrap();
    for frames in [0, 10, 11] {
        ws.cache_clear();
        ws.fail_gpu(frames, GpuFault::Late);
        let film = ws.render_range(P, "slept.mkv", Some(b), None, None, false, true).unwrap_or_else(|e| panic!("after {frames} frames: {e}"));
        assert_eq!((&film.frames_sha256, &film.frame_hashes), (&whole.frames_sha256, &whole.frame_hashes), "after {frames} frames");
        assert!(ws.render_verify(P, Some(b), None, None).unwrap().identical, "what is kept is right too");
        std::fs::remove_file(root.0.join("slept.mkv")).unwrap();
    }
    // One that is never done fails: after one more try, and nothing of it is kept.
    ws.cache_clear();
    let before = names(&root.0);
    ws.fail_gpu(10, GpuFault::NeverDone);
    let e = ws.render_range(P, "never.mkv", Some(b), None, None, false, false).unwrap_err();
    assert!(e.code == Code::Render && e.message.starts_with(tomada::render::NOT_DONE), "{e}");
    let_go(&root.0);
    assert_eq!(names(&root.0), before);
    ws.fail_gpu(0, GpuFault::Late);
    assert!(ws.render_verify(P, Some(b), None, None).unwrap().identical, "what was kept is right");
    // A single frame as well.
    let right = ws.render_frame_pixels_clean(P, Some(b), 5).unwrap().1;
    ws.fail_gpu(0, GpuFault::Late);
    assert!(ws.render_frame_pixels_clean(P, Some(b), 5).unwrap().1 == right);
}

#[test]
fn the_server_answers_with_the_error_and_stays_up() {
    let root = Root::new("server");
    build(&mut Workspace::without_cache(&root.0).unwrap());
    // Out of memory with two frames on the card it goes on with one, so the call works; the log tells.
    for (fault, code, frame) in [("memory@3", None, 4), ("lost@3", Some("gpu_lost"), 4), ("refused@3", Some("render"), 4), ("late@0", Some("gpu_lost"), 2)] {
        let mut server = Command::new(env!("CARGO_BIN_EXE_tomada-mcp"))
            .args(["--no-app", "--root"])
            .arg(&root.0)
            .env("TOMADA_TEST_GPU_FAULT", fault)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = server.stdin.take().unwrap();
        let mut stdout = BufReader::new(server.stdout.take().unwrap());
        let mut ask = |id: i64, method: &str, params: Value| -> Value {
            writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
            loop {
                let mut line = String::new();
                assert!(stdout.read_line(&mut line).unwrap() > 0, "{fault}: the server ended");
                let reply: Value = serde_json::from_str(&line).unwrap();
                if reply["id"] == id {
                    return reply["result"].clone();
                }
            }
        };
        ask(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "gpu", "version": "0" } }));
        let export = json!({ "name": "render_range", "arguments": { "project": P, "output": "o.mkv", "clean": true, "overwrite": true, "minutes": 0 } });
        let failed = ask(2, "tools/call", export.clone());
        assert_eq!((&failed["isError"], failed["structuredContent"]["error"]["code"].as_str()), (&json!(code.is_some()), code), "{fault}: {failed}");
        assert_eq!(root.0.join("o.mkv").exists(), code.is_none());
        let made = ask(3, "tools/call", export);
        assert_eq!(made["isError"], json!(false), "{fault}: {made}");
        std::fs::remove_file(root.0.join("o.mkv")).unwrap();
        drop(stdin);
        let out = server.wait_with_output().unwrap();
        let log = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{fault}");
        let line = log.lines().find(|l| l.contains("graphics failure on")).unwrap_or_else(|| panic!("{fault}: no line in {log}"));
        assert!(line.contains(&format!("frame {frame} of this renderer at 160x90")) && line.contains("textures and"), "{line}");
        assert!(line.contains("or the frame before it failed"), "{line}");
    }
}
