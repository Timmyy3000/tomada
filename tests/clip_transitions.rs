//! Dissolves on a cut: the clip coming in is drawn over the one going out
//! with an opacity that rises across the transition, edits that separate or
//! shorten the clips take the transition with them, and undo puts it back.
//! Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use tomada::{CacheConfig, Code, Edge, Op, Stream, Time, Transition, TransitionKind, Workspace};

const P: &str = "transitions.toma";
const W: usize = 64;
const H: usize = 36;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-transitions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ffmpeg = |args: &[&str], file: &str| {
            let status = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(file)).status().expect("run ffmpeg");
            assert!(status.success());
        };
        ffmpeg(&["-f", "lavfi", "-i", "color=white:size=64x36:rate=30:duration=2", "-vf", "format=rgb24", "-c:v", "ffv1"], "white.mkv");
        ffmpeg(&["-f", "lavfi", "-i", "color=red:size=64x36:rate=30:duration=2", "-vf", "format=rgb24", "-c:v", "ffv1"], "red.mkv");
        // Red for its first second, blue for its second.
        ffmpeg(&["-f", "lavfi", "-i", "color=red:size=64x36:rate=30:duration=1", "-f", "lavfi", "-i", "color=blue:size=64x36:rate=30:duration=1", "-filter_complex", "[0][1]concat=n=2:v=1,format=rgb24", "-c:v", "ffv1"], "redblue.mkv");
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

fn clip(id: &str, media: &str, start: Time, source_in: Time, duration: Time) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream: Stream::Video, track: Some(0), start, source_in, duration, gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None }
}

fn dissolve(id: &str, from: &str, to: &str, before: Time, after: Time) -> Op {
    Op::AddTransition { transition: TransitionKind::Dissolve, from: from.into(), to: to.into(), before, after, hash: None, params: None, id: Some(id.into()) }
}

fn transitions(ws: &mut Workspace) -> Vec<Transition> {
    ws.project_status(P, None).unwrap().state.timeline.unwrap().transitions
}

fn frame(ws: &mut Workspace, revision: i64, k: i64) -> Vec<u8> {
    let (_, rgb) = ws.render_frame_pixels(P, Some(revision), k).unwrap();
    let (_, clean) = ws.render_frame_pixels_clean(P, Some(revision), k).unwrap();
    assert_eq!(rgb, clean, "frame {k}: the cached frame is the frame drawn from the project alone");
    rgb
}

/// The colour in the middle of a frame.
fn mid(rgb: &[u8]) -> [u8; 3] {
    let i = (H / 2 * W + W / 2) * 3;
    [rgb[i], rgb[i + 1], rgb[i + 2]]
}

#[test]
fn a_dissolve_draws_the_clip_coming_in_over_the_one_going_out() {
    let root = Root::new("blend");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let red = ws.media_import(P, "red.mkv").unwrap().hash;
    let white = ws.media_import(P, "white.mkv").unwrap().hash;
    let cut = ws.edit_apply(P, 0, &[clip("a", &red, Time::ZERO, Time::ZERO, Time::int(1)), clip("b", &white, Time::int(1), Time::ZERO, Time::int(1))], None, None).unwrap();
    // 6 frames each side of the cut at frame 30: frames 24 to 35.
    let made = ws.edit_apply(P, cut.revision, &[dissolve("x", "a", "b", t(1, 5), t(1, 5))], None, None).unwrap();
    assert_eq!(made.ops[0], dissolve("x", "a", "b", t(1, 5), t(1, 5)));

    let green: Vec<u8> = (22..38).map(|k| mid(&frame(&mut ws, made.revision, k))[1]).collect();
    assert_eq!(&green[..3], &[0, 0, 0], "before the dissolve and at its first frame only a shows: {green:?}");
    assert_eq!(&green[14..], &[255, 255], "from its end only b shows: {green:?}");
    for pair in green[2..14].windows(2) {
        assert!(pair[0] < pair[1], "b comes in a little more each frame: {green:?}");
    }
    for k in [22, 36] {
        assert_eq!(frame(&mut ws, made.revision, k), frame(&mut ws, cut.revision, k), "outside the dissolve the frame is the plain cut");
    }

    // A dissolve with no frames before the cut starts at the cut.
    let after_only = ws.edit_apply(P, made.revision, &[Op::UpdateTransition { id: "x".into(), before: Some(Time::ZERO), after: None, params: None }], None, None).unwrap();
    assert_eq!(mid(&frame(&mut ws, after_only.revision, 29))[1], 0);
    assert_eq!(mid(&frame(&mut ws, after_only.revision, 30))[1], 0, "the cut is its first frame, all a");
    assert!(mid(&frame(&mut ws, after_only.revision, 33))[1] > 0);

    // A retried batch gives its first commit's notes, also for a transition
    // the batch itself added to a timeline that had none.
    let plain = ws.edit_apply(P, after_only.revision, &[Op::RemoveTransition { id: "x".into() }], None, None).unwrap();
    let batch = [dissolve("z", "a", "b", t(1, 5), t(1, 5)), Op::RemoveClip { id: "b".into(), alone: false }];
    let once = ws.edit_apply(P, plain.revision, &batch, Some("retry-z"), None).unwrap();
    assert_eq!(once.notes.len(), 1, "{:?}", once.notes);
    let again = ws.edit_apply(P, plain.revision, &batch, Some("retry-z"), None).unwrap();
    assert!(again.retried);
    assert_eq!(again.notes, once.notes);
}

#[test]
fn past_the_cut_each_clip_plays_on_into_its_source_or_holds_its_edge() {
    let root = Root::new("past");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let redblue = ws.media_import(P, "redblue.mkv").unwrap().hash;
    let white = ws.media_import(P, "white.mkv").unwrap().hash;
    // a plays the red first second; past its out point its source is blue.
    let made = ws
        .edit_apply(P, 0, &[clip("a", &redblue, Time::ZERO, Time::ZERO, Time::int(1)), clip("b", &white, Time::int(1), Time::ZERO, Time::int(1)), dissolve("x", "a", "b", t(1, 5), t(1, 5))], None, None)
        .unwrap();
    let [r, _, b] = mid(&frame(&mut ws, made.revision, 33));
    assert!(b > r, "after the cut a shows its source after its out point, which is blue: {r} {b}");

    // Played from 1 s, a has no source past 2 s: it holds its last (blue) frame.
    let late = ws
        .edit_apply(P, made.revision, &[Op::RemoveTransition { id: "x".into() }, Op::RemoveClip { id: "a".into(), alone: false }, Op::RemoveClip { id: "b".into(), alone: false }, clip("a", &redblue, Time::ZERO, Time::int(1), Time::int(1)), clip("b", &white, Time::int(1), Time::ZERO, Time::int(1)), dissolve("x", "a", "b", t(1, 5), t(1, 5))], None, None)
        .unwrap();
    let [r, _, b] = mid(&frame(&mut ws, late.revision, 33));
    assert!(b > r, "a holds its last (blue) frame under b: {r} {b}");
    // b comes in from before its in point: white has no frames before 0, so it holds its first.
    assert!(mid(&frame(&mut ws, late.revision, 26))[1] > 0);
}

#[test]
fn transition_ops_refuse_what_cannot_be_and_edits_carry_the_transitions() {
    let root = Root::new("edits");
    let mut ws = root.workspace();
    ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
    let red = ws.media_import(P, "red.mkv").unwrap().hash;
    let white = ws.media_import(P, "white.mkv").unwrap().hash;
    let made = ws
        .edit_apply(P, 0, &[
            clip("a", &red, Time::ZERO, Time::ZERO, Time::int(1)),
            clip("b", &white, Time::int(1), Time::ZERO, Time::int(1)),
            clip("c", &red, Time::int(2), Time::ZERO, Time::int(1)),
            clip("gap", &red, Time::int(4), Time::ZERO, Time::int(1)),
            Op::AddClip { id: Some("up".into()), media: white.clone(), stream: Stream::Video, track: Some(1), start: Time::int(1), source_in: Time::ZERO, duration: Time::int(1), gains: vec![], resampler: None, framing: None, still: false, clear: false, sound: None, link: None },
            // A small inset over b, out of the way.
            Op::SetTransform { clip: "up".into(), x: Some(-28.0), y: Some(-14.0), scale: Some(0.1), rotation: None, opacity: None, framing: None, zoom: None },
        ], None, None)
        .unwrap();
    let head = made.revision;
    for (op, why) in [
        (dissolve("x", "a", "c", t(1, 5), t(1, 5)), "the clips do not meet"),
        (dissolve("x", "c", "gap", t(1, 5), t(1, 5)), "a gap between them"),
        (dissolve("x", "a", "up", t(1, 5), t(1, 5)), "another track"),
        (dissolve("x", "b", "a", t(1, 5), t(1, 5)), "the wrong way round"),
        (dissolve("x", "a", "b", t(-1, 5), t(1, 5)), "a negative side"),
        (dissolve("x", "a", "b", Time::ZERO, Time::ZERO), "both sides 0"),
        (dissolve("x", "a", "b", t(6, 5), t(1, 5)), "before longer than from"),
        (dissolve("x", "a", "b", t(1, 5), t(6, 5)), "after longer than to"),
        (dissolve("x", "a", "none", t(1, 5), t(1, 5)), "no such clip"),
        (dissolve("bad id", "a", "b", t(1, 5), t(1, 5)), "a bad id"),
        (Op::UpdateTransition { id: "none".into(), before: Some(t(1, 5)), after: None, params: None }, "no such transition"),
        (Op::RemoveTransition { id: "none".into() }, "no transition to remove"),
        (Op::RestoreTransitions { transitions: vec![], then: Box::new(Op::RemoveClip { id: "gap".into(), alone: false }) }, "the engine's own op"),
    ] {
        let refused = ws.edit_apply(P, head, &[op], None, None).expect_err(why);
        assert_eq!(refused.code, Code::InvalidOp, "{why}: {refused:?}");
    }
    let one = ws.edit_apply(P, head, &[dissolve("x", "a", "b", t(1, 5), t(1, 2))], None, None).unwrap();
    for (op, why) in [
        (dissolve("y", "a", "b", t(1, 5), t(1, 5)), "the cut already has one"),
        (dissolve("x", "b", "c", t(1, 5), t(1, 5)), "an id in use"),
        (dissolve("y", "b", "c", t(3, 5), t(1, 5)), "overlapping on b"),
        (Op::UpdateTransition { id: "x".into(), before: None, after: None, params: None }, "nothing to change"),
        (Op::UpdateTransition { id: "x".into(), before: Some(t(1, 5)), after: None, params: None }, "changes nothing"),
    ] {
        let refused = ws.edit_apply(P, one.revision, &[op], None, None).expect_err(why);
        assert_eq!(refused.code, Code::InvalidOp, "{why}: {refused:?}");
    }
    // Two on b that just meet are fine.
    let two = ws.edit_apply(P, one.revision, &[dissolve("y", "b", "c", t(1, 2), t(1, 5))], None, None).unwrap();
    assert_eq!(transitions(&mut ws).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["x", "y"]);

    // Trimming b's end shortens both of its sides in proportion and breaks the
    // cut to c, which removes y; the notes say so, and undo puts them back.
    let before = transitions(&mut ws);
    let trimmed = ws.edit_apply(P, two.revision, &[Op::TrimClip { id: "b".into(), edge: Edge::End, to: Some(t(13, 10)), delta_frames: None, restore: None, shortens: false, source_in: None, alone: false }], None, None).unwrap();
    let now = transitions(&mut ws);
    assert_eq!(now.len(), 1);
    assert_eq!((now[0].id.as_str(), now[0].before, now[0].after), ("x", t(1, 5), t(3, 10)), "x's after is cut to b's length");
    assert_eq!(trimmed.notes.len(), 2, "{:?}", trimmed.notes);
    assert!(trimmed.notes.iter().any(|n| n.contains("\"y\"") && n.contains("removed")), "{:?}", trimmed.notes);
    assert!(trimmed.notes.iter().any(|n| n.contains("\"x\"") && n.contains("shortened")), "{:?}", trimmed.notes);
    let undone = ws.edit_undo(P, trimmed.revision).unwrap();
    assert_eq!(transitions(&mut ws), before);
    let redone = ws.edit_redo(P, undone.revision).unwrap();
    assert_eq!(transitions(&mut ws), now);
    let undone = ws.edit_undo(P, redone.revision).unwrap();

    // Moving b off a removes x, and the transitions of a batch follow each op.
    let moved = ws.edit_apply(P, undone.revision, &[Op::MoveClip { id: "gap".into(), start: Some(Time::int(5)), delta_frames: None, track: None, alone: false }, Op::MoveClip { id: "c".into(), start: Some(Time::int(3)), delta_frames: None, track: None, alone: false }], None, None).unwrap();
    assert_eq!(transitions(&mut ws).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["x"]);
    assert_eq!(moved.notes.len(), 1, "{:?}", moved.notes);
    let head = ws.edit_undo(P, moved.revision).unwrap().revision;
    assert_eq!(transitions(&mut ws), before);

    // Splitting b keeps x on the first half and y on the second; joining gives them back to b.
    let split = ws.edit_apply(P, head, &[Op::SplitClip { id: "b".into(), at: Some(t(3, 2)), frame: None, new_id: Some("b2".into()), source_in: None, alone: false, links: None }], None, None).unwrap();
    let now = transitions(&mut ws);
    assert_eq!((now[0].to.as_str(), now[1].from.as_str()), ("b", "b2"));
    assert!(split.notes.is_empty(), "{:?}", split.notes);
    let joined = ws.edit_apply(P, split.revision, &[Op::JoinClips { id: "b".into(), next: "b2".into(), alone: false, link: None }], None, None).unwrap();
    assert_eq!(transitions(&mut ws), before);
    assert!(joined.notes.is_empty(), "{:?}", joined.notes);
    // A split inside a side shortens it to the half it lies on.
    let split = ws.edit_apply(P, joined.revision, &[Op::SplitClip { id: "b".into(), at: Some(t(6, 5)), frame: None, new_id: Some("b2".into()), source_in: None, alone: false, links: None }], None, None).unwrap();
    assert_eq!(transitions(&mut ws)[0].after, t(1, 5));
    assert_eq!(split.notes.len(), 1, "{:?}", split.notes);
    let head = ws.edit_undo(P, split.revision).unwrap().revision;

    // Removing a clip removes its transitions; undo restores the clip and them.
    let removed = ws.edit_apply(P, head, &[Op::RemoveClip { id: "b".into(), alone: false }], None, None).unwrap();
    assert!(transitions(&mut ws).is_empty());
    assert_eq!(removed.notes.len(), 2, "{:?}", removed.notes);
    let head = ws.edit_undo(P, removed.revision).unwrap().revision;
    assert_eq!(transitions(&mut ws), before);

    let replay = ws.project_replay(P).unwrap();
    assert_eq!(replay.state_hash, ws.project_status(P, None).unwrap().state_hash);

    // A diff names the transitions section; a comparison counts the dissolve's
    // frames as affected and nothing else; a cuts-only export says it is dropped.
    let diff = ws.timeline_diff(P, made.revision, head).unwrap();
    assert_eq!(diff.sections, ["transitions"]);
    assert!(diff.clips.changed.is_empty());
    let compared = serde_json::to_value(ws.render_compare(P, made.revision, one.revision, None, None).unwrap()).unwrap();
    // x runs from 0.8 s to 1.5 s: frames 24 to 44; frame 24 is all a, so it draws the same.
    assert_eq!((&compared["affected_frames"], &compared["unexpected_frames"]), (&serde_json::json!([[24, 45]]), &serde_json::json!([])), "{compared}");
    let compared = serde_json::to_value(ws.render_compare(P, one.revision, two.revision, None, None).unwrap()).unwrap();
    assert_eq!((&compared["affected_frames"], &compared["unexpected_frames"]), (&serde_json::json!([[45, 66]]), &serde_json::json!([])), "{compared}");
    let export = serde_json::to_value(ws.timeline_export(P, "cut.otio", Some(head), false, false).unwrap()).unwrap();
    let dropped: Vec<&str> = export["report"]["dropped"].as_array().unwrap().iter().filter(|n| n["item"] == "x").filter_map(|n| n["note"].as_str()).collect();
    assert!(dropped.iter().any(|n| n.contains("dissolve from \"a\" to \"b\"")), "{dropped:?}");
}
