//! render_pcm_window: raw windows of a pinned revision's mix. Each window is
//! exactly the samples render_audio writes for its range, windows joined end
//! to end are the whole mix, and the samples travel once over MCP.
//! Needs ffmpeg for the sound files.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tomada::{audio, Code, MixOptions, Op, Stream, Time, Workspace};

const P: &str = "window.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-pcm-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (i, (tone, seconds)) in [(220, 1), (331, 1), (447, 3)].iter().enumerate() {
            let source = format!("aevalsrc=0.3*sin(2*PI*{tone}*t):s=48000:d={seconds}");
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", &source, "-c:a", "pcm_f32le", "-ac", "2"]).arg(dir.join(format!("{i}.wav"))).status().expect("run ffmpeg");
            assert!(status.success());
        }
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn decode(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("not base64: {c}"),
    };
    let mut out = Vec::new();
    for chunk in text.as_bytes().chunks(4) {
        assert_eq!(chunk.len(), 4, "padded");
        let pad = chunk.iter().filter(|c| **c == b'=').count();
        let n = chunk.iter().take(4 - pad).enumerate().fold(0u32, |n, (i, c)| n | (value(*c) as u32) << (18 - 6 * i));
        out.extend(&n.to_be_bytes()[1..4 - pad]);
    }
    out
}

/// A one-second project: tone 0 on track 0, tone 1 on track 1 from 1/3 s with a fade and a level.
fn build(ws: &mut Workspace) -> i64 {
    ws.project_create_timeline(P, 64, 36, Time::new(30000, 1001).unwrap(), Some(48000)).unwrap();
    let a = ws.media_import(P, "0.wav").unwrap().hash;
    let b = ws.media_import(P, "1.wav").unwrap().hash;
    let ops = [
        Op::AddClip { id: Some("a".into()), media: a, stream: Stream::Audio, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None },
        Op::AddClip { id: Some("b".into()), media: b, stream: Stream::Audio, track: Some(1), start: Time::new(1, 3).unwrap(), source_in: Time::ZERO, duration: Time::new(1, 2).unwrap(), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None },
        serde_json::from_value(json!({ "op": "set_fade", "clip": "b", "fade_in": "1/10", "fade_out": "1/7" })).unwrap(),
        Op::SetClipGain { clip: "b".into(), gain_db: -2.5 },
        Op::SetMasterGain { gain_db: -1.25 },
    ];
    ws.edit_apply(P, 0, &ops, None, None).unwrap().revision
}

fn wav(ws: &mut Workspace, revision: i64, first: i64, end: i64, tracks: Option<Vec<u32>>, master: Option<f64>) -> Vec<u8> {
    let made = ws.render_audio(P, "ref.wav", &MixOptions { revision: Some(revision), start: Some(Time::new(first, 48000).unwrap()), end: Some(Time::new(end, 48000).unwrap()), tracks, master_gain_db: master, overwrite: true, ..MixOptions::default() }).unwrap();
    assert_eq!((made.first_sample, made.end_sample), (first, end));
    std::fs::read(&made.path).unwrap()[audio::WAV_HEADER..].to_vec()
}

#[test]
fn windows_are_the_samples_render_audio_writes() {
    let root = Root::new("sdk");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let revision = build(&mut ws);
    for (tracks, master) in [(None, None), (Some(vec![1]), Some(-6.0)), (Some(vec![]), None)] {
        let whole = wav(&mut ws, revision, 0, 48000, tracks.clone(), master);
        let mut joined = Vec::new();
        // Windows that cut through the second clip and its fades, ending exactly at the end.
        let cuts = [0i64, 1, 15999, 16000, 16001, 20800, 27000, 40000, 47999, 48000];
        for pair in cuts.windows(2) {
            let w = ws.render_pcm_window(P, revision, pair[0], pair[1] - pair[0], tracks.as_deref(), master, false).unwrap();
            let bytes = decode(&w.pcm);
            assert_eq!((w.first_sample, w.end_sample, w.audio_rate, w.revision), (pair[0], pair[1], 48000, revision));
            assert_eq!(bytes.len() as i64, (pair[1] - pair[0]) * 8);
            assert_eq!(w.audio_sha256, tomada::state::sha256_hex(&bytes));
            assert_eq!(bytes, wav(&mut ws, revision, pair[0], pair[1], tracks.clone(), master), "window {pair:?} with {tracks:?}");
            joined.extend(bytes);
        }
        assert_eq!(joined, whole, "joined windows are the whole mix, {tracks:?}");
    }
    // A window that runs past the end is cut there.
    let w = ws.render_pcm_window(P, revision, 47000, 48000, None, None, false).unwrap();
    assert_eq!((w.first_sample, w.end_sample), (47000, 48000));
    // An earlier revision stays pinned while the head moves on.
    let head = ws.edit_apply(P, revision, &[Op::SetMasterGain { gain_db: -20.0 }], None, None).unwrap();
    let pinned = ws.render_pcm_window(P, revision, 0, 4800, None, None, false).unwrap();
    assert_eq!((pinned.revision, decode(&pinned.pcm)), (revision, wav(&mut ws, revision, 0, 4800, None, None)));
    assert_ne!(ws.render_pcm_window(P, head.revision, 0, 4800, None, None, false).unwrap().audio_sha256, pinned.audio_sha256);

    // Refused: an empty or oversized window, a start outside the timeline, a revision that is not there, a bad level.
    for (start, n, why) in [(0, 0, "no samples"), (0, 48001, "more than a second"), (-1, 10, "before the start"), (48000, 10, "at the end"), (i64::MAX, 1, "far past the end")] {
        let e = ws.render_pcm_window(P, revision, start, n, None, None, false).expect_err(why);
        assert_eq!(e.code, Code::InvalidRequest, "{why}: {e:?}");
    }
    assert!(ws.render_pcm_window(P, 99, 0, 10, None, None, false).is_err(), "unknown revision");
    assert_eq!(ws.render_pcm_window(P, revision, 0, 10, None, Some(40.0), false).unwrap_err().code, Code::InvalidRequest);
}

/// Over MCP the samples arrive once, in structuredContent; the text mirror leaves them out.
#[test]
fn over_mcp_the_samples_travel_once() {
    let root = Root::new("mcp");
    let revision = build(&mut Workspace::without_cache(&root.0).unwrap());
    let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(&root.0).args(["--no-cache", "--no-app"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |id: i64, method: &str, params: Value| -> Value {
        writeln!(stdin, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    ask(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "player", "version": "0" } }));
    let tools = ask(2, "tools/list", json!({}));
    assert!(tools["result"]["tools"].as_array().unwrap().iter().all(|t| t["name"] != "render_pcm_window"), "for apps: served by its name, and not shown to agents");
    let reply = ask(3, "tools/call", json!({ "name": "render_pcm_window", "arguments": { "project": P, "revision": revision, "start_sample": 100, "n_samples": 2400, "tracks": [0, 1] } }));
    let result = &reply["result"];
    assert_eq!(result["isError"], false, "{reply}");
    let body = &result["structuredContent"];
    let bytes = decode(body["pcm"].as_str().unwrap());
    assert_eq!((bytes.len(), body["audio_sha256"].as_str().unwrap()), (2400 * 8, tomada::state::sha256_hex(&bytes).as_str()));
    let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(text.get("pcm").is_none() && text["audio_sha256"] == body["audio_sha256"] && text["end_sample"] == 2500, "{text}");
    // revision is required.
    let refused = ask(4, "tools/call", json!({ "name": "render_pcm_window", "arguments": { "project": P, "start_sample": 0, "n_samples": 10 } }));
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    drop(stdin);
    assert!(child.wait().unwrap().success());
}

/// With decoded sound kept, a window is put together from cached pieces of
/// 65,536 source samples. The clip starts at source sample 0, so timeline
/// sample 65536 is the edge between the first two pieces. One window spans
/// the edge and is asked for first, so both pieces are decoded and stored in
/// that one call; then windows end one before the edge, at it and one after
/// it. Cold and then warm, each is exactly what render_audio writes from the
/// sources.
#[test]
fn cached_windows_join_across_decoded_pieces() {
    let root = Root::new("cached");
    let mut ws = Workspace::new(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let long = ws.media_import(P, "2.wav").unwrap().hash;
    let clip = Op::AddClip { id: Some("long".into()), media: long, stream: Stream::Audio, track: Some(0), start: Time::ZERO, source_in: Time::ZERO, duration: Time::new(5, 2).unwrap(), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    let revision = ws.edit_apply(P, 0, &[clip], None, None).unwrap().revision;
    let reference = ws.render_audio(P, "clean.wav", &MixOptions { clean: true, overwrite: true, ..MixOptions::default() }).unwrap();
    let whole = std::fs::read(&reference.path).unwrap()[audio::WAV_HEADER..].to_vec();
    assert_eq!(whole.len(), 120000 * 8);
    let cuts = [0i64, 30000, 65535, 65536, 65537, 96000, 120000];
    for pass in ["cold", "warm"] {
        let across = ws.render_pcm_window(P, revision, 65000, 1000, None, None, false).unwrap();
        assert_eq!(decode(&across.pcm), whole[65000 * 8..66000 * 8], "{pass}: a window across the edge");
        let mut reused = across.sources.reused;
        let mut joined = Vec::new();
        for pair in cuts.windows(2) {
            let w = ws.render_pcm_window(P, revision, pair[0], pair[1] - pair[0], None, None, false).unwrap();
            reused += w.sources.reused;
            joined.extend(decode(&w.pcm));
        }
        assert_eq!(joined, whole, "{pass}: joined windows are the clean mix");
        if pass == "warm" {
            assert_eq!(reused, cuts.len() as i64, "every warm window comes from kept sound");
        } else {
            assert_eq!(across.sources.decoded, 1, "the cache was empty: the first window decoded its source");
            // Both pieces were stored by that one call: every later window reads them.
            assert_eq!(reused, cuts.len() as i64 - 1, "after the first window nothing is decoded again");
        }
    }
}
