//! End-to-end checks of the M1 story: a founder's dialogue under a muted
//! screen insert, then a second version with the insert six frames earlier.
//!
//! The MCP test talks to the real `tomada-mcp` binary over stdio. Expected
//! pictures and sound are worked out here, not by the engine: the test picks
//! each source frame with its own integer arithmetic and decodes the source
//! and the rendered files with FFmpeg directly. Needs `ffmpeg` and `ffprobe`.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};
use tomada::{Code, Op, Stream, Time, Workspace};

#[path = "../examples/make_media.rs"]
mod make_media;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
const W: usize = 320;
const H: usize = 180;
const FRAME: usize = W * H * 3;
/// The documented conversion from decoded video to RGB8.
const TO_RGB: &str = "scale=flags=accurate_rnd+full_chroma_int+bitexact,format=rgb24";

/// A fresh workspace root holding freshly generated synthetic media. Removed on drop.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-cut-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        make_media::generate(&dir);
        std::fs::copy(format!("{FIXTURES}/fonts/Inter-Bold.otf"), dir.join("Inter-Bold.otf")).unwrap();
        Root(dir.canonicalize().unwrap())
    }
    fn path(&self) -> &Path {
        &self.0
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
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
    calls: u32,
}

impl Mcp {
    fn start(root: &Path) -> Mcp {
        let mut child =
            Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).arg("--no-cache").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut mcp = Mcp { child, stdin, stdout, next_id: 1, calls: 0 };
        let init = mcp.request("initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "first-cut", "version": "0" } }));
        assert_eq!(init["result"]["serverInfo"]["contract"], tomada::CONTRACT_VERSION);
        mcp
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).expect("one JSON reply per line");
        assert_eq!(reply["id"], id);
        reply
    }
    fn call_raw(&mut self, tool: &str, args: Value) -> (Value, bool) {
        self.calls += 1;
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

/// Run FFmpeg on a file and return what it writes to stdout.
fn ffmpeg(input: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-noautorotate", "-i"]).arg(input).args(args).arg("-").output().expect("run ffmpeg");
    assert!(out.status.success(), "ffmpeg {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

/// Every frame of a file's video as RGB8, with no frame added or dropped.
fn frames_of(file: &Path, filter: &str) -> Vec<Vec<u8>> {
    let raw = ffmpeg(file, &["-map", "0:v:0", "-vf", filter, "-fps_mode", "passthrough", "-f", "rawvideo"]);
    assert_eq!(raw.len() % FRAME, 0);
    raw.chunks_exact(FRAME).map(<[u8]>::to_vec).collect()
}

/// A file's first audio stream as raw little-endian float samples.
fn audio_of(file: &Path) -> Vec<u8> {
    ffmpeg(file, &["-map", "0:a:0", "-f", "f32le"])
}

fn sha(bytes: &[u8]) -> String {
    tomada::state::sha256_hex(bytes)
}

fn ranges(v: &Value) -> Vec<[i64; 2]> {
    serde_json::from_value(v.clone()).unwrap()
}

fn clip<'a>(inspection: &'a Value, id: &str) -> &'a Value {
    inspection["clips"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("no clip {id} in {inspection}"))
}

/// The picture the cut must show at output frame `k` (30 fps) when the insert
/// starts at frame `insert`: the screen recording for 30 frames from its
/// 0.5 s in-point, the founder everywhere else. Derived from the fixtures'
/// frame rates alone.
fn expected<'a>(founder: &'a [Vec<u8>], screen: &'a [Vec<u8>], insert: i64, k: i64) -> &'a [u8] {
    if (insert..insert + 30).contains(&k) {
        // 60 fps source, 30 fps output: source frame 30 at the in-point, then every second frame.
        &screen[(30 + (k - insert) * 2) as usize]
    } else {
        // Source frame i is on screen from i * 1001 / 24000 s; output frame k is at k / 30 s.
        &founder[(k * 800).div_euclid(1001) as usize]
    }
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
fn first_cut_moves_the_insert_and_keeps_both_versions() {
    let root = Root::new("story");
    let founder_px = frames_of(&root.file("founder.mp4"), TO_RGB);
    let screen_px = frames_of(&root.file("screen.mp4"), TO_RGB);
    assert_eq!((founder_px.len(), screen_px.len()), (96, 180));
    let dialogue = audio_of(&root.file("founder.mp4"));
    let p = "cut.toma";

    // ---- Build the rough cut through MCP alone.
    let mut mcp = Mcp::start(root.path());
    let created = mcp.call("project_create", json!({ "project": p, "width": W, "height": H, "frame_rate": 30 }));
    assert_eq!(created["state"]["timeline"], json!({ "frame_rate": "30", "audio_rate": 48000, "clips": [] }));
    let founder = mcp.call("media_import", json!({ "project": p, "path": "founder.mp4" }));
    let screen = mcp.call("media_import", json!({ "project": p, "path": "screen.mp4" }));
    assert_eq!(founder["video"], json!({ "width": 320, "height": 180, "frames": 96, "frame_rate": "24000/1001", "codec": "h264", "start": "0", "end": "1001/250", "clear": false }));
    assert_eq!((&founder["audio"]["sample_rate"], &founder["audio"]["channels"]), (&json!(48000), &json!(2)));
    assert_eq!(founder["hash"], sha(&std::fs::read(root.file("founder.mp4")).unwrap()));
    assert_eq!(screen["video"]["frame_rate"], "60");
    assert_eq!(mcp.call("project_status", json!({ "project": p, "detail": "full" }))["embedded_bytes"], 0, "media is linked, not embedded");

    let rough = json!({ "project": p, "expected_revision": 0, "batch_id": "rough-cut", "label": "dialogue under a muted screen insert", "ops": [
        { "op": "add_clip", "id": "talk", "media": founder["hash"], "stream": "video", "start": 0, "duration": 4 },
        { "op": "add_clip", "id": "voice", "media": founder["hash"], "stream": "audio", "start": 0, "duration": 4 },
        { "op": "add_clip", "id": "insert", "media": screen["hash"], "stream": "video", "track": 1, "start": "3/2", "source_in": "1/2", "duration": 1 }
    ] });
    let v1 = mcp.call("edit_apply", rough.clone());
    assert_eq!((v1["revision"].as_i64(), v1["retried"].as_bool()), (Some(1), Some(false)));

    // Refused edits say why and commit nothing.
    let too_long = mcp.refused("edit_apply", json!({ "project": p, "expected_revision": 1, "ops": [
        { "op": "add_clip", "media": screen["hash"], "stream": "video", "track": 2, "start": 0, "source_in": "5/2", "duration": 1 } ] }), "invalid_op");
    assert!(too_long["message"].as_str().unwrap().contains("ends at 3 s"), "{too_long}");
    for (op, why) in [
        (json!({ "op": "add_clip", "media": screen["hash"], "stream": "video", "track": 1, "start": 2, "duration": 1 }), "overlap"),
        (json!({ "op": "add_clip", "media": "0000", "stream": "video", "start": 9, "duration": 1 }), "media_import"),
        (json!({ "op": "move_clip", "id": "insert", "start": "-1/30" }), "before the start"),
        (json!({ "op": "move_clip", "id": "insert" }), "needs start or delta_frames"),
    ] {
        let e = mcp.refused("edit_apply", json!({ "project": p, "expected_revision": 1, "ops": [op] }), "invalid_op");
        assert!(e["message"].as_str().unwrap().contains(why), "{e}");
    }
    mcp.refused("edit_apply", json!({ "project": p, "expected_revision": 1, "ops": [{ "op": "move_clip", "id": "insert", "start": 1.5 }] }), "invalid_request");

    // ---- The second version: branch from the rough cut, move the insert six frames earlier.
    let branch = mcp.call("branch_create", json!({ "project": p, "name": "earlier", "revision": 1 }));
    assert_eq!((branch["tip"].as_i64(), branch["origin"].as_i64()), (Some(1), Some(1)));
    let nudge = json!({ "project": p, "branch": "earlier", "expected_revision": 1, "batch_id": "insert-6-earlier", "label": "show the product sooner",
        "ops": [{ "op": "move_clip", "id": "insert", "delta_frames": -6 }] });
    let v2 = mcp.call("edit_apply", nudge.clone());
    assert_eq!((v2["revision"].as_i64(), v2["parent"].as_i64(), v2["retried"].as_bool()), (Some(2), Some(1), Some(false)));
    assert_eq!(v2["ops"], json!([{ "op": "move_clip", "id": "insert", "start": "13/10" }]), "stored resolved: 3/2 s minus 6/30 s");

    // A retried request applies once, whatever happened in between.
    let again = mcp.call("edit_apply", nudge.clone());
    assert_eq!((again["revision"].as_i64(), again["retried"].as_bool(), &again["state_hash"]), (Some(2), Some(true), &v2["state_hash"]));
    assert_eq!(mcp.call("edit_apply", rough.clone())["revision"], 1, "the first batch still answers with revision 1");
    assert_eq!(mcp.call("branch_create", json!({ "project": p, "name": "earlier", "revision": 1 }))["tip"], 2, "repeating branch_create is harmless");
    let mut different = nudge.clone();
    different["ops"][0]["delta_frames"] = json!(-7);
    mcp.refused("edit_apply", different, "batch_conflict");
    let stale = mcp.refused("edit_apply", json!({ "project": p, "branch": "earlier", "expected_revision": 1, "ops": [{ "op": "remove_clip", "id": "insert" }] }), "stale_revision");
    assert_eq!(stale["head_revision"], 2);
    mcp.refused("edit_apply", json!({ "project": p, "branch": "nope", "expected_revision": 1, "ops": [{ "op": "remove_clip", "id": "insert" }] }), "not_found");
    mcp.refused("branch_create", json!({ "project": p, "name": "earlier", "revision": 0 }), "invalid_request");
    let status = mcp.call("project_status", json!({ "project": p, "detail": "full" }));
    assert_eq!((status["head_revision"].as_i64(), status["revision"].as_i64()), (Some(1), Some(1)), "main did not move");
    assert_eq!(status["state_hash"], v1["state_hash"]);
    let tips: Vec<(&str, i64)> = status["branches"].as_array().unwrap().iter().map(|b| (b["name"].as_str().unwrap(), b["tip"].as_i64().unwrap())).collect();
    assert_eq!(tips, [("main", 1), ("earlier", 2)]);
    assert_eq!(mcp.call("history_list", json!({ "project": p }))["revisions"].as_array().unwrap().len(), 3, "retries added nothing");

    // ---- Exact boundaries, read without rendering.
    let (i1, i2) = (mcp.call("timeline_inspect", json!({ "project": p, "revision": 1 })), mcp.call("timeline_inspect", json!({ "project": p, "revision": 2 })));
    assert_eq!((i1["frames"].as_i64(), i1["samples"].as_i64(), &i1["duration"]), (Some(120), Some(192_000), &json!("4")));
    let (before, after) = (clip(&i1, "insert"), clip(&i2, "insert"));
    assert_eq!((before["first"].as_i64(), before["end_index"].as_i64()), (Some(45), Some(75)));
    assert_eq!((after["first"].as_i64(), after["end_index"].as_i64()), (Some(39), Some(69)), "both boundaries moved by exactly six frames");
    assert_eq!((&before["start"], &after["start"], &after["end"]), (&json!("3/2"), &json!("13/10"), &json!("23/10")));
    for key in ["source_in", "duration", "media", "track"] {
        assert_eq!(before[key], after[key], "{key} is unchanged by the move");
    }
    assert_eq!((&after["source_in"], &after["duration"], &after["on_grid"]), (&json!("1/2"), &json!("1"), &json!(true)));
    for id in ["talk", "voice"] {
        assert_eq!(clip(&i1, id), clip(&i2, id), "{id} is untouched");
    }
    let spans = |i: &Value| -> Vec<(i64, i64, String, i64, i64)> {
        let get = |s: &Value, k: &str| s[k].as_i64().unwrap();
        i["video"].as_array().unwrap().iter().map(|s| (get(s, "first_frame"), get(s, "end_frame"), s["clip"].as_str().unwrap().to_string(), get(s, "source_first_frame"), get(s, "source_last_frame"))).collect()
    };
    assert_eq!(spans(&i1), [(0, 45, "talk".into(), 0, 35), (45, 75, "insert".into(), 30, 88), (75, 120, "talk".into(), 59, 95)]);
    assert_eq!(spans(&i2), [(0, 39, "talk".into(), 0, 30), (39, 69, "insert".into(), 30, 88), (69, 120, "talk".into(), 55, 95)], "same source frames, six frames sooner");
    assert_eq!(i2["audio"], json!([{ "first_sample": 0, "end_sample": 192_000, "clip": "voice", "media": founder["hash"], "source_first_sample": 0 }]));
    assert_eq!(i1["audio"], i2["audio"]);
    assert!(i2["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("24000/1001 fps media on a 30 fps timeline")));

    // ---- Render both versions losslessly and check the files themselves.
    let r1 = mcp.call("render_range", json!({ "project": p, "revision": 1, "output": "v1.mkv", "frame_hashes": true }));
    let r2 = mcp.call("render_range", json!({ "project": p, "revision": 2, "output": "v2.mkv", "frame_hashes": true }));
    let (out1, out2) = (frames_of(&root.file("v1.mkv"), "format=rgb24"), frames_of(&root.file("v2.mkv"), "format=rgb24"));
    assert_eq!((out1.len(), out2.len()), (120, 120));
    for (render, frames) in [(&r1, &out1), (&r2, &out2)] {
        assert_eq!((render["first_frame"].as_i64(), render["end_frame"].as_i64(), render["lossless"].as_bool()), (Some(0), Some(120), Some(true)));
        assert_eq!(render["frames_sha256"], sha(&frames.concat()), "the file decodes to the frames the engine hashed");
        let each: Vec<String> = serde_json::from_value(render["frame_hashes"].clone()).unwrap();
        assert_eq!(each, frames.iter().map(|f| sha(f)).collect::<Vec<_>>());
        assert_eq!(render["file_sha256"], sha(&std::fs::read(render["path"].as_str().unwrap()).unwrap()));
    }
    // Every frame of both versions is the source frame this test chose independently.
    for k in 0..120i64 {
        assert!(out1[k as usize] == expected(&founder_px, &screen_px, 45, k), "version 1, frame {k}");
        assert!(out2[k as usize] == expected(&founder_px, &screen_px, 39, k), "version 2, frame {k}");
    }
    // Frames outside the union of the two insert ranges are untouched; every frame inside it changed.
    let changed: Vec<i64> = (0..120).filter(|k| out1[*k as usize] != out2[*k as usize]).collect();
    assert_eq!(changed, (39..75).collect::<Vec<i64>>());
    // The first and last insert frames show the same source frames in both versions.
    assert!(out1[45] == out2[39] && out1[74] == out2[68] && out1[45] == screen_px[30] && out1[74] == screen_px[88]);

    // Dialogue: sample-identical between the versions and to the source, and the insert's tone never leaks.
    let (a1, a2) = (audio_of(&root.file("v1.mkv")), audio_of(&root.file("v2.mkv")));
    assert_eq!(a1.len(), 192_000 * 2 * 4);
    assert!(a1 == a2, "both versions carry the same samples");
    assert!(a1 == dialogue[..a1.len()], "and they are the founder's samples, bit for bit");
    assert!(a1.chunks_exact(4).any(|s| f32::from_le_bytes([s[0], s[1], s[2], s[3]]).abs() > 0.2), "the dialogue is not silence");
    assert_eq!((r1["audio_sha256"].as_str().unwrap(), r2["audio_sha256"].as_str().unwrap()), (sha(&a1).as_str(), sha(&a1).as_str()));
    assert_ne!(r1["frames_sha256"], r2["frames_sha256"]);
    assert!(r1["adapter"].is_null(), "a straight cut at canvas size needs no compositing");

    // The engine's own comparison says the same in one call.
    let cmp = mcp.call("render_compare", json!({ "project": p, "a": 1, "b": 2 }));
    assert_eq!((ranges(&cmp["differing_frames"]), ranges(&cmp["affected_frames"]), ranges(&cmp["unexpected_frames"])), (vec![[39, 75]], vec![[39, 75]], vec![]));
    assert_eq!((cmp["audio_identical"].as_bool(), cmp["differing_samples"].as_i64(), cmp["end_sample"].as_i64()), (Some(true), Some(0), Some(192_000)));
    assert_eq!(cmp["a_audio_sha256"], r1["audio_sha256"]);

    // ---- A range preview with handles around the cut is the same frames and samples as the full render.
    let preview = mcp.call("render_range", json!({ "project": p, "revision": 2, "output": "v2-cut.mkv", "start": "31/30", "end": "71/30", "frame_hashes": true }));
    assert_eq!((preview["first_frame"].as_i64(), preview["end_frame"].as_i64()), (Some(31), Some(71)));
    assert_eq!((preview["first_sample"].as_i64(), preview["end_sample"].as_i64()), (Some(49_600), Some(113_600)));
    assert_eq!(frames_of(&root.file("v2-cut.mkv"), "format=rgb24"), out2[31..71]);
    assert!(audio_of(&root.file("v2-cut.mkv")) == a2[49_600 * 8..113_600 * 8]);
    assert_eq!(preview["frame_hashes"].as_array().unwrap()[..], r2["frame_hashes"].as_array().unwrap()[31..71]);
    // The viewing format plays the same range.
    let mp4 = mcp.call("render_range", json!({ "project": p, "revision": 2, "output": "v2-cut.mp4", "start": "31/30", "end": "71/30" }));
    assert_eq!((mp4["lossless"].as_bool(), &mp4["frames_sha256"]), (Some(false), &preview["frames_sha256"]));
    assert_eq!(frames_of(&root.file("v2-cut.mp4"), "format=rgb24").len(), 40);
    mcp.refused("render_range", json!({ "project": p, "output": "v2-cut.mkv" }), "unsafe_path");
    mcp.refused("render_range", json!({ "project": p, "output": "v2.mov" }), "invalid_request");
    mcp.refused("render_range", json!({ "project": p, "output": "../v2.mkv" }), "unsafe_path");
    mcp.refused("render_range", json!({ "project": p, "output": "none.mkv", "start": 9 }), "invalid_request");

    // ---- Hand the second version to another editor.
    let export = mcp.call("timeline_export", json!({ "project": p, "revision": 2, "output": "v2.otio" }));
    let otio: Value = serde_json::from_slice(&std::fs::read(export["path"].as_str().unwrap()).unwrap()).unwrap();
    assert_eq!((&otio["OTIO_SCHEMA"], &otio["tracks"]["OTIO_SCHEMA"]), (&json!("Timeline.1"), &json!("Stack.1")));
    let tracks = otio["tracks"]["children"].as_array().unwrap();
    assert_eq!(tracks.iter().map(|t| (t["name"].as_str().unwrap(), t["kind"].as_str().unwrap())).collect::<Vec<_>>(), [("V1", "Video"), ("V2", "Video"), ("A1", "Audio")]);
    let time = |v: &Value| (v["value"].as_f64().unwrap(), v["rate"].as_f64().unwrap());
    let (gap, moved) = (&tracks[1]["children"][0], &tracks[1]["children"][1]);
    assert_eq!((gap["OTIO_SCHEMA"].as_str(), time(&gap["source_range"]["duration"])), (Some("Gap.1"), (39.0, 30.0)));
    assert_eq!((moved["OTIO_SCHEMA"].as_str(), moved["name"].as_str()), (Some("Clip.1"), Some("insert")));
    assert_eq!((time(&moved["source_range"]["start_time"]), time(&moved["source_range"]["duration"])), ((15.0, 30.0), (30.0, 30.0)), "in at 0.5 s, 30 frames long");
    assert_eq!(moved["metadata"]["tomada"], json!({ "id": "insert", "media_sha256": screen["hash"], "start": "13/10", "source_in": "1/2", "duration": "1" }));
    assert_eq!((moved["media_reference"]["target_url"].as_str(), time(&moved["media_reference"]["available_range"]["duration"])), (Some("screen.mp4"), (180.0, 60.0)));
    assert_eq!(time(&tracks[0]["children"][0]["source_range"]["duration"]), (120.0, 30.0));
    assert_eq!(tracks[2]["children"][0]["media_reference"]["target_url"], "founder.mp4");
    assert!(root.file(moved["media_reference"]["target_url"].as_str().unwrap()).is_file(), "the link resolves beside the exported file");
    let report = &export["report"];
    let items = |list: &str| -> Vec<&str> { report[list].as_array().unwrap().iter().map(|n| n["item"].as_str().unwrap()).collect() };
    assert_eq!((items("survived"), items("approximated"), items("baked"), items("dropped")), (vec!["voice"], vec!["talk", "insert"], vec![], vec!["canvas"]));
    assert!(report["approximated"][0]["note"].as_str().unwrap().contains("24000/1001 fps on a 30 fps timeline"));
    assert!(!String::from_utf8(std::fs::read(root.file("v2.otio")).unwrap()).unwrap().contains(root.path().to_str().unwrap()), "no absolute path leaves the workspace by default");
    let linked = mcp.call("timeline_export", json!({ "project": p, "revision": 2, "output": "v2-abs.otio", "absolute_media_paths": true }));
    assert!(std::fs::read_to_string(linked["path"].as_str().unwrap()).unwrap().contains(&format!("file://{}/screen.mp4", root.path().display())));
    assert_eq!(mcp.call("project_status", json!({ "project": p, "detail": "full", "revision": 2 }))["state_hash"], v2["state_hash"], "export leaves the project alone");

    // ---- Missing or changed media is named exactly and never replaced.
    std::fs::rename(root.file("screen.mp4"), root.file("gone.mp4")).unwrap();
    let missing = mcp.refused("render_range", json!({ "project": p, "revision": 2, "output": "missing.mkv" }), "not_found");
    assert!(missing["message"].as_str().unwrap().contains(screen["hash"].as_str().unwrap()), "{missing}");
    std::fs::copy(root.file("small.mp4"), root.file("screen.mp4")).unwrap();
    let swapped = mcp.refused("render_range", json!({ "project": p, "revision": 2, "output": "missing.mkv" }), "not_found");
    assert!(swapped["message"].as_str().unwrap().contains("never used in its place"), "{swapped}");
    assert!(!root.file("missing.mkv").exists());
    let_go(root.path());
    // Importing the original from where it now lives relinks it by hash.
    std::fs::create_dir(root.file("moved")).unwrap();
    std::fs::rename(root.file("gone.mp4"), root.file("moved/screen-recording.mp4")).unwrap();
    let relinked = mcp.call("media_import", json!({ "project": p, "path": "moved/screen-recording.mp4" }));
    assert_eq!((&relinked["hash"], &relinked["path"]), (&screen["hash"], &json!("moved/screen-recording.mp4")));
    assert_eq!(mcp.call("render_range", json!({ "project": p, "revision": 2, "output": "relinked.mkv" }))["frames_sha256"], r2["frames_sha256"]);

    let status_before = mcp.call("project_status", json!({ "project": p, "detail": "full" }));
    eprintln!("first cut: {} tool calls before restart", mcp.calls);
    mcp.stop();

    // ---- Restart: a new server process finds both versions and renders the same bytes.
    let mut mcp = Mcp::start(root.path());
    assert_eq!(mcp.call("project_status", json!({ "project": p, "detail": "full" })), status_before);
    let replayed = mcp.call("project_replay", json!({ "project": p }));
    assert_eq!((replayed["revisions_verified"].as_i64(), replayed["head_revision"].as_i64()), (Some(3), Some(1)));
    assert_eq!(replayed["branches"], status_before["branches"]);
    for (revision, first) in [(1, &r1), (2, &r2)] {
        let again = mcp.call("render_range", json!({ "project": p, "revision": revision, "output": format!("restart-{revision}.mkv") }));
        for key in ["state_hash", "frames_sha256", "audio_sha256", "file_sha256"] {
            assert_eq!(again[key], first[key], "revision {revision}: {key} after restart");
        }
    }
    assert_eq!(mcp.call("edit_apply", nudge)["retried"], true, "the retry key survives a restart");
    mcp.stop();

    // ---- The same story through the SDK, in this process.
    let mut sdk = Workspace::without_cache(root.path()).unwrap();
    let replay = sdk.project_replay(p).unwrap();
    assert_eq!((replay.revisions_verified, replay.head_revision, replay.state_hash.as_str()), (3, 1, v1["state_hash"].as_str().unwrap()));
    for (revision, commit, render) in [(1, &v1, &r1), (2, &v2, &r2)] {
        let status = sdk.project_status(p, Some(revision)).unwrap();
        assert_eq!(status.state_hash, commit["state_hash"].as_str().unwrap());
        let again = sdk.render_range(p, &format!("sdk-{revision}.mkv"), Some(revision), None, None, false, false).unwrap();
        assert_eq!((again.frames_sha256.as_str(), again.audio_sha256.as_str()), (render["frames_sha256"].as_str().unwrap(), render["audio_sha256"].as_str().unwrap()));
        assert_eq!(serde_json::to_value(sdk.timeline_inspect(p, Some(revision), None, None).unwrap()).unwrap(), if revision == 1 { i1.clone() } else { i2.clone() });
    }
    assert_eq!(serde_json::to_value(sdk.render_compare(p, 1, 2, None, None).unwrap()).unwrap(), cmp);

    // Replaying the stored operations into a new project gives the same states and the same output.
    let q = "replayed.toma";
    sdk.project_create_timeline(q, W as u32, H as u32, Time::int(30), None).unwrap();
    for media in ["founder.mp4", "moved/screen-recording.mp4"] {
        sdk.media_import(q, media).unwrap();
    }
    let history = sdk.history_list(p).unwrap();
    assert_eq!(sdk.edit_apply(q, 0, &history[1].ops, None, None).unwrap().state_hash, v1["state_hash"].as_str().unwrap());
    sdk.branch_create(q, "earlier", 1).unwrap();
    assert_eq!(sdk.edit_apply_on(q, "earlier", 1, &history[2].ops, None, None).unwrap().state_hash, v2["state_hash"].as_str().unwrap());
    assert_eq!(sdk.render_range(q, "replayed-2.mkv", Some(2), None, None, false, false).unwrap().file_sha256, r2["file_sha256"].as_str().unwrap());

    // Each version keeps living on its own line.
    let m = sdk.edit_apply(p, 1, &[Op::MoveClip { id: "insert".into(), start: None, delta_frames: Some(3), track: None, alone: false }], None, None).unwrap();
    assert_eq!((m.revision, m.parent), (3, 1));
    let u = sdk.edit_undo_on(p, "earlier", 2).unwrap();
    assert_eq!((u.revision, u.undone_revision, u.state_hash.as_str()), (4, 2, v1["state_hash"].as_str().unwrap()), "undo on a branch undoes that branch's edit");
    assert_eq!(sdk.edit_undo_on(p, "earlier", 4).unwrap().undone_revision, 1, "then the shared rough cut, on this branch only");
    assert_eq!(sdk.project_status(p, None).unwrap().state_hash, m.state_hash, "main is where its own edit left it");
    assert_eq!(sdk.project_status(p, Some(2)).unwrap().state_hash, v2["state_hash"].as_str().unwrap(), "the earlier version is still readable");
    assert_eq!(sdk.render_range(p, "sdk-2-again.mkv", Some(2), None, None, false, false).unwrap().file_sha256, r2["file_sha256"].as_str().unwrap());
    assert_eq!(sdk.project_replay(p).unwrap().revisions_verified, 6);
}

#[test]
fn titles_scaling_and_ntsc_timing_share_the_same_path() {
    let root = Root::new("mixed");
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    let p = "ntsc.toma";
    let t = |n, d| Time::new(n, d).unwrap();
    assert_eq!(ws.project_create_timeline(p, 320, 180, Time::int(500), None).unwrap_err().code, Code::InvalidRequest);
    ws.project_create_timeline(p, 320, 180, t(30000, 1001), None).unwrap();
    let founder = ws.media_import(p, "founder.mp4").unwrap().hash;
    let small = ws.media_import(p, "small.mp4").unwrap();
    assert!(small.audio.is_none());
    let font = ws.asset_import(p, "Inter-Bold.otf", tomada::AssetKind::Font).unwrap().hash;
    let add = |id: &str, media: &str, stream, track, start, source_in, duration| Op::AddClip { id: Some(id.into()), media: media.into(), stream, track: Some(track), start, source_in, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    assert_eq!(ws.edit_apply(p, 0, &[add("mute", &small.hash, Stream::Audio, 0, Time::ZERO, Time::ZERO, t(1, 2))], None, None).unwrap_err().code, Code::InvalidOp);
    // Clip times that sit between NTSC frames, a quarter-size insert and a gap at the head.
    ws.edit_apply(
        p,
        0,
        &[
            add("talk", &founder, Stream::Video, 0, t(1, 7), t(1, 3), Time::int(2)),
            add("voice", &founder, Stream::Audio, 0, t(1, 7), t(1, 3), Time::int(2)),
            add("small", &small.hash, Stream::Video, 1, Time::int(1), t(1, 5), t(1, 2)),
        ],
        None,
        None,
    )
    .unwrap();
    let seen = ws.timeline_inspect(p, None, None, None).unwrap();
    // 1/7 s is frame 4.28 at 29.97 fps, so the clip owns frames from 5; it ends at 15/7 s = frame 64.22, so 65 is free.
    assert_eq!((seen.frames, seen.samples), (65, 102_858));
    let spans: Vec<(i64, i64, Option<&str>)> = seen.video.iter().map(|s| (s.first_frame, s.end_frame, s.clip.as_deref())).collect();
    assert_eq!(spans, [(0, 5, None), (5, 30, Some("talk")), (30, 45, Some("small")), (45, 65, Some("talk"))]);
    assert_eq!((seen.audio[0].first_sample, seen.audio[0].source_first_sample), (6858, 6858 + 9142), "48000/7 rounds up; the source runs 16000 - 6857.14 samples ahead, rounded down");
    assert!(seen.warnings.iter().any(|w| w.contains("the picture is empty in frames 0 .. 5")) && seen.warnings.iter().any(|w| w.contains("between output frames")));

    let full = ws.render_range(p, "full.mkv", None, None, None, false, true).unwrap();
    assert!(full.adapter.is_some(), "the quarter-size insert goes through the compositor");
    let frames = frames_of(&root.file("full.mkv"), "format=rgb24");
    let sound = audio_of(&root.file("full.mkv"));
    assert_eq!((frames.len(), sound.len() / 8, full.end_sample), (65, 104_104, 104_104), "65 NTSC frames are exactly 104104 samples");
    assert!(frames[0].iter().all(|v| *v == 0), "a gap is black");
    let source = frames_of(&root.file("founder.mp4"), TO_RGB);
    // Frame k is at k * 1001 / 30000 s; the source is 1/3 s minus 1/7 s ahead; a source frame lasts 1001 / 24000 s.
    let pick = |k: i64| ((k * 1001 * 21 + 30000 * 4) * 24000).div_euclid(30000 * 21 * 1001) as usize;
    for k in (5..30).chain(45..65) {
        assert!(frames[k as usize] == source[pick(k)], "frame {k} shows source frame {}", pick(k));
    }
    let dialogue = audio_of(&root.file("founder.mp4"));
    assert!(sound[..6858 * 8].iter().all(|b| *b == 0) && sound[102_858 * 8..].iter().all(|b| *b == 0), "silence before and after the clip");
    assert!(sound[6858 * 8..102_858 * 8] == dialogue[16000 * 8..(16000 + 96_000) * 8], "a whole-sample copy from the in-point");

    // Any two ranges cut at a frame meet exactly, in picture and in sound.
    let (head, tail) = (ws.render_range(p, "head.mkv", None, None, Some(t(1001 * 37, 30000)), false, true).unwrap(), ws.render_range(p, "tail.mkv", None, Some(t(1001 * 37, 30000)), None, false, true).unwrap());
    assert_eq!((head.end_frame, tail.first_frame, head.end_sample, tail.first_sample), (37, 37, 59_260, 59_260));
    assert_eq!([head.frame_hashes.unwrap(), tail.frame_hashes.unwrap()].concat(), full.frame_hashes.clone().unwrap());
    assert!([audio_of(&root.file("head.mkv")), audio_of(&root.file("tail.mkv"))].concat() == sound);

    // A title over moving video on a branch: every frame changes, the sound does not, the original stays.
    ws.branch_create(p, "titled", 1).unwrap();
    let titled = ws
        .edit_apply_on(
            p,
            "titled",
            1,
            &[Op::AddTitle { id: Some("name".into()), index: None, text: "ADA".into(), font, size_px: 40.0, x: 20.0, y: 160.0, align: tomada::Align::Left, color: "#ffffff".into(), opacity: 1.0, tracking_px: 0.0 }],
            None,
            None,
        )
        .unwrap();
    let cmp = ws.render_compare(p, 1, titled.revision, None, None).unwrap();
    assert_eq!((cmp.differing_frames.clone(), cmp.unexpected_frames.len(), cmp.audio_identical), (vec![[0, 65]], 0, true));
    let ink = ws.layer_inspect(p, "name", Some(titled.revision)).unwrap().ink_bounds.unwrap();
    ws.render_range(p, "titled.mkv", Some(titled.revision), Some(t(1, 2)), Some(t(3, 5)), false, false).unwrap();
    let with_title = &frames_of(&root.file("titled.mkv"), "format=rgb24")[0];
    let plain = &frames[14];
    for (i, (a, b)) in with_title.chunks_exact(3).zip(plain.chunks_exact(3)).enumerate() {
        let (x, y) = ((i % W) as u32, (i / W) as u32);
        let inside = x >= ink.x0 && x < ink.x1 && y >= ink.y0 && y < ink.y1;
        assert!(inside || a == b, "pixel ({x}, {y}) outside the title's ink is the video frame, unchanged by compositing");
    }
    assert!(with_title != plain);
    let report = ws.timeline_export(p, "titled.otio", Some(titled.revision), false, false).unwrap().report;
    let dropped: Vec<&str> = report.dropped.iter().map(|n| n.item.as_str()).collect();
    assert_eq!(dropped, ["small", "name", "canvas"], "scaling, the title and the canvas size are reported, not lost quietly");
    assert_eq!(report.approximated.iter().map(|n| n.item.as_str()).collect::<Vec<_>>(), ["talk", "small", "voice"]);
    assert_eq!(ws.render_range(p, "again.mkv", Some(1), None, None, false, false).unwrap().file_sha256, full.file_sha256);
}

#[test]
fn an_m0_project_opens_as_the_main_branch() {
    // Rebuild the format 1 layout by hand: no branches, no media table.
    let root = Root::new("upgrade");
    let mut ws = Workspace::without_cache(root.path()).unwrap();
    let p = "old.toma";
    ws.project_create(p, 320, 200).unwrap();
    let font = ws.asset_import(p, "Inter-Bold.otf", tomada::AssetKind::Font).unwrap().hash;
    let title = Op::AddTitle { id: None, index: None, text: "A".into(), font, size_px: 64.0, x: 10.0, y: 80.0, align: tomada::Align::Left, color: "#ffffff".into(), opacity: 1.0, tracking_px: 0.0 };
    let a = ws.edit_apply(p, 0, std::slice::from_ref(&title), Some("first"), None).unwrap();
    let db = rusqlite::Connection::open(root.file(p)).unwrap();
    db.execute_batch("DROP TABLE branches; DROP TABLE media; PRAGMA user_version = 1;").unwrap();
    drop(db);

    let status = ws.project_status(p, None).unwrap();
    assert_eq!((status.head_revision, status.state_hash.as_str(), status.state.timeline.is_none()), (1, a.state_hash.as_str(), true));
    assert_eq!(status.branches.iter().map(|b| (b.name.as_str(), b.tip)).collect::<Vec<_>>(), [("main", 1)]);
    assert!(ws.edit_apply(p, 0, &[title], Some("first"), None).unwrap().retried, "an M0 retry key still matches");
    assert_eq!(ws.edit_undo(p, 1).unwrap().revision, 2);
    assert_eq!(ws.render_range(p, "x.mkv", None, None, None, false, false).unwrap_err().code, Code::InvalidRequest, "a stills project has no timeline to render");
    assert_eq!(ws.project_replay(p).unwrap().revisions_verified, 3);
}
