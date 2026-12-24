//! Parts of a film as groups: clips, sound, captions and layers that belong
//! together. Every edit goes in as the JSON an agent sends. Needs ffmpeg and
//! a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Code, Request, State, Time, Workspace};

const P: &str = "film.toma";
const W: usize = 64;
const H: usize = 36;

struct Studio {
    ws: Workspace,
    root: PathBuf,
    head: i64,
    film: String,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Studio {
    /// A project of ten frames a second and a file of 40 s with picture and sound.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-film-parts-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let (picture, sound) = ("testsrc2=size=64x36:rate=10:duration=40", "sine=frequency=330:sample_rate=48000:duration=40");
        let made = Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", sound, "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_s16le", "film.mkv"]).status().expect("run ffmpeg");
        assert!(made.success());
        let ws = Workspace::without_cache(&root).unwrap();
        let mut s = Studio { ws, root, head: 0, film: String::new() };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 10 })).unwrap();
        s.film = s.call("media_import", json!({ "path": "film.mkv" })).unwrap()["hash"].as_str().unwrap().to_string();
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).expect("a call a client may send"))
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}: {ops}"));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn refused(&mut self, ops: Value) -> String {
        let before = self.hash();
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_err();
        assert!(e.code == Code::InvalidOp && self.hash() == before, "{e}");
        e.message
    }

    fn state(&mut self) -> State {
        self.ws.project_status(P, None).unwrap().state
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, None).unwrap().state_hash
    }

    fn step(&mut self, tool: &str) {
        self.head = self.call(tool, json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    /// Put a new hand on the same file, as after a restart.
    fn reopen(&mut self) {
        self.ws = Workspace::without_cache(&self.root).unwrap();
    }

    /// Start and end of a clip.
    fn at(&mut self, id: &str) -> (Time, Time) {
        let c = self.state().timeline.unwrap().clips.into_iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no clip {id}"));
        (c.start, c.start.plus(c.duration).unwrap())
    }

    /// The mix as it is written, every sample of both sides.
    fn sound(&mut self) -> Vec<f32> {
        let _ = std::fs::remove_file(self.root.join("mix.wav"));
        self.call("render_audio", json!({ "output": "mix.wav" })).unwrap();
        let bytes = std::fs::read(self.root.join("mix.wav")).unwrap();
        let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        bytes[at..].chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
    }

    fn frame(&mut self, k: i64) -> Vec<u8> {
        self.ws.render_frame_pixels(P, None, k).unwrap().1
    }
}

/// The example of `docs/moving-graphics.md`, on a canvas of this size.
#[test]
fn a_part_fades_to_black_as_one() {
    let mut s = Studio::new("black");
    let film = s.film.clone();
    s.edit(json!([
        { "op": "add_clip", "id": "under", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 4, "sound": true },
        { "op": "add_clip", "id": "over", "media": film, "stream": "video", "track": 1, "start": 0, "source_in": 9, "duration": 4 }
    ]));
    let (plain, last) = (s.frame(35), s.frame(39));
    s.edit(json!([
        { "op": "add_vector", "id": "to-black", "path": "M0 0H64V36H0Z", "fill": "#000000", "x": 0, "y": 0, "start": 3, "duration": 1 },
        { "op": "set_keyframes", "layer": "to-black", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": "9/10", "value": 1 }] },
        { "op": "set_fade", "clip": "under-sound", "fade_out": 1 }
    ]));
    // Five ninths of the way, what is left of the upper picture and nothing of the one under it.
    let part = s.frame(35);
    for (now, was) in part.iter().zip(&plain) {
        assert!((*now as f64 - *was as f64 * 4.0 / 9.0).abs() <= 2.0, "{now} of {was}");
    }
    assert!(last.iter().any(|v| *v > 50) && s.frame(39).iter().all(|v| *v == 0), "the last frame is black");
}

/// Parts of four seconds, one after the other: two pictures with a dissolve between them, the sound of both, a title in
/// a group of its own that is moved by keys, and two captions. Each in a group, `part 1` and on.
fn parts(s: &mut Studio, count: i64) -> Value {
    let film = s.film.clone();
    let mut ops = vec![json!({ "op": "set_caption_style", "size": 8 })];
    let mut cues = Vec::new();
    for n in 1..=count {
        let at = (n - 1) * 4;
        let (a, b, title) = (format!("a{n}"), format!("b{n}"), format!("title{n}"));
        ops.extend([
            json!({ "op": "add_clip", "id": a, "media": film, "stream": "video", "track": 0, "start": at, "source_in": at / 2, "duration": 2, "sound": 0 }),
            json!({ "op": "add_clip", "id": b, "media": film, "stream": "video", "track": 0, "start": at + 2, "source_in": 20 + at / 2, "duration": 2, "sound": 0 }),
            json!({ "op": "add_transition", "id": format!("mix{n}"), "transition": "dissolve", "from": a, "to": b, "before": "1/2", "after": "1/2" }),
            json!({ "op": "set_clip_gain", "clip": format!("{a}-sound"), "gain_db": -n }),
            json!({ "op": "add_text", "id": title, "text": format!("N{n}"), "font": "DM Sans 700", "size_px": 16, "x": 4, "y": 16, "start": at, "duration": 3, "group": format!("part {n}/title") }),
            json!({ "op": "set_group", "group": format!("part {n}/title"), "keyframes": [{ "property": "position", "keys": [{ "at": at, "value": { "x": 0, "y": 0 } }, { "at": at + 2, "value": { "x": 20, "y": 0 } }] }] }),
        ]);
        cues.extend([json!({ "id": format!("c{n}"), "start": at, "end": at + 1, "text": format!("One {n}") }), json!({ "id": format!("d{n}"), "start": at + 1, "end": at + 3, "text": format!("Two {n}") })]);
    }
    ops.insert(0, json!({ "op": "set_captions", "captions": { "cues": cues } }));
    s.edit(json!(ops));
    let of = |n: i64| json!({ "op": "group_range", "group": format!("part {n}"), "clips": [format!("a{n}"), format!("b{n}")], "cues": [format!("c{n}"), format!("d{n}")] });
    s.edit(json!((1..=count).map(of).collect::<Vec<_>>()))
}

#[test]
fn a_part_moves_behind_others_and_back() {
    let mut s = Studio::new("ten");
    parts(&mut s, 10);
    let (first, frames, sound) = (s.hash(), (0..400).step_by(7).map(|k| (k, s.frame(k))).collect::<Vec<_>>(), s.sound());
    let by = |n: i64, by: i64| json!({ "op": "move_group", "group": format!("part {n}"), "by": by });
    // Out of the way, those behind it closer, and in after them.
    let done = s.edit(json!([by(4, 100), by(5, -4), by(6, -4), by(7, -4), by(4, -88)]));
    assert_eq!(done["ops"][0], json!({ "op": "move_group", "group": "part 4", "by": "100" }), "stored as it was asked");
    assert!(done["notes"].as_array().is_none_or(|n| n.is_empty()), "no transition was lost: {}", done["notes"]);
    let there = s.hash();
    let t = |n: i64| Time::int(n);
    assert_eq!((s.at("a4"), s.at("b4-sound"), s.at("a5"), s.at("b7")), ((t(24), t(26)), (t(26), t(28)), (t(12), t(14)), (t(22), t(24))));
    let state = s.state();
    let tl = state.timeline.as_ref().unwrap();
    let cue = |id: &str| tl.captions.as_ref().unwrap().cues.iter().find(|c| c.id == id).map(|c| (c.start, c.end)).unwrap();
    assert_eq!((cue("d4"), cue("c7")), ((t(25), t(27)), (t(20), t(21))));
    assert_eq!(tl.transitions.len(), 10);
    // Every picture and every sample is there, at its new place.
    let place = |k: i64| match k { 120..160 => k + 120, 160..280 => k - 40, _ => k };
    for (k, was) in &frames {
        assert!(s.frame(place(*k)) == *was, "frame {k}, now {}", place(*k));
    }
    // A sample of 48000 a second, two sides; a frame is a tenth of one.
    let now = s.sound();
    assert_eq!(now.len(), sound.len());
    for k in 0..400 {
        let of = |k: i64| (k as usize * 9600)..((k as usize + 1) * 9600);
        assert!(now[of(place(k))] == sound[of(k)], "sound of frame {k}");
    }

    // Back again, by hand: the very state it was.
    s.edit(json!([by(4, 100), by(7, 4), by(6, 4), by(5, 4), by(4, -112)]));
    assert_eq!(s.hash(), first);
    // And by undo and redo, also by one that reads the file anew.
    s.step("edit_undo");
    assert_eq!(s.hash(), there);
    s.reopen();
    s.step("edit_undo");
    assert_eq!(s.hash(), first);
    s.step("edit_redo");
    assert_eq!(s.hash(), there);
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn what_is_in_the_way_is_named_and_nothing_moves() {
    let mut s = Studio::new("way");
    parts(&mut s, 3);
    let said = s.refused(json!([{ "op": "move_group", "group": "part 1", "by": 5 }]));
    assert!(said.contains("clip \"a1") && said.contains("of group \"part 1\" would be at 5 .. 7 s on ") && said.contains("where clip"), "{said}");
    let said = s.refused(json!([{ "op": "move_group", "group": "part 2", "by": -5 }]));
    assert!(said.contains("before the timeline"), "{said}");
    // A caption in the way, where no clip is.
    s.edit(json!([{ "op": "add_cue", "id": "late", "start": 30, "end": 34, "text": "Late" }]));
    let said = s.refused(json!([{ "op": "move_group", "group": "part 3", "by": 22 }]));
    assert!(said.contains("cues cannot overlap") && said.contains("\"late\"") && said.contains("\"c3\""), "{said}");
    // Half a frame goes as far as any: the times are exact.
    s.edit(json!([{ "op": "move_group", "group": "part 3", "by": "1/20" }]));
    assert_eq!(s.at("b3").0, Time::new(201, 20).unwrap());
    // On the canvas footage moves by the keys of its group, not by a step.
    let said = s.refused(json!([{ "op": "move_group", "group": "part 3", "dx": 5 }]));
    assert!(said.contains("set_transform"), "{said}");
}

#[test]
fn linked_clips_are_in_one_group_or_in_none() {
    let mut s = Studio::new("linked");
    let film = s.film.clone();
    s.edit(json!([
        { "op": "add_clip", "id": "talk", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 4, "sound": 0 },
        { "op": "add_clip", "id": "other", "media": film, "stream": "video", "track": 0, "start": 4, "duration": 4 }
    ]));
    let group = |s: &mut Studio, id: &str| s.state().timeline.unwrap().clips.into_iter().find(|c| c.id == id).unwrap().group;
    let before = s.hash();
    let done = s.edit(json!([{ "op": "group_range", "group": "talking", "clips": ["talk"] }]));
    assert_eq!(done["ops"], json!([{ "op": "group_range", "group": "talking", "clips": ["talk", "talk-sound"] }]));
    assert!(done["notes"][0].as_str().unwrap().contains("\"talk-sound\" goes along"), "{}", done["notes"]);
    assert_eq!(group(&mut s, "talk-sound").as_deref(), Some("talking"));
    // Linking it with one that is elsewhere would part them.
    let said = s.refused(json!([{ "op": "link_clips", "clips": ["talk", "talk-sound", "other"] }]));
    assert!(said.contains("in one group or in none"), "{said}");
    s.edit(json!([{ "op": "link_clips", "clips": ["talk", "talk-sound", "other"] }, { "op": "group_range", "group": "talking", "clips": ["other"] }]));
    // Both halves of a cut stay in it, and out it goes as it came.
    s.edit(json!([{ "op": "split_clip", "id": "talk", "at": 2, "new_id": "after" }]));
    assert_eq!((group(&mut s, "after").as_deref(), group(&mut s, "after-sound").as_deref()), (Some("talking"), Some("talking")));
    for _ in 0..2 {
        s.step("edit_undo");
    }
    // A clip that is removed comes back in its group.
    s.edit(json!([{ "op": "remove_clip", "id": "talk" }]));
    s.step("edit_undo");
    assert_eq!(group(&mut s, "talk").as_deref(), Some("talking"));
    s.edit(json!([{ "op": "group_range", "group": null, "clips": ["talk-sound"] }]));
    assert_eq!(s.hash(), before);
    let said = s.refused(json!([{ "op": "move_group", "group": "talking", "by": 1 }]));
    assert!(said.contains("nothing is in a group \"talking\""), "{said}");
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn a_part_is_renamed_and_removed_whole() {
    let mut s = Studio::new("rename");
    parts(&mut s, 3);
    let whole = s.hash();
    s.edit(json!([{ "op": "rename_group", "group": "part 2", "to": "film/middle" }]));
    let groups = s.call("timeline_inspect", json!({})).unwrap()["groups"].clone();
    let middle = groups.as_array().unwrap().iter().find(|g| g["group"] == "film/middle").unwrap().clone();
    assert_eq!((&middle["clips"], &middle["cues"], &middle["layers"]), (&json!(["a2", "b2", "a2-sound", "b2-sound"]), &json!(["c2", "d2"]), &json!(["title2"])));
    assert_eq!((&middle["start"], &middle["end"]), (&json!("4"), &json!("8")));
    s.edit(json!([{ "op": "rename_group", "group": "film/middle", "to": "part 2" }]));
    assert_eq!(s.hash(), whole);
    // Removed, it leaves its gap, and undo puts back all of it, dissolve and keys too.
    s.edit(json!([{ "op": "remove_group", "group": "part 2" }]));
    let state = s.state();
    let tl = state.timeline.unwrap();
    assert_eq!((tl.clips.len(), tl.captions.unwrap().cues.len(), tl.transitions.len(), state.layers.len()), (8, 4, 2, 2));
    s.step("edit_undo");
    assert_eq!(s.hash(), whole);
    s.step("edit_redo");
    s.step("edit_undo");
    assert_eq!(s.hash(), whole);
    // One without its name is what it was before it had one, but for the titles, which had theirs.
    s.edit(json!([{ "op": "rename_group", "group": "part 2", "to": null }]));
    assert!(s.state().timeline.unwrap().clips.iter().all(|c| (c.group.is_none()) == c.id.contains('2')));
    s.step("edit_undo");
    // A locked caption track holds the captions of a part too.
    s.edit(json!([{ "op": "set_caption_track", "locked": true }]));
    let said = s.refused(json!([{ "op": "move_group", "group": "part 3", "by": 5 }]));
    assert!(said.contains("caption track is locked"), "{said}");
    // As a locked track holds its clips.
    s.edit(json!([{ "op": "set_caption_track", "locked": false }, { "op": "set_track", "stream": "audio", "track": 0, "locked": true }]));
    let said = s.refused(json!([{ "op": "move_group", "group": "part 3", "by": 5 }]));
    assert!(said.contains("audio track 0 is locked"), "{said}");
}

#[test]
fn a_stretch_of_time_goes_in_whole_and_what_does_not_is_told_first() {
    let mut s = Studio::new("range");
    let film = s.film.clone();
    // Two shots in 4 .. 8 with their sound, one that begins sooner, whose sound begins sooner still, and music under it all.
    s.edit(json!([
        { "op": "add_clip", "id": "early", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 4, "sound": 0 },
        { "op": "add_clip", "id": "one", "media": film, "stream": "video", "track": 0, "start": 4, "source_in": 4, "duration": 2, "sound": 0 },
        { "op": "add_clip", "id": "two", "media": film, "stream": "video", "track": 0, "start": 6, "source_in": 6, "duration": 2, "sound": 0 },
        { "op": "add_clip", "id": "over", "media": film, "stream": "video", "track": 1, "start": 5, "source_in": 9, "duration": 1, "sound": 2 },
        { "op": "trim_clip", "id": "over-sound", "edge": "start", "to": 3, "alone": true },
        { "op": "add_clip", "id": "music", "media": film, "stream": "audio", "track": 1, "start": 0, "duration": 12 },
        { "op": "set_captions", "captions": { "cues": [{ "id": "in", "start": 4, "end": 5, "text": "In" }, { "id": "half", "start": 7, "end": 9, "text": "Half" }, { "id": "before", "start": 0, "end": 4, "text": "Before" }] } },
        { "op": "add_text", "id": "head", "text": "A", "font": "DM Sans 700", "size_px": 12, "x": 4, "y": 16, "start": 4, "duration": 2, "group": "card/head" },
        { "op": "add_text", "id": "line", "text": "B", "font": "DM Sans 700", "size_px": 12, "x": 4, "y": 30, "start": 5, "duration": 3, "group": "card" },
        { "op": "set_group", "group": "card", "keyframes": [{ "property": "opacity", "keys": [{ "at": 4, "value": 0 }, { "at": 5, "value": 1 }] }] },
        { "op": "add_text", "id": "logo", "text": "L", "font": "DM Sans 700", "size_px": 12, "x": 50, "y": 30 },
        { "op": "add_text", "id": "mark", "text": "M", "font": "DM Sans 700", "size_px": 12, "x": 50, "y": 10, "start": 4, "duration": 1, "group": "marks" },
        { "op": "add_text", "id": "late", "text": "M", "font": "DM Sans 700", "size_px": 12, "x": 50, "y": 10, "start": 20, "duration": 1, "group": "marks" }
    ]));
    let before = s.hash();
    let done = s.edit(json!([{ "op": "group_range", "group": "fight", "start": 4, "end": 8 }]));
    assert_eq!(done["notes"][0], "LEFT OUT of group \"fight\": 3 clips (\"over\", \"music\", \"over-sound\"), 1 caption (\"half\"), 2 layers (\"logo\", \"mark\") not wholly in 4 .. 8 s (2 of them because of what they are linked or grouped with), 1 of them in group \"marks\". split true cuts the clips there");
    assert_eq!(done["notes"][1], "put in group \"fight\": 4 clips (\"one\", \"two\", \"one-sound\" and 1 more), 1 caption (\"in\"), 2 layers (\"head\", \"line\")");
    // Stored by name; the card goes in whole, with its keys.
    assert_eq!(
        done["ops"],
        json!([{ "op": "rename_group", "group": "card", "to": "fight/card" }, { "op": "group_range", "group": "fight", "clips": ["one", "two", "one-sound", "two-sound"], "cues": ["in"] }])
    );
    // The same again puts nothing in.
    let said = s.refused(json!([{ "op": "group_range", "group": "fight", "start": 4, "end": 8 }]));
    assert!(said.contains("nothing more lies wholly in 4 .. 8 s") && said.contains("3 clips"), "{said}");
    // With a batch id, a second time it says the same.
    let hash = s.hash();
    s.step("edit_undo");
    assert_eq!(s.hash(), before);
    s.step("edit_redo");
    assert_eq!(s.hash(), hash);
    s.step("edit_undo");

    // Cut there, all of the picture and sound is in it. Captions and layers are not cut.
    let args = json!({ "expected_revision": s.head, "batch_id": "cut", "ops": [{ "op": "group_range", "group": "fight", "start": 4, "end": 8, "split": true }] });
    let first = s.call("edit_apply", args.clone()).unwrap();
    s.head = first["revision"].as_i64().unwrap();
    let said = first["notes"][0].as_str().unwrap();
    assert!(said.starts_with("LEFT OUT of group \"fight\": 1 caption (\"half\"), 2 layers") && !said.contains("split"), "{}", first["notes"]);
    assert_eq!(s.call("edit_apply", args).unwrap()["notes"], first["notes"], "a retry says the same");
    let clips = s.state().timeline.unwrap().clips;
    let t = |n: i64| Time::int(n);
    for c in &clips {
        let inside = c.start >= t(4) && c.start.plus(c.duration).unwrap() <= t(8);
        assert_eq!(c.group.as_deref(), inside.then_some("fight"), "{} at {}", c.id, c.start);
    }
    // The music in three pieces and the sound of `over` in two, of which only the later is linked with its picture.
    assert_eq!((clips.iter().filter(|c| c.track == 1 && c.stream == tomada::Stream::Audio).count(), clips.len()), (3, 12));
    let link = |id: &str| clips.iter().find(|c| c.id == id).unwrap().link.clone();
    assert!(link("over") == link("over-sound-from-4") && link("over") != link("over-sound"));
    s.edit(json!([{ "op": "move_group", "group": "fight", "by": 100 }]));
    assert_eq!((s.at("one").0, s.at("over-sound-from-4").0, s.at("over-sound")), (t(104), t(104), (t(3), t(4))));
    s.call("project_replay", json!({})).unwrap();
    for _ in 0..2 {
        s.step("edit_undo");
    }
    assert_eq!(s.hash(), before);

    for (op, says) in [
        (json!({ "start": 8, "end": 4 }), "must be after"),
        (json!({ "start": 4 }), "needs a group and start and end"),
        (json!({ "start": 4, "end": 8, "clips": ["one"] }), "not both"),
        (json!({ "start": 30, "end": 31 }), "nothing lies wholly in 30 .. 31 s to put in group \"x\": 1 layer"),
        (json!({}), "group_range needs clips, cues or layers"),
    ] {
        let mut op = op;
        (op["op"], op["group"]) = (json!("group_range"), json!("x"));
        let said = s.refused(json!([op]));
        assert!(said.contains(says), "{said}");
    }
}

#[test]
fn of_many_left_out_a_few_are_named_and_all_counted() {
    let mut s = Studio::new("many");
    let film = s.film.clone();
    let clip = |i: i64| json!({ "op": "add_clip", "id": format!("n{i}"), "media": film, "stream": "video", "track": i, "start": i, "duration": 20 });
    s.edit(json!((0..30).map(clip).chain([json!({ "op": "add_clip", "id": "in", "media": film, "stream": "audio", "track": 0, "start": 31, "duration": 1 })]).collect::<Vec<_>>()));
    let done = s.edit(json!([{ "op": "group_range", "group": "x", "start": 0, "end": 32 }]));
    let said = done["notes"][0].as_str().unwrap();
    assert!(said.starts_with("LEFT OUT of group \"x\": 17 clips (\"n13\", \"n14\", \"n15\" and 14 more)") && said.len() < 200, "{said}");
}

#[test]
fn a_hidden_part_is_neither_seen_nor_heard() {
    let mut s = Studio::new("hide");
    parts(&mut s, 3);
    // Something over the edge of the part on other tracks, and a dissolve into it.
    let film = s.film.clone();
    s.edit(json!([
        { "op": "add_clip", "id": "under", "media": film, "stream": "audio", "track": 1, "start": 0, "source_in": 1, "duration": 12 },
        { "op": "set_track", "track": 0, "role": "dialogue" },
        { "op": "set_duck", "track": 1, "by": ["dialogue"], "depth_db": -12 },
        { "op": "add_transition", "id": "into", "transition": "dissolve", "from": "b2", "to": "a3", "before": "1/2", "after": "1/2" }
    ]));
    let (before, was, sound) = (s.hash(), (0..120).step_by(5).map(|k| s.frame(k)).collect::<Vec<_>>(), s.sound());
    let done = s.edit(json!([{ "op": "set_group", "group": "part 2", "hidden": true }]));
    let said = done["notes"][0].as_str().unwrap();
    assert!(said.starts_with("group \"part 2\" is hidden, and with it now 2 pictures, 2 sounds, 2 captions, 1 layer; what is hidden with its group is silent too"), "{said}");

    // Black where it was, and the rest as before; the dissolve out of it is a cut.
    for (i, was) in was.iter().enumerate() {
        let k = i as i64 * 5;
        let now = s.frame(k);
        match k {
            40..80 => assert!(now.iter().all(|v| *v == 0), "frame {k}"),
            80..85 => assert!(now != *was),
            _ => assert!(now == *was, "frame {k}"),
        }
    }
    // In its time only the other sound is heard, and it no longer ducks: as with the part's sound removed.
    let hushed = s.sound();
    s.edit(json!([{ "op": "set_group", "group": "part 2", "hidden": false }]));
    assert_eq!(s.hash(), before);
    s.edit(json!([{ "op": "remove_clip", "id": "a2-sound", "alone": true }, { "op": "remove_clip", "id": "b2-sound", "alone": true }]));
    assert!(hushed == s.sound() && hushed != sound && hushed.len() == sound.len());
    s.step("edit_undo");
    s.edit(json!([{ "op": "set_group", "group": "part 2", "hidden": true }]));

    // What reads the film says the same everywhere.
    let seen = s.call("timeline_inspect", json!({})).unwrap();
    assert_eq!(seen["frames"], 120);
    let numbers = |list: &str| seen[list].as_array().unwrap().iter().map(|t| t["track"].as_i64().unwrap()).collect::<Vec<_>>();
    assert_eq!((numbers("tracks"), numbers("video_tracks")), (vec![0, 1], vec![0]), "no track that the project does not have");
    assert!(seen["audio"].as_array().unwrap().iter().all(|a| !a["clip"].as_str().unwrap().contains('2')), "{}", seen["audio"]);
    assert_eq!(seen["clips"].as_array().unwrap().len(), 13, "the clips are still listed");
    let group = seen["groups"].as_array().unwrap().iter().find(|g| g["group"] == "part 2").unwrap().clone();
    assert_eq!((&group["hidden"], group["clips"].as_array().unwrap().len()), (&json!(true), 4));
    let srt = s.call("captions_export", json!({ "output": "film.srt" })).unwrap();
    let text = std::fs::read_to_string(s.root.join("film.srt")).unwrap();
    assert!(text.contains("One 1") && !text.contains("One 2") && srt["report"].to_string().contains("2 more are hidden"), "{srt}");
    let otio = s.call("timeline_export", json!({ "output": "cut.otio" })).unwrap();
    let text = std::fs::read_to_string(s.root.join("cut.otio")).unwrap();
    // By their whole names: a hash may begin with the same letters.
    let named = |clip: &str| text.contains(&format!("\"{clip}\"")) || text.contains(&format!("\"{clip}-sound\""));
    assert!(named("a1") && !named("a2") && !named("b2") && otio["report"].to_string().contains("group part 2"), "{otio}");
    let wav = s.call("render_audio", json!({ "output": "again.wav" })).unwrap();
    // A track aside has a number from 1000 on; a hash may have those digits too.
    assert!(!wav.to_string().contains("track\":1000"), "{wav}");
    assert!(s.call("render_verify", json!({})).unwrap()["identical"] == true);

    // Hidden at the end, the film keeps its length and nobody is told of black frames.
    let done = s.edit(json!([{ "op": "set_group", "group": "part 3", "hidden": true }, { "op": "remove_clip", "id": "under" }]));
    assert!(!done["notes"].to_string().contains("black"), "{}", done["notes"]);
    assert_eq!(s.call("timeline_inspect", json!({})).unwrap()["frames"], 120);
    assert!(s.frame(110).iter().all(|v| *v == 0));
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn a_locked_part_refuses_every_edit_of_what_is_in_it() {
    let mut s = Studio::new("lock");
    parts(&mut s, 3);
    let film = s.film.clone();
    s.edit(json!([{ "op": "add_clip", "id": "free", "media": film, "stream": "video", "track": 3, "start": 0, "duration": 1 }, { "op": "set_group", "group": "part 2", "locked": true }]));
    for op in [
        json!({ "op": "move_clip", "id": "a2", "start": 50 }),
        json!({ "op": "split_clip", "id": "b2", "at": 7 }),
        json!({ "op": "remove_clip", "id": "a2-sound" }),
        json!({ "op": "set_clip_gain", "clip": "a2-sound", "gain_db": -9 }),
        json!({ "op": "set_transform", "clip": "a2", "scale": 0.5 }),
        json!({ "op": "remove_transition", "id": "mix2" }),
        json!({ "op": "update_cue", "id": "c2", "text": "Other" }),
        json!({ "op": "remove_cue", "id": "d2" }),
        json!({ "op": "set_caption_style", "cue": "d2", "size": 20 }),
        json!({ "op": "set_captions", "captions": null }),
        json!({ "op": "set_layer", "layer": "title2", "start": 5 }),
        json!({ "op": "group_range", "group": "part 2", "clips": ["free"] }),
        json!({ "op": "group_range", "group": null, "clips": ["a2"] }),
        json!({ "op": "group_range", "group": null, "cues": ["c2"] }),
        json!({ "op": "move_group", "group": "part 2", "by": 50 }),
        json!({ "op": "trim_group", "group": "part 2", "edge": "end", "to": 7 }),
        json!({ "op": "rename_group", "group": "part 2", "to": "other" }),
        json!({ "op": "remove_group", "group": "part 2" }),
    ] {
        let said = s.refused(json!([op]));
        assert!(said.contains("locked") && said.contains("set_group"), "{op}: {said}");
    }
    // What is not in it is free, also on its tracks; it hides, and unlocked it can be edited again.
    s.edit(json!([{ "op": "set_clip_gain", "clip": "a1-sound", "gain_db": -9 }, { "op": "update_cue", "id": "c1", "text": "Other" }, { "op": "set_group", "group": "part 2", "hidden": true }]));
    s.edit(json!([{ "op": "set_group", "group": "part 2", "locked": false }, { "op": "remove_clip", "id": "a2" }]));
    s.edit(json!([{ "op": "set_track", "stream": "video", "track": 3, "locked": true }]));
    let said = s.refused(json!([{ "op": "group_range", "group": "part 1", "clips": ["free"] }]));
    assert!(said.contains("video track 3 is locked"), "{said}");
}

#[test]
fn a_part_is_trimmed_at_one_end() {
    let mut s = Studio::new("trim");
    parts(&mut s, 3);
    let (whole, t) = (s.hash(), |n: i64, d: i64| Time::new(n, d).unwrap());
    let cues = |s: &mut Studio| s.state().timeline.unwrap().captions.unwrap().cues.into_iter().map(|c| (c.id, (c.start, c.end))).collect::<std::collections::HashMap<_, _>>();
    // Its end from 12 to 21/2: into the second picture, its sound, the second caption and the title.
    let done = s.edit(json!([{ "op": "trim_group", "group": "part 3", "edge": "end", "to": "21/2" }]));
    assert_eq!((s.at("a3"), s.at("b3"), s.at("b3-sound")), ((t(8, 1), t(10, 1)), (t(10, 1), t(21, 2)), (t(10, 1), t(21, 2))));
    assert_eq!((cues(&mut s)["c3"], cues(&mut s)["d3"]), ((t(8, 1), t(9, 1)), (t(9, 1), t(21, 2))));
    assert_eq!(s.state().layers.iter().find(|l| l.id() == "title3").unwrap().time(), Some((t(8, 1), Some(t(5, 2)))));
    assert_eq!(done["ops"][0], json!({ "op": "trim_group", "group": "part 3", "edge": "end", "to": "21/2" }));
    let short = s.hash();
    // Longer again, all that was at the end follows.
    s.edit(json!([{ "op": "trim_group", "group": "part 3", "edge": "end", "delta_frames": 5 }]));
    assert_eq!((s.at("b3").1, s.at("b3-sound").1, cues(&mut s)["d3"].1, cues(&mut s)["c3"].1), (t(11, 1), t(11, 1), t(11, 1), t(9, 1)));
    s.step("edit_undo");
    assert_eq!(s.hash(), short);
    s.reopen();
    s.step("edit_undo");
    assert_eq!(s.hash(), whole);
    s.step("edit_redo");
    assert_eq!(s.hash(), short);
    s.step("edit_undo");
    // At the start the clip begins later in its source.
    s.edit(json!([{ "op": "trim_group", "group": "part 1", "edge": "start", "to": "1/2" }]));
    let a = s.state().timeline.unwrap().clips.into_iter().find(|c| c.id == "a1").unwrap();
    assert_eq!((a.start, a.source_in, cues(&mut s)["c1"].0), (t(1, 2), t(1, 2), t(1, 2)));
    // What would be gone, and what runs into the next part, refuse it.
    let said = s.refused(json!([{ "op": "trim_group", "group": "part 2", "edge": "end", "to": 5 }]));
    assert!(said.contains("would be gone"), "{said}");
    let said = s.refused(json!([{ "op": "trim_group", "group": "part 2", "edge": "end", "to": 9 }]));
    assert!(said.contains("would overlap") || said.contains("overlap"), "{said}");
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn clips_of_two_groups_are_not_joined() {
    let mut s = Studio::new("join");
    let film = s.film.clone();
    s.edit(json!([
        { "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 4, "sound": 0 },
        { "op": "split_clip", "id": "a", "at": 2, "new_id": "b" },
        { "op": "group_range", "group": "one", "clips": ["a"] },
        { "op": "group_range", "group": "two", "clips": ["b"] }
    ]));
    let join = json!([{ "op": "join_clips", "id": "a", "next": "b" }]);
    let said = s.refused(join.clone());
    assert!(said.contains("\"a\" is in group \"one\" and \"b\" in group \"two\"") && said.contains("group_range"), "{said}");
    s.edit(json!([{ "op": "group_range", "group": null, "clips": ["b"] }]));
    let said = s.refused(join.clone());
    assert!(said.contains("\"b\" in no group"), "{said}");
    // In one group they are, picture and sound, and undo brings back both as they were.
    s.edit(json!([{ "op": "group_range", "group": "one", "clips": ["b"] }]));
    let before = s.hash();
    s.edit(join);
    assert_eq!(s.state().timeline.unwrap().clips.len(), 2);
    s.step("edit_undo");
    assert_eq!(s.hash(), before);
}

#[test]
fn what_goes_into_a_hidden_part_is_told() {
    let mut s = Studio::new("into");
    let film = s.film.clone();
    s.edit(json!([
        { "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 1 },
        { "op": "add_clip", "id": "b", "media": film, "stream": "video", "track": 0, "start": 1, "duration": 2, "sound": 0 },
        { "op": "add_clip", "id": "c", "media": film, "stream": "video", "track": 0, "start": 3, "duration": 1, "sound": 0 },
        { "op": "add_text", "id": "t", "text": "T", "font": "DM Sans 700", "size_px": 12, "x": 4, "y": 16, "start": 0, "duration": 1 },
        { "op": "add_cue", "id": "q", "start": 0, "end": 1, "text": "Q" },
        { "op": "group_range", "group": "off", "clips": ["a"] },
        { "op": "group_range", "group": "on", "clips": ["c"] },
        { "op": "set_group", "group": "off", "hidden": true }
    ]));
    let note = |done: Value| done["notes"].as_array().and_then(|n| n.first().and_then(|n| n.as_str().map(str::to_string))).unwrap_or_default();
    let done = s.edit(json!([{ "op": "group_range", "group": "off", "clips": ["b"], "cues": ["q"] }]));
    assert!(done["notes"].to_string().contains("group \\\"off\\\" is hidden, and with it now 1 picture, 1 sound, 1 caption; what is hidden"), "{}", done["notes"]);
    let said = note(s.edit(json!([{ "op": "set_layer", "layer": "t", "group": "off" }])));
    assert_eq!(said, "group \"off\" is hidden, and with it now 1 layer");
    let said = note(s.edit(json!([{ "op": "rename_group", "group": "on", "to": "off/on" }])));
    assert!(said.starts_with("group \"off\" is hidden, and with it now 1 picture, 1 sound"), "{said}");
    // A cut in it hides nothing new, and showing it says nothing.
    assert_eq!(note(s.edit(json!([{ "op": "split_clip", "id": "a", "at": "1/2" }]))), "");
    assert_eq!(note(s.edit(json!([{ "op": "set_group", "group": "off", "hidden": false }]))), "");
}

#[test]
fn new_captions_keep_their_groups_by_their_ids() {
    let mut s = Studio::new("cues");
    parts(&mut s, 2);
    // As an app or a transcription sends them: with their ids, without a word of groups.
    let cues = json!([{ "id": "c1", "start": 0, "end": 1, "text": "Better" }, { "id": "new", "start": 1, "end": 2, "text": "New" }, { "id": "c2", "start": 4, "end": 5, "text": "Two" }]);
    let before = s.hash();
    let done = s.edit(json!([{ "op": "set_captions", "captions": { "cues": cues } }]));
    let groups: Vec<Option<String>> = s.state().timeline.unwrap().captions.unwrap().cues.into_iter().map(|c| c.group).collect();
    assert_eq!(groups, [Some("part 1".to_string()), None, Some("part 2".to_string())]);
    assert_eq!(done["notes"], json!(["1 caption left group \"part 1\": the new caption track has none with its id", "1 caption left group \"part 2\": the new caption track has none with its id"]));
    s.step("edit_undo");
    assert_eq!(s.hash(), before);
    s.step("edit_redo");
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn a_cut_leaves_another_part_whole() {
    let mut s = Studio::new("whole");
    let film = s.film.clone();
    s.edit(json!([
        { "op": "add_clip", "id": "theirs", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 6, "sound": 0 },
        { "op": "add_clip", "id": "loose", "media": film, "stream": "video", "track": 1, "start": 2, "duration": 6 },
        { "op": "group_range", "group": "other", "clips": ["theirs"] }
    ]));
    let done = s.edit(json!([{ "op": "group_range", "group": "mine", "start": 4, "end": 8, "split": true }]));
    assert_eq!(done["notes"][0], "LEFT OUT of group \"mine\": 2 clips (\"theirs\", \"theirs-sound\") not wholly in 4 .. 8 s, 2 of them in group \"other\"");
    assert_eq!((s.at("theirs").1, s.at("loose").1), (Time::int(6), Time::int(4)));
    // In a batch, what holds only at its end is not asked halfway: here two captions overlap until the last op.
    s.edit(json!([{ "op": "add_cue", "id": "x", "start": 0, "end": 1, "text": "X" }, { "op": "add_cue", "id": "y", "start": 1, "end": 2, "text": "Y" }]));
    s.edit(json!([
        { "op": "add_clip", "id": "far", "media": film, "stream": "video", "track": 2, "start": 20, "duration": 6 },
        { "op": "update_cue", "id": "x", "end": "3/2" },
        { "op": "group_range", "group": "more", "start": 21, "end": 23, "split": true },
        { "op": "update_cue", "id": "y", "start": "3/2" }
    ]));
}

#[test]
fn a_stretch_inside_clips_with_sound_is_cut_out_pair_by_pair() {
    let mut s = Studio::new("inside");
    let film = s.film.clone();
    // Two pictures with their sound, one over the other, and music by itself.
    s.edit(json!([
        { "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 9, "sound": 0 },
        { "op": "add_clip", "id": "b", "media": film, "stream": "video", "track": 1, "start": 1, "duration": 9, "sound": 1 },
        { "op": "add_clip", "id": "music", "media": film, "stream": "audio", "track": 2, "start": 0, "duration": 12 }
    ]));
    let before = s.hash();
    let heard = s.sound();
    let done = s.edit(json!([{ "op": "group_range", "group": "part", "start": 3, "end": 6, "split": true }]));
    assert!(done["notes"][0].as_str().unwrap().starts_with("put in group \"part\": 5 clips"), "nothing is left out: {}", done["notes"]);
    let clips = s.state().timeline.unwrap().clips;
    assert_eq!(clips.len(), 15, "each in three");
    for c in &clips {
        assert_eq!(c.group.as_deref(), (c.start == Time::int(3)).then_some("part"), "{} at {}", c.id, c.start);
        // A piece goes with the one of its own pair that begins where it does, and with nothing else.
        let with: Vec<_> = clips.iter().filter(|o| o.id != c.id && c.link.is_some() && o.link == c.link).map(|o| (o.track, o.start, o.stream == c.stream)).collect();
        let wanted = if c.track == 2 { vec![] } else { vec![(c.track, c.start, false)] };
        assert_eq!(with, wanted, "{} at {}", c.id, c.start);
    }
    assert!(s.sound() == heard, "a cut is not heard");
    let after = s.hash();
    s.call("project_replay", json!({})).unwrap();
    // One undo takes all of it back.
    s.step("edit_undo");
    assert_eq!(s.hash(), before);
    s.step("edit_redo");
    assert_eq!(s.hash(), after);
    // The part goes by itself: what is before and after it stays.
    s.edit(json!([{ "op": "move_group", "group": "part", "by": 20 }]));
    let mut starts: Vec<Time> = s.state().timeline.unwrap().clips.iter().map(|c| c.start).collect();
    starts.sort();
    assert_eq!(starts, [0, 0, 0, 1, 1, 6, 6, 6, 6, 6, 23, 23, 23, 23, 23].map(Time::int));
}

#[test]
fn a_part_whose_sound_is_over_sooner_grows_again() {
    let mut s = Studio::new("shorter");
    let made = Command::new("ffmpeg").current_dir(&s.root).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=64x36:rate=10:duration=8", "-f", "lavfi", "-i", "sine=sample_rate=48000:duration=7.9", "-c:v", "ffv1", "-c:a", "pcm_s16le", "short.mkv"]).status().unwrap();
    assert!(made.success());
    let short = s.call("media_import", json!({ "path": "short.mkv" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "add_clip", "id": "a", "media": short, "stream": "video", "track": 0, "start": 0, "duration": 8, "sound": 0 }, { "op": "group_range", "group": "p", "clips": ["a"] }]));
    let whole = s.hash();
    assert_eq!(s.at("a-sound").1, Time::new(79, 10).unwrap());
    let to = |to: i64| json!([{ "op": "trim_group", "group": "p", "edge": "end", "to": to }]);
    s.edit(to(5));
    assert_eq!((s.at("a").1, s.at("a-sound").1), (Time::int(5), Time::int(5)));
    s.edit(to(8));
    assert_eq!(s.hash(), whole, "each as long as it was");
    let said = s.refused(to(9));
    assert!(said.contains("ends at 8 s"), "{said}");
    // One that changes nothing is left out of a batch, and refuses alone.
    let done = s.edit(json!([{ "op": "trim_group", "group": "p", "edge": "end", "to": 8 }, { "op": "trim_group", "group": "p", "edge": "end", "to": 7 }]));
    assert!(done["notes"][0].as_str().unwrap().contains("ops[0] was left out: trim_group changes nothing"), "{}", done["notes"]);
    assert!(s.refused(to(7)).contains("changes nothing"));
}

#[test]
fn small_things_said_of_hidden_and_locked_parts_are_right() {
    let mut s = Studio::new("small");
    parts(&mut s, 3);
    s.edit(json!([
        { "op": "set_gain", "clip": "a2-sound", "offset": 0, "duration": 1, "gain_db": -3 },
        { "op": "set_fade", "clip": "b2-sound", "fade_out": "1/2" },
        { "op": "set_group", "group": "part 1", "locked": true },
        { "op": "set_group", "group": "part 3", "locked": true }
    ]));
    let said = s.refused(json!([{ "op": "remove_transition", "id": "mix3" }]));
    assert!(said.contains("transition \"mix3\"") && said.contains("group \"part 3\"") && !said.contains("part 1"), "{said}");
    let seen = s.call("timeline_inspect", json!({})).unwrap();
    let count = |v: &Value, list: &str| v[list].as_array().into_iter().flatten().filter(|x| x["clip"].as_str().or(x["id"].as_str()).unwrap().contains('2')).count();
    assert_eq!((count(&seen, "gains"), count(&seen, "fades"), count(&seen, "cues")), (1, 1, 2));
    s.edit(json!([{ "op": "set_group", "group": "part 2", "hidden": true }]));
    let seen = s.call("timeline_inspect", json!({})).unwrap();
    assert_eq!((count(&seen, "gains"), count(&seen, "fades"), count(&seen, "cues")), (0, 0, 0));
    s.edit(json!([{ "op": "set_group", "group": "part 1", "hidden": true }, { "op": "set_group", "group": "part 3", "hidden": true }]));
    let e = s.call("captions_export", json!({ "output": "x.srt" })).unwrap_err();
    assert!(e.message.contains("all 6 captions") && e.message.contains("hidden with their group"), "{e}");
    // A clip given whole has a group that is one.
    let mut clip = serde_json::to_value(s.state().timeline.unwrap().clips.remove(0)).unwrap();
    (clip["id"], clip["track"], clip["group"]) = (json!("z"), json!(9), json!("/ /"));
    let said = s.refused(json!([{ "op": "restore_clip", "clip": clip }]));
    assert!(said.contains("is not a group"), "{said}");
}

/// Keys, fades, level changes and speed sit on the clip and go wherever its part goes; so it is on a branch and back.
#[test]
fn what_sits_on_the_clips_goes_along_on_every_branch() {
    let mut s = Studio::new("branch");
    parts(&mut s, 3);
    s.edit(json!([
        { "op": "set_keyframes", "clip": "a3", "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": 1, "value": 2, "ease": "smooth" }] },
        { "op": "set_keyframes", "clip": "b3-sound", "property": "gain", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": -12 }] },
        { "op": "set_fade", "clip": "a3-sound", "fade_in": "1/2" },
        { "op": "set_gain", "clip": "a3-sound", "start": 9, "end": "19/2", "gain_db": -6 },
        { "op": "remove_transition", "id": "mix3" },
        { "op": "set_speed", "clip": "b3", "speed": -1 }
    ]));
    let (first, picture, sound) = (s.head, s.frame(87), s.sound());
    let (hash, back) = (s.hash(), s.frame(105));
    s.call("branch_create", json!({ "name": "other", "revision": first })).unwrap();
    s.edit(json!([{ "op": "move_group", "group": "part 3", "by": 10 }]));
    let moved = s.hash();
    assert!(s.frame(187) == picture && s.frame(205) == back);
    let (a, n) = (s.sound(), 9600);
    assert!(a[180 * n..220 * n] == sound[80 * n..120 * n]);
    // The other branch is as it was, and goes its own way.
    let done = s.call("edit_apply", json!({ "branch": "other", "expected_revision": first, "ops": [{ "op": "trim_group", "group": "part 3", "edge": "end", "to": "23/2" }] })).unwrap();
    assert_ne!(done["state_hash"], json!(hash));
    let undone = s.call("edit_undo", json!({ "branch": "other", "expected_revision": done["revision"] })).unwrap();
    assert_eq!(undone["state_hash"], json!(hash));
    // Going back over many steps, and there again.
    for i in 0..40 {
        s.edit(json!([{ "op": "move_group", "group": "part 3", "by": if i % 2 == 0 { 1 } else { -1 } }]));
    }
    assert_eq!(s.hash(), moved);
    s.reopen();
    let to = s.call("edit_undo", json!({ "expected_revision": s.head, "to": first })).unwrap();
    s.head = to["revision"].as_i64().unwrap();
    assert_eq!(s.hash(), hash);
    s.step("edit_undo");
    assert_eq!(s.hash(), moved);
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn a_push_makes_room_and_takes_whole_parts_along() {
    let mut s = Studio::new("push");
    parts(&mut s, 5);
    let film = s.film.clone();
    // Something of part 4 on a track that part 2 has nothing on, a dissolve between two parts, and a caption and a title in no group.
    s.edit(json!([
        { "op": "add_clip", "id": "high", "media": film, "stream": "video", "track": 2, "start": 13, "duration": 1 },
        { "op": "group_range", "group": "part 4", "clips": ["high"] },
        { "op": "add_transition", "id": "between", "transition": "dissolve", "from": "b3", "to": "a4", "before": "1/4", "after": "1/4" },
        { "op": "add_clip", "id": "end", "media": film, "stream": "video", "track": 0, "start": 20, "duration": 2, "sound": 0 },
        { "op": "add_text", "id": "bye", "text": "B", "font": "DM Sans 700", "size_px": 12, "x": 4, "y": 16, "start": 20, "duration": 1 }
    ]));
    let first = s.hash();
    let push = |by: Value| json!([{ "op": "move_group", "group": "part 2", "by": by, "push": true }]);
    let refused = s.refused(json!([{ "op": "move_group", "group": "part 2", "by": 5 }]));
    assert!(refused.contains("push true"), "{refused}");
    let done = s.edit(push(json!(5)));
    assert_eq!(done["ops"], json!([{ "op": "move_group", "group": "part 2", "by": "5", "along": { "clips": ["end", "end-sound"], "groups": ["part 3", "part 4", "part 5"] } }]));
    assert!(done["notes"][0].as_str().unwrap().starts_with("moved along with group \"part 2\" by 5 s: 15 clips and 6 captions, among them all of \"part 3\", \"part 4\", \"part 5\""), "{}", done["notes"]);
    assert!(done["notes"][1].as_str().unwrap().contains("0 captions and 1 layer stay where they were"), "{}", done["notes"]);
    let t = |n: i64| Time::int(n);
    assert_eq!((s.at("a1").0, s.at("a2").0, s.at("b5-sound").0, s.at("high").0, s.at("end-sound").0), (t(0), t(9), t(23), t(18), t(25)));
    let state = s.state();
    let tl = state.timeline.as_ref().unwrap();
    assert_eq!((tl.transitions.len(), tl.captions.as_ref().unwrap().cues.last().unwrap().end), (6, t(24)));
    assert_eq!(state.layers.iter().find(|l| l.id() == "title5").unwrap().time().unwrap().0, t(21));
    // Earlier by as much, it closes up: the first state.
    s.edit(push(json!(-5)));
    assert_eq!(s.hash(), first);
    for _ in 0..2 {
        s.step("edit_undo");
    }
    assert_eq!(s.hash(), first);
    s.step("edit_redo");
    s.step("edit_redo");
    s.call("project_replay", json!({})).unwrap();

    // What has to move and cannot is named: a clip that stays, a lock, the start of the film.
    s.edit(json!([{ "op": "add_clip", "id": "wall", "media": film, "stream": "video", "track": 2, "start": 16, "duration": 1 }]));
    let said = s.refused(push(json!(3)));
    assert!(said.contains("\"high\"") && said.contains("\"wall\" is in the way"), "{said}");
    s.edit(json!([{ "op": "remove_clip", "id": "wall" }, { "op": "set_group", "group": "part 4", "locked": true }]));
    let said = s.refused(push(json!(3)));
    assert!(said.contains("locked with its group \"part 4\""), "{said}");
    s.edit(json!([{ "op": "set_group", "group": "part 4", "locked": false }, { "op": "set_track", "stream": "video", "track": 2, "locked": true }]));
    let said = s.refused(push(json!(3)));
    assert!(said.contains("video track 2 is locked"), "{said}");
    let said = s.refused(push(json!(-2)));
    assert!(said.contains("where clip \"b1") && !said.contains("push true"), "{said}");
    let said = s.refused(json!([{ "op": "move_group", "group": "part 2/title", "dx": 3, "push": true }]));
    assert!(said.contains("push is for a move in time"), "{said}");
    let said = s.refused(json!([{ "op": "move_group", "group": "part 2", "by": 1, "along": { "clips": ["a1"] } }]));
    assert!(said.contains("along is set by the engine"), "{said}");
}

#[test]
fn a_locked_part_of_five_hundred_costs_an_edit_little() {
    let mut s = Studio::new("large");
    let film = s.film.clone();
    let clip = |i: i64| json!({ "op": "add_clip", "id": format!("n{i}"), "media": film, "stream": "video", "track": i % 5, "start": i / 5 * 2, "duration": 1 });
    s.edit(json!((0..500).map(clip).chain([json!({ "op": "add_clip", "id": "free", "media": film, "stream": "video", "track": 9, "start": 0, "duration": 1 })]).collect::<Vec<_>>()));
    let ids: Vec<String> = (0..500).map(|i| format!("n{i}")).collect();
    s.edit(json!([{ "op": "group_range", "group": "all", "clips": ids }]));
    let mut time = |ops: Value| {
        let at = std::time::Instant::now();
        s.edit(ops);
        at.elapsed().as_secs_f64()
    };
    let nudge = |n: i64| json!((0..100).map(|i| json!({ "op": "move_clip", "id": "free", "start": n + 1 + i % 2 })).collect::<Vec<_>>());
    let (one, open) = (time(json!([{ "op": "move_clip", "id": "free", "start": 7 }])), time(nudge(10)));
    let moved = time(json!([{ "op": "move_group", "group": "all", "by": 1 }]));
    time(json!([{ "op": "set_group", "group": "all", "locked": true }]));
    let (one_locked, locked) = (time(json!([{ "op": "move_clip", "id": "free", "start": 7 }])), time(nudge(20)));
    println!("one edit {one:.3} s, and {one_locked:.3} s with 500 clips locked; a hundred in a batch {open:.3} and {locked:.3} s; moving all 500 {moved:.3} s");
    assert!(one_locked < 1.0 && locked < 3.0 && moved < 3.0, "{one_locked} {locked} {moved}");
}

/// Captions of nobody behind those of a part that goes along: they keep their order and their distance, whatever moved it.
#[test]
fn later_captions_of_nobody_make_room_for_those_of_any_part() {
    let mut s = Studio::new("loose");
    let film = s.film.clone();
    let clip = |id: &str, track: u32, start: i64, duration: i64| json!({ "op": "add_clip", "id": id, "media": film, "stream": "video", "track": track, "start": start, "source_in": start, "duration": duration });
    let cue = |id: &str, start: f64, end: f64| json!({ "op": "add_cue", "id": id, "start": format!("{}/2", (start * 2.0) as i64), "end": format!("{}/2", (end * 2.0) as i64), "text": id });
    s.edit(json!([
        clip("intro", 0, 0, 4), clip("a", 0, 4, 4), clip("far", 3, 14, 2),
        cue("early", 1.0, 2.0), cue("loose", 5.0, 5.5), cue("mine", 6.0, 7.0), cue("between", 7.0, 7.5), cue("last", 7.5, 8.0), cue("behind", 8.0, 9.0), cue("other", 14.0, 15.0), cue("end", 17.0, 18.0),
        { "op": "group_range", "group": "opening", "clips": ["intro"] },
        { "op": "group_range", "group": "part", "clips": ["a"], "cues": ["mine", "last"] },
        // On a track nothing makes room on: it goes for its caption.
        { "op": "group_range", "group": "outro", "clips": ["far"], "cues": ["other"] }
    ]));
    let first = s.hash();
    let starts = |s: &mut Studio| -> Vec<(String, f64)> { s.state().timeline.unwrap().captions.unwrap().cues.iter().map(|c| (c.id.clone(), c.start.as_f64())).collect() };
    let was = starts(&mut s);
    let push = |by: Value| json!([{ "op": "move_group", "group": "opening", "by": by, "push": true }]);
    let slower = json!([{ "op": "set_speed", "clip": "intro", "speed": "1/2", "pitch": "follow", "push": true }]);
    let faster = json!([{ "op": "set_speed", "clip": "intro", "speed": 2, "pitch": "follow", "push": true }]);
    for (ops, by) in [(push(json!(4)), 4.0), (slower, 4.0), (faster.clone(), -2.0)] {
        // Closing up, the first of them would come over one that stays, and says so.
        if by < 0.0 {
            assert!(s.refused(ops.clone()).contains("loose"));
            s.edit(json!([{ "op": "remove_cue", "id": "loose" }]));
        }
        let done = s.edit(ops);
        for (id, now) in starts(&mut s) {
            let then = was.iter().find(|w| w.0 == id).unwrap().1;
            let stays = ["early", "loose"].contains(&id.as_str());
            assert_eq!(now, if stays { then } else { then + by }, "{id} by {by}");
        }
        assert_eq!(s.at("far").0.as_f64(), 14.0 + by);
        assert!(done["notes"].to_string().contains("6 captions, among them all of \\\"outro\\\", \\\"part\\\""), "{done}");
        s.call("project_replay", json!({})).unwrap();
        s.step("edit_undo");
        if by < 0.0 {
            s.step("edit_undo");
        }
        assert_eq!(s.hash(), first);
    }
    // Where no captions go with a group, those of nobody stay.
    s.edit(json!([{ "op": "group_range", "group": null, "cues": ["mine", "last"] }]));
    s.edit(push(json!(4)));
    assert_eq!(starts(&mut s), was);
}

/// Another speed for a clip makes room as a push does: a part that has to move goes whole, and of the part the clip is
/// in what comes after it.
#[test]
fn another_speed_takes_whole_parts_along() {
    let mut s = Studio::new("speed");
    parts(&mut s, 3);
    let film = s.film.clone();
    // Before the parts a clip in none, after them music of part 1 on a track of its own, and things in no part.
    s.edit(json!([
        { "op": "move_group", "group": "part 1", "by": 4, "push": true },
        { "op": "add_clip", "id": "intro", "media": film, "stream": "video", "track": 0, "start": 0, "source_in": 1, "duration": 4, "sound": 0 },
        { "op": "add_clip", "id": "music", "media": film, "stream": "audio", "track": 3, "start": 5, "duration": 2 },
        { "op": "group_range", "group": "part 1", "clips": ["music"] },
        { "op": "add_text", "id": "loose", "text": "L", "font": "DM Sans 700", "size_px": 12, "x": 4, "y": 16, "start": 9, "duration": 1 },
        { "op": "add_cue", "id": "line", "start": 0, "end": 1, "text": "Line" }
    ]));
    let first = s.hash();
    let times = |s: &mut Studio| {
        let state = s.state();
        let tl = state.timeline.unwrap();
        let mut out: std::collections::BTreeMap<String, Time> = tl.clips.iter().map(|c| (c.id.clone(), c.start)).collect();
        out.extend(tl.captions.unwrap().cues.iter().map(|c| (c.id.clone(), c.start)));
        out.extend(state.layers.iter().map(|l| (l.id().to_string(), l.time().unwrap().0)));
        out.extend(state.layer_groups.iter().map(|g| (g.group.clone(), g.keyframes[0].keys[0].at)));
        (out, tl.transitions.len())
    };
    let (was, dissolves) = times(&mut s);
    let moved = |s: &mut Studio, by: Time, stay: &[&str]| {
        let (now, left) = times(s);
        assert_eq!(left, dissolves);
        for (id, start) in &was {
            let want = if stay.contains(&id.as_str()) { *start } else { start.plus(by).unwrap() };
            assert_eq!(now.get(id), Some(&want), "{id}");
        }
    };
    let speed = |clip: &str, more: Value| {
        let mut op = json!({ "op": "set_speed", "clip": clip, "push": true });
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!([op])
    };
    // Half as fast, it needs four seconds more: all three parts move, title, captions, keys and music with them.
    let outside = ["intro", "intro-sound", "line", "loose"];
    let done = s.edit(speed("intro", json!({ "speed": "1/2", "pitch": "follow" })));
    moved(&mut s, Time::int(4), &outside);
    assert!(done["notes"][0].as_str().unwrap().starts_with("moved along with clip \"intro\" by 4 s: 13 clips and 6 captions, among them all of \"part 1\", \"part 2\", \"part 3\""), "{}", done["notes"]);
    let slow = s.hash();
    s.step("edit_undo");
    assert_eq!(s.hash(), first);
    s.step("edit_redo");
    assert_eq!(s.hash(), slow);
    // As fast as before again, they close up.
    s.edit(speed("intro", json!({ "speed": 1 })));
    assert_eq!(s.hash(), first);

    // A held frame, with the sound waiting and with the sound going on past the clip's end.
    s.edit(speed("intro", json!({ "speed": 0, "at": 2, "duration": 3, "sound": "pause" })));
    moved(&mut s, Time::int(3), &outside);
    s.reopen();
    s.step("edit_undo");
    assert_eq!(s.hash(), first);
    s.edit(speed("intro", json!({ "speed": 0, "at": 4, "duration": 2 })));
    moved(&mut s, Time::int(2), &outside);
    s.step("edit_undo");

    // In part 1 the first clip: of its own part the second goes, and its caption that begins there; the title, the music and
    // the caption from before stay, the part's own keys too. The parts after it go whole, and so does the caption track.
    s.edit(json!([{ "op": "add_cue", "id": "end", "start": 7, "end": 8, "text": "End" }, { "op": "group_range", "group": "part 1", "cues": ["end"] }, { "op": "add_cue", "id": "after", "start": 16, "end": 17, "text": "After" }]));
    let whole = s.hash();
    s.edit(speed("a1", json!({ "speed": "1/2", "pitch": "follow" })));
    let (now, _) = times(&mut s);
    let at = |id: &str| now[id];
    let t = |n: i64| Time::int(n);
    assert_eq!((at("a1"), at("b1"), at("b1-sound"), at("end"), at("after")), (t(4), t(8), t(8), t(9), t(18)));
    assert_eq!((at("title1"), at("part 1/title"), at("music"), at("c1"), at("d1"), at("loose"), at("line")), (t(4), t(4), t(5), t(4), t(5), t(9), t(0)));
    assert_eq!((at("a2"), at("title2"), at("part 2/title"), at("c2"), at("d3")), (t(10), t(10), t(10), t(10), t(15)));
    s.step("edit_undo");
    assert_eq!(s.hash(), whole);
    s.call("project_replay", json!({})).unwrap();

    // Without push nothing moves, and what cannot move refuses it.
    assert!(s.refused(json!([{ "op": "set_speed", "clip": "intro", "speed": "1/2", "pitch": "follow" }])).contains("Give push true"));
    s.edit(json!([{ "op": "set_group", "group": "part 2", "locked": true }]));
    let said = s.refused(speed("intro", json!({ "speed": "1/2", "pitch": "follow" })));
    assert!(said.contains("locked") && said.contains("part 2"), "{said}");
}

/// Without groups the same operations are stored as before there were any.
#[test]
fn another_speed_without_groups_stores_what_it_did() {
    let mut s = Studio::new("nogroups");
    let film = s.film.clone();
    s.edit(json!([
        { "op": "add_clip", "id": "a", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 2, "sound": 0 },
        { "op": "add_clip", "id": "b", "media": film, "stream": "video", "track": 0, "start": 2, "duration": 2, "sound": 0 },
        { "op": "add_cue", "id": "q", "start": 2, "end": 3, "text": "Q" }
    ]));
    let done = s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": "1/2", "pitch": "follow", "push": true }]));
    let ops: Vec<&str> = done["ops"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(ops, ["replace_clips"]);
    assert!(!done["notes"].to_string().contains("moved along"), "{}", done["notes"]);
    s.step("edit_undo");
    let done = s.edit(json!([{ "op": "set_speed", "clip": "a", "speed": 0, "at": 1, "duration": 1, "sound": "pause", "push": true }]));
    let ops: Vec<&str> = done["ops"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(ops, ["split_clip", "split_clip", "shift_clips", "restore_clip"]);
}
