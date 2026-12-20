//! The level of a whole audio clip: every sample of the clip is its source
//! times one factor, formed with the clip's fades and level changes in one
//! multiplication; other clips are untouched bit for bit; and the level
//! stays with the clip through trims, moves and cuts. Needs ffmpeg.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;
use tomada::{audio, Clip, Code, MixOptions, Op, Time, Workspace};

const RATE: i64 = 48000;
const P: &str = "level.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-clip-gain-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let made = |file: &str, args: &[&str]| {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i"]).args(args).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success());
        };
        made("a.wav", &["aevalsrc=0.4*sin(2*PI*(190+40*sin(2*PI*0.9*t))*t)|0.35*sin(2*PI*(230+30*sin(2*PI*1.3*t))*t):s=48000:d=4", "-c:a", "pcm_f32le"]);
        made("b.wav", &["aevalsrc=0.3*sin(2*PI*(410+25*sin(2*PI*0.7*t))*t)|0.3*sin(2*PI*(520+35*sin(2*PI*1.1*t))*t):s=48000:d=4", "-c:a", "pcm_f32le"]);
        made("v.mkv", &["testsrc2=size=64x36:rate=30:duration=1", "-c:v", "ffv1"]);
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

fn op(value: serde_json::Value) -> Op {
    serde_json::from_value(value).unwrap()
}

fn decode(file: &Path) -> Vec<f32> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-i"]).arg(file).args(["-map", "0:a:0", "-f", "f32le", "-"]).output().expect("run ffmpeg");
    assert!(out.status.success());
    out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn mix(ws: &mut Workspace, tracks: Option<Vec<u32>>) -> Vec<f32> {
    let made = ws.render_audio(P, "out.wav", &MixOptions { overwrite: true, tracks, ..MixOptions::default() }).unwrap();
    std::fs::read(&made.path).unwrap()[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn clip(ws: &mut Workspace, id: &str) -> Clip {
    ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no clip {id}"))
}

/// A project with `first` (a.wav, 0..2 s, track 0) and `second` (b.wav, 1..3 s, track 1). Returns the head revision.
fn two_clips(ws: &mut Workspace) -> i64 {
    ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE as u32)).unwrap();
    let (a, b) = (ws.media_import(P, "a.wav").unwrap().hash, ws.media_import(P, "b.wav").unwrap().hash);
    let ops = [
        op(json!({ "op": "add_clip", "id": "first", "media": a, "stream": "audio", "track": 0, "start": 0, "duration": 2 })),
        op(json!({ "op": "add_clip", "id": "second", "media": b, "stream": "audio", "track": 1, "start": 1, "duration": 2 })),
    ];
    ws.edit_apply(P, 0, &ops, None, None).unwrap().revision
}

#[test]
fn a_clip_level_scales_that_clip_and_nothing_else() {
    let root = Root::new("level");
    let a = decode(&root.0.join("a.wav"));
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let base = two_clips(&mut ws);
    let base_hash = ws.project_status(P, None).unwrap().state_hash;
    let (plain_first, plain_second, plain) = (mix(&mut ws, Some(vec![0])), mix(&mut ws, Some(vec![1])), mix(&mut ws, None));

    let set = ws.edit_apply(P, base, &[Op::SetClipGain { clip: "first".into(), gain_db: -6.0 }], None, None).unwrap();
    assert_eq!(set.ops, [Op::SetClipGain { clip: "first".into(), gain_db: -6.0 }]);
    assert_eq!((clip(&mut ws, "first").gain_db, clip(&mut ws, "second").gain_db), (-6.0, 0.0));
    let inspected = serde_json::to_value(ws.timeline_inspect(P, None, None, None).unwrap()).unwrap();
    assert!(inspected.to_string().contains("\"gain_db\":-6.0"), "timeline_inspect shows the level: {inspected}");

    // Every sample of the clip is the source times 10^(-6/20), formed in 64 bits and rounded once.
    let factor = 10f64.powf(-6.0 / 20.0);
    let first = mix(&mut ws, Some(vec![0]));
    assert_eq!(first.len(), 3 * RATE as usize * 2);
    for (n, got) in first.iter().enumerate().take(2 * RATE as usize * 2) {
        assert_eq!(got.to_bits(), ((a[n] as f64 * factor) as f32).to_bits(), "value {n}");
    }
    assert!(same(&mix(&mut ws, Some(vec![1])), &plain_second), "the other clip is untouched");
    let both = mix(&mut ws, None);
    assert!(same(&both[..RATE as usize * 2], &first[..RATE as usize * 2]) && !same(&both, &plain));

    // With a fade and a level change on the same clip the three multiply, once.
    let shaped = ws
        .edit_apply(
            P,
            set.revision,
            &[Op::SetFade { clip: "first".into(), fade_in: Some(t(1, 4)), fade_out: None }, op(json!({ "op": "set_gain", "clip": "first", "id": "word", "start": "1/8", "end": 1, "gain_db": 3 }))],
            None,
            None,
        )
        .unwrap();
    let first = mix(&mut ws, Some(vec![0]));
    let (fade, word) = (RATE / 4, (RATE / 8, RATE));
    for n in 0..2 * RATE {
        let rise = if n < fade { (n + 1) as f64 / (fade + 1) as f64 } else { 1.0 };
        let change = if word.0 <= n && n < word.1 { 10f64.powf(3.0 / 20.0) } else { 1.0 };
        let level = rise * change * factor;
        for side in 0..2 {
            let at = n as usize * 2 + side;
            assert_eq!(first[at].to_bits(), ((a[at] as f64 * level) as f32).to_bits(), "sample {n}");
        }
    }

    // Undo by undo it goes back, and 0 is the same state as never having set it.
    let undone = ws.edit_undo(P, shaped.revision).unwrap();
    let back = ws.edit_undo(P, undone.revision).unwrap();
    assert_eq!(back.state_hash, base_hash);
    assert!(same(&mix(&mut ws, Some(vec![0])), &plain_first));
    let again = ws.edit_apply(P, back.revision, &[Op::SetClipGain { clip: "first".into(), gain_db: 12.5 }], None, None).unwrap();
    let zero = ws.edit_apply(P, again.revision, &[Op::SetClipGain { clip: "first".into(), gain_db: -0.0 }], None, None).unwrap();
    assert_eq!(zero.state_hash, base_hash, "a level of 0 is not stored");
    assert!(same(&mix(&mut ws, None), &plain));
}

#[test]
fn the_level_stays_with_the_clip() {
    let root = Root::new("stays");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let base = two_clips(&mut ws);
    let mut rev = ws.edit_apply(P, base, &[Op::SetClipGain { clip: "first".into(), gain_db: -9.0 }], None, None).unwrap().revision;
    let before = mix(&mut ws, Some(vec![0]));
    let mut apply = |ws: &mut Workspace, ops: &[Op]| -> tomada::Result<()> {
        let done = ws.edit_apply(P, rev, ops, None, None)?;
        rev = done.revision;
        Ok(())
    };

    // A trim of either edge is allowed and keeps the level: what is left sounds as it did.
    apply(&mut ws, &[op(json!({ "op": "trim_clip", "id": "first", "edge": "start", "to": "1/2" })), op(json!({ "op": "trim_clip", "id": "first", "edge": "end", "to": "3/2" }))]).unwrap();
    assert_eq!(clip(&mut ws, "first").gain_db, -9.0);
    let trimmed = mix(&mut ws, Some(vec![0]));
    let (from, to) = (RATE as usize, 3 * RATE as usize);
    assert!(same(&trimmed[from..to], &before[from..to]) && trimmed[..from].iter().all(|s| *s == 0.0));

    // A cut gives both parts the level and changes no sample; the parts join again.
    apply(&mut ws, &[op(json!({ "op": "split_clip", "id": "first", "at": 1, "new_id": "rest" }))]).unwrap();
    assert_eq!((clip(&mut ws, "first").gain_db, clip(&mut ws, "rest").gain_db), (-9.0, -9.0));
    assert!(same(&mix(&mut ws, Some(vec![0])), &trimmed));
    apply(&mut ws, &[Op::SetClipGain { clip: "rest".into(), gain_db: -3.0 }]).unwrap();
    let apart = apply(&mut ws, &[op(json!({ "op": "join_clips", "id": "first", "next": "rest" }))]).unwrap_err();
    assert!(apart.code == Code::InvalidOp && apart.message.contains("set_clip_gain"), "{apart:?}");
    apply(&mut ws, &[Op::SetClipGain { clip: "rest".into(), gain_db: -9.0 }, op(json!({ "op": "join_clips", "id": "first", "next": "rest" }))]).unwrap();
    assert!(same(&mix(&mut ws, Some(vec![0])), &trimmed));

    // A move takes it along, and a removed clip comes back with it.
    apply(&mut ws, &[op(json!({ "op": "move_clip", "id": "first", "track": 4 }))]).unwrap();
    assert_eq!(clip(&mut ws, "first").gain_db, -9.0);
    assert!(same(&mix(&mut ws, Some(vec![4])), &trimmed));
    apply(&mut ws, &[op(json!({ "op": "remove_clip", "id": "first" }))]).unwrap();
    let restored = ws.edit_undo(P, rev).unwrap();
    assert_eq!(clip(&mut ws, "first").gain_db, -9.0);
    assert!(same(&mix(&mut ws, Some(vec![4])), &trimmed));

    // The export says the level does not travel.
    let export = ws.timeline_export(P, "cut.otio", Some(restored.revision), false, false).unwrap();
    assert!(export.report.dropped.iter().any(|n| n.item == "first" && n.note.contains("-9 dB")), "{:?}", export.report.dropped);
    // Every state on the way replays.
    ws.project_replay(P).unwrap();
}

#[test]
fn what_a_clip_level_refuses() {
    let root = Root::new("refuses");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let base = two_clips(&mut ws);
    let picture = ws.media_import(P, "v.mkv").unwrap().hash;
    let rev = ws.edit_apply(P, base, &[op(json!({ "op": "add_clip", "id": "shot", "media": picture, "stream": "video", "track": 0, "start": 0, "duration": 1 }))], None, None).unwrap().revision;
    let mut refused = |gain: Op, part: &str| {
        let e = ws.edit_apply(P, rev, &[gain], None, None).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(part), "{e:?}");
    };
    refused(Op::SetClipGain { clip: "shot".into(), gain_db: -3.0 }, "needs an audio clip");
    refused(Op::SetClipGain { clip: "first".into(), gain_db: 24.5 }, "between -120 and 24");
    refused(Op::SetClipGain { clip: "first".into(), gain_db: -121.0 }, "between -120 and 24");
    refused(Op::SetClipGain { clip: "first".into(), gain_db: f64::NAN }, "between -120 and 24");
    refused(Op::SetClipGain { clip: "first".into(), gain_db: 0.0 }, "changes nothing");
    // A clip put back whole is held to the same rules.
    let whole = |id: &str, stream: &str, media: &str, gain: f64| op(json!({ "op": "restore_clip", "clip": { "id": id, "media": media, "stream": stream, "track": if id == "y" { 8 } else { 7 }, "start": "0", "source_in": "0", "duration": "1", "gain_db": gain } }));
    let sound = clip(&mut ws, "first").media;
    let mut refused = |gain: Op, part: &str| {
        let e = ws.edit_apply(P, rev, &[gain], None, None).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(part), "{e:?}");
    };
    refused(whole("x", "audio", &sound, 1e308), "between -120 and 24");
    refused(whole("x", "audio", &sound, 25.0), "between -120 and 24");
    refused(whole("x", "video", &picture, -3.0), "needs an audio clip");
    let put = ws.edit_apply(P, rev, &[whole("x", "audio", &sound, -4.0), whole("y", "audio", &sound, -0.0)], None, None);
    assert_eq!(put.map(|_| (clip(&mut ws, "x").gain_db, clip(&mut ws, "y").gain_db.to_bits())).unwrap(), (-4.0, 0f64.to_bits()));
    let rev = ws.edit_undo(P, rev + 1).unwrap().revision;
    assert!(ws.edit_apply(P, rev, &[Op::SetClipGain { clip: "nobody".into(), gain_db: -3.0 }], None, None).is_err());
    assert_eq!(ws.project_status(P, None).unwrap().revision, rev, "a refusal changes nothing");
}
