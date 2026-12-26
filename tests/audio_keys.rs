//! Keys on the level of an audio clip: every sample against the arithmetic
//! docs/audio.md gives, beside fades and level changes, through cuts, trims
//! and undo, in a player's windows and in a film. The sound is made here.
//! Needs ffmpeg, to read it.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{audio, Animated, Edge, KeyEase, KeyValue, Keyframe, MixOptions, Op, Stream, Time, Workspace};

const P: &str = "keys.toma";
const RATE: i64 = 48000;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-level-keys-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tone.wav"), audio::wav(&source(), RATE as u32)).unwrap();
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Four seconds that repeat nowhere.
fn source() -> Vec<f32> {
    let mut seed = 5u32;
    (0..4 * RATE * 2)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32 / (1 << 23) as f32 - 1.0) * 0.5
        })
        .collect()
}

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn keys(list: &[(Time, f64, KeyEase)]) -> Op {
    let keys = list.iter().map(|(at, db, ease)| Keyframe { at: *at, value: KeyValue::Number(*db), ease: *ease, on: None }).collect();
    Op::SetKeyframes { clip: Some("tone".into()), layer: None, property: Animated::Gain, effect: None, param: None, keys, part: None, repeat: None }
}

fn mix(ws: &mut Workspace, options: MixOptions) -> Vec<f32> {
    let made = ws.render_audio(P, "out.wav", &MixOptions { overwrite: true, ..options }).unwrap();
    std::fs::read(&made.path).unwrap()[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn whole(ws: &mut Workspace) -> Vec<f32> {
    mix(ws, MixOptions::default())
}

fn bits(pcm: &[f32]) -> Vec<u32> {
    pcm.iter().map(|v| v.to_bits()).collect()
}

/// The tone from 1/3 s on, for three seconds.
fn project(root: &Root) -> Workspace {
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE as u32)).unwrap();
    let media = ws.media_import(P, "tone.wav").unwrap().hash;
    let clip = Op::AddClip { id: Some("tone".into()), media, stream: Stream::Audio, track: Some(0), start: t(1, 3), source_in: Time::ZERO, duration: Time::int(3), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    ws.edit_apply(P, 0, &[clip], None, None).unwrap();
    ws
}

#[test]
fn every_sample_takes_the_level_of_its_own_time() {
    let root = Root::new("samples");
    let mut ws = project(&root);
    let plain = whole(&mut ws);
    let lane = [(t(1, 2), -30.0, KeyEase::Linear), (t(3, 2), 6.0, KeyEase::Linear), (t(5, 2), -12.0, KeyEase::Smooth)];
    let level = |n: i64| {
        let at = (n - 16000) as f64 / RATE as f64;
        match at {
            _ if at < 0.5 => -30.0,
            _ if at < 1.5 => -30.0 + 36.0 * (at - 0.5),
            _ if at < 2.5 => 6.0 - 18.0 * (at - 1.5) * (at - 1.5) * (3.0 - 2.0 * (at - 1.5)),
            _ => -12.0,
        }
    };
    let set = ws.edit_apply(P, 1, &[keys(&lane)], None, None).unwrap();
    let keyed = whole(&mut ws);
    let near = |pcm: &[f32], factor: &dyn Fn(i64) -> f64| {
        (0..pcm.len()).all(|i| (pcm[i] as f64 - plain[i] as f64 * factor(i as i64 / 2)).abs() <= 1e-7)
    };
    assert!(near(&keyed, &|n| audio::amplitude(level(n))));

    // The clip's own level steps aside while there are keys, and the commit says so. A track's does not.
    let track = Op::SetTrack { stream: None, hidden: None, locked: None, track: 0, role: None, muted: None, gain_db: Some(-4.0), solo: None };
    let quiet = ws.edit_apply(P, set.revision, &[Op::SetClipGain { clip: "tone".into(), gain_db: -20.0 }], None, None).unwrap();
    assert!(quiet.notes.iter().any(|n| n.contains("keys of property gain")), "{:?}", quiet.notes);
    assert_eq!(bits(&whole(&mut ws)), bits(&keyed));
    let more = ws.edit_apply(P, quiet.revision, &[track, Op::SetFade { clip: "tone".into(), fade_in: Some(t(1, 4)), fade_out: None }], None, None).unwrap();
    let word = Op::SetGain { clip: "tone".into(), id: Some("word".into()), start: None, end: None, offset: Some(Time::int(1)), duration: Some(t(1, 4)), gain_db: -8.0, ramp: Time::ZERO };
    let all = ws.edit_apply(P, more.revision, &[word], None, None).unwrap();
    let mixed = whole(&mut ws);
    let factor = |n: i64| {
        let into = n - 16000;
        let fade = if into < 12000 { (into + 1) as f64 / 12001.0 } else { 1.0 };
        let word = if (48000..60000).contains(&into) { audio::amplitude(-8.0) } else { 1.0 };
        fade * word * audio::amplitude(level(n)) * audio::amplitude(-4.0)
    };
    assert!(near(&mixed, &factor));

    // Any range, and a player's window, are the same samples; so is a film.
    let some = mix(&mut ws, MixOptions { start: Some(t(9, 7)), end: Some(Time::int(2)), ..MixOptions::default() });
    let first = (9 * RATE + 6) / 7;
    assert_eq!(bits(&some), bits(&mixed[first as usize * 2..2 * RATE as usize * 2]));
    let window = ws.render_pcm_window(P, all.revision, 61000, 5000, None, None, false).unwrap();
    assert_eq!(window.pcm, audio::base64(&audio::pcm_bytes(&mixed[61000 * 2..66000 * 2])));
    let film = ws.render_range(P, "film.mkv", None, Some(Time::int(1)), Some(Time::int(2)), false, false).unwrap();
    let same = ws.render_audio(P, "same.wav", &MixOptions { start: Some(Time::int(1)), end: Some(Time::int(2)), ..MixOptions::default() }).unwrap();
    assert_eq!(film.audio_sha256, same.audio_sha256);

    // Without the keys the clip has its own level again, and everything replays.
    let clear = Op::ClearKeyframes { clip: Some("tone".into()), layer: None, property: Animated::Gain, effect: None, param: None };
    ws.edit_apply(P, all.revision, &[clear], None, None).unwrap();
    assert!(near(&whole(&mut ws), &|n| factor(n) / audio::amplitude(level(n)) * audio::amplitude(-20.0)));
    let undone = ws.edit_undo(P, all.revision + 1).unwrap();
    assert_eq!(bits(&whole(&mut ws)), bits(&mixed));
    assert_eq!(undone.state_hash, all.state_hash);
    ws.project_replay(P).unwrap();
}

#[test]
fn cutting_moving_and_trimming_keep_the_level_on_its_sound() {
    let root = Root::new("cuts");
    let mut ws = project(&root);
    let lane = keys(&[(t(1, 7), -20.0, KeyEase::Linear), (t(11, 5), 3.0, KeyEase::Spring), (Time::int(3), -40.0, KeyEase::Linear)]);
    ws.edit_apply(P, 1, &[lane], None, None).unwrap();
    let keyed = whole(&mut ws);

    // A cut inside a move of the level, not on a sample.
    let cut = Op::SplitClip { id: "tone".into(), at: Some(t(10, 7)), frame: None, new_id: Some("rest".into()), source_in: None, alone: false, links: None };
    ws.edit_apply(P, 2, &[cut], None, None).unwrap();
    assert_eq!(bits(&whole(&mut ws)), bits(&keyed));
    ws.edit_apply(P, 3, &[Op::JoinClips { id: "tone".into(), next: "rest".into(), alone: false, link: None }], None, None).unwrap();
    assert_eq!(bits(&whole(&mut ws)), bits(&keyed));

    // Trimmed at the start, what is left is as it was.
    let trim = Op::TrimClip { id: "tone".into(), edge: Edge::Start, to: Some(Time::int(1)), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false };
    ws.edit_apply(P, 4, &[trim], None, None).unwrap();
    let trimmed = whole(&mut ws);
    let at = RATE as usize * 2;
    assert!(trimmed[..at].iter().all(|v| *v == 0.0));
    assert_eq!(bits(&trimmed[at..]), bits(&keyed[at..]));

    // Moved, the same sound a second later.
    ws.edit_apply(P, 5, &[Op::MoveClip { id: "tone".into(), start: Some(Time::int(2)), delta_frames: None, track: None, alone: false }], None, None).unwrap();
    let moved = whole(&mut ws);
    assert!(moved[2 * at..].iter().zip(&trimmed[at..]).all(|(a, b)| (a - b).abs() < 1e-7));
}

#[test]
fn an_agent_sets_level_keys_over_mcp() {
    let root = Root::new("mcp");
    let mut ws = project(&root);
    let mut call = |tool: &str, args: Value| tomada::mcp::handle(&mut ws, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": tool, "arguments": args } })).unwrap()["result"].clone();
    let mut edit = |revision: i64, op: Value| call("edit_apply", json!({ "project": P, "expected_revision": revision, "ops": [op] }));
    let made = edit(1, json!({ "op": "set_keyframe", "clip": "tone", "property": "gain", "at": "1/2", "value": -6, "ease": "ease_out" }));
    assert_eq!(made["structuredContent"]["revision"], 2, "{made}");
    let said = |v: Value| v["content"][0]["text"].as_str().unwrap().to_string();
    let loud = said(edit(2, json!({ "op": "set_keyframe", "clip": "tone", "property": "gain", "at": 1, "value": 30 })));
    assert!(loud.contains("a gain key must be from -120 to 24"), "{loud}");
    let picture = said(edit(2, json!({ "op": "set_keyframe", "clip": "tone", "property": "opacity", "at": 1, "value": 1 })));
    assert!(picture.contains("its keys set its level, property gain"), "{picture}");
    let status = call("project_status", json!({ "project": P, "detail": "full" }));
    assert_eq!(status["structuredContent"]["state"]["timeline"]["clips"][0]["keyframes"][0], json!({ "property": "gain", "keys": [{ "at": "1/2", "value": -6.0, "ease": "ease_out" }] }));
}

/// Keys on music that ducks under a voice: the two levels multiply. And the
/// first key on a clip that has a level of its own says that it no longer counts.
#[test]
fn keys_and_a_duck_multiply() {
    let root = Root::new("duck");
    let mut ws = project(&root);
    let plain = whole(&mut ws);
    let media = ws.media_import(P, "tone.wav").unwrap().hash;
    let voice = Op::AddClip { id: Some("voice".into()), media, stream: Stream::Audio, track: Some(1), start: Time::int(1), source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    let role = Op::SetTrack { stream: None, hidden: None, locked: None, track: 1, role: Some(tomada::Role::Voiceover), muted: None, gain_db: None, solo: None };
    let duck = Op::SetDuck { track: 0, by: vec![tomada::Role::Voiceover], depth_db: -12.0, attack: Time::ZERO, recovery: Time::ZERO };
    let level = Op::SetClipGain { clip: "tone".into(), gain_db: 5.0 };
    let leveled = ws.edit_apply(P, 1, &[voice, role, duck, level], None, None).unwrap();
    assert!(!leveled.notes.iter().any(|n| n.contains("property gain")));
    let keyed = ws.edit_apply(P, 2, &[keys(&[(Time::ZERO, -30.0, KeyEase::Linear), (Time::int(3), 0.0, KeyEase::Linear)])], None, None).unwrap();
    assert!(keyed.notes.iter().any(|n| n.contains("its own gain_db (5 dB) is not heard")), "{:?}", keyed.notes);
    let more = ws.edit_apply(P, 3, &[keys(&[(Time::ZERO, -30.0, KeyEase::Linear), (Time::int(3), -1.0, KeyEase::Linear)])], None, None).unwrap();
    assert!(!more.notes.iter().any(|n| n.contains("property gain")), "said once: {:?}", more.notes);
    let music = mix(&mut ws, MixOptions { tracks: Some(vec![0]), ..MixOptions::default() });
    let near = (0..plain.len()).all(|i| {
        let n = i as i64 / 2;
        let key = audio::amplitude(-30.0 + 29.0 * (n - 16000) as f64 / (3 * RATE) as f64);
        let duck = if (RATE..2 * RATE).contains(&n) { audio::amplitude(-12.0) } else { 1.0 };
        (music[i] as f64 - plain[i] as f64 * key * duck).abs() <= 1e-7
    });
    assert!(near);
}
