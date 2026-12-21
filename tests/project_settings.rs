//! Project settings as undoable edits (decision 0048): canvas size, timeline
//! rates, a target duration and a display name. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use tomada::{Align, AssetKind, Code, Layer, Op, Stream, Time, Workspace};

const P: &str = "settings.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-settings-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/Inter-Bold.otf"), dir.join("Inter-Bold.otf")).unwrap();
        let ffmpeg = |args: &[&str], out: &str| assert!(Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).arg(dir.join(out)).status().unwrap().success());
        ffmpeg(&["-f", "lavfi", "-i", "testsrc=d=3:s=64x36:r=30", "-pix_fmt", "yuv420p", "-c:v", "libx264"], "pic.mp4");
        ffmpeg(&["-f", "lavfi", "-i", "sine=f=440:r=48000:d=3", "-ac", "2", "-c:a", "pcm_s16le"], "tone.wav");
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

fn clip(id: &str, media: &str, stream: Stream, start: Time, duration: Time) -> Op {
    Op::AddClip { id: Some(id.into()), media: media.into(), stream, track: 0, start, source_in: Time::ZERO, duration, gains: vec![], resampler: None, framing: None }
}

fn place(ws: &mut Workspace, id: &str) -> (f64, f64) {
    match ws.project_status(P, None).unwrap().state.layers.iter().find(|l| l.id() == id).unwrap() {
        Layer::Title(t) => (t.x, t.y),
        _ => unreachable!(),
    }
}

#[test]
fn set_canvas_keeps_layers_about_the_centre_and_undoes_exactly() {
    let root = Root::new("canvas");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let font = ws.asset_import(P, "Inter-Bold.otf", AssetKind::Font).unwrap().hash;
    let pic = ws.media_import(P, "pic.mp4").unwrap().hash;
    // 0.1 is not exact in binary: moving it by 14 and back by 14 would not give it back.
    let title = Op::AddTitle { id: Some("t".into()), index: None, text: "HI".into(), font, size_px: 16.0, x: 0.1, y: 26.0, align: Align::Left, color: "#ffffff".into(), opacity: 1.0, tracking_px: 0.0 };
    let made = ws.edit_apply(P, 0, &[title, clip("v", &pic, Stream::Video, Time::ZERO, Time::int(2))], None, None).unwrap();

    let swapped = ws.edit_apply(P, made.revision, &[Op::SetCanvas { width: 36, height: 64, places: vec![] }], None, None).unwrap();
    let status = ws.project_status(P, None).unwrap();
    assert_eq!((status.state.canvas.width, status.state.canvas.height), (36, 64));
    assert_eq!(place(&mut ws, "t"), (0.1 - 14.0, 26.0 + 14.0), "the same offset from the centre");
    assert_eq!(ws.timeline_diff(P, made.revision, swapped.revision).unwrap().sections, ["canvas", "layers"]);
    let (canvas, pixels) = ws.render_frame_pixels(P, None, 15).unwrap();
    assert_eq!((canvas.width, canvas.height, pixels.len()), (36, 64, 36 * 64 * 3), "frames are drawn at the new size");

    let undone = ws.edit_undo(P, swapped.revision).unwrap();
    assert_eq!(undone.state_hash, made.state_hash, "undo puts every layer back bit for bit");
    assert_eq!(place(&mut ws, "t"), (0.1, 26.0));
    let redone = ws.edit_redo(P, undone.revision).unwrap();
    assert_eq!(redone.state_hash, swapped.state_hash);
    assert_eq!(ws.project_replay(P).unwrap().state_hash, swapped.state_hash);

    let same = ws.edit_apply(P, redone.revision, &[Op::SetCanvas { width: 36, height: 64, places: vec![] }], None, None).unwrap_err();
    assert!(same.message.contains("changes nothing"), "{}", same.message);
    let big = ws.edit_apply(P, redone.revision, &[Op::SetCanvas { width: 8192, height: 64, places: vec![] }], None, None).unwrap_err();
    assert_eq!(big.code, Code::InvalidOp);
}

#[test]
fn set_timeline_rates_moves_no_time_and_refuses_a_clip_that_would_hold_no_frame() {
    let root = Root::new("rates");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let pic = ws.media_import(P, "pic.mp4").unwrap().hash;
    let tone = ws.media_import(P, "tone.wav").unwrap().hash;
    // Two clips that touch at an instant that is no frame boundary at 24 fps.
    let made = ws.edit_apply(P, 0, &[clip("a", &pic, Stream::Video, Time::ZERO, t(4, 3)), clip("b", &pic, Stream::Video, t(4, 3), t(2, 3)), clip("s", &tone, Stream::Audio, Time::ZERO, Time::int(2))], None, None).unwrap();
    let before = ws.project_status(P, None).unwrap().state.timeline.unwrap();

    let ntsc = ws.edit_apply(P, made.revision, &[Op::SetTimelineRates { frame_rate: Some(t(24000, 1001)), audio_rate: Some(44100), resamplers: vec![] }], None, None).unwrap();
    let after = ws.project_status(P, None).unwrap().state.timeline.unwrap();
    assert_eq!((after.frame_rate, after.audio_rate), (t(24000, 1001), 44100));
    for (a, b) in before.clips.iter().zip(&after.clips) {
        assert_eq!((&a.id, a.start, a.duration, a.source_in), (&b.id, b.start, b.duration, b.source_in), "no time moves");
    }
    let sound = after.clips.iter().find(|c| c.id == "s").unwrap();
    assert!(sound.resampler.is_some(), "48 kHz sound on a 44.1 kHz timeline is resampled");
    assert_eq!(ws.timeline_diff(P, made.revision, ntsc.revision).unwrap().sections, ["timeline"]);
    // The clips still touch, so every frame across the cut is drawn: frame 31 is a's, 32 is b's.
    for frame in [31, 32] {
        ws.render_frame_pixels(P, None, frame).unwrap();
    }
    ws.render_audio(P, "mix.wav", &tomada::MixOptions { overwrite: true, ..Default::default() }).unwrap();

    let undone = ws.edit_undo(P, ntsc.revision).unwrap();
    assert_eq!(undone.state_hash, made.state_hash);
    assert!(ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.iter().find(|c| c.id == "s").unwrap().resampler.is_none());
    let redone = ws.edit_redo(P, undone.revision).unwrap();
    assert_eq!(redone.state_hash, ntsc.state_hash);
    assert_eq!(ws.project_replay(P).unwrap().state_hash, ntsc.state_hash);

    // A sliver that holds frame 1 at 30 fps (1/30 s) and nothing at 24 fps.
    let sliver = ws.edit_apply(P, redone.revision, &[Op::SetTimelineRates { frame_rate: Some(Time::int(30)), audio_rate: None, resamplers: vec![] }], None, None).unwrap();
    let sliver = ws.edit_apply(P, sliver.revision, &[Op::AddClip { id: Some("x".into()), media: pic.clone(), stream: Stream::Video, track: 1, start: t(1, 100), source_in: Time::ZERO, duration: t(1, 40), gains: vec![], resampler: None, framing: None }], None, None).unwrap();
    let e = ws.edit_apply(P, sliver.revision, &[Op::SetTimelineRates { frame_rate: Some(Time::int(24)), audio_rate: None, resamplers: vec![] }], None, None).unwrap_err();
    assert!(e.message.contains("\"x\"") && e.message.contains("no frame"), "{}", e.message);
    let e = ws.edit_apply(P, sliver.revision, &[Op::SetTimelineRates { frame_rate: None, audio_rate: None, resamplers: vec![] }], None, None).unwrap_err();
    assert!(e.message.contains("changes nothing"), "{}", e.message);

    // A clip that holds a frame only at the new rate: [1/25, 1/25 + 1/200) holds none at 30 fps
    // and frame 1 at 24. The rate change and its undo and redo all go through.
    let tiny = Op::AddClip { id: Some("y".into()), media: pic.clone(), stream: Stream::Video, track: 2, start: t(1, 25), source_in: Time::ZERO, duration: t(1, 200), gains: vec![], resampler: None, framing: None };
    let placed = ws.edit_apply(P, sliver.revision, &[Op::RemoveClip { id: "x".into() }, tiny], None, None).unwrap();
    let slower = ws.edit_apply(P, placed.revision, &[Op::SetTimelineRates { frame_rate: Some(Time::int(24)), audio_rate: None, resamplers: vec![] }], None, None).unwrap();
    let back = ws.edit_undo(P, slower.revision).unwrap();
    assert_eq!(back.state_hash, placed.state_hash, "undo restores 30 fps although y then holds no frame again");
    assert_eq!(ws.edit_redo(P, back.revision).unwrap().state_hash, slower.state_hash);
    assert_eq!(ws.project_replay(P).unwrap().state_hash, slower.state_hash);
}

#[test]
fn target_duration_and_name_are_stored_undoable_and_seen_by_a_diff() {
    let root = Root::new("goal");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let created = ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    assert!(created.state.name.is_none() && created.state.timeline.as_ref().unwrap().target_duration.is_none());

    let goal = ws.edit_apply(P, 0, &[Op::SetTargetDuration { duration: None, frames: Some(90) }], None, None).unwrap();
    assert_eq!(ws.project_status(P, None).unwrap().state.timeline.unwrap().target_duration, Some(Time::int(3)), "90 frames at 30 fps");
    assert_eq!(ws.timeline_diff(P, 0, goal.revision).unwrap().sections, ["timeline"]);
    let named = ws.edit_apply(P, goal.revision, &[Op::SetProjectName { name: Some("Launch cut".into()) }], None, None).unwrap();
    assert_eq!(ws.project_status(P, None).unwrap().state.name.as_deref(), Some("Launch cut"));
    assert_eq!(ws.timeline_diff(P, goal.revision, named.revision).unwrap().sections, ["name"]);
    assert_eq!(ws.edit_undo(P, named.revision).unwrap().state_hash, goal.state_hash);

    for (op, why) in [
        (Op::SetTargetDuration { duration: Some(Time::int(3)), frames: Some(90) }, "both"),
        (Op::SetTargetDuration { duration: Some(Time::ZERO), frames: None }, "more than 0"),
        (Op::SetProjectName { name: Some(" padded".into()) }, "space at either end"),
        (Op::SetProjectName { name: Some("two\nlines".into()) }, "control"),
    ] {
        let head = ws.project_status(P, None).unwrap().head_revision;
        let e = ws.edit_apply(P, head, &[op], None, None).unwrap_err();
        assert_eq!(e.code, Code::InvalidOp, "{why}: {}", e.message);
    }
    let head = ws.project_status(P, None).unwrap().head_revision;
    let cleared = ws.edit_apply(P, head, &[Op::SetTargetDuration { duration: None, frames: None }], None, None).unwrap();
    assert_eq!(cleared.state_hash, created.state_hash, "clearing both leaves the state as created");
}

#[test]
fn a_project_without_settings_edits_keeps_its_hashes() {
    // State and timeline JSON leave the new fields out when unset, so hashes of older projects do not move.
    let root = Root::new("old");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    let created = ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let json = serde_json::to_string(&created.state).unwrap();
    assert!(!json.contains("name") && !json.contains("target_duration"), "{json}");
}

#[test]
fn project_status_takes_detail_full_and_returns_the_same() {
    let root = Root::new("detail");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let run = |ws: &mut Workspace, args: serde_json::Value| ws.execute(serde_json::from_value(serde_json::json!({ "tool": "project_status", "args": args })).unwrap()).unwrap();
    let plain = run(&mut ws, serde_json::json!({ "project": P }));
    let full = run(&mut ws, serde_json::json!({ "project": P, "detail": "full" }));
    assert_eq!(plain, full);
    assert!(serde_json::from_value::<tomada::Request>(serde_json::json!({ "tool": "project_status", "args": { "project": P, "detail": "short" } })).is_err());
}

