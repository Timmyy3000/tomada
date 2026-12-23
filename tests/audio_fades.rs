//! Fades on audio clips: the samples a fade touches are the source times a
//! straight line, every other sample is the source bit for bit, and a fade
//! is an edit like any other.

use std::path::{Path, PathBuf};
use std::process::Command;

use tomada::{audio, Code, MixOptions, Op, Stream, Time, Workspace};

const RATE: i64 = 48000;
const P: &str = "fades.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-fades-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, source) in [
            ("a.wav", "aevalsrc=0.4*sin(2*PI*(190+40*sin(2*PI*0.9*t))*t)|0.35*sin(2*PI*(230+30*sin(2*PI*1.3*t))*t):s=48000:d=4"),
            ("b.wav", "aevalsrc=0.3*sin(2*PI*(410+25*sin(2*PI*0.7*t))*t)|0.3*sin(2*PI*(520+35*sin(2*PI*1.1*t))*t):s=48000:d=4"),
        ] {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source, "-c:a", "pcm_f32le"]).arg(dir.join(file)).status().expect("run ffmpeg");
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

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn decode(file: &Path) -> Vec<f32> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-i"]).arg(file).args(["-map", "0:a:0", "-f", "f32le", "-"]).output().expect("run ffmpeg");
    assert!(out.status.success());
    out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn samples(file: &str) -> Vec<f32> {
    std::fs::read(file).unwrap()[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn mix(ws: &mut Workspace, options: MixOptions) -> (tomada::AudioRender, Vec<f32>) {
    let made = ws.render_audio(P, "out.wav", &MixOptions { overwrite: true, ..options }).unwrap();
    let pcm = samples(&made.path);
    (made, pcm)
}

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// The level of sample `n` of a clip over samples `first .. end` with fades
/// of `fade_in` and `fade_out` samples, written out from the rule alone.
fn level(n: i64, first: i64, end: i64, fade_in: i64, fade_out: i64) -> f64 {
    let rise = if n - first < fade_in { (n - first + 1) as f64 / (fade_in + 1) as f64 } else { 1.0 };
    let fall = if end - 1 - n < fade_out { (end - n) as f64 / (fade_out + 1) as f64 } else { 1.0 };
    rise * fall
}

#[test]
fn a_fade_touches_only_its_own_samples() {
    let root = Root::new("sdk");
    let (a, b) = (decode(&root.0.join("a.wav")), decode(&root.0.join("b.wav")));
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE as u32)).unwrap();
    let (ha, hb) = (ws.media_import(P, "a.wav").unwrap().hash, ws.media_import(P, "b.wav").unwrap().hash);
    let clip = |id: &str, media: &str, track, start: Time, duration: Time| Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Audio, track: Some(track), start, source_in: Time::ZERO, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None };
    // `first` plays 0 .. 2 s on track 0; `second` starts between samples at 3/2 s on track 1, so they overlap for half a second.
    let base = ws.edit_apply(P, 0, &[clip("first", &ha, 0, Time::ZERO, Time::int(2)), clip("second", &hb, 1, t(3, 2).plus(t(1, 96001)).unwrap(), Time::int(2))], None, None).unwrap().revision;
    let (_, plain) = mix(&mut ws, MixOptions::default());
    let first_alone = mix(&mut ws, MixOptions { tracks: Some(vec![0]), ..MixOptions::default() }).1;
    let second_alone = mix(&mut ws, MixOptions { tracks: Some(vec![1]), ..MixOptions::default() }).1;

    // A crossfade: the first clip goes down over its last half second while the second comes up over its first.
    // 1/3 s is not a whole number of samples either: floor(16000.0) is exact, so use 1001/3000 s = 16016 samples.
    let fade = ws.edit_apply(P, base, &[Op::SetFade { clip: "first".into(), fade_in: Some(t(1001, 3000)), fade_out: Some(t(1, 2)) }, Op::SetFade { clip: "second".into(), fade_in: Some(t(1, 2)), fade_out: None }], None, None).unwrap();
    assert_eq!(fade.ops[1], Op::SetFade { clip: "second".into(), fade_in: Some(t(1, 2)), fade_out: Some(Time::ZERO) }, "the stored form has both");
    let (made, faded) = mix(&mut ws, MixOptions::default());
    let second_first = 72001; // ceil((3/2 + 1/96001) * 48000)
    let listed: Vec<(&str, u32, i64, i64, i64, i64)> = made.fades.iter().map(|f| (f.clip.as_str(), f.track, f.first_sample, f.end_sample, f.fade_in_samples, f.fade_out_samples)).collect();
    assert_eq!(listed, vec![("first", 0, 0, 96000, 16016, 24000), ("second", 1, second_first, second_first + 96000, 24000, 0)]);
    assert_eq!(ws.timeline_inspect(P, None, None, None).unwrap().fades, made.fades);

    // Each track alone is its source times the line, formed in 64 bits and rounded once; outside the fades it is the source.
    let one = mix(&mut ws, MixOptions { tracks: Some(vec![0]), ..MixOptions::default() }).1;
    let two = mix(&mut ws, MixOptions { tracks: Some(vec![1]), ..MixOptions::default() }).1;
    for n in 0..96000i64 {
        let l = level(n, 0, 96000, 16016, 24000);
        for side in 0..2 {
            let (got, source) = (one[n as usize * 2 + side], a[n as usize * 2 + side]);
            let want = if l == 1.0 { source } else { (source as f64 * l) as f32 };
            assert_eq!(got.to_bits(), want.to_bits(), "first, sample {n}");
        }
    }
    assert!((one[0] as f64 - a[0] as f64 / 16017.0).abs() < 1e-9 && one[2 * 95999] != 0.0, "the first and last samples are one step from silence, not silent");
    assert!(same(&one[16016 * 2..72000 * 2], &first_alone[16016 * 2..72000 * 2]), "between its fades the clip is untouched");
    for n in second_first..second_first + 96000 {
        let l = level(n, second_first, second_first + 96000, 24000, 0);
        for side in 0..2 {
            let (got, source) = (two[n as usize * 2 + side], b[(n - second_first) as usize * 2 + side]);
            let want = if l == 1.0 { source } else { (source as f64 * l) as f32 };
            assert_eq!(got.to_bits(), want.to_bits(), "second, sample {n}");
        }
    }
    assert!(same(&two[(second_first + 24000) as usize * 2..], &second_alone[(second_first + 24000) as usize * 2..]));
    // The mix is the sum of the two tracks, and differs from the plain mix only under the fades.
    let sum: Vec<f32> = (0..faded.len()).map(|i| if (i / 2) as i64 >= second_first && i / 2 < 96000 { one[i] + two[i] } else if (i / 2) < 96000 { one[i] } else { two[i] }).collect();
    assert!(same(&faded, &sum));
    assert!(same(&faded[16016 * 2..72000 * 2], &plain[16016 * 2..72000 * 2]) && same(&faded[(second_first + 24000) as usize * 2..], &plain[(second_first + 24000) as usize * 2..]));
    // A range is the same samples of the whole.
    let (part, piece) = mix(&mut ws, MixOptions { start: Some(t(7, 5)), end: Some(t(9, 5)), ..MixOptions::default() });
    assert!(same(&piece, &faded[part.first_sample as usize * 2..part.end_sample as usize * 2]) && part.fades.len() == 2);

    // A fade and a level change over the same samples multiply, in one rounding.
    let both = ws.edit_apply(P, fade.revision, &[Op::SetGain { clip: "first".into(), id: Some("g".into()), start: None, end: None, offset: Some(t(7, 4)), duration: Some(t(1, 8)), gain_db: -6.0, ramp: Time::ZERO }], None, None).unwrap();
    let under = mix(&mut ws, MixOptions { tracks: Some(vec![0]), ..MixOptions::default() }).1;
    let factor = 10f64.powf(-6.0 / 20.0);
    for n in 84000..90000i64 {
        let want = (a[n as usize * 2] as f64 * (level(n, 0, 96000, 16016, 24000) * factor)) as f32;
        assert_eq!(under[n as usize * 2].to_bits(), want.to_bits(), "sample {n}");
    }
    assert!(same(&under[..84000 * 2], &one[..84000 * 2]) && same(&under[90000 * 2..], &one[90000 * 2..]));

    // Moving the clip takes its fades along; removing it and undoing puts back the clip with everything it held.
    let moved = ws.edit_apply(P, both.revision, &[Op::MoveClip { id: "first".into(), start: Some(t(1, 4)), delta_frames: None, track: None, alone: false }], None, None).unwrap();
    let later = mix(&mut ws, MixOptions { tracks: Some(vec![0]), ..MixOptions::default() }).1;
    assert!(same(&later[12000 * 2..108000 * 2], &under[..96000 * 2]) && later[..12000 * 2].iter().all(|v| *v == 0.0));
    let removed = ws.edit_apply(P, moved.revision, &[Op::RemoveClip { id: "first".into(), alone: false }], None, None).unwrap();
    let restored = ws.edit_undo(P, removed.revision).unwrap();
    assert_eq!(restored.state_hash, moved.state_hash);
    assert!(same(&mix(&mut ws, MixOptions { tracks: Some(vec![0]), ..MixOptions::default() }).1, &later));
    let history = ws.history_list(P).unwrap();
    assert!(matches!(&history.last().unwrap().ops[0], Op::RestoreClip { clip } if clip.fade_out == t(1, 2) && clip.gains.len() == 1), "{:?}", history.last().unwrap().ops);

    // Removing the fades gives back the mix without them; undo gives them back.
    let cleared = ws.edit_apply(P, restored.revision, &[Op::SetFade { clip: "second".into(), fade_in: Some(Time::ZERO), fade_out: None }], None, None).unwrap();
    assert!(same(&mix(&mut ws, MixOptions { tracks: Some(vec![1]), ..MixOptions::default() }).1, &second_alone));
    let back = ws.edit_undo(P, cleared.revision).unwrap();
    assert!(same(&mix(&mut ws, MixOptions { tracks: Some(vec![1]), ..MixOptions::default() }).1, &two));
    assert_eq!(ws.project_replay(P).unwrap().head_revision, back.revision);
    let earlier = mix(&mut ws, MixOptions { revision: Some(base), ..MixOptions::default() }).1;
    assert!(same(&earlier, &plain), "the revision before the fades still mixes without them");

    // What is refused, and that the export says what it leaves out.
    let fade = |clip: &str, fade_in: Option<Time>, fade_out: Option<Time>| Op::SetFade { clip: clip.into(), fade_in, fade_out };
    for (op, why) in [
        (fade("second", Some(t(3, 2)), Some(Time::int(1))), "longer than the clip"),
        (fade("second", Some(t(-1, 2)), None), "negative"),
        (fade("second", None, None), "nothing given"),
        (fade("second", Some(t(1, 2)), None), "changes nothing"),
        (fade("nobody", Some(t(1, 2)), None), "no such clip"),
    ] {
        assert_eq!(ws.edit_apply(P, back.revision, &[op], None, None).expect_err(why).code, Code::InvalidOp, "{why}");
    }
    let export = ws.timeline_export(P, "cut.otio", None, false, false).unwrap();
    assert_eq!(export.report.dropped.iter().filter(|n| n.note.contains("fades")).map(|n| n.item.as_str()).collect::<Vec<_>>(), ["first", "second"]);
}

/// The same edit as an agent makes it, with fraction strings, and what a
/// project written before fades existed looks like.
#[test]
fn fades_over_the_contract() {
    let root = Root::new("contract");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE as u32)).unwrap();
    let hash = ws.media_import(P, "a.wav").unwrap().hash;
    let call = |ws: &mut Workspace, tool: &str, args: serde_json::Value| ws.execute(serde_json::from_value(serde_json::json!({ "tool": tool, "args": args })).unwrap());
    let added = call(&mut ws, "edit_apply", serde_json::json!({ "project": P, "expected_revision": 0, "ops": [{ "op": "add_clip", "id": "a", "media": hash, "stream": "audio", "start": 0, "duration": 2 }] })).unwrap();
    // A clip without fades is stored exactly as before fades existed.
    assert_eq!(added["ops"][0], serde_json::json!({ "op": "add_clip", "id": "a", "media": hash, "stream": "audio", "track": 0, "start": "0", "source_in": "0", "duration": "2" }));
    let status = call(&mut ws, "project_status", serde_json::json!({ "project": P, "detail": "full" })).unwrap();
    assert!(status["state"]["timeline"]["clips"][0].get("fade_in").is_none());
    let faded = call(&mut ws, "edit_apply", serde_json::json!({ "project": P, "expected_revision": 1, "ops": [{ "op": "set_fade", "clip": "a", "fade_out": "1/4" }] })).unwrap();
    assert_eq!(faded["ops"][0], serde_json::json!({ "op": "set_fade", "clip": "a", "fade_in": "0", "fade_out": "1/4" }));
    let inspected = call(&mut ws, "timeline_inspect", serde_json::json!({ "project": P })).unwrap();
    assert_eq!(inspected["fades"], serde_json::json!([{ "clip": "a", "track": 0, "first_sample": 0, "end_sample": 96000, "fade_in_samples": 0, "fade_out_samples": 12000 }]));
    // An unknown field is refused before it reaches the engine, not ignored.
    let unknown = serde_json::json!({ "tool": "edit_apply", "args": { "project": P, "expected_revision": 2, "ops": [{ "op": "set_fade", "clip": "a", "fade": "1/4" }] } });
    assert!(serde_json::from_value::<tomada::Request>(unknown).is_err());
}
