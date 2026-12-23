//! Moving a clip to another track, in time, or both at once: it stays the
//! same clip with everything it holds, lands only where there is room, and
//! is heard as its new track is.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tomada::{audio, Clip, Code, MixOptions, Op, Role, Stream, Time, Workspace};

const P: &str = "moves.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-moves-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = |args: &[&str], file: &str| {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success());
        };
        for (i, tone) in [220, 331, 467].iter().enumerate() {
            let source = format!("aevalsrc=0.2*sin(2*PI*({tone}+20*sin(2*PI*0.{}*t))*t):s=48000:d=3", i + 3);
            ffmpeg(&["-f", "lavfi", "-i", &source, "-c:a", "pcm_f32le", "-ac", "2"], &format!("{i}.wav"));
        }
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=64x36:rate=30:duration=1", "-c:v", "ffv1"], "picture.mkv");
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn samples(file: &str) -> Vec<f32> {
    std::fs::read(file).unwrap()[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn mix(ws: &mut Workspace, options: MixOptions) -> (tomada::AudioRender, Vec<f32>) {
    let made = ws.render_audio(P, "out.wav", &MixOptions { overwrite: true, ..options }).unwrap();
    let pcm = samples(&made.path);
    (made, pcm)
}

fn track(ws: &mut Workspace, track: u32) -> Vec<f32> {
    mix(ws, MixOptions { tracks: Some(vec![track]), ..MixOptions::default() }).1
}

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn clip(ws: &mut Workspace, id: &str) -> Clip {
    ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().find(|c| c.id == id).unwrap()
}

fn to(id: &str, start: Option<Time>, delta_frames: Option<i64>, track: Option<u32>) -> Op {
    Op::MoveClip { id: id.into(), start, delta_frames, track, alone: false }
}

/// A project with three audio clips and two video clips. `a` holds a source
/// trim, a level change and both fades.
fn project(root: &Root) -> (Workspace, i64) {
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(48000)).unwrap();
    let media: Vec<String> = (0..3).map(|i| ws.media_import(P, &format!("{i}.wav")).unwrap().hash).collect();
    let picture = ws.media_import(P, "picture.mkv").unwrap().hash;
    let add = |id: &str, media: &str, stream, track, start: Time, source_in: Time, duration: Time| Op::AddClip { id: Some(id.into()), media: media.into(), stream, track: Some(track), start, source_in, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    let ops = vec![
        add("a", &media[0], Stream::Audio, 0, Time::ZERO, t(1, 4), Time::int(2)),
        add("b", &media[1], Stream::Audio, 1, Time::int(1), Time::ZERO, Time::int(1)),
        add("c", &media[2], Stream::Audio, 2, Time::ZERO, Time::ZERO, Time::int(1)),
        add("v", &picture, Stream::Video, 0, Time::ZERO, Time::ZERO, Time::int(1)),
        add("w", &picture, Stream::Video, 1, Time::ZERO, t(1, 2), t(1, 2)),
        Op::SetGain { clip: "a".into(), id: Some("word".into()), start: None, end: None, offset: Some(t(1, 2)), duration: Some(t(1, 2)), gain_db: -6.0, ramp: t(1, 100) },
        Op::SetFade { clip: "a".into(), fade_in: Some(t(1, 10)), fade_out: Some(t(1, 5)) },
    ];
    let head = ws.edit_apply(P, 0, &ops, None, None).unwrap().revision;
    (ws, head)
}

#[test]
fn a_clip_changes_track_and_stays_the_same_clip() {
    let root = Root::new("sdk");
    let (mut ws, made) = project(&root);
    let start_hash = ws.project_status(P, None).unwrap().state_hash;
    let before = clip(&mut ws, "a");
    assert!(before.gains.len() == 1 && !before.fade_in.is_zero() && !before.fade_out.is_zero() && before.source_in == t(1, 4));
    let stems: Vec<Vec<f32>> = (0..3).map(|n| track(&mut ws, n)).collect();
    // The mix sums its clips in track order.
    let sum = |parts: &[&[f32]]| -> Vec<f32> {
        let mut out = parts[0].to_vec();
        for other in &parts[1..] {
            out.iter_mut().zip(other.iter()).for_each(|(o, v)| *o += *v);
        }
        out
    };

    // Track only.
    let up = ws.edit_apply(P, made, &[to("a", None, None, Some(5))], None, None).unwrap();
    assert_eq!(up.ops[0], to("a", Some(Time::ZERO), None, Some(5)), "the stored form has the time and the track");
    assert_eq!(clip(&mut ws, "a"), Clip { track: 5, ..before.clone() }, "nothing else about the clip changes");
    assert!(same(&track(&mut ws, 5), &stems[0]), "on its new track it sounds as it did, sample for sample");
    assert!(track(&mut ws, 0).iter().all(|v| *v == 0.0), "and its old track is empty");
    assert!(same(&mix(&mut ws, MixOptions::default()).1, &sum(&[&stems[1], &stems[2], &stems[0]])));
    let seen = ws.timeline_inspect(P, None, None, None).unwrap();
    assert_eq!((seen.gains[0].track, seen.fades[0].track, seen.gains[0].first_sample, seen.fades[0].fade_out_samples), (5, 5, 24000, 9600));
    let back = ws.edit_undo(P, up.revision).unwrap();
    assert_eq!(back.state_hash, start_hash, "undo puts it back on its track");

    // Time and track in one step, by a time or by frames: the same clip half a second later on track 3.
    let both = ws.edit_apply(P, back.revision, &[to("a", Some(t(1, 2)), None, Some(3))], None, None).unwrap();
    assert_eq!(clip(&mut ws, "a"), Clip { track: 3, start: t(1, 2), ..before.clone() });
    let late = track(&mut ws, 3);
    assert!(late[..48000].iter().all(|v| *v == 0.0) && same(&late[48000..], &stems[0]), "the same samples, 24000 samples later");
    let seen = ws.timeline_inspect(P, None, None, None).unwrap();
    assert_eq!((seen.gains[0].first_sample, seen.gains[0].end_sample, seen.fades[0].first_sample, seen.fades[0].end_sample), (48000, 72000, 24000, 120_000));
    let back = ws.edit_undo(P, both.revision).unwrap();
    assert_eq!(back.state_hash, start_hash);
    let by_frames = ws.edit_apply(P, back.revision, &[to("a", None, Some(15), Some(3))], None, None).unwrap();
    assert_eq!((by_frames.state_hash.as_str(), &by_frames.ops[0]), (both.state_hash.as_str(), &to("a", Some(t(1, 2)), None, Some(3))));
    let mut head = ws.edit_undo(P, by_frames.revision).unwrap().revision;

    // Where it lands must be free. A refused move commits nothing, alone or in a batch.
    for (op, why) in [
        (to("a", None, None, Some(1)), "b is there from 1 s to 2 s"),
        (to("a", None, None, Some(2)), "c is there from 0 s to 1 s"),
        (to("a", Some(t(1, 2)), None, Some(2)), "still half a second into c"),
        (to("b", Some(t(3, 2)), None, Some(0)), "half a second into a"),
        (to("a", None, None, Some(64)), "no such track"),
        (to("a", None, None, Some(0)), "the track it is on"),
        (to("a", Some(Time::ZERO), None, Some(0)), "where it is"),
        (to("a", None, None, None), "nothing given"),
        (to("a", Some(Time::int(1)), Some(3), Some(4)), "a time and frames"),
        (to("a", Some(t(-1, 2)), None, Some(4)), "before the start"),
        (to("nobody", None, None, Some(4)), "no such clip"),
    ] {
        let e = ws.edit_apply(P, head, &[op.clone()], None, None).expect_err(why);
        assert!(matches!(e.code, Code::InvalidOp | Code::NotFound), "{why}: {:?}", e.code);
        // A move to where it is stops no batch: it is left out of one (tests/masks.rs).
        if e.message.contains("changes nothing") {
            continue;
        }
        let batch = [Op::SetTrack { stream: None, hidden: None, locked: None, track: 9, role: Some(Role::Music), muted: None, gain_db: None, solo: None }, op];
        assert!(ws.edit_apply(P, head, &batch, None, None).is_err(), "{why}, in a batch");
    }
    let status = ws.project_status(P, None).unwrap();
    assert_eq!((status.revision, status.state_hash.as_str()), (head, start_hash.as_str()), "nothing was committed");
    // A move that would overlap on the same time fits once the time changes with it; touching is room enough.
    let fits = ws.edit_apply(P, head, &[to("a", Some(Time::int(2)), None, Some(1))], None, None).unwrap();
    assert_eq!(clip(&mut ws, "a"), Clip { track: 1, start: Time::int(2), ..before.clone() });
    // Two clips trade tracks in one batch only in an order that leaves room at each step.
    head = ws.edit_undo(P, fits.revision).unwrap().revision;
    assert!(ws.edit_apply(P, head, &[to("c", None, None, Some(0)), to("a", None, None, Some(2))], None, None).is_err());
    let traded = ws.edit_apply(P, head, &[to("c", None, None, Some(7)), to("a", None, None, Some(2)), to("c", None, None, Some(0))], None, None).unwrap();
    assert!(same(&track(&mut ws, 2), &stems[0]) && same(&track(&mut ws, 0), &stems[2]));
    let untraded = ws.edit_undo(P, traded.revision).unwrap();
    assert_eq!(untraded.state_hash, start_hash, "a batch of moves undoes as one");
    head = untraded.revision;

    // The clip is heard as its new track is: muted there, it is silent.
    head = ws.edit_apply(P, head, &[Op::SetTrack { stream: None, hidden: None, locked: None, track: 5, role: None, muted: Some(true), gain_db: None, solo: None }], None, None).unwrap().revision;
    let (all, pcm) = mix(&mut ws, MixOptions::default());
    assert!(all.silent_tracks.is_empty() && same(&pcm, &sum(&[&stems[0], &stems[1], &stems[2]])));
    let muted = ws.edit_apply(P, head, &[to("a", None, None, Some(5))], None, None).unwrap();
    let (all, pcm) = mix(&mut ws, MixOptions::default());
    assert!(all.silent_tracks == [5] && same(&pcm, &sum(&[&stems[1], &stems[2]])));
    head = ws.edit_undo(P, muted.revision).unwrap().revision;
    // And a duck answers to the track a clip is on: `c` ducks under voiceover, and `b` becomes voiceover by moving.
    head = ws
        .edit_apply(
            P,
            head,
            &[Op::SetTrack { stream: None, hidden: None, locked: None, track: 4, role: Some(Role::Voiceover), muted: None, gain_db: None, solo: None }, Op::SetDuck { track: 2, by: vec![Role::Voiceover], depth_db: -12.0, attack: t(1, 5), recovery: t(1, 2) }],
            None,
            None,
        )
        .unwrap()
        .revision;
    assert!(ws.timeline_inspect(P, None, None, None).unwrap().ducks.is_empty() && same(&track(&mut ws, 2), &stems[2]));
    let voiced = ws.edit_apply(P, head, &[to("b", None, None, Some(4))], None, None).unwrap();
    let ducks = ws.timeline_inspect(P, None, None, None).unwrap().ducks;
    assert_eq!((ducks.len(), ducks[0].clip.as_str(), ducks[0].clip_track, ducks[0].first_sample), (1, "b", 4, 48000));
    let ducked = track(&mut ws, 2);
    assert!(!same(&ducked, &stems[2]) && same(&ducked[..(48000 - 9600) * 2], &stems[2][..(48000 - 9600) * 2]), "the music falls before b, where b now counts");

    // A video clip changes track the same way.
    let lifted = ws.edit_apply(P, voiced.revision, &[to("v", None, None, Some(3))], None, None).unwrap();
    let v = clip(&mut ws, "v");
    assert_eq!((v.stream, v.track, v.start, v.duration), (Stream::Video, 3, Time::ZERO, Time::int(1)));
    assert!(ws.edit_apply(P, lifted.revision, &[to("w", None, None, Some(3))], None, None).is_err(), "v is in the way now");

    // A new process reads the same project, and the whole history replays.
    let (final_hash, final_audio) = (ws.project_status(P, None).unwrap().state_hash, mix(&mut ws, MixOptions::default()).0.audio_sha256);
    drop(ws);
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let replayed = ws.project_replay(P).unwrap();
    assert_eq!((replayed.head_revision, replayed.state_hash), (lifted.revision, final_hash));
    assert_eq!(mix(&mut ws, MixOptions::default()).0.audio_sha256, final_audio);
    assert_eq!(ws.edit_undo(P, lifted.revision).unwrap().state_hash, voiced.state_hash);
}

#[test]
fn a_move_in_time_alone_is_asked_for_and_stored_as_before() {
    let root = Root::new("old");
    let (mut ws, made) = project(&root);
    let call = |ws: &mut Workspace, tool: &str, args: Value| ws.execute(serde_json::from_value(json!({ "tool": tool, "args": args })).unwrap());
    // The request an older client sends, and the row an older build stored.
    let moved = call(&mut ws, "edit_apply", json!({ "project": P, "expected_revision": made, "ops": [{ "op": "move_clip", "id": "b", "delta_frames": 30 }] })).unwrap();
    assert_eq!(moved["ops"], json!([{ "op": "move_clip", "id": "b", "start": "2" }]));
    let db = rusqlite::Connection::open(root.0.join(P)).unwrap();
    let row = |revision: i64| db.query_row("SELECT ops, inverse FROM revisions WHERE id = ?1", [revision], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).unwrap();
    assert_eq!(row(made + 1), (r#"[{"op":"move_clip","id":"b","start":"2"}]"#.to_string(), r#"[{"op":"move_clip","id":"b","start":"1"}]"#.to_string()));
    // Naming a track stores the track, there and in what undoes it.
    let across = call(&mut ws, "edit_apply", json!({ "project": P, "expected_revision": made + 1, "ops": [{ "op": "move_clip", "id": "b", "track": 6 }] })).unwrap();
    assert_eq!(across["ops"], json!([{ "op": "move_clip", "id": "b", "start": "2", "track": 6 }]));
    assert_eq!(row(made + 2).1, r#"[{"op":"move_clip","id":"b","start":"2","track":1}]"#);
    // A retry of an old request under its key is the same request.
    let first = call(&mut ws, "edit_apply", json!({ "project": P, "expected_revision": made + 2, "batch_id": "k", "ops": [{ "op": "move_clip", "id": "c", "start": "1/2" }] })).unwrap();
    let again = call(&mut ws, "edit_apply", json!({ "project": P, "expected_revision": made + 2, "batch_id": "k", "ops": [{ "op": "move_clip", "id": "c", "start": "1/2" }] })).unwrap();
    assert_eq!((first["revision"].clone(), again["retried"].clone()), (again["revision"].clone(), json!(true)));
    assert!(serde_json::from_value::<Op>(json!({ "op": "move_clip", "id": "b", "track": -1 })).is_err() && serde_json::from_value::<Op>(json!({ "op": "move_clip", "id": "b", "lane": 1 })).is_err());
    assert_eq!(ws.project_replay(P).unwrap().revisions_verified, made + 4);
}

#[test]
fn a_clip_changes_track_through_the_mcp_server() {
    let root = Root::new("mcp");
    let (ws, made) = project(&root);
    drop(ws);
    let start = || {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tomada-mcp")).arg("--root").arg(&root.0).arg("--no-cache").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("start tomada-mcp");
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        (child, stdin, stdout, 0i64)
    };
    type Server = (std::process::Child, std::process::ChildStdin, BufReader<std::process::ChildStdout>, i64);
    fn request(server: &mut Server, method: &str, params: Value) -> Value {
        server.3 += 1;
        writeln!(server.1, "{}", json!({ "jsonrpc": "2.0", "id": server.3, "method": method, "params": params })).unwrap();
        server.1.flush().unwrap();
        let mut line = String::new();
        server.2.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn call(server: &mut Server, tool: &str, args: Value) -> (Value, bool) {
        let reply = request(server, "tools/call", json!({ "name": tool, "arguments": args }));
        (reply["result"]["structuredContent"].clone(), reply["result"]["isError"].as_bool().unwrap())
    }
    let open = |server: &mut Server| {
        request(server, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "moves", "version": "0" } }));
        writeln!(server.1, "{}", json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).unwrap();
    };
    let mut server = start();
    open(&mut server);
    let tools = request(&mut server, "tools/list", json!({}));
    let edit = tools["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "edit_apply").unwrap();
    let ops = edit["inputSchema"]["properties"]["ops"]["items"]["oneOf"].as_array().unwrap();
    let moves = ops.iter().find(|o| o["properties"]["op"]["const"] == "move_clip").unwrap();
    assert!(moves["properties"]["track"].is_object(), "the schema offers track on move_clip");

    let clip_a = |server: &mut Server| -> Value {
        let (status, failed) = call(server, "project_status", json!({ "project": P, "detail": "full" }));
        assert!(!failed);
        status["state"]["timeline"]["clips"].as_array().unwrap().iter().find(|c| c["id"] == "a").unwrap().clone()
    };
    let before = clip_a(&mut server);
    let (start_status, _) = call(&mut server, "project_status", json!({ "project": P, "detail": "full" }));
    let (refused, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": made, "ops": [{ "op": "move_clip", "id": "a", "track": 1 }] }));
    assert!(failed && refused["error"]["code"] == "invalid_op" && refused["error"]["message"].as_str().unwrap().contains("overlap"), "{refused}");
    let (moved, failed) = call(&mut server, "edit_apply", json!({ "project": P, "expected_revision": made, "ops": [{ "op": "move_clip", "id": "a", "delta_frames": 15, "track": 3 }] }));
    assert!(!failed, "{moved}");
    assert_eq!(moved["ops"], json!([{ "op": "move_clip", "id": "a", "start": "1/2", "track": 3 }]));
    let mut expected = before.clone();
    expected["track"] = json!(3);
    expected["start"] = json!("1/2");
    assert_eq!(clip_a(&mut server), expected, "id, source_in, duration, gains and fades are kept");
    assert!(expected["gains"].as_array().unwrap().len() == 1 && expected["fade_out"] == "1/5" && expected["source_in"] == "1/4");

    // A new server process sees the move, and undoes it.
    drop(server.1);
    assert!(server.0.wait().unwrap().success());
    let mut server = start();
    open(&mut server);
    assert_eq!(clip_a(&mut server), expected);
    let (undone, failed) = call(&mut server, "edit_undo", json!({ "project": P, "expected_revision": moved["revision"] }));
    assert!(!failed && undone["state_hash"] == start_status["state_hash"], "{undone}");
    assert_eq!(clip_a(&mut server), before);
    let (replayed, failed) = call(&mut server, "project_replay", json!({ "project": P }));
    assert!(!failed && replayed["revisions_verified"] == json!(made + 3), "{replayed}");
    let _ = server.0.kill();
}
