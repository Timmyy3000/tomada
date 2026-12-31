//! Keyframes on a video clip: position, scale, rotation, opacity and an
//! effect's radius take their values from keys at clip times, eased into
//! each key by its own easing, and held before the first and after the
//! last. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use tomada::{Animated, CacheConfig, Code, EffectKind, EffectParam, KeyEase, KeyValue, Keyframe, Keyframes, Op, Stream, Time, Workspace};

const P: &str = "keys.toma";
const W: usize = 128;
const H: usize = 36;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-keys-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = |args: &[&str], file: &str| {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success());
        };
        ffmpeg(&["-f", "lavfi", "-i", "color=white:size=128x36:rate=30:duration=2", "-vf", "format=rgb24", "-c:v", "ffv1"], "white.mkv");
        ffmpeg(&["-f", "lavfi", "-i", "color=red:size=128x36:rate=30:duration=2", "-vf", "format=rgb24", "-c:v", "ffv1"], "red.mkv");
        ffmpeg(&["-f", "lavfi", "-i", "color=white:size=128x36:rate=24:duration=3", "-vf", "format=rgb24", "-c:v", "ffv1"], "white24.mkv");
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

fn t(n: i64, d: i64) -> Time {
    Time::new(n, d).unwrap()
}

fn add(id: &str, media: &str, track: u32) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Video, track: Some(track), start: Time::ZERO, source_in: Time::ZERO, duration: Time::int(2), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

fn key(clip: &str, property: Animated, at: Time, value: Option<f64>, ease: Option<KeyEase>) -> Op {
    Op::SetKeyframe { on: None, clip: Some(clip.into()), layer: None, property, effect: None, param: None, at, value: value.map(KeyValue::Number), ease }
}

fn lanes(ws: &mut Workspace, clip: &str) -> Vec<Keyframes> {
    ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().find(|c| c.id == clip).unwrap().keyframes
}

fn frame(ws: &mut Workspace, revision: i64, k: i64) -> Vec<u8> {
    let (_, rgb) = ws.render_frame_pixels(P, Some(revision), k).unwrap();
    let (_, clean) = ws.render_frame_pixels_clean(P, Some(revision), k).unwrap();
    assert_eq!(rgb, clean, "frame {k}: the cached frame is the frame drawn from the project alone");
    rgb
}

/// How wide the white picture is on the middle row, in pixels, counting
/// partly covered ones in part.
fn width(rgb: &[u8]) -> f64 {
    let row = H / 2 * W;
    (0..W).map(|x| rgb[(row + x) * 3] as f64 / 255.0).sum()
}

#[test]
fn scale_keys_ease_into_each_key_and_hold_outside_them() {
    let root = Root::new("ease");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let white = ws.media_import(P, "white.mkv").unwrap().hash;
    let made = ws.edit_apply(P, 0, &[add("w", &white, 0)], None, None).unwrap();
    // 0.3 at 1/3 s (frame 10) to 0.6 at 4/3 s (frame 40).
    let keyed = ws.edit_apply(P, made.revision, &[key("w", Animated::Scale, t(1, 3), Some(0.3), None), key("w", Animated::Scale, t(4, 3), Some(0.6), None)], None, None).unwrap();
    let lane = &lanes(&mut ws, "w")[0];
    assert_eq!((lane.property, lane.keys.len(), lane.keys[1].ease), (Animated::Scale, 2, KeyEase::Linear), "a new key eases in linearly");
    let near = |got: f64, want: f64, why: &str| assert!((got - want).abs() <= 1.5, "{why}: {got:.2} px, want {want:.2}");
    near(width(&frame(&mut ws, keyed.revision, 0)), 0.3 * W as f64, "before the first key it holds the first");
    near(width(&frame(&mut ws, keyed.revision, 10)), 0.3 * W as f64, "on the first key");
    near(width(&frame(&mut ws, keyed.revision, 55)), 0.6 * W as f64, "after the last key it holds the last");
    // Frame 16 is p = 0.2 of the way.
    let mut revision = keyed.revision;
    for (ease, p) in [(KeyEase::Linear, 0.2), (KeyEase::EaseIn, 0.04), (KeyEase::EaseOut, 0.36), (KeyEase::Smooth, 3.0 * 0.04 - 2.0 * 0.008)] {
        if ease != KeyEase::Linear {
            revision = ws.edit_apply(P, revision, &[key("w", Animated::Scale, t(4, 3), None, Some(ease))], None, None).unwrap().revision;
        }
        near(width(&frame(&mut ws, revision, 16)), (0.3 + 0.3 * p) * W as f64, &format!("{ease:?}"));
    }
    // The first key's easing is kept and changes nothing.
    let first_eased = ws.edit_apply(P, revision, &[key("w", Animated::Scale, t(1, 3), None, Some(KeyEase::EaseIn))], None, None).unwrap();
    assert_eq!(frame(&mut ws, first_eased.revision, 16), frame(&mut ws, revision, 16));

    // While a property has keys, its static value is not used; it is again when they are gone.
    let static_scale = ws.edit_apply(P, first_eased.revision, &[Op::SetTransform { clip: "w".into(), x: None, y: None, scale: Some(0.9), rotation: None, opacity: None, framing: None, zoom: None }], None, None).unwrap();
    assert_eq!(frame(&mut ws, static_scale.revision, 16), frame(&mut ws, first_eased.revision, 16));
    let cleared = ws.edit_apply(P, static_scale.revision, &[Op::ClearKeyframes { clip: Some("w".into()), layer: None, property: Animated::Scale, effect: None, param: None }], None, None).unwrap();
    near(width(&frame(&mut ws, cleared.revision, 16)), 0.9 * W as f64, "the static scale");
    assert!(lanes(&mut ws, "w").is_empty());
    let back = ws.edit_undo(P, cleared.revision).unwrap();
    assert_eq!(lanes(&mut ws, "w")[0].keys.len(), 2);
    assert_eq!(frame(&mut ws, back.revision, 16), frame(&mut ws, first_eased.revision, 16));
}

#[test]
fn every_property_animates_and_the_lanes_follow_their_clip() {
    let root = Root::new("lanes");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let red = ws.media_import(P, "red.mkv").unwrap().hash;
    let white = ws.media_import(P, "white.mkv").unwrap().hash;
    let made = ws.edit_apply(P, 0, &[add("under", &red, 0), add("v", &white, 1), Op::AddEffect { clip: Some("v".into()), layer: None, group: None, effect: EffectKind::Blur, hash: None, radius: Some(0.0), params: None, follow: None, id: Some("fx".into()), index: None, bypass: false, keyframes: vec![] }], None, None).unwrap();
    let still = frame(&mut ws, made.revision, 20);

    let point = |x: f64, y: f64| KeyValue::Point { x, y };
    let radius = |at: Time, v: f64| Op::SetKeyframe { on: None, clip: Some("v".into()), layer: None, property: Animated::Effect, effect: Some("fx".into()), param: Some(EffectParam::Radius), at, value: Some(KeyValue::Number(v)), ease: None };
    let keyed = ws
        .edit_apply(P, made.revision, &[
            Op::SetKeyframe { on: None, clip: Some("v".into()), layer: None, property: Animated::Position, effect: None, param: None, at: Time::ZERO, value: Some(point(0.0, 0.0)), ease: None },
            Op::SetKeyframe { on: None, clip: Some("v".into()), layer: None, property: Animated::Position, effect: None, param: None, at: Time::int(1), value: Some(point(40.0, -10.0)), ease: Some(KeyEase::Smooth) },
            key("v", Animated::Scale, Time::ZERO, Some(0.5), None),
            key("v", Animated::Rotation, Time::ZERO, Some(0.0), None),
            key("v", Animated::Rotation, Time::int(1), Some(90.0), None),
            key("v", Animated::Opacity, Time::ZERO, Some(1.0), None),
            key("v", Animated::Opacity, Time::int(1), Some(0.25), None),
            radius(Time::ZERO, 0.0),
            radius(Time::int(1), 12.0),
        ], None, None)
        .unwrap();
    let order: Vec<Animated> = lanes(&mut ws, "v").iter().map(|l| l.property).collect();
    assert_eq!(order, [Animated::Position, Animated::Scale, Animated::Rotation, Animated::Opacity, Animated::Effect], "lanes are kept in one order");
    // Frame 0 is every lane's first key: half size, at rest, unblurred.
    let at_rest = ws.edit_apply(P, keyed.revision, &[Op::SetTransform { clip: "v".into(), x: None, y: None, scale: Some(0.5), rotation: None, opacity: None, framing: None, zoom: None }], None, None).unwrap();
    let mut seen = Vec::new();
    for k in [0, 10, 20, 30, 45] {
        seen.push(frame(&mut ws, keyed.revision, k));
    }
    assert_ne!(seen[2], still);
    for pair in seen.windows(2).take(3) {
        assert_ne!(pair[0], pair[1], "every frame of a change is drawn as it is then");
    }
    assert_eq!(seen[3], seen[4], "after the last keys everything holds");
    // A static transform under keyed properties draws the same; scale is the static 0.5 here.
    assert_eq!(frame(&mut ws, at_rest.revision, 0), seen[0]);

    // A diff names the clip.
    let diff = ws.timeline_diff(P, made.revision, keyed.revision).unwrap();
    assert_eq!(diff.clips.changed.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["v"]);

    // Trimming the start keeps each key on its picture: a key at 1 s is at 2/3 s
    // after 1/3 s is trimmed, and a key that ends up before the clip is kept.
    let trimmed = ws.edit_apply(P, at_rest.revision, &[Op::TrimClip { id: "v".into(), edge: tomada::Edge::Start, to: Some(t(1, 3)), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }], None, None).unwrap();
    let scale_lane = lanes(&mut ws, "v").into_iter().find(|l| l.property == Animated::Rotation).unwrap();
    assert_eq!(scale_lane.keys.iter().map(|k| k.at).collect::<Vec<_>>(), [t(-1, 3), t(2, 3)]);
    assert_eq!(frame(&mut ws, trimmed.revision, 20), seen[2], "frame 20 shows the same picture of the same moment");
    // A comparison counts keyed frames as affected, and a trim that keeps each key
    // on its picture changes only the frames it cuts away.
    let compared = serde_json::to_value(ws.render_compare(P, made.revision, keyed.revision, None, None).unwrap()).unwrap();
    assert_eq!((&compared["affected_frames"], &compared["unexpected_frames"]), (&serde_json::json!([[0, 60]]), &serde_json::json!([])), "{compared}");
    let compared = serde_json::to_value(ws.render_compare(P, at_rest.revision, trimmed.revision, None, None).unwrap()).unwrap();
    assert_eq!((&compared["affected_frames"], &compared["unexpected_frames"]), (&serde_json::json!([[0, 10]]), &serde_json::json!([])), "{compared}");
    // A cuts-only export says the animation does not travel.
    let export = serde_json::to_value(ws.timeline_export(P, "cut.otio", Some(keyed.revision), false, false).unwrap()).unwrap();
    let dropped: Vec<&str> = export["report"]["dropped"].as_array().unwrap().iter().filter(|n| n["item"] == "v").filter_map(|n| n["note"].as_str()).collect();
    assert!(dropped.iter().any(|n| n.contains("keyframes of this clip (position, scale, rotation, opacity, \"fx\" radius)")), "{dropped:?}");
    let untrimmed = ws.edit_undo(P, trimmed.revision).unwrap();

    // A split keeps every key on both halves, the second's shifted; they join again.
    let split = ws.edit_apply(P, untrimmed.revision, &[Op::SplitClip { id: "v".into(), at: Some(t(1, 2)), frame: None, new_id: Some("v2".into()), source_in: None, alone: false, links: None }], None, None).unwrap();
    let second = lanes(&mut ws, "v2").into_iter().find(|l| l.property == Animated::Opacity).unwrap();
    assert_eq!(second.keys.iter().map(|k| k.at).collect::<Vec<_>>(), [t(-1, 2), t(1, 2)]);
    for k in [10, 20, 30] {
        assert_eq!(frame(&mut ws, split.revision, k), seen[k as usize / 10], "a split changes no frame");
    }
    let joined = ws.edit_apply(P, split.revision, &[Op::JoinClips { id: "v".into(), next: "v2".into(), alone: false, link: None }], None, None).unwrap();
    assert_eq!(frame(&mut ws, joined.revision, 20), seen[2]);
    let split = ws.edit_undo(P, joined.revision).unwrap();
    let moved = ws.edit_apply(P, split.revision, &[Op::MoveKeyframe { clip: Some("v2".into()), layer: None, property: Animated::Opacity, effect: None, param: None, from: t(1, 2), to: t(1, 4) }], None, None).unwrap();
    let refused = ws.edit_apply(P, moved.revision, &[Op::JoinClips { id: "v".into(), next: "v2".into(), alone: false, link: None }], None, None).unwrap_err();
    assert!(refused.message.contains("keyframes"), "{refused:?}");

    // Removing the effect takes its lane; undoing puts both back.
    let head = ws.edit_undo(P, moved.revision).unwrap();
    let head = ws.edit_undo(P, head.revision).unwrap();
    let removed = ws.edit_apply(P, head.revision, &[Op::RemoveEffect { clip: Some("v".into()), layer: None, group: None, id: "fx".into() }], None, None).unwrap();
    assert!(lanes(&mut ws, "v").iter().all(|l| l.property != Animated::Effect));
    let restored = ws.edit_undo(P, removed.revision).unwrap();
    assert_eq!(lanes(&mut ws, "v").iter().filter(|l| l.property == Animated::Effect).count(), 1);
    assert_eq!(frame(&mut ws, restored.revision, 20), seen[2]);
    let replay = ws.project_replay(P).unwrap();
    assert_eq!(replay.state_hash, ws.project_status(P, None).unwrap().state_hash);
}

#[test]
fn keyframe_ops_change_one_key_and_refuse_what_they_cannot_do() {
    let root = Root::new("ops");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let white = ws.media_import(P, "white.mkv").unwrap().hash;
    let made = ws.edit_apply(P, 0, &[add("w", &white, 0), key("w", Animated::Opacity, Time::ZERO, Some(1.0), None), key("w", Animated::Opacity, Time::int(1), Some(0.5), Some(KeyEase::EaseOut))], None, None).unwrap();
    let keys = |ws: &mut Workspace| lanes(ws, "w")[0].keys.clone();
    let k = |at: Time, value: f64, ease: KeyEase| Keyframe { at, value: KeyValue::Number(value), ease, on: None };

    // A value alone keeps the easing; an easing alone keeps the value.
    let r = ws.edit_apply(P, made.revision, &[key("w", Animated::Opacity, Time::int(1), Some(0.25), None)], None, None).unwrap();
    assert_eq!(keys(&mut ws)[1], k(Time::int(1), 0.25, KeyEase::EaseOut));
    let r = ws.edit_apply(P, r.revision, &[Op::MoveKeyframe { clip: Some("w".into()), layer: None, property: Animated::Opacity, effect: None, param: None, from: Time::int(1), to: t(3, 2) }], None, None).unwrap();
    assert_eq!(keys(&mut ws)[1], k(t(3, 2), 0.25, KeyEase::EaseOut), "a moved key keeps its value and easing");
    let r = ws.edit_apply(P, r.revision, &[Op::RemoveKeyframe { clip: Some("w".into()), layer: None, property: Animated::Opacity, effect: None, param: None, at: Time::ZERO }], None, None).unwrap();
    assert_eq!(keys(&mut ws).len(), 1);
    let whole = vec![k(Time::ZERO, 0.0, KeyEase::Linear), k(Time::int(2), 1.0, KeyEase::Smooth)];
    let r = ws.edit_apply(P, r.revision, &[Op::SetKeyframes { clip: Some("w".into()), layer: None, property: Animated::Opacity, effect: None, param: None, keys: whole.clone(), part: None, repeat: None }], None, None).unwrap();
    assert_eq!(keys(&mut ws), whole, "a whole lane replaced at once");
    for _ in 0..4 {
        let tip = ws.project_status(P, None).unwrap().revision;
        ws.edit_undo(P, tip).unwrap();
    }
    assert_eq!(keys(&mut ws), [k(Time::ZERO, 1.0, KeyEase::Linear), k(Time::int(1), 0.5, KeyEase::EaseOut)], "undone, key by key");
    let head = ws.project_status(P, None).unwrap().revision;
    assert!(head > r.revision);

    let op = |property: Animated, at: Time, value: Option<KeyValue>| Op::SetKeyframe { on: None, clip: Some("w".into()), layer: None, property, effect: None, param: None, at, value, ease: None };
    let n = |v: f64| Some(KeyValue::Number(v));
    for (op, why) in [
        (op(Animated::Scale, Time::ZERO, None), "a new key needs a value"),
        (op(Animated::Scale, t(-1, 30), n(1.0)), "a new key before the clip"),
        (op(Animated::Scale, t(61, 30), n(1.0)), "a new key after the clip"),
        (op(Animated::Scale, Time::ZERO, n(0.0)), "a scale out of range"),
        (op(Animated::Opacity, Time::int(1), n(1.5)), "an opacity out of range"),
        (op(Animated::Rotation, Time::ZERO, n(f64::NAN)), "not a number"),
        (op(Animated::Position, Time::ZERO, n(3.0)), "a position is a point"),
        (op(Animated::Scale, Time::ZERO, Some(KeyValue::Point { x: 1.0, y: 1.0 })), "a scale is a number"),
        (op(Animated::Position, Time::ZERO, Some(KeyValue::Point { x: 1e9, y: 0.0 })), "a position out of range"),
        (op(Animated::Opacity, Time::int(1), n(0.5)), "changes nothing"),
        (op(Animated::Effect, Time::ZERO, n(4.0)), "an effect lane needs an effect and a parameter"),
        (Op::SetKeyframe { on: None, clip: Some("w".into()), layer: None, property: Animated::Effect, effect: Some("none".into()), param: Some(EffectParam::Radius), at: Time::ZERO, value: n(4.0), ease: None }, "no such effect"),
        (Op::SetKeyframe { on: None, clip: Some("w".into()), layer: None, property: Animated::Scale, effect: Some("none".into()), param: None, at: Time::ZERO, value: n(1.0), ease: None }, "an effect named on a transform lane"),
        (Op::MoveKeyframe { clip: Some("w".into()), layer: None, property: Animated::Opacity, effect: None, param: None, from: Time::ZERO, to: Time::int(1) }, "onto another key"),
        (Op::MoveKeyframe { clip: Some("w".into()), layer: None, property: Animated::Opacity, effect: None, param: None, from: t(1, 2), to: Time::int(1) }, "no key to move"),
        (Op::MoveKeyframe { clip: Some("w".into()), layer: None, property: Animated::Opacity, effect: None, param: None, from: Time::ZERO, to: Time::int(3) }, "moved off the clip"),
        (Op::RemoveKeyframe { clip: Some("w".into()), layer: None, property: Animated::Opacity, effect: None, param: None, at: t(1, 2) }, "no key to remove"),
        (Op::ClearKeyframes { clip: Some("w".into()), layer: None, property: Animated::Scale, effect: None, param: None }, "no keys to clear"),
        (Op::SetKeyframes { clip: Some("w".into()), layer: None, property: Animated::Scale, effect: None, param: None, keys: vec![k(Time::ZERO, 1.0, KeyEase::Linear), k(Time::ZERO, 2.0, KeyEase::Linear)], part: None, repeat: None }, "two keys at one time"),
    ] {
        let refused = ws.edit_apply(P, head, &[op], None, None).expect_err(why);
        assert_eq!(refused.code, Code::InvalidOp, "{why}: {refused:?}");
    }
    assert_eq!(ws.project_status(P, None).unwrap().revision, head, "a refusal changes nothing");
}

#[test]
fn a_keyed_clip_moved_by_a_frame_is_affected_at_every_frame_whatever_its_source_rate() {
    let root = Root::new("move");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    // 24 frames a second under a 30 frame timeline: some neighbouring frames show one source frame.
    let white = ws.media_import(P, "white24.mkv").unwrap().hash;
    let made = ws.edit_apply(P, 0, &[add("w", &white, 0), key("w", Animated::Scale, Time::ZERO, Some(0.3), None), key("w", Animated::Scale, Time::int(2), Some(0.6), None)], None, None).unwrap();
    let moved = ws.edit_apply(P, made.revision, &[Op::MoveClip { id: "w".into(), start: None, delta_frames: Some(1), track: None, alone: false }], None, None).unwrap();
    let compared = serde_json::to_value(ws.render_compare(P, made.revision, moved.revision, None, None).unwrap()).unwrap();
    assert_eq!(compared["unexpected_frames"], serde_json::json!([]), "{compared}");
    assert_eq!(compared["affected_frames"], serde_json::json!([[0, 61]]), "{compared}");
}

#[test]
fn key_times_are_bounded_so_every_frame_can_be_worked_out() {
    let root = Root::new("bounds");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let white = ws.media_import(P, "white.mkv").unwrap().hash;
    let made = ws.edit_apply(P, 0, &[add("w", &white, 0), Op::AddEffect { clip: Some("w".into()), layer: None, group: None, effect: EffectKind::Blur, hash: None, radius: Some(0.0), params: None, follow: None, id: Some("fx".into()), index: None, bypass: false, keyframes: vec![] }, key("w", Animated::Opacity, Time::ZERO, Some(1.0), None)], None, None).unwrap();
    let before = lanes(&mut ws, "w");
    let k = |at: Time| Keyframe { at, value: KeyValue::Number(0.5), ease: KeyEase::Linear, on: None };
    let lane = |keys: Vec<Keyframe>| Op::SetKeyframes { clip: Some("w".into()), layer: None, property: Animated::Opacity, effect: None, param: None, keys, part: None, repeat: None };
    let far = Time::new(9_000_000_000_000_000_000, 1).unwrap();
    for (op, why) in [
        (lane(vec![k(Time::ZERO), k(far)]), "a key 9e18 s on"),
        (lane(vec![k(Time::ZERO.minus(far).unwrap()), k(Time::int(1))]), "a key 9e18 s before"),
        (lane(vec![k(Time::ZERO), k(Time::int(1_000_001))]), "just past the limit"),
        (lane(vec![k(Time::ZERO), k(t(1, 1_000_001))]), "too fine a fraction"),
        (Op::MoveKeyframe { clip: Some("w".into()), layer: None, property: Animated::Opacity, effect: None, param: None, from: Time::ZERO, to: t(1, 1_000_001) }, "moved to too fine a fraction"),
        (key("w", Animated::Opacity, t(1, 1_000_001), Some(0.5), None), "a new key at too fine a fraction"),
    ] {
        let refused = ws.edit_apply(P, made.revision, &[op], None, None).expect_err(why);
        assert_eq!(refused.code, Code::InvalidOp, "{why}: {refused:?}");
    }
    // restore_clip from a caller is held to the same bound; the clip it would bring back is not there.
    let mut clip = ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().find(|c| c.id == "w").unwrap();
    clip.id = "w2".into();
    clip.start = Time::int(2);
    clip.keyframes[0].keys = vec![k(Time::ZERO), k(far)];
    let refused = ws.edit_apply(P, made.revision, &[Op::RestoreClip { clip: clip.clone() }], None, None).unwrap_err();
    assert_eq!(refused.code, Code::InvalidOp, "{refused:?}");
    assert!(refused.message.contains("key time"), "{refused:?}");
    clip.keyframes[0].keys = vec![k(Time::ZERO), k(Time::int(1))];
    let restored = ws.edit_apply(P, made.revision, &[Op::RestoreClip { clip }], None, None).unwrap();
    let made = ws.edit_undo(P, restored.revision).unwrap();
    assert_eq!(lanes(&mut ws, "w"), before, "a refusal changes no key");
    // At the limit is fine, and every frame between the keys is drawn.
    let edge = ws.edit_apply(P, made.revision, &[lane(vec![k(Time::ZERO.minus(Time::int(1_000_000)).unwrap()), k(t(1_000_000, 1)), k(t(999_999, 1_000_000))])], None, None).unwrap();
    frame(&mut ws, edge.revision, 30);
    ws.timeline_inspect(P, Some(edge.revision), None, None).unwrap();
}

#[test]
fn keyed_blur_radii_count_toward_the_stacked_blur_limit() {
    let root = Root::new("cap");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let white = ws.media_import(P, "white.mkv").unwrap().hash;
    let made = ws.edit_apply(P, 0, &[add("w", &white, 0)], None, None).unwrap();
    let blur = |id: &str| Op::AddEffect { clip: Some("w".into()), layer: None, group: None, effect: EffectKind::Blur, hash: None, radius: Some(10.0), params: None, follow: None, id: Some(id.into()), index: None, bypass: false, keyframes: vec![] };
    let radius = |id: &str, v: f64| Op::SetKeyframe { on: None, clip: Some("w".into()), layer: None, property: Animated::Effect, effect: Some(id.into()), param: Some(EffectParam::Radius), at: Time::int(1), value: Some(KeyValue::Number(v)), ease: None };
    // Four blurs keyed to 100 stack to 200, past 192: the batch is refused whole.
    let mut ops = Vec::new();
    for id in ["a", "b", "c", "d"] {
        ops.extend([blur(id), radius(id, 100.0)]);
    }
    let refused = ws.edit_apply(P, made.revision, &ops, None, None).unwrap_err();
    assert_eq!(refused.code, Code::InvalidOp, "{refused:?}");
    assert!(lanes(&mut ws, "w").is_empty(), "nothing of the batch is kept");
    // Three keyed to 100 and one at 10 is within it (about 173.5) ...
    let three = ws.edit_apply(P, made.revision, &ops[..7], None, None).unwrap();
    assert_eq!(lanes(&mut ws, "w").len(), 3);
    // ... and raising the fourth's static radius to 100 would pass it at the keys.
    let refused = ws.edit_apply(P, three.revision, &[Op::UpdateEffect { clip: Some("w".into()), layer: None, group: None, id: "d".into(), effect: None, hash: None, params: None, follow: None, radius: Some(100.0), bypass: None, index: None }], None, None).unwrap_err();
    assert_eq!(refused.code, Code::InvalidOp, "{refused:?}");
    assert_eq!(ws.project_status(P, None).unwrap().revision, three.revision);
}

#[test]
fn a_keyed_clip_covers_what_is_under_it_only_at_the_frames_it_fills_the_canvas() {
    let root = Root::new("cover");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let red = ws.media_import(P, "red.mkv").unwrap().hash;
    let white = ws.media_import(P, "white.mkv").unwrap().hash;
    // Full size at 0, half size from 1 s.
    let made = ws.edit_apply(P, 0, &[add("under", &red, 0), add("top", &white, 1), key("top", Animated::Scale, Time::ZERO, Some(1.0), None), key("top", Animated::Scale, Time::int(1), Some(0.5), None)], None, None).unwrap();
    let corner = |rgb: &[u8]| [rgb[0], rgb[1], rgb[2]];
    assert_eq!(corner(&frame(&mut ws, made.revision, 0)), [255, 255, 255], "full size: the top clip covers the corner");
    let [r, g, b] = corner(&frame(&mut ws, made.revision, 30));
    assert!(r > 240 && g < 8 && b < 8, "half size: the red clip shows in the corner: {r} {g} {b}");
    let inspect = serde_json::to_value(ws.timeline_inspect(P, Some(made.revision), None, None).unwrap()).unwrap();
    let spans = inspect["video"].as_array().unwrap();
    let pictures = |k: i64| {
        let s = spans.iter().find(|s| s["first_frame"].as_i64().unwrap() <= k && k < s["end_frame"].as_i64().unwrap()).unwrap();
        1 + s.get("under").and_then(|u| u.as_array()).map_or(0, |u| u.len())
    };
    assert_eq!((pictures(0), pictures(1), pictures(30)), (1, 2, 2), "{spans:?}");
}
