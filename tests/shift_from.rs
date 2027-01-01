//! `shift_from` makes room in a film or closes it: what belongs together goes or stays together. Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Commit, Op, Time, Workspace};

const P: &str = "film.toma";

struct Film {
    root: PathBuf,
    ws: Workspace,
    head: i64,
    sound: String,
}

impl Drop for Film {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Film {
    fn new(name: &str) -> Film {
        let root = std::env::temp_dir().join(format!("tomada-shift-from-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let done = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "anullsrc=r=8000:cl=mono", "-t", "330"]).arg(root.join("s.wav")).status().expect("run ffmpeg");
        assert!(done.success());
        let mut ws = Workspace::without_cache(&root).unwrap();
        ws.project_create_timeline(P, 160, 90, Time::int(5), None).unwrap();
        let sound = ws.media_import(P, "s.wav").unwrap().hash;
        Film { root, ws, head: 0, sound }
    }

    fn try_edit(&mut self, ops: Value) -> Result<Commit, String> {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        let made = self.ws.edit_apply(P, self.head, &ops, None, None).map_err(|e| e.message)?;
        self.head = made.revision;
        Ok(made)
    }

    fn edit(&mut self, ops: Value) -> Commit {
        self.try_edit(ops).unwrap()
    }

    fn state(&mut self) -> Value {
        serde_json::to_value(self.ws.project_status(P, None).unwrap().state).unwrap()
    }

    /// The start of everything there is, by id.
    fn starts(&mut self) -> std::collections::BTreeMap<String, String> {
        let s = self.state();
        let tl = &s["timeline"];
        let of = |all: &Value, at: &str| -> Vec<(String, String)> { all.as_array().into_iter().flatten().map(|c| (c["id"].as_str().unwrap().to_string(), c.get(at).map_or("0".into(), |v| v.to_string().replace('"', "")))).collect() };
        [of(&tl["clips"], "start"), of(&tl["captions"]["cues"], "start"), of(&s["layers"], "start"), of(&s["moments"], "at")].concat().into_iter().collect()
    }

    fn sound(&self, id: &str, track: i64, start: i64, long: i64) -> Value {
        json!({ "op": "add_clip", "id": id, "media": self.sound, "stream": "audio", "track": track, "start": start, "source_in": 0, "duration": long })
    }
}

fn cue(id: &str, start: i64, end: i64) -> Value {
    json!({ "op": "add_cue", "id": id, "text": format!("Said {id}"), "start": start, "end": end })
}

fn text(id: &str, start: i64, duration: i64) -> Value {
    json!({ "op": "add_text", "id": id, "text": id, "font": "DM Sans 700", "size_px": 18, "x": 8, "y": 20, "start": start, "duration": duration })
}

#[test]
fn a_scene_put_into_a_long_film_moves_what_comes_after_it() {
    let mut f = Film::new("long");
    let ops = json!([
        f.sound("voice", 0, 574, 94), f.sound("second", 0, 676, 40), f.sound("music", 1, 318, 323),
        { "op": "set_track", "track": 0, "role": "voiceover" }, { "op": "set_track", "track": 1, "role": "music" },
        cue("a", 574, 600), cue("b", 600, 640), cue("c", 640, 668),
        // A breath before its voice.
        cue("d", 675, 690), cue("e", 690, 716),
        text("early", 620, 20), text("late", 650, 5),
    ]);
    f.edit(ops);
    let (before, hash) = (f.starts(), f.ws.project_status(P, None).unwrap().state_hash);
    let made = f.edit(json!([
        { "op": "set_sequence", "id": "new" },
        { "op": "shift_from", "at": 629, "by": 18 },
        { "op": "add_clip", "id": "shown", "media": "sequence:new", "stream": "video", "track": 0, "start": 629, "source_in": 0, "duration": 18 },
    ]));
    let after = f.starts();
    for (id, was) in &before {
        let goes = ["second", "d", "e", "late"].contains(&id.as_str());
        let was: i64 = was.parse().unwrap();
        assert_eq!(after[id], (was + if goes { 18 } else { 0 }).to_string(), "{id}");
    }
    assert_eq!(made.stayed, ["voice", "music"]);
    assert!(made.notes.iter().any(|n| n.contains("\"voice\"") && n.contains("\"music\"")), "{:?}", made.notes);
    let back = f.ws.edit_undo(P, f.head).unwrap();
    f.head = back.revision;
    assert_eq!(f.ws.project_status(P, None).unwrap().state_hash, hash);
}

#[test]
fn a_caption_goes_with_the_voice_it_was_said_in() {
    // Only the narrator's track has a role, and there is an interview on a plain one.
    let mut f = Film::new("voices");
    let ops = json!([
        f.sound("narrator", 0, 0, 10), f.sound("interview", 2, 8, 30), f.sound("music", 1, 20, 100),
        { "op": "set_track", "track": 0, "role": "voiceover" }, { "op": "set_track", "track": 1, "role": "music" },
        cue("one", 9, 12), cue("two", 25, 30), cue("three", 50, 55),
    ]);
    f.edit(ops);
    f.edit(json!([{ "op": "shift_from", "at": 8, "by": 5 }]));
    let now = f.starts();
    // The narrator's stays, the interview's goes, and what lies over music alone goes by its own start.
    assert_eq!(["one", "two", "three", "narrator", "interview", "music"].map(|id| now[id].as_str()), ["9", "30", "55", "0", "13", "25"]);
}

#[test]
fn what_belongs_together_goes_by_its_earliest_start() {
    let mut f = Film::new("wholes");
    let ops = json!([
        f.sound("a", 0, 0, 10), f.sound("linked", 1, 6, 4), { "op": "link_clips", "clips": ["a", "linked"] },
        f.sound("b", 0, 20, 10),
        text("in", 3, 2), text("in-too", 12, 2), text("out", 12, 2), text("out-too", 15, 2),
        { "op": "group_range", "group": "early", "clips": [], "layers": ["in", "in-too"] },
        { "op": "group_range", "group": "late/inner", "clips": [], "layers": ["out"] },
        { "op": "group_range", "group": "late/other", "clips": [], "layers": ["out-too"] },
        { "op": "set_group", "group": "late", "keyframes": [{ "property": "opacity", "keys": [{ "at": 12, "value": 0 }, { "at": 13, "value": 1 }] }] },
        { "op": "set_moment", "id": "free", "at": 11 }, { "op": "set_moment", "id": "sooner", "at": 4 },
        { "op": "set_moment", "id": "cut", "clip": "b", "edge": "start" },
        text("hung", 0, 2), { "op": "set_layer", "layer": "hung", "start_on": { "moment": "cut", "offset": -1 } },
        text("stays", 0, 2), { "op": "set_layer", "layer": "stays", "start_on": { "moment": "sooner", "offset": 7 } },
    ]);
    f.edit(ops);
    f.edit(json!([{ "op": "shift_from", "at": 5, "by": 4 }]));
    let now = f.starts();
    let want = [("a", "0"), ("linked", "6"), ("b", "24"), ("in", "3"), ("in-too", "12"), ("out", "16"), ("out-too", "19"), ("free", "15"), ("sooner", "4"), ("cut", "24"), ("hung", "23"), ("stays", "11")];
    for (id, at) in want {
        assert_eq!(now[id], at, "{id}: {now:?}");
    }
    let keys = f.state()["layer_groups"].as_array().unwrap().iter().find(|g| g["group"] == "late").unwrap()["keyframes"][0]["keys"].clone();
    assert_eq!((keys[0]["at"].to_string().replace('"', ""), keys[1]["at"].to_string().replace('"', "")), ("16".into(), "17".into()));
}

#[test]
fn what_would_not_fit_is_refused_with_both_named() {
    let mut f = Film::new("refused");
    let ops = json!([f.sound("a", 0, 0, 10), f.sound("b", 0, 12, 10), f.sound("long", 1, 0, 30), cue("one", 1, 5), cue("two", 40, 45)]);
    f.edit(ops);
    let said = f.try_edit(json!([{ "op": "shift_from", "at": 12, "by": -3 }])).unwrap_err();
    assert!(said.contains("\"a\"") && said.contains("\"b\""), "{said}");
    let said = f.try_edit(json!([{ "op": "shift_from", "at": 40, "by": -36 }])).unwrap_err();
    assert!(said.contains("\"one\"") && said.contains("\"two\""), "{said}");
    f.edit(json!([{ "op": "set_track", "track": 0, "locked": true }]));
    let said = f.try_edit(json!([{ "op": "shift_from", "at": 12, "by": 3 }])).unwrap_err();
    assert!(said.contains("locked"), "{said}");
    f.edit(json!([{ "op": "set_track", "track": 0, "locked": false }]));
    // Closed by what there is room for: up to the end of the one before.
    f.edit(json!([{ "op": "shift_from", "at": 12, "by": -2 }]));
    assert_eq!(f.starts()["b"], "10");
    // At the end there is nothing to move, which is no reason to refuse the rest.
    let made = f.edit(json!([{ "op": "shift_from", "at": 80, "by": 5 }, text("t", 80, 2)]));
    assert!(made.notes.iter().any(|n| n.contains("nothing begins at 80 s")), "{:?}", made.notes);
    let said = f.try_edit(json!([{ "op": "shift_from", "at": 90, "by": 5 }])).unwrap_err();
    assert!(said.contains("nothing begins at 90 s"), "{said}");
}
