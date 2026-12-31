//! A layer that sticks to a point of a video. Needs ffmpeg and, for the last
//! picture, a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Animated, Code, KeyValue, Op, State, Time, Workspace};

const P: &str = "follow.toma";

struct Desk {
    ws: Workspace,
    root: PathBuf,
    head: i64,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Desk {
    /// A patterned card goes from left to right in 3 s and out of the picture
    /// from 2 s on, 70 pixels a second and then faster.
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("tomada-follow-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let made = Command::new("ffmpeg")
            .current_dir(&root)
            .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "color=0x406080:s=320x180:r=30:d=3,format=gbrp", "-f", "lavfi", "-i", "testsrc=s=64x64:r=1:d=1,format=gbrp"])
            .args(["-filter_complex", "[0][1]overlay=x='if(lt(t,2),20+70*t,160+300*(t-2))':y='40+10*t':format=gbrp:eof_action=repeat,format=bgr0", "-c:v", "ffv1", "card.mkv"])
            .status()
            .expect("run ffmpeg");
        assert!(made.success());
        let mut ws = Workspace::without_cache(&root).unwrap();
        ws.project_create_timeline(P, 640, 360, Time::int(30), None).unwrap();
        let mut desk = Desk { ws, root, head: 0 };
        let card = desk.ws.media_import(P, "card.mkv").unwrap().hash;
        desk.edit(json!([
            { "op": "add_clip", "id": "card", "media": card, "stream": "video", "track": 0, "start": 1, "duration": 3 },
            { "op": "add_vector", "id": "label", "path": "M0 0H30V10H0Z", "x": 200, "y": 60, "start": "3/2" } ]))
            .unwrap();
        desk
    }

    fn edit(&mut self, ops: Value) -> tomada::Result<Vec<String>> {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        let done = self.ws.edit_apply(P, self.head, &ops, None, None)?;
        self.head = done.revision;
        Ok(done.notes)
    }

    fn state(&mut self) -> State {
        self.ws.project_status(P, None).unwrap().state
    }

    /// Where the layer is told to be, `at` timeline seconds.
    fn at(&mut self, at: f64) -> (f64, f64) {
        let state = self.state();
        let staging = state.layers[0].staging().unwrap();
        let keys = &staging.keyframes.iter().find(|l| l.property == Animated::Position).unwrap().keys;
        let own = at - staging.start.as_f64();
        let point = |i: usize| if let KeyValue::Point { x, y } = keys[i].value { (x, y) } else { panic!("no point") };
        let after = keys.iter().position(|k| k.at.as_f64() > own);
        let (a, b) = match after {
            Some(0) => return point(0),
            None => return point(keys.len() - 1),
            Some(i) => (i - 1, i),
        };
        let p = (own - keys[a].at.as_f64()) / (keys[b].at.as_f64() - keys[a].at.as_f64());
        (point(a).0 + (point(b).0 - point(a).0) * p, point(a).1 + (point(b).1 - point(a).1) * p)
    }
}

/// Where the card's corner is on the canvas, twice as large as the video, `t` seconds into it.
fn card(t: f64) -> (f64, f64) {
    ((if t < 2.0 { 20.0 + 70.0 * t } else { 160.0 + 300.0 * (t - 2.0) }) * 2.0, (40.0 + 10.0 * t) * 2.0)
}

/// The clip a follow was measured from, and when.
fn on_clip(f: &tomada::Follow) -> Option<(&str, Time)> {
    if let tomada::Follow::Clip(p) = f { Some((&p.clip, p.at)) } else { None }
}

#[test]
fn a_layer_keeps_its_place_on_what_moves_under_it() {
    let mut desk = Desk::new("sticks");
    // 1 s into the video: the point is inside the card, 40 and 60 from its corner.
    let then = card(1.0);
    let follow = json!([{ "op": "set_layer", "layer": "label", "follow": { "clip": "card", "x": then.0 + 40.0, "y": then.1 + 60.0, "at": 2 } }]);
    let notes = desk.edit(follow.clone()).unwrap();
    let note = notes.iter().find(|n| n.contains("follows the point")).unwrap_or_else(|| panic!("{notes:?}"));
    assert!(note.contains("LOST") && note.contains("send follow again"), "it goes out of the picture: {note}");
    let check = |desk: &mut Desk, moved: (f64, f64), by: f64| {
        for t in [0.5, 0.7, 1.0, 1.4, 1.9, 2.1] {
            let (now, got) = (card(t), desk.at(1.0 + t));
            let want = (200.0 + (now.0 - then.0) * by + moved.0, 60.0 + (now.1 - then.1) * by + moved.1);
            assert!((got.0 - want.0).abs() < 2.5 && (got.1 - want.1).abs() < 2.5, "{t} s: {got:?}, not {want:?}");
        }
    };
    check(&mut desk, (0.0, 0.0), 1.0);
    let state = desk.state();
    let staging = state.layers[0].staging().unwrap();
    assert_eq!(staging.follow.as_ref().and_then(on_clip), Some(("card", Time::int(2))));

    // The reply says what was asked, and not every key.
    let request = serde_json::from_value(json!({ "tool": "edit_apply", "args": { "project": P, "expected_revision": desk.head, "ops": [{ "op": "set_layer", "layer": "label", "follow": { "clip": "card", "x": then.0 + 40.0, "y": then.1 + 62.0, "at": 2 } }] } })).unwrap();
    let reply = desk.ws.execute(request).unwrap();
    desk.head = reply["revision"].as_i64().unwrap();
    assert!(reply["ops"].as_array().unwrap().len() == 1 && reply["ops"][0]["follow"]["clip"] == "card" && reply["notes"].to_string().contains("follows the point"), "{reply}");

    // Nothing is measured again by itself, and asking again does.
    desk.edit(json!([{ "op": "set_transform", "clip": "card", "scale": 0.5 }])).unwrap();
    check(&mut desk, (0.0, 0.0), 1.0);
    let half = |v: f64, middle: f64| middle + (v - middle) / 2.0;
    desk.edit(json!([{ "op": "set_layer", "layer": "label", "follow": { "clip": "card", "x": half(then.0 + 40.0, 320.0), "y": half(then.1 + 60.0, 180.0), "at": 2 } }])).unwrap();
    check(&mut desk, (0.0, 0.0), 0.5);
    let again = desk.head;
    let undone = desk.ws.edit_undo(P, again).unwrap().revision;
    desk.head = undone;
    check(&mut desk, (0.0, 0.0), 1.0);
    // Another file in the clip is told, as the keys are of the old one.
    std::fs::copy(desk.root.join("card.mkv"), desk.root.join("take2.mkv")).unwrap();
    std::fs::OpenOptions::new().append(true).open(desk.root.join("take2.mkv")).and_then(|mut f| std::io::Write::write_all(&mut f, &[0xec, 0x81, 0])).unwrap();
    let take = desk.ws.media_import(P, "take2.mkv").unwrap().hash;
    let notes = desk.edit(json!([{ "op": "replace_media", "clip": "card", "media": take }])).unwrap();
    assert!(notes.iter().any(|n| n.contains("layer \"label\" follows a point of the old file")), "{notes:?}");
    // It is a picture like any other, the same whenever it is drawn.
    let (_, a) = desk.ws.render_frame_pixels(P, None, 75).unwrap();
    desk.ws.render_frame_pixels(P, None, 60).unwrap();
    assert!(desk.ws.render_frame_pixels(P, None, 75).unwrap().1 == a);
}

/// In a group that moves both, on a clip that goes backwards, and asked twice.
#[test]
fn it_starts_where_the_point_is_seen() {
    let mut desk = Desk::new("seen");
    let then = card(1.0);
    desk.edit(json!([{ "op": "set_speed", "clip": "card", "speed": -1 }])).unwrap();
    desk.edit(json!([
        { "op": "group_range", "group": "both", "clips": ["card"], "layers": ["label"] },
        { "op": "set_group", "group": "both", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": 60, "y": 20 } }, { "at": 4, "value": { "x": -60, "y": 20 } }] }] } ]))
        .unwrap();
    // Backwards, the clip's third second is the video's first: at 3 s it shows 1 s. There the group has gone 30 to the left.
    let ops: Vec<Op> = serde_json::from_value(json!([{ "op": "set_layer", "layer": "label", "follow": { "clip": "card", "x": then.0 + 40.0 - 30.0, "y": then.1 + 60.0 + 20.0, "at": 3 } }])).unwrap();
    let old = desk.ws.edit_apply(P, desk.head - 1, &ops, Some("once"), None).unwrap_err();
    assert_eq!(old.code, Code::StaleRevision, "{old}");
    let first = desk.ws.edit_apply(P, desk.head, &ops, Some("once"), None).unwrap();
    // Within its group the label goes as the card does there, and the group moves both.
    for t in [0.9, 1.0, 1.4, 1.9] {
        let (now, got) = (card(t), desk.at(4.0 - t));
        let want = (200.0 + now.0 - then.0, 60.0 + now.1 - then.1);
        assert!((got.0 - want.0).abs() < 2.5 && (got.1 - want.1).abs() < 2.5, "{t} s: {got:?}, not {want:?}");
    }
    // A retry has its answer without the file.
    std::fs::rename(desk.root.join("card.mkv"), desk.root.join("gone.mkv")).unwrap();
    let again = desk.ws.edit_apply(P, desk.head, &ops, Some("once"), None).unwrap();
    assert!(again.retried && again.revision == first.revision && again.notes == first.notes, "{:?} {:?}", again.notes, first.notes);
}

#[test]
fn a_scene_follows_from_where_it_rests() {
    let mut desk = Desk::new("scene");
    let then = card(1.0);
    desk.edit(json!([{ "op": "set_scene", "layer": "cup", "scene": { "parts": { "ball": { "shape": "ball", "color": "#ffffff" } } } }])).unwrap();
    let notes = desk.edit(json!([{ "op": "set_layer", "layer": "cup", "follow": { "clip": "card", "x": then.0 + 40.0, "y": then.1 + 60.0, "at": 2 } }])).unwrap();
    assert!(notes.iter().any(|n| n.contains("layer \"cup\" follows the point")), "{notes:?}");
    let state = desk.state();
    let staging = state.layers.iter().find(|l| l.id() == "cup").unwrap().staging().unwrap();
    let keys = &staging.keyframes.iter().find(|l| l.property == Animated::Position).unwrap().keys;
    for t in [0.2, 1.0, 1.8] {
        let KeyValue::Point { x, y } = value(keys, 1.0 + t) else { panic!("no point") };
        let now = card(t);
        assert!((x - now.0 + then.0).abs() < 2.5 && (y - now.1 + then.1).abs() < 2.5, "{t} s: {x}, {y}");
    }
    desk.ws.render_frame_pixels(P, None, 60).unwrap();
}

/// A label of two layers and an inset video, as one group.
#[test]
fn a_group_follows_as_one() {
    let mut desk = Desk::new("group");
    let then = card(1.0);
    std::fs::copy(desk.root.join("card.mkv"), desk.root.join("inset.mkv")).unwrap();
    let media = desk.state().timeline.unwrap().clips[0].media.clone();
    desk.edit(json!([
        { "op": "add_vector", "id": "dot", "path": "M0 0H8V8H0Z", "x": 240, "y": 60, "start": "3/2" },
        { "op": "add_clip", "id": "inset", "media": media, "stream": "video", "track": 1, "start": 1, "duration": 3 },
        { "op": "set_transform", "clip": "inset", "scale": 0.2, "x": -200 },
        { "op": "group_range", "group": "tag", "clips": ["inset"], "layers": ["label", "dot"] } ]))
        .unwrap();
    let follow = json!({ "clip": "card", "x": then.0 + 40.0, "y": then.1 + 60.0, "at": 2 });
    let notes = desk.edit(json!([{ "op": "set_group", "group": "tag", "follow": follow }])).unwrap();
    assert!(notes.iter().any(|n| n.starts_with("ops[0]: group \"tag\" follows the point from 1.00 s")), "{notes:?}");
    let state = desk.state();
    let group = &state.layer_groups[0];
    assert_eq!((group.follow.as_ref().and_then(on_clip).map(|f| f.0), group.keyframes.len()), (Some("card"), 1));
    // Moved by nothing in the frame it was placed in, and as far as the card has gone in the others.
    let at = |t: f64| match value(&group.keyframes[0].keys, 1.0 + t) {
        KeyValue::Point { x, y } => (x, y),
        other => panic!("{other:?}"),
    };
    for t in [0.1, 0.5, 1.0, 1.4, 1.9] {
        let (now, got) = (card(t), at(t));
        assert!((got.0 - now.0 + then.0).abs() < 2.5 && (got.1 - now.1 + then.1).abs() < 2.5, "{t} s: {got:?}");
    }
    // Nothing in it has keys of its own, and one undo takes all of it back.
    assert!(state.layers.iter().all(|l| l.staging().unwrap().keyframes.is_empty()));
    let undone = desk.ws.edit_undo(P, desk.head).unwrap().revision;
    desk.head = undone;
    assert!(desk.state().layer_groups.is_empty());

    // Nothing goes twice as far: not in one edit, and not when one in it follows by itself.
    let both = json!([{ "op": "set_group", "group": "tag", "follow": follow }, { "op": "set_layer", "layer": "label", "follow": follow }]);
    let e = desk.edit(both).unwrap_err();
    assert!(e.message.contains("ops[1]") && e.message.contains("is moved by the keys of group \"tag\", and clip \"card\" is not moved in the same way"), "{e}");
    desk.edit(json!([{ "op": "set_layer", "layer": "label", "follow": follow }])).unwrap();
    let e = desk.edit(json!([{ "op": "set_group", "group": "tag", "follow": follow }])).unwrap_err();
    assert!(e.message.contains("layer \"label\" in group \"tag\" follows a point already"), "{e}");
    let undone = desk.ws.edit_undo(P, desk.head).unwrap().revision;
    desk.head = undone;
    // A lock keeps what it follows too.
    desk.edit(json!([{ "op": "set_group", "group": "tag", "follow": follow }, ])).unwrap();
    desk.edit(json!([{ "op": "set_group", "group": "tag", "locked": true }])).unwrap();
    assert!(desk.edit(json!([{ "op": "set_group", "group": "tag", "follow": null }])).unwrap_err().message.contains("locked"));
    for _ in 0..2 {
        let undone = desk.ws.edit_undo(P, desk.head).unwrap().revision;
        desk.head = undone;
    }

    let e = desk.edit(json!([{ "op": "set_group", "group": "tag", "follow": { "clip": "inset", "x": 120, "y": 180, "at": 2 } }])).unwrap_err();
    assert!(e.message.contains("is in group \"tag\" itself"), "{e}");
    // A refusal that comes only with the edit names the op as it was sent.
    desk.edit(json!([{ "op": "group_range", "group": null, "clips": ["inset"], "layers": ["label", "dot"] }, { "op": "set_layer", "layer": "dot", "locked": true }])).unwrap();
    let e = desk.edit(json!([{ "op": "set_layer", "layer": "label", "follow": follow }, { "op": "set_layer", "layer": "dot", "follow": follow }])).unwrap_err();
    assert!(e.message.contains("ops[1]") && e.message.contains("locked"), "{e}");
}

/// Whichever way a clip is told to follow, the answer has the two edits that do it.
#[test]
fn a_clip_told_to_follow_is_told_how() {
    let follow = json!({ "clip": "card", "x": card(1.0).0 + 40.0, "y": card(1.0).1 + 60.0, "at": 2 });
    for (nth, tried) in [
        json!({ "op": "set_transform", "clip": "inset", "follow": follow }),
        json!({ "op": "set_layer", "layer": "inset", "follow": follow }),
        json!({ "op": "set_group", "group": "inset", "follow": follow }),
        json!({ "op": "follow", "clip": "inset", "follow": follow }),
    ]
    .into_iter()
    .enumerate()
    {
        let mut desk = Desk::new(&format!("clip-{nth}"));
        let media = desk.state().timeline.unwrap().clips[0].media.clone();
        desk.edit(json!([{ "op": "add_clip", "id": "inset", "media": media, "stream": "video", "track": 1, "start": 1, "duration": 3 }, { "op": "set_transform", "clip": "inset", "scale": 0.2 }])).unwrap();
        let mut send = |ops: Value, head: i64| tomada::mcp::handle(&mut desk.ws, &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "edit_apply", "arguments": { "project": P, "expected_revision": head, "ops": ops } } })).unwrap()["result"].clone();
        let head = desk.head;
        let said = send(json!([tried]), head)["structuredContent"]["error"]["message"].as_str().unwrap().to_string();
        assert!(said.contains("ops[0]") && said.contains("in a group of its own"), "{said}");
        // Word for word as it says.
        let told: Vec<Value> = said.match_indices("{\"").filter_map(|(at, _)| serde_json::Deserializer::from_str(&said[at..]).into_iter::<Value>().next()?.ok()).filter(|v| v.get("op").is_some()).collect();
        assert_eq!(told.iter().map(|v| v["op"].as_str().unwrap()).collect::<Vec<_>>(), ["group_range", "set_group"], "{said}");
        for (k, op) in told.into_iter().enumerate() {
            let done = send(json!([op]), head + k as i64);
            assert_eq!(done["isError"], json!(false), "{done}");
        }
        assert_eq!(desk.state().layer_groups[0].follow.as_ref().and_then(on_clip).map(|f| f.0), Some("card"));
    }
}

/// The place on straight lines between the keys, `at` seconds on their clock.
fn value(keys: &[tomada::Keyframe], at: f64) -> KeyValue {
    let after = keys.iter().position(|k| k.at.as_f64() > at).unwrap_or(keys.len() - 1).max(1);
    let (a, b) = (&keys[after - 1], &keys[after]);
    let p = ((at - a.at.as_f64()) / (b.at.as_f64() - a.at.as_f64())).clamp(0.0, 1.0);
    let (KeyValue::Point { x, y }, KeyValue::Point { x: x1, y: y1 }) = (a.value, b.value) else { panic!("no points") };
    KeyValue::Point { x: x + (x1 - x) * p, y: y + (y1 - y) * p }
}

#[test]
fn what_cannot_be_followed_is_told_and_changes_nothing() {
    let mut desk = Desk::new("refused");
    let was = desk.head;
    for (follow, says) in [
        (json!({ "clip": "card", "x": 600, "y": 20, "at": 2 }), "nothing to go by"),
        (json!({ "clip": "card", "x": 900, "y": 20, "at": 2 }), "is not at x 900"),
        (json!({ "clip": "card", "x": 200, "y": 150, "at": 9 }), "is not on screen at 9 s"),
        (json!({ "clip": "cart", "x": 200, "y": 150, "at": 2 }), "no clip with id"),
    ] {
        let e = desk.edit(json!([{ "op": "set_layer", "layer": "label", "follow": follow }])).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(says) && e.message.contains("Nothing was committed"), "{says}: {e}");
    }
    let follow = json!({ "clip": "card", "x": 220, "y": 150, "at": 2 });
    let e = desk.edit(json!([{ "op": "set_layer", "layer": "label", "follow": follow, "hidden": true }])).unwrap_err();
    assert!(e.message.contains("goes alone"), "{e}");
    let e = desk.edit(json!([{ "op": "remove_layer", "id": "label" }, { "op": "set_layer", "layer": "label", "follow": follow }])).unwrap_err();
    assert!(e.message.contains("an edit of its own"), "{e}");
    assert_eq!(desk.ws.project_status(P, None).unwrap().revision, was);
}

/// A minute and a half, from its third second both ways: more frames onward than can be
/// named to FFmpeg in one go on Windows, which allows 32,767 characters.
#[test]
fn a_long_clip_is_followed_in_parts() {
    let mut desk = Desk::new("long");
    let made = Command::new("ffmpeg")
        .current_dir(&desk.root)
        .args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "color=0x406080:s=160x90:r=30:d=90,format=gbrp", "-f", "lavfi", "-i", "testsrc=s=48x48:r=1:d=1,format=gbrp"])
        .args(["-filter_complex", "[0][1]overlay=x='50+40*sin(t/5)':y=20:format=gbrp:eof_action=repeat,format=bgr0", "-c:v", "ffv1", "-g", "30", "long.mkv"])
        .status()
        .expect("run ffmpeg");
    assert!(made.success());
    let long = desk.ws.media_import(P, "long.mkv").unwrap().hash;
    desk.edit(json!([
        { "op": "remove_clip", "id": "card" },
        { "op": "add_clip", "id": "long", "media": long, "stream": "video", "track": 0, "start": 0, "duration": 90 },
        { "op": "set_layer", "layer": "label", "start": 0 } ]))
        .unwrap();
    // Four canvas pixels to each of the video's.
    let x = |t: f64| (50.0 + 40.0 * (t / 5.0).sin()) * 4.0;
    let notes = desk.edit(json!([{ "op": "set_layer", "layer": "label", "follow": { "clip": "long", "x": x(3.0) + 96.0, "y": 176, "at": 3 } }])).unwrap();
    assert!(notes.iter().any(|n| n.contains("from 0.00 s (frame 0) to 89.97 s (frame 2699)")), "{notes:?}");
    for t in [0.0, 1.4, 2.9, 16.3, 16.4, 30.0, 45.0, 58.0, 75.0, 89.0] {
        let (got, want) = (desk.at(t).0, 200.0 + x(t) - x(3.0));
        assert!((got - want).abs() < 8.0, "{t} s: {got}, not {want}");
    }
}
