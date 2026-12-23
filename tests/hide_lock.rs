//! Hide and lock on video tracks, audio tracks and layers, stored in the
//! project. Every edit goes in as the JSON an agent sends. Needs ffmpeg and a
//! graphics adapter.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use serde_json::{json, Value};
use tomada::{AssetKind, CacheConfig, Code, Op, Time, Workspace};

const P: &str = "locks.toma";
const W: usize = 64;
const H: usize = 36;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-locks-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for color in ["red", "blue"] {
            ffmpeg(
                &[
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("color={color}:size={W}x{H}:rate=30:duration=4"),
                    "-vf",
                    "format=rgb24",
                    "-c:v",
                    "ffv1",
                ],
                dir.join(format!("{color}.mkv")),
            );
        }
        ffmpeg(&["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4"], dir.join("tone.wav"));
        std::fs::write(
            dir.join("dot.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 0H10V10H0Z" fill="#ffffff"/></svg>"##,
        )
        .unwrap();
        Root(dir.canonicalize().unwrap())
    }
}

fn ffmpeg(args: &[&str], out: PathBuf) {
    assert!(Command::new("ffmpeg")
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y"])
        .args(args)
        .arg(out)
        .status()
        .unwrap()
        .success());
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Studio {
    ws: Workspace,
    head: i64,
}

impl Studio {
    /// Red on video track 0 for 2 s, blue over all of it on track 1 for 4 s,
    /// a tone on audio track 0, and a white dot over everything.
    fn new(root: &Root) -> Studio {
        let mut ws = Workspace::with_cache(
            &root.0,
            CacheConfig {
                dir: Some(root.0.join("cache")),
                ..Default::default()
            },
        )
        .unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
        let mut media = |f: &str| ws.media_import(P, f).unwrap().hash;
        let (red, blue, tone) = (media("red.mkv"), media("blue.mkv"), media("tone.wav"));
        let svg = ws.asset_import(P, "dot.svg", AssetKind::Svg).unwrap().hash;
        let mut s = Studio { ws, head: 0 };
        s.edit(json!([
            { "op": "add_clip", "id": "red", "media": red, "stream": "video", "track": 0, "start": 0, "duration": 2 },
            { "op": "add_clip", "id": "blue", "media": blue, "stream": "video", "track": 1, "start": 0, "duration": 4 },
            { "op": "add_clip", "id": "tone", "media": tone, "stream": "audio", "track": 0, "start": 0, "duration": 2 },
            { "op": "add_vector", "id": "dot", "svg": svg, "x": 20, "y": 10 } ]));
        s
    }

    fn try_edit(&mut self, ops: Value) -> tomada::Result<tomada::Commit> {
        let ops: Vec<Op> = serde_json::from_value(ops).expect("ops an agent may send");
        self.ws.edit_apply(P, self.head, &ops, None, None)
    }

    fn edit(&mut self, ops: Value) -> tomada::Commit {
        let commit = self.try_edit(ops).unwrap();
        self.head = commit.revision;
        commit
    }

    fn refused(&mut self, op: Value, needle: &str) {
        let e = self.try_edit(json!([op])).expect_err(&format!("{op} should be refused"));
        assert_eq!(e.code, Code::InvalidOp, "{op}: {e}");
        assert!(e.message.contains(needle), "{op}: {}", e.message);
    }

    fn undo(&mut self) {
        self.head = self.ws.edit_undo(P, self.head).unwrap().revision;
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, Some(self.head)).unwrap().state_hash
    }

    /// The colours of the middle of the dot and of the corner, `r`, `b`, `w` or `k`.
    fn look(&mut self, k: i64) -> [char; 2] {
        let rgb = self.ws.render_frame_pixels(P, Some(self.head), k).unwrap().1;
        assert!(
            rgb == self.ws.render_frame_pixels_clean(P, Some(self.head), k).unwrap().1,
            "frame {k}: cached and clean are one"
        );
        look(&rgb)
    }

    fn inspect(&mut self) -> Value {
        serde_json::to_value(self.ws.timeline_inspect(P, Some(self.head), None, None).unwrap()).unwrap()
    }
}

fn look(rgb: &[u8]) -> [char; 2] {
    [(25, 15), (2, 2)].map(|(x, y)| match rgb[(y * W + x) * 3..][..3].iter().map(|v| *v > 128).collect::<Vec<_>>()[..] {
        [true, true, true] => 'w',
        [true, false, false] => 'r',
        [false, false, true] => 'b',
        _ => 'k',
    })
}

fn track(stream: &str, track: u32, set: Value) -> Value {
    let mut op = json!({ "op": "set_track", "stream": stream, "track": track });
    op.as_object_mut().unwrap().extend(set.as_object().unwrap().clone());
    op
}

fn layer(set: Value) -> Value {
    let mut op = json!({ "op": "set_layer", "layer": "dot" });
    op.as_object_mut().unwrap().extend(set.as_object().unwrap().clone());
    op
}

#[test]
fn what_is_hidden_is_in_no_picture_and_covers_nothing() {
    let root = Root::new("hidden");
    let mut s = Studio::new(&root);
    let plain = s.hash();
    assert_eq!((s.look(10), s.look(90)), (['w', 'b'], ['w', 'b']));
    let video = |s: &mut Studio| s.inspect()["video_tracks"].clone();
    assert_eq!(video(&mut s), json!([{ "track": 0 }, { "track": 1 }]));

    // Blue filled the canvas over red. Hidden, red shows, then nothing; the film is as long as it was.
    s.edit(json!([track("video", 1, json!({ "hidden": true }))]));
    assert_eq!((s.look(10), s.look(90)), (['w', 'r'], ['w', 'k']));
    let seen = s.inspect();
    assert_eq!(
        (&seen["frames"], &seen["video_tracks"][1]),
        (&json!(120), &json!({ "track": 1, "hidden": true }))
    );
    assert_eq!(seen["order"][0]["order"], json!([{ "clip": "red" }, { "layer": "dot" }]));
    let film = s.ws.render_range(P, "film.mkv", Some(s.head), None, None, false, false).unwrap();
    assert_eq!(film.end_frame, 120);
    // An export to another editor leaves it out and says so.
    let export = s.ws.timeline_export(P, "cut.otio", Some(s.head), false, false).unwrap();
    let written = std::fs::read_to_string(root.0.join("cut.otio")).unwrap();
    assert!(written.contains("\"red\"") && !written.contains("\"blue\""));
    assert!(export.report.dropped.iter().any(|n| n.item == "video track 1" && n.note.contains("hidden")));
    // A hidden group is one note, whatever is in it.
    s.edit(json!([layer(json!({ "group": "g" })), { "op": "set_group", "group": "g", "hidden": true }]));
    let report = serde_json::to_string(&s.ws.timeline_export(P, "cut.otio", Some(s.head), true, false).unwrap().report).unwrap();
    assert!(report.contains(r#"{"item":"group g","note":"hidden in the project, so what is in it is not in the file"}"#) && !report.contains("\"dot\""), "{report}");
    s.undo();
    // Of what is not in the file the report says only that, once.
    s.edit(json!([{ "op": "set_transform", "clip": "blue", "x": 3 }, { "op": "split_clip", "id": "blue", "at": 1, "new_id": "blue2" },
        { "op": "add_transition", "id": "tr", "transition": "dissolve", "from": "blue", "to": "blue2", "before": "1/5", "after": "1/5" }, layer(json!({ "hidden": true }))]));
    let report = serde_json::to_string(&s.ws.timeline_export(P, "cut.otio", Some(s.head), true, false).unwrap().report).unwrap();
    assert!(report.contains(r#"{"item":"dot","note":"hidden in the project, so it is not in the file"}"#), "{report}");
    assert!(!["\"blue", "\"tr\""].iter().any(|hidden| report.contains(hidden)) && report.contains("video track 1"), "{report}");
    s.undo();
    // What is not drawn is not needed.
    std::fs::rename(root.0.join("blue.mkv"), root.0.join("away.mkv")).unwrap();
    assert_eq!(s.look(11), ['w', 'r']);
    std::fs::rename(root.0.join("away.mkv"), root.0.join("blue.mkv")).unwrap();

    // The layer too, in a frame and at rest. It is still there to be measured, and still gives its length.
    s.edit(json!([layer(json!({ "hidden": true, "start": 0, "duration": 5 }))]));
    assert_eq!((s.look(10), s.look(130)), (['r', 'r'], ['k', 'k']));
    assert!(s.ws.render_pixels(P, Some(s.head)).unwrap().1.iter().all(|v| *v == 0), "at rest");
    let seen = s.inspect();
    assert_eq!((&seen["frames"], &seen["hidden_layers"]), (&json!(150), &json!(["dot"])));
    let measured = s.ws.layer_inspect_at(P, "dot", Some(s.head), 10).unwrap();
    assert!(measured.hidden && measured.ink_pixels == 100 && measured.order.len() == 1);

    // Below a track as well: hidden there, and then in its place under blue, which fills the canvas.
    s.edit(json!([layer(json!({ "below_track": 1 }))]));
    assert_eq!(s.look(10), ['r', 'r']);
    s.edit(json!([layer(json!({ "hidden": false }))]));
    assert_eq!(s.look(10), ['w', 'r'], "over red, with blue hidden");
    s.edit(json!([track("video", 1, json!({ "hidden": false }))]));
    assert_eq!(s.look(10), ['b', 'b'], "behind blue");
    s.undo();
    s.undo();
    s.undo();

    // Both back by undo, as they were.
    s.undo();
    s.undo();
    assert_eq!((s.hash(), s.look(10)), (plain.clone(), ['w', 'b']));
    // And back by an edit, with nothing left of it in the state.
    s.edit(json!([
        track("video", 1, json!({ "hidden": true, "locked": true })),
        layer(json!({ "hidden": true, "locked": true }))
    ]));
    s.edit(json!([
        track("video", 1, json!({ "hidden": false, "locked": false })),
        layer(json!({ "hidden": false, "locked": false }))
    ]));
    assert_eq!(s.hash(), plain);
    s.ws.project_replay(P).unwrap();
}

/// Hiding is an edit on its branch alone, the same picture from any cache, and a change a comparison names.
#[test]
fn hiding_is_an_edit_like_any_other() {
    let root = Root::new("edit");
    let mut s = Studio::new(&root);
    let from = s.head;
    s.ws.branch_create(P, "other", from).unwrap();
    let ops: Vec<Op> = serde_json::from_value(json!([track("video", 1, json!({ "hidden": true, "locked": true }))])).unwrap();
    let other = s.ws.edit_apply_on(P, "other", from, &ops, None, None).unwrap().revision;
    assert_eq!(s.look(10), ['w', 'b'], "main is as it was");
    assert_eq!(look(&s.ws.render_frame_pixels(P, Some(other), 10).unwrap().1), ['w', 'r']);
    let compared = s.ws.render_compare(P, from, other, None, None).unwrap();
    assert_eq!((compared.differing_frames, compared.unexpected_frames.len()), (vec![[0, 120]], 0));
    let diff = s.ws.timeline_diff(P, from, other).unwrap();
    assert_eq!(diff.sections, ["video_tracks"]);

    // A track takes its hide and lock along when tracks change places.
    s.edit(json!([track("video", 0, json!({ "hidden": true })), { "op": "move_track", "stream": "video", "from": 0, "to": 3 }]));
    assert_eq!(s.inspect()["video_tracks"], json!([{ "track": 0 }, { "track": 3, "hidden": true }]));
    // A dissolve on a hidden track is hidden with it.
    s.edit(json!([{ "op": "split_clip", "id": "blue", "at": 1, "new_id": "blue2" }, { "op": "add_transition", "transition": "dissolve", "from": "blue", "to": "blue2", "before": "1/5", "after": "1/5" },
        track("video", 0, json!({ "hidden": true }))]));
    assert_eq!(s.look(30), ['w', 'k']);
}

#[test]
fn a_locked_track_or_layer_refuses_every_edit() {
    let root = Root::new("locked");
    let mut s = Studio::new(&root);
    let media = s.ws.media_import(P, "red.mkv").unwrap().hash;
    s.edit(json!([{ "op": "split_clip", "id": "blue", "at": 2, "new_id": "blue2" },
        { "op": "add_transition", "id": "tr", "transition": "dissolve", "from": "blue", "to": "blue2", "before": "1/5", "after": "1/5" }]));
    let before = s.hash();
    s.edit(json!([
        track("video", 1, json!({ "locked": true })),
        track("audio", 0, json!({ "locked": true })),
        layer(json!({ "locked": true }))
    ]));
    let seen = s.inspect();
    assert_eq!(
        (&seen["video_tracks"][1], &seen["tracks"][0]["locked"], &seen["locked_layers"]),
        (&json!({ "track": 1, "locked": true }), &json!(true), &json!(["dot"]))
    );
    assert!(s.ws.layer_inspect(P, "dot", Some(s.head)).unwrap().locked);

    let video = "video track 1 is locked; unlock it first with set_track, stream video, track 1, locked false";
    for op in [
        json!({ "op": "move_clip", "id": "blue", "track": 2 }),
        json!({ "op": "move_clip", "id": "red", "track": 1, "start": 5 }),
        json!({ "op": "trim_clip", "id": "blue", "edge": "end", "to": 1 }),
        json!({ "op": "split_clip", "id": "blue", "at": 1 }),
        json!({ "op": "remove_clip", "id": "blue" }),
        json!({ "op": "add_clip", "media": media, "stream": "video", "track": 1, "start": 6, "duration": 1 }),
        json!({ "op": "set_transform", "clip": "blue", "x": 3 }),
        json!({ "op": "add_effect", "clip": "blue", "effect": "blur", "radius": 3 }),
        json!({ "op": "set_mask", "clip": "blue", "mask": { "path": "M0 0H9V9Z" } }),
        json!({ "op": "set_keyframe", "clip": "blue", "property": "opacity", "at": 0, "value": 0 }),
        json!({ "op": "remove_transition", "id": "tr" }),
        json!({ "op": "update_transition", "id": "tr", "before": "1/10" }),
        json!({ "op": "move_track", "stream": "video", "from": 1, "to": 0 }),
    ] {
        s.refused(op, video);
    }
    let audio = "audio track 0 is locked; unlock it first with set_track, stream audio, track 0, locked false";
    for op in [
        json!({ "op": "set_clip_gain", "clip": "tone", "gain_db": -3 }),
        json!({ "op": "set_fade", "clip": "tone", "fade_in": "1/2" }),
        json!({ "op": "set_gain", "clip": "tone", "start": 0, "end": 1, "gain_db": -3 }),
        json!({ "op": "set_track", "track": 0, "gain_db": -3 }),
        json!({ "op": "set_track", "track": 0, "role": "music" }),
        json!({ "op": "set_duck", "track": 0, "by": ["voiceover"], "depth_db": -9 }),
    ] {
        s.refused(op, audio);
    }
    for op in [
        json!({ "op": "update_vector", "id": "dot", "x": 1 }),
        json!({ "op": "remove_layer", "id": "dot" }),
        json!({ "op": "set_keyframe", "layer": "dot", "property": "opacity", "at": 0, "value": 0 }),
        json!({ "op": "set_motion", "layer": "dot", "motion": { "blur": { "base": 1 } } }),
        json!({ "op": "update_path", "layer": "dot", "path": "path-1", "fill": "#ff0000" }),
        layer(json!({ "start": 1 })),
        layer(json!({ "locked": false, "start": 1 })),
    ] {
        s.refused(op, "layer \"dot\" is locked; unlock it first with set_layer, locked false");
    }
    // One locked thing in a batch, such as a ripple over all tracks, refuses all of it.
    let head = s.head;
    let e = s
        .try_edit(json!([{ "op": "move_clip", "id": "red", "start": 1 }, { "op": "move_clip", "id": "blue2", "start": 5 }]))
        .unwrap_err();
    assert!(e.message.starts_with("ops[1]") && e.message.contains(video), "{}", e.message);
    assert_eq!(s.ws.project_status(P, None).unwrap().head_revision, head);

    // What a lock leaves free: hide, mute and the lock itself, everything beside it, and the whole project's size and rates.
    s.edit(json!([
        track("video", 1, json!({ "hidden": true })),
        track("audio", 0, json!({ "muted": true })),
        layer(json!({ "hidden": true }))
    ]));
    s.edit(json!([
        track("video", 1, json!({ "hidden": false })),
        track("audio", 0, json!({ "muted": false })),
        layer(json!({ "hidden": false }))
    ]));
    s.edit(json!([{ "op": "set_transform", "clip": "red", "x": 3 }, { "op": "set_canvas", "width": 80, "height": 36 }, { "op": "set_timeline_rates", "frame_rate": 25 }]));
    // Another track passes it: it gets another number and is as it was, still locked.
    s.edit(json!([{ "op": "move_track", "stream": "video", "from": 0, "to": 1 }]));
    assert_eq!(s.inspect()["video_tracks"], json!([{ "track": 0, "locked": true }, { "track": 1 }]));
    s.refused(json!({ "op": "remove_clip", "id": "blue" }), "video track 0 is locked");

    // Undo goes back through all of it, locked or not, and redo comes forward again.
    let tip = s.hash();
    for _ in 0..5 {
        s.undo();
    }
    assert_eq!(s.hash(), before);
    for _ in 0..5 {
        s.head = s.ws.edit_redo(P, s.head).unwrap().revision;
    }
    assert_eq!(s.hash(), tip);
    // Unlocked and edited in one batch.
    s.edit(json!([track("video", 0, json!({ "locked": false })), { "op": "remove_clip", "id": "blue2" }, layer(json!({ "locked": false })), layer(json!({ "start": 1 })), track("video", 0, json!({ "locked": true }))]));
    s.ws.project_replay(P).unwrap();
}

#[test]
fn what_a_track_cannot_have_is_refused() {
    let root = Root::new("refuse");
    let mut s = Studio::new(&root);
    s.refused(track("video", 0, json!({ "muted": true })), "a video track takes hidden and locked");
    s.refused(track("video", 0, json!({})), "needs hidden or locked");
    s.refused(track("audio", 0, json!({ "hidden": true })), "left out with muted");
    s.refused(track("video", 0, json!({ "hidden": false })), "changes nothing");
    s.refused(track("video", 64, json!({ "hidden": true })), "between 0 and 63");
    s.refused(layer(json!({ "hidden": false })), "changes nothing");
    // A track without clips can be hidden and locked ahead of them.
    s.edit(json!([track("video", 7, json!({ "locked": true }))]));
    s.refused(json!({ "op": "move_clip", "id": "red", "track": 7 }), "video track 7 is locked");
}

/// A hidden layer that is removed comes back hidden, and the history stays whole.
#[test]
fn a_removed_layer_comes_back_as_it_was() {
    let root = Root::new("removed");
    let mut s = Studio::new(&root);
    let mut hashes = vec![s.hash()];
    s.edit(json!([layer(json!({ "hidden": true }))]));
    hashes.push(s.hash());
    s.edit(json!([{ "op": "remove_layer", "id": "dot" }]));
    hashes.push(s.hash());
    for want in [1, 0] {
        s.undo();
        assert_eq!(s.hash(), hashes[want]);
    }
    for want in [1, 2] {
        s.head = s.ws.edit_redo(P, s.head).unwrap().revision;
        assert_eq!(s.hash(), hashes[want]);
    }
    s.ws.project_replay(P).unwrap();
}

/// What is locked is copied once for a batch and kept in step with its ops: every way that could go wrong.
#[test]
fn a_batch_meets_the_locks_its_own_ops_made() {
    let root = Root::new("batch");
    let mut s = Studio::new(&root);
    let media = s.ws.media_import(P, "red.mkv").unwrap().hash;
    let svg = serde_json::to_value(s.ws.project_status(P, None).unwrap()).unwrap()["state"]["layers"][0]["svg"].clone();
    let nudge = json!({ "op": "update_vector", "id": "dot", "x": 1 });
    let shift = |clip: &str| json!({ "op": "set_transform", "clip": clip, "x": 3 });
    let (dot, video) = ("layer \"dot\" is locked", "is locked; unlock it first with set_track, stream video");
    let locked = |on: bool| json!({ "locked": on });
    let named = json!({ "op": "set_project_name", "name": "n" });
    for (ops, at, says) in [
        // Locked, then edited; also with others between, and one that was left out.
        (json!([layer(locked(true)), nudge]), 1, dot),
        (json!([layer(locked(true)), named, { "op": "set_canvas", "width": 80, "height": 36 }, shift("red"), nudge]), 4, dot),
        (json!([layer(locked(true)), layer(locked(true)), nudge]), 2, dot),
        (json!([layer(locked(true)), layer(json!({ "hidden": true })), nudge]), 2, dot),
        (json!([track("video", 1, locked(true)), shift("red"), shift("blue")]), 2, video),
        // The locked track has another number: it is held under that one, and the other is free.
        (json!([track("video", 1, locked(true)), { "op": "move_track", "stream": "video", "from": 0, "to": 1 }, shift("red"), shift("blue")]), 3, "video track 0 is locked"),
        (json!([track("video", 1, locked(true)), { "op": "move_track", "stream": "video", "from": 0, "to": 1 }, { "op": "move_track", "stream": "video", "from": 0, "to": 1 }]), 2, "video track 0 is locked"),
        (json!([track("video", 1, locked(true)), { "op": "add_clip", "media": media, "stream": "video", "track": 1, "start": 6, "duration": 1 }]), 1, video),
        // The same id, on another layer.
        (json!([{ "op": "remove_layer", "id": "dot" }, { "op": "add_vector", "id": "dot", "svg": svg, "x": 5, "y": 5 }, nudge, layer(locked(true)), nudge]), 4, dot),
    ] {
        let mut ops = ops;
        // An op that would change nothing the second time is left out, so the last nudge asks for more.
        if let Some(last) = ops.as_array_mut().unwrap().last_mut().filter(|o| o["op"] == "update_vector") {
            last["x"] = json!(2);
        }
        let e = s.try_edit(ops.clone()).expect_err(&ops.to_string());
        assert!(e.message.starts_with(&format!("ops[{at}]")) && e.message.contains(says), "{ops}: {}", e.message);
    }
    // Unlocked on the way, each is free again.
    s.edit(json!([layer(locked(true)), track("video", 1, locked(true)), layer(locked(false)), nudge, track("video", 1, locked(false)), shift("blue")]));
    s.edit(json!([layer(locked(true))]));
    s.refused(json!({ "op": "update_vector", "id": "dot", "x": 4 }), dot);
    s.edit(json!([layer(locked(false)), { "op": "remove_layer", "id": "dot" }, { "op": "add_vector", "id": "dot", "svg": svg, "x": 5, "y": 5 }, { "op": "update_vector", "id": "dot", "x": 9 }]));
    s.ws.project_replay(P).unwrap();
}

/// A lock is no part of a picture: what was drawn before it is used after it.
#[test]
fn locking_draws_nothing_again() {
    let root = Root::new("kept");
    let mut s = Studio::new(&root);
    let made = |s: &mut Studio, name: &str| {
        let reuse = s.ws.render_range(P, name, Some(s.head), Some(Time::ZERO), Some(Time::new(1, 3).unwrap()), true, false).unwrap().reuse;
        (reuse.rendered, reuse.reused)
    };
    assert!(made(&mut s, "a.mkv").0 > 0);
    let from = s.head;
    for set in [json!({ "locked": true }), json!({ "locked": false })] {
        s.edit(json!([layer(set.clone()), track("video", 1, set.clone()), track("audio", 0, set)]));
        assert_eq!(made(&mut s, "b.mkv"), (0, 10));
        let compared = s.ws.render_compare(P, from, s.head, Some(Time::ZERO), Some(Time::new(1, 3).unwrap())).unwrap();
        assert!(compared.affected_frames.is_empty(), "{:?}", compared.affected_frames);
    }
    s.edit(json!([{ "op": "update_vector", "id": "dot", "x": 21 }]));
    assert!(made(&mut s, "b.mkv").0 > 0, "a change is drawn");
}

/// A project without a timeline has layers too. Only what is about time or tracks needs one.
#[test]
fn a_still_has_layers_to_hide_and_lock() {
    let root = Root::new("still");
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create("still.toma", W as u32, H as u32).unwrap();
    let svg = ws.asset_import("still.toma", "dot.svg", AssetKind::Svg).unwrap().hash;
    let mut head = 0;
    let mut edit = |ws: &mut Workspace, op: Value| {
        let ops: Vec<Op> = serde_json::from_value(json!([op])).unwrap();
        ws.edit_apply("still.toma", head, &ops, None, None).map(|c| head = c.revision)
    };
    edit(&mut ws, json!({ "op": "add_vector", "id": "dot", "svg": svg, "x": 20, "y": 10 })).unwrap();
    let ink = |ws: &mut Workspace| ws.render_pixels("still.toma", None).unwrap().1.iter().filter(|v| **v > 0).count();
    assert_eq!(ink(&mut ws), 300);
    edit(&mut ws, layer(json!({ "hidden": true, "locked": true }))).unwrap();
    assert_eq!(ink(&mut ws), 0);
    let e = edit(&mut ws, json!({ "op": "update_vector", "id": "dot", "x": 1 })).unwrap_err();
    assert!(e.message.contains("layer \"dot\" is locked"), "{e}");
    edit(&mut ws, layer(json!({ "hidden": false, "locked": false }))).unwrap();
    assert_eq!(ink(&mut ws), 300);
    for op in [layer(json!({ "start": 1 })), layer(json!({ "duration": 1 })), layer(json!({ "below_track": 1 })), json!({ "op": "set_keyframe", "layer": "dot", "property": "opacity", "at": 0, "value": 0 })] {
        let e = edit(&mut ws, op.clone()).unwrap_err();
        assert!(e.message.contains("need a timeline"), "{op}: {e}");
    }
    ws.project_replay("still.toma").unwrap();
}

/// How long this thread has run, where the system says; else the time.
fn on_cpu() -> Duration {
    static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let ran = std::fs::read_to_string("/proc/thread-self/schedstat").ok().and_then(|s| s.split(' ').next()?.parse().ok());
    ran.map_or_else(|| BEGAN.get_or_init(std::time::Instant::now).elapsed(), Duration::from_nanos)
}

/// Hundreds of ops on a large project take as long with everything locked as with nothing locked.
#[test]
fn locks_cost_a_large_batch_next_to_nothing() {
    let root = Root::new("speed");
    let mut s = Studio::new(&root);
    let status = serde_json::to_value(s.ws.project_status(P, None).unwrap()).unwrap();
    let svg = status["state"]["layers"][0]["svg"].clone();
    let red = s.ws.media_import(P, "red.mkv").unwrap().hash;
    // 300 clips that meet, so as many cuts, on three tracks; 1,000 layers.
    let clips = (0..300).map(|i| json!({ "op": "add_clip", "id": format!("c{i}"), "media": red, "stream": "video", "track": 2 + i / 100, "start": i % 100, "duration": 1 }));
    s.edit(clips.collect());
    for from in [0, 500] {
        s.edit((from..from + 500).map(|i| json!({ "op": "add_vector", "id": format!("l{i}"), "svg": svg, "x": i, "y": 10 })).collect());
    }
    let nudge = |id: String, x: usize| json!({ "op": "update_vector", "id": id, "x": x });
    let mut worst = Vec::new();
    let mut time = |s: &mut Studio, what: &str, ops: Value| {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        // On a copy, so each run meets the same history. The best of a few: the machine has other work.
        let took = (0..6).map(|_| {
            std::fs::copy(root.0.join(P), root.0.join("run.toma")).unwrap();
            let began = on_cpu();
            s.ws.edit_apply("run.toma", s.head, &ops, None, None).unwrap();
            on_cpu() - began
        }).min().unwrap();
        println!("{what}: {took:?}");
        worst.push((took, what.to_string()));
    };
    let layers: Value = (0..500).map(|i| nudge(format!("l{i}"), i + 1)).collect();
    let moves: Value = (0..500).map(|i| json!({ "op": "set_transform", "clip": format!("c{}", i % 100), "x": i + 1 })).collect();
    let lock = |ids: std::ops::Range<usize>, on: bool| -> Value { ids.map(|i| json!({ "op": "set_layer", "layer": format!("l{i}"), "locked": on })).collect() };
    time(&mut s, "layers, nothing locked", layers.clone());
    time(&mut s, "clips, nothing locked", moves.clone());
    time(&mut s, "locking 500 layers", lock(0..500, true));
    s.edit(lock(999..1000, true));
    time(&mut s, "layers, one layer locked", layers.clone());
    time(&mut s, "clips, one layer locked", moves.clone());
    s.edit(lock(500..999, true));
    s.edit(json!([track("video", 3, json!({ "locked": true })), track("video", 4, json!({ "locked": true }))]));
    time(&mut s, "layers, 500 others and two tracks locked", layers);
    s.edit(lock(0..500, true));
    time(&mut s, "clips, every layer and two tracks locked", moves);
    let captions: Value = (0..500).map(|i| json!({ "op": "set_caption_style", "size": 20 + i % 50 })).collect();
    s.edit(json!([{ "op": "add_cue", "id": "cue", "start": 0, "end": 1, "text": "word" }]));
    time(&mut s, "caption styles, every layer and two tracks locked", captions);
    time(&mut s, "unlocking 500 layers", lock(0..500, false));
    let slow: Vec<_> = worst.iter().filter(|(took, _)| took.as_millis() >= 100).collect();
    assert!(slow.is_empty(), "{slow:?}");
}
