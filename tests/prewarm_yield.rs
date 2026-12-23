//! A player's window never waits behind a prewarm on the same server. The
//! server answers one request at a time, so a render_pcm_window sent while
//! an audio_prewarm decodes used to wait for the whole prewarm: up to 30
//! seconds of every source. Now the prewarm works in chunks and gives way at
//! the next one when a window arrives, answering with how far it got.
//! Needs ffmpeg.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tomada::{Job, Op, Stream, Time, Workspace};

const P: &str = "play.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-yield-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        // Four minute-long AAC sources: deep windows start from a seek, and decoding is real work.
        for i in 0..4 {
            let status = Command::new("ffmpeg")
                .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &format!("sine=frequency={}:sample_rate=48000:duration=60", 220 + 110 * i)])
                .args(["-c:a", "aac", "-ac", "2"])
                .arg(root.0.join(format!("s{i}.m4a")))
                .status()
                .expect("run ffmpeg");
            assert!(status.success());
        }
        root
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Four tracks, one source each, for the whole minute.
fn build(ws: &mut Workspace) -> i64 {
    ws.project_create_timeline(P, 320, 180, Time::int(30), Some(48000)).unwrap();
    let mut ops = Vec::new();
    for i in 0..4u32 {
        let media = ws.media_import(P, &format!("s{i}.m4a")).unwrap().hash;
        ops.push(Op::AddClip { id: Some(format!("a{i}")), media, stream: Stream::Audio, track: Some(i), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(60), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None });
    }
    ws.edit_apply(P, 0, &ops, None, None).unwrap().revision
}

#[test]
fn a_prewarm_told_to_give_way_stops_after_one_chunk() {
    let root = Root::new("sdk");
    let mut ws = Workspace::new(&root.0).unwrap();
    let revision = build(&mut ws);
    let whole = ws.audio_prewarm(P, revision, 0, 3 * 48000, None).unwrap();
    assert!(!whole.yielded && whole.end_sample == 3 * 48000);
    assert_eq!((whole.sources.decoded, whole.sources.reused), (4, 0), "each clip counted once over every chunk");

    let job = Job::new();
    job.give_way();
    ws.set_job(job);
    let start = 20 * 48000;
    let part = ws.audio_prewarm(P, revision, start, 30 * 48000, None).unwrap();
    assert!(part.yielded, "{part:?}");
    assert!(part.end_sample > start && part.end_sample - start <= 1 << 16, "one chunk: {part:?}");
}

struct Mcp {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    stdout: BufReader<std::process::ChildStdout>,
}

impl Mcp {
    fn start(root: &Path) -> Mcp {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(root).arg("--no-app").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take(), BufReader::new(child.stdout.take().unwrap()));
        let mut mcp = Mcp { child, stdin, stdout };
        mcp.send(json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "player", "version": "0" } } }));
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
    fn call(&mut self, id: i64, tool: &str, args: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": args } }));
    }
    fn reply(&mut self, id: i64) -> Value {
        loop {
            let m = self.line();
            if m["id"] == id {
                assert_eq!(m["result"]["isError"], false, "{m}");
                return m["result"]["structuredContent"].clone();
            }
        }
    }
    fn stop(mut self) {
        drop(self.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn a_window_sent_during_a_prewarm_is_answered_after_one_chunk() {
    let root = Root::new("mcp");
    let revision = build(&mut Workspace::new(&root.0).unwrap());
    let mut mcp = Mcp::start(&root.0);
    let window = |start: i64| json!({ "project": P, "revision": revision, "start_sample": start, "n_samples": 24000 });

    // A window whose sound is already decoded: alone, it is quick.
    let played = 10 * 48000;
    mcp.call(1, "render_pcm_window", window(played));
    mcp.reply(1);
    let alone = Instant::now();
    mcp.call(2, "render_pcm_window", window(played));
    assert_eq!(mcp.reply(2)["sources"]["decoded"], 0);
    let alone = alone.elapsed();

    // A prewarm of 30 seconds of all four sources, from deep in them, and the same window right behind it.
    let ahead = 25 * 48000;
    mcp.call(3, "audio_prewarm", json!({ "project": P, "revision": revision, "start_sample": ahead, "n_samples": 30 * 48000 }));
    std::thread::sleep(Duration::from_millis(50));
    let sent = Instant::now();
    mcp.call(4, "render_pcm_window", window(played));
    let warmed = mcp.reply(3);
    let got = mcp.reply(4);
    let waited = sent.elapsed();
    assert_eq!(got["sources"]["decoded"], 0, "{got}");
    assert_eq!(warmed["yielded"], true, "the prewarm gave way: {warmed}");
    let reached = warmed["end_sample"].as_i64().unwrap();
    assert!(reached > ahead && reached < ahead + 30 * 48000, "{warmed}");
    eprintln!("window alone {alone:?}, behind a prewarm {waited:?}; the prewarm reached {:.2} s of 30", (reached - ahead) as f64 / 48000.0);
    assert!(waited < Duration::from_millis(2500), "a window waited {waited:?} behind a prewarm");

    // A window sent as a notification, with no id, is never run: it does not
    // make a later prewarm give way.
    mcp.send(json!({ "jsonrpc": "2.0", "method": "tools/call", "params": { "name": "render_pcm_window", "arguments": window(played) } }));
    // A prewarm with no window behind it does all its work.
    // Three seconds: more than two chunks, so a prewarm that gave way would stop short.
    mcp.call(5, "audio_prewarm", json!({ "project": P, "revision": revision, "start_sample": reached, "n_samples": 3 * 48000 }));
    let rest = mcp.reply(5);
    assert!(rest.get("yielded").is_none() && rest["end_sample"] == reached + 3 * 48000, "{rest}");
    mcp.stop();
}
