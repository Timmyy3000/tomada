//! What keeps a film with scenes safe: the locks of the film hold in a scene too, a file that no engine made is refused
//! in plain words, and scenes shown more often than fits are not put together. Needs a graphics adapter.

use std::path::PathBuf;

use rusqlite::{params, Connection};
use serde_json::{json, Value};
use tomada::{state, store, Code, Op, Request, State, Workspace};

const P: &str = "film.toma";

struct Desk {
    root: PathBuf,
    ws: Workspace,
    head: i64,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn text(id: &str, start: i64) -> Value {
    json!({ "op": "add_text", "id": id, "text": id, "font": "DM Sans 700", "size_px": 14, "x": 5, "y": 40, "color": "#ffffff", "start": start, "duration": 2 })
}

fn shown(id: &str, of: &str, track: i64, start: i64, duration: i64) -> Value {
    json!({ "op": "add_clip", "id": id, "media": format!("sequence:{of}"), "stream": "video", "track": track, "start": start, "duration": duration })
}

impl Desk {
    /// The scenes `a` and `b`, with a text in `a`. No clip shows either.
    fn new(name: &str) -> Desk {
        let root = std::env::temp_dir().join(format!("tomada-scenes-safe-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut d = Desk { ws: Workspace::without_cache(&root).unwrap(), root, head: 0 };
        d.call("project_create", json!({ "width": 160, "height": 90, "frame_rate": 10 })).unwrap();
        d.edit(None, json!([{ "op": "set_sequence", "id": "a" }, { "op": "set_sequence", "id": "b" }]));
        d.edit(Some("a"), json!([text("first", 0)]));
        d
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).expect("a call a client may send"))
    }

    fn try_edit(&mut self, sequence: Option<&str>, on: i64, ops: Value) -> tomada::Result<Value> {
        let made = self.call("edit_apply", json!({ "expected_revision": on, "sequence": sequence, "ops": ops }))?;
        self.head = made["revision"].as_i64().unwrap();
        Ok(made)
    }

    #[track_caller]
    fn edit(&mut self, sequence: Option<&str>, ops: Value) {
        self.try_edit(sequence, self.head, ops).unwrap();
    }

    /// An edit, an undo and a redo in `a` are refused, each in words that have all of `names`.
    #[track_caller]
    fn is_locked(&mut self, on: i64, names: &[&str]) {
        let tries = [("edit_apply", json!({ "ops": [text("more", 0)] })), ("edit_undo", json!({})), ("edit_redo", json!({}))];
        for (tool, mut args) in tries {
            (args["expected_revision"], args["sequence"]) = (json!(on), json!("a"));
            let said = self.call(tool, args).unwrap_err();
            assert!(said.code == Code::InvalidOp && names.iter().all(|n| said.message.contains(n)), "{tool}: {said}");
        }
    }
}

#[test]
fn a_lock_on_the_clip_of_a_scene_holds_what_is_in_it() {
    let mut d = Desk::new("locks");
    // Something to undo and something to make again.
    d.edit(Some("a"), json!([text("second", 2)]));
    d.edit(Some("a"), json!([text("third", 4)]));
    d.head = d.call("edit_undo", json!({ "expected_revision": d.head, "sequence": "a" })).unwrap()["revision"].as_i64().unwrap();
    let track = |locked: bool| json!([{ "op": "set_track", "stream": "video", "track": 1, "locked": locked }]);
    let group = |locked: bool| json!([{ "op": "set_group", "group": "kept", "locked": locked }]);

    // By its track. One who has not seen that yet is told that the film has moved on, as with all that is set on tracks.
    d.edit(None, json!([shown("one", "a", 1, 0, 3)]));
    let known = d.head;
    d.edit(None, track(true));
    assert_eq!(d.try_edit(Some("a"), known, json!([text("more", 0)])).unwrap_err().code, Code::StaleRevision);
    d.is_locked(d.head, &["sequence \"a\" is locked with clip \"one\"", "video track 1", "set_track", "without sequence"]);
    // What is in another scene, or in one that no clip shows, is free.
    d.edit(Some("b"), json!([text("other", 0)]));
    // A clip that is free shows it too.
    d.edit(None, json!([shown("two", "a", 0, 5, 3)]));
    d.edit(Some("a"), json!([{ "op": "update_text", "id": "first", "text": "New" }]));
    d.head = d.call("edit_undo", json!({ "expected_revision": d.head, "sequence": "a" })).unwrap()["revision"].as_i64().unwrap();

    // By the group around its group, set after the revision that the other one knows: that is no reason to refuse an
    // edit in a scene, and the lock counts all the same.
    d.edit(None, json!([{ "op": "group_range", "group": "kept/in", "clips": ["two"] }]));
    let known = d.head;
    d.edit(None, group(true));
    d.is_locked(known, &["sequence \"a\" is locked with clip"]);
    d.edit(None, track(false));
    d.edit(Some("a"), json!([text("fourth", 0)]));
    d.head = d.call("edit_undo", json!({ "expected_revision": d.head, "sequence": "a" })).unwrap()["revision"].as_i64().unwrap();
    d.edit(None, json!([{ "op": "remove_clip", "id": "one" }]));
    d.is_locked(d.head, &["clip \"two\"", "group \"kept\"", "set_group"]);
    d.edit(None, group(false));
    d.edit(Some("a"), json!([text("fifth", 0)]));
    let back = d.call("edit_undo", json!({ "expected_revision": d.head, "sequence": "a" })).unwrap();
    d.call("edit_redo", json!({ "expected_revision": back["revision"], "sequence": "a" })).unwrap();
}

/// Write `ops` into the file as its next revision, with the hashes that belong to it, as anybody can. `after` is what the
/// state is made from there on, where the engine would not make it.
fn forge(d: &Desk, ops: Vec<Value>, inverse: Option<Vec<Value>>) {
    let file = d.root.join(P);
    let conn = store::open(&file).unwrap();
    let (tip, mut state, _): (i64, State, String) = store::replay(&conn, None).unwrap();
    drop(conn);
    let ops: Vec<Op> = serde_json::from_value(json!(ops)).unwrap();
    let mut back = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        // One that even a replay refuses has no state to hash.
        let Ok((_, undo)) = state::apply(&mut state, op, tip + 1, i, None) else { break };
        back.insert(0, undo);
    }
    let back = inverse.map_or_else(|| json!(back), |i| json!(i));
    let db = Connection::open(&file).unwrap();
    db.execute("INSERT INTO revisions (id, parent, kind, ops, inverse, state_hash) VALUES (?1, ?2, 'edit', ?3, ?4, ?5)", params![tip + 1, tip, json!(ops).to_string(), back.to_string(), state::state_hash(&state)]).unwrap();
    db.execute("UPDATE branches SET tip = ?1 WHERE name = 'main'", [tip + 1]).unwrap();
}

#[test]
fn a_file_with_scenes_that_no_engine_made_is_refused() {
    let clip = |of: &str| json!({ "id": "c", "media": format!("sequence:{of}"), "stream": "video", "track": 0, "start": "0", "source_in": "0", "duration": "3" });
    let scene = |id: &str, clips: Vec<Value>| json!({ "id": id, "name": id, "clips": clips });
    let put = |at: usize, sequence: Value| json!({ "op": "restore_sequence", "index": at, "sequence": sequence });
    let fast = |mut clip: Value| {
        clip["speed"] = json!("2");
        json!({ "op": "restore_clip", "clip": clip })
    };
    let bad = [
        ("a scene in a scene", vec![put(2, scene("c", vec![clip("a")]))], "can't hold another scene"),
        ("a scene in itself", vec![put(2, scene("c", vec![clip("c")]))], "can't hold another scene"),
        ("a clip of a scene that is not there", vec![json!({ "op": "restore_clip", "clip": clip("gone") })], "no sequence with id \"gone\""),
        ("two scenes with one id", vec![put(0, scene("a", vec![]))], "can't be put back"),
        ("more scenes than there can be", (0..199).map(|i| put(0, scene(&format!("s{i}"), vec![]))).collect(), "at most 200 scenes"),
        ("an id that is none", vec![put(0, scene("a:b", vec![]))], "\"a:b\""),
        ("a speed that no engine draws", vec![fast(clip("a"))], "another speed"),
    ];
    for (n, (what, ops, says)) in bad.into_iter().enumerate() {
        let mut d = Desk::new(&format!("forged-{n}"));
        forge(&d, ops, None);
        let before = std::fs::read(d.root.join(P)).unwrap();
        // As a new process finds it, and as this one does.
        for fresh in [true, false] {
            let next = d.head + 1;
            for (tool, args) in [
                ("project_status", json!({})),
                ("project_replay", json!({})),
                ("render_png", json!({ "output": "o.png", "frame": 1 })),
                ("render_png", json!({ "output": "o.png", "frame": 1, "sequence": "a" })),
                ("render_range", json!({ "output": "o.mp4" })),
                ("render_sheet", json!({})),
                ("timeline_inspect", json!({})),
                ("captions_export", json!({ "output": "o.srt" })),
                ("edit_apply", json!({ "expected_revision": next, "ops": [text("mine", 0)] })),
                ("edit_apply", json!({ "expected_revision": next, "sequence": "a", "ops": [text("mine", 0)] })),
                ("edit_undo", json!({ "expected_revision": next })),
            ] {
                if fresh {
                    store::forget();
                }
                let said = d.call(tool, args).expect_err(what);
                assert!(said.code == Code::Corrupt && said.message.contains(says), "{what}, {tool}: {said}");
            }
        }
        assert!(std::fs::read(d.root.join(P)).unwrap() == before && !d.root.join("o.png").exists(), "{what}: the file is as it was");
        // What came before it is still there.
        assert!(d.call("project_status", json!({ "revision": d.head })).is_ok(), "{what}");
    }

    // The way back can be forged as well: the undo is refused, and the film stays as good as it is.
    let mut d = Desk::new("forged-undo");
    forge(&d, vec![text("mine", 0)], Some(vec![put(2, scene("c", vec![clip("a")]))]));
    let tip = d.head + 1;
    let said = d.call("edit_undo", json!({ "expected_revision": tip })).unwrap_err();
    assert!(said.message.contains("can't hold another scene"), "{said}");
    assert_eq!(d.call("project_status", json!({})).unwrap()["revision"], tip);
}

#[test]
fn scenes_shown_more_often_than_fits_are_refused_and_can_still_be_edited() {
    let mut d = Desk::new("many");
    d.edit(Some("a"), Value::Array((0..500).map(|i| text(&format!("t{i}"), i % 9)).collect()));
    d.edit(None, Value::Array((0..1000).map(|i| shown(&format!("c{i}"), "a", 0, i, 1)).collect()));
    for (tool, args) in [("render_range", json!({ "output": "o.mp4", "start": 0, "end": 1 })), ("render_sheet", json!({})), ("captions_export", json!({ "output": "o.srt" }))] {
        let said = d.call(tool, args).unwrap_err();
        assert!(said.message.contains("too much to be shown together") && said.message.contains("501 layers") && said.message.contains("1000 clips"), "{tool}: {said}");
    }
    // One picture needs no more than what shows in it, and the scene alone is as good as ever.
    d.call("render_png", json!({ "output": "o.png", "frame": 1 })).unwrap();
    d.call("render_sheet", json!({ "sequence": "a" })).unwrap();
    // The way out of it.
    d.edit(None, Value::Array((20..1000).map(|i| json!({ "op": "remove_clip", "id": format!("c{i}") })).collect()));
    d.call("render_range", json!({ "output": "o.mp4", "start": 0, "end": 1 })).unwrap();
}
