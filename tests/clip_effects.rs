//! Effects on a video clip: an ordered stack with ids, applied to the
//! picture at its framed size before the transform. The one effect is a
//! Gaussian blur that repeats the picture's edge past its edge. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use tomada::{CacheConfig, Code, Effect, EffectKind, Op, Stream, Time, Workspace};

const P: &str = "effects.toma";
const W: usize = 128;
const H: usize = 36;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-effects-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = |args: &[&str], file: &str| {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success());
        };
        // Lossless RGB: black on the left half, white on the right.
        ffmpeg(&["-f", "lavfi", "-i", "color=white:size=128x36:rate=30:duration=2", "-vf", "drawbox=x=0:y=0:w=64:h=36:color=black:t=fill,format=rgb24", "-c:v", "ffv1"], "edge.mkv");
        ffmpeg(&["-f", "lavfi", "-i", "color=0x3366cc:size=128x36:rate=30:duration=2", "-vf", "format=rgb24", "-c:v", "ffv1"], "flat.mkv");
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=128x36:rate=30:duration=2", "-c:v", "ffv1"], "busy.mkv");
        ffmpeg(&["-f", "lavfi", "-i", "aevalsrc=0.2*sin(2*PI*220*t):s=48000:d=2", "-c:a", "pcm_f32le", "-ac", "2"], "sound.wav");
        Root(dir.canonicalize().unwrap())
    }

    fn workspace(&self) -> Workspace {
        Workspace::with_cache(&self.0, CacheConfig { dir: Some(self.0.join("cache")), ..Default::default() }).unwrap()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add(id: &str, media: &str, stream: Stream, track: u32) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(2), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

fn blur(clip: &str, id: Option<&str>, radius: f64) -> Op {
    Op::AddEffect { clip: Some(clip.into()), layer: None, group: None, effect: EffectKind::Blur, hash: None, radius: Some(radius), params: None, follow: None, id: id.map(Into::into), index: None, bypass: false, keyframes: vec![] }
}

fn update(clip: &str, id: &str, radius: Option<f64>, bypass: Option<bool>, index: Option<u32>) -> Op {
    Op::UpdateEffect { clip: Some(clip.into()), layer: None, group: None, id: id.into(), effect: None, hash: None, params: None, follow: None, radius, bypass, index }
}

fn effects(ws: &mut Workspace, clip: &str) -> Vec<Effect> {
    ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().find(|c| c.id == clip).unwrap().effects
}

fn pixels(ws: &mut Workspace, revision: i64) -> Vec<u8> {
    let (_, rgb) = ws.render_frame_pixels(P, Some(revision), 3).unwrap();
    let (_, clean) = ws.render_frame_pixels_clean(P, Some(revision), 3).unwrap();
    assert_eq!(rgb, clean, "the cached frame is the frame drawn from the project alone");
    rgb
}

/// What a Gaussian of `sigma` makes of a black-to-white step at x = 64,
/// with the edge repeated: the weights of the taps that land on white.
fn step(sigma: f64, x: usize) -> f64 {
    let radius = (3.0 * sigma).ceil() as i64;
    let w: Vec<f64> = (-radius..=radius).map(|i| (-((i * i) as f64) / (2.0 * sigma * sigma)).exp()).collect();
    let total: f64 = w.iter().sum();
    (-radius..=radius).zip(&w).filter(|(i, _)| (x as i64 + i).clamp(0, W as i64 - 1) >= 64).map(|(_, w)| w).sum::<f64>() / total * 255.0
}

#[test]
fn a_blur_is_a_gaussian_of_radius_over_three_at_the_framed_size() {
    let root = Root::new("gauss");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let edge = ws.media_import(P, "edge.mkv").unwrap().hash;
    let flat = ws.media_import(P, "flat.mkv").unwrap().hash;
    let made = ws.edit_apply(P, 0, &[add("edge", &edge, Stream::Video, 0)], None, None).unwrap();
    let sharp = pixels(&mut ws, made.revision);
    assert_eq!((sharp[63 * 3], sharp[64 * 3]), (0, 255));

    // Radius 30 is σ 10 canvas pixels. Every row is the same step, blurred.
    let blurred = ws.edit_apply(P, made.revision, &[blur("edge", Some("soft"), 30.0)], None, None).unwrap();
    let rgb = pixels(&mut ws, blurred.revision);
    for y in [0, H / 2, H - 1] {
        for x in 0..W {
            let want = step(10.0, x);
            let got = rgb[(y * W + x) * 3] as f64;
            assert!((got - want).abs() <= 2.0, "row {y}, x {x}: {got}, a Gaussian gives {want:.1}");
        }
    }

    // The picture's edge goes on past the edge: a flat picture stays flat, and
    // a blurred clip that fills the canvas still hides the track below.
    let flat_on_top = ws.edit_apply(P, blurred.revision, &[add("flat", &flat, Stream::Video, 1)], None, None).unwrap();
    let plain = pixels(&mut ws, flat_on_top.revision);
    let flat_blurred = ws.edit_apply(P, flat_on_top.revision, &[blur("flat", None, 100.0)], None, None).unwrap();
    let rgb = pixels(&mut ws, flat_blurred.revision);
    assert!(rgb.iter().zip(&plain).all(|(a, b)| a.abs_diff(*b) <= 1), "a flat picture blurred is the same picture");

    // At half scale the blur is half as wide on the canvas: σ 5 about the step's new place.
    let small = ws.edit_apply(P, flat_blurred.revision, &[Op::RemoveClip { id: "flat".into(), alone: false }, Op::SetTransform { clip: "edge".into(), x: None, y: None, scale: Some(0.5), rotation: None, opacity: None, framing: None, zoom: None }], None, None).unwrap();
    let rgb = pixels(&mut ws, small.revision);
    // The picture spans x 32 .. 96 and its step is at 64, as the full-size step is.
    let row = (H / 2) * W;
    for x in 40..88 {
        let want = step(5.0, x);
        let got = rgb[(row + x) * 3] as f64;
        assert!((got - want).abs() <= 6.0, "x {x}: {got}, a Gaussian of σ 5 gives {want:.1}");
    }
    // Two blurs in a stack are one: σ² adds, so 18 and 24 draw as 30.
    let two = ws.edit_apply(P, small.revision, &[Op::RemoveEffect { clip: Some("edge".into()), layer: None, group: None, id: "soft".into() }, blur("edge", Some("a"), 18.0), blur("edge", Some("b"), 24.0), Op::SetTransform { clip: "edge".into(), x: None, y: None, scale: Some(1.0), rotation: None, opacity: None, framing: None, zoom: None }], None, None).unwrap();
    let one = pixels(&mut ws, blurred.revision);
    assert!(pixels(&mut ws, two.revision).iter().zip(&one).all(|(a, b)| a.abs_diff(*b) <= 1));
}

#[test]
fn the_stack_is_ordered_kept_by_id_undone_and_refused_when_wrong() {
    let root = Root::new("stack");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), Some(48000)).unwrap();
    let busy = ws.media_import(P, "busy.mkv").unwrap().hash;
    let sound = ws.media_import(P, "sound.wav").unwrap().hash;
    let made = ws.edit_apply(P, 0, &[add("v", &busy, Stream::Video, 0), add("a", &sound, Stream::Audio, 0)], None, None).unwrap();
    let plain = pixels(&mut ws, made.revision);

    // Assigned ids, the end of the stack by default, and an index.
    let added = ws.edit_apply(P, made.revision, &[blur("v", None, 6.0), blur("v", Some("first"), 3.0), Op::AddEffect { clip: Some("v".into()), layer: None, group: None, effect: EffectKind::Blur, hash: None, radius: Some(9.0), params: None, follow: None, id: Some("mid".into()), index: Some(1), bypass: false, keyframes: vec![] }], None, None).unwrap();
    let ids: Vec<String> = effects(&mut ws, "v").into_iter().map(|e| e.id).collect();
    assert_eq!(ids, [format!("fx-{}-0", added.revision), "mid".into(), "first".into()]);
    let auto = ids[0].clone();
    let stacked = pixels(&mut ws, added.revision);
    assert_ne!(stacked, plain);
    // A comparison counts the blurred frames as affected, none as unexpected.
    let compared = serde_json::to_value(ws.render_compare(P, made.revision, added.revision, None, None).unwrap()).unwrap();
    assert_eq!((&compared["differing_frames"], &compared["affected_frames"], &compared["unexpected_frames"]), (&serde_json::json!([[0, 60]]), &serde_json::json!([[0, 60]]), &serde_json::json!([])), "{compared}");
    // A cuts-only export says the effects do not travel.
    let export = serde_json::to_value(ws.timeline_export(P, "cut.otio", Some(added.revision), false, false).unwrap()).unwrap();
    let dropped: Vec<&str> = export["report"]["dropped"].as_array().unwrap().iter().filter(|n| n["item"] == "v").filter_map(|n| n["note"].as_str()).collect();
    assert!(dropped.iter().any(|n| n.contains("effects of this clip") && n.contains("blur \"mid\"")), "{dropped:?}");

    // Moving one in the stack changes the order, not the picture: blurs add up.
    let moved = ws.edit_apply(P, added.revision, &[update("v", "first", None, None, Some(0))], None, None).unwrap();
    assert_eq!(effects(&mut ws, "v").iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["first", auto.as_str(), "mid"]);
    assert_eq!(pixels(&mut ws, moved.revision), stacked);

    // Bypassed, every one: the picture is the clip's own, and the values stay.
    let bypassed = ws.edit_apply(P, moved.revision, &[update("v", "first", None, Some(true), None), update("v", &auto, None, Some(true), None), update("v", "mid", Some(12.0), Some(true), None)], None, None).unwrap();
    assert_eq!(pixels(&mut ws, bypassed.revision), plain);
    let kept = effects(&mut ws, "v");
    assert!(kept.iter().all(|e| e.bypass) && kept[2].radius == Some(12.0));

    // A diff names the clip; undo puts the stack back exactly; redo again.
    let diff = ws.timeline_diff(P, moved.revision, bypassed.revision).unwrap();
    assert_eq!(diff.clips.changed.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["v"]);
    let undone = ws.edit_undo(P, bypassed.revision).unwrap();
    assert_eq!(pixels(&mut ws, undone.revision), stacked);
    assert_eq!(effects(&mut ws, "v").iter().map(|e| e.bypass).collect::<Vec<_>>(), [false; 3]);
    let redone = ws.edit_redo(P, undone.revision).unwrap();
    assert_eq!(pixels(&mut ws, redone.revision), plain);

    // Removed, and the removal undone: back in its place.
    let removed = ws.edit_apply(P, redone.revision, &[Op::RemoveEffect { clip: Some("v".into()), layer: None, group: None, id: "mid".into() }], None, None).unwrap();
    assert_eq!(effects(&mut ws, "v").len(), 2);
    let back = ws.edit_undo(P, removed.revision).unwrap();
    assert_eq!(effects(&mut ws, "v")[2].id, "mid");

    // A split keeps the stack on both halves; they join back only while it is the same.
    let split = ws.edit_apply(P, back.revision, &[Op::SplitClip { id: "v".into(), at: Some(Time::int(1)), frame: None, new_id: Some("v2".into()), source_in: None, alone: false, links: None }], None, None).unwrap();
    assert_eq!(effects(&mut ws, "v2"), effects(&mut ws, "v"));
    let apart = ws.edit_apply(P, split.revision, &[Op::RemoveEffect { clip: Some("v2".into()), layer: None, group: None, id: "mid".into() }], None, None).unwrap();
    let refused = ws.edit_apply(P, apart.revision, &[Op::JoinClips { id: "v".into(), next: "v2".into(), alone: false, link: None }], None, None).unwrap_err();
    assert!(refused.message.contains("effects differ"), "{refused:?}");

    // Removing a clip with effects and undoing it puts them back.
    let gone = ws.edit_apply(P, apart.revision, &[Op::RemoveClip { id: "v".into(), alone: false }], None, None).unwrap();
    ws.edit_undo(P, gone.revision).unwrap();
    assert_eq!(effects(&mut ws, "v").len(), 3);
    // Blurs add up to at most radius 192, bypassed ones counted: 100, 100, 100 and 92 is 197, with 80 it is 191.
    let tip = ws.project_status(P, None).unwrap().revision;
    let wide = ws.edit_apply(P, tip, &[update("v", "first", Some(100.0), None, None), update("v", &auto, Some(100.0), Some(true), None), update("v", "mid", Some(100.0), None, None)], None, None).unwrap();
    assert_eq!(ws.edit_apply(P, wide.revision, &[blur("v", None, 92.0)], None, None).unwrap_err().code, Code::InvalidOp);
    let wider = ws.edit_apply(P, wide.revision, &[blur("v", None, 80.0)], None, None).unwrap().revision;
    let head = wider;

    for (op, code, why) in [
        (blur("a", None, 4.0), Code::InvalidOp, "an audio clip"),
        (blur("v", None, 100.5), Code::InvalidOp, "past the largest radius"),
        (blur("v", None, -1.0), Code::InvalidOp, "a negative radius"),
        (blur("v", None, f64::NAN), Code::InvalidOp, "not a number"),
        (blur("v", Some("mid"), 4.0), Code::InvalidOp, "an id the clip already has"),
        (blur("v", Some("no spaces"), 4.0), Code::InvalidOp, "a malformed id"),
        (Op::AddEffect { clip: Some("v".into()), layer: None, group: None, effect: EffectKind::Blur, hash: None, radius: Some(4.0), params: None, follow: None, id: None, index: Some(5), bypass: false, keyframes: vec![] }, Code::InvalidOp, "past the end of the stack"),
        (update("v", "nobody", Some(4.0), None, None), Code::InvalidOp, "no such effect"),
        (update("v", "mid", None, None, None), Code::InvalidOp, "nothing to change"),
        (update("v", "mid", Some(100.0), None, None), Code::InvalidOp, "changes nothing"),
        (update("v", "mid", None, None, Some(4)), Code::InvalidOp, "past the end of the stack"),
        (Op::RemoveEffect { clip: Some("v".into()), layer: None, group: None, id: "nobody".into() }, Code::InvalidOp, "no such effect"),
        (blur("nobody", None, 4.0), Code::InvalidOp, "no such clip"),
        (blur("v", None, 100.0), Code::InvalidOp, "the stack would blur more than is drawn"),
        (update("v", &format!("fx-{wider}-0"), Some(100.0), None, None), Code::InvalidOp, "an update would make the stack blur more than is drawn"),
    ] {
        let refused = ws.edit_apply(P, head, &[op], None, None).expect_err(why);
        assert_eq!(refused.code, code, "{why}: {refused:?}");
    }
    assert_eq!(ws.project_status(P, None).unwrap().revision, head, "a refusal changes nothing");

    // The history replays to the same state.
    let replay = ws.project_replay(P).unwrap();
    assert_eq!(replay.state_hash, ws.project_status(P, None).unwrap().state_hash);
}
