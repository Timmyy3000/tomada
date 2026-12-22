//! A history to read and to go back in: when each step was made and how much
//! it did, in pages, and an earlier state made again as a step of its own.
//! Calls go in as the JSON a client sends. Needs no graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{AssetKind, Code, Op, Request, Time, Workspace};

#[path = "../examples/make_media.rs"]
mod make_media;

const P: &str = "history.toma";

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-history-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("box.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0H40V20H0Z" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        make_media::plate(&dir, 64, 36, 4);
        Root(dir.canonicalize().unwrap())
    }

    fn sql(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.0.join(P)).unwrap()
    }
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
    fn new(root: &Root) -> Studio {
        let mut ws = Workspace::without_cache(&root.0).unwrap();
        ws.set_author(Some("an agent"));
        ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
        Studio { ws, head: 0 }
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).expect("a call a client may send");
        self.ws.execute(request)
    }

    fn edit(&mut self, label: Option<&str>, ops: Value) -> i64 {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        self.head = self.ws.edit_apply(P, self.head, &ops, None, label).unwrap().revision;
        self.head
    }

    fn go(&mut self, tool: &str, more: Value) -> Value {
        let mut args = json!({ "expected_revision": self.head });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let done = self.call(tool, args).unwrap();
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn hash(&mut self, revision: i64) -> String {
        self.ws.project_status(P, Some(revision)).unwrap().state_hash
    }

    fn page(&mut self, more: Value) -> Value {
        self.call("history_list", more).unwrap()
    }
}

/// Twelve sounds and two pictures, in a step with a name.
fn film(s: &mut Studio) -> (String, String) {
    let media = s.ws.media_import(P, "plate.mp4").unwrap().hash;
    let svg = s.ws.asset_import(P, "box.svg", AssetKind::Svg).unwrap().hash;
    let sounds =
        (0..12).map(|i| json!({ "op": "add_clip", "id": format!("s{i}"), "media": media, "stream": "audio", "track": i % 3, "start": i, "duration": 1 }));
    let pictures =
        (0..2).map(|i| json!({ "op": "add_clip", "id": format!("v{i}"), "media": media, "stream": "video", "track": 0, "start": 2 * i, "duration": 2 }));
    s.edit(Some("voice, music and effects"), sounds.chain(pictures).collect());
    (media, svg)
}

#[test]
fn a_list_says_who_when_what_and_how_much() {
    let root = Root::new("list");
    let began = std::time::SystemTime::now();
    let mut s = Studio::new(&root);
    let (_, svg) = film(&mut s);
    s.edit(
        Some("a word"),
        json!([{ "op": "add_vector", "id": "a", "svg": svg, "x": 1, "y": 2 }, { "op": "add_vector", "id": "b", "svg": svg, "x": 1, "y": 2 },
        { "op": "add_cue", "id": "c", "start": 0, "end": 1, "text": "word" }, { "op": "set_track", "track": 1, "muted": true }]),
    );
    s.ws.set_author(Some("the person"));
    s.edit(None, json!([{ "op": "update_vector", "id": "a", "x": 5 }, { "op": "remove_layer", "id": "b" }, { "op": "split_clip", "id": "v0", "at": 1, "new_id": "v0b" }, { "op": "set_project_name", "name": "film" }]));
    let undone = s.go("edit_undo", json!({}));
    assert_eq!(
        (undone.get("label"), &undone["changes"]["layers"]),
        (None, &json!({ "added": 1, "changed": 1 }))
    );
    let undone = s.go("edit_undo", json!({}));
    assert_eq!(
        (&undone["label"], &undone["changes"]),
        (
            &json!("a word"),
            &json!({ "layers": { "removed": 2 }, "cues": { "removed": 1 }, "other": ["audio_tracks", "caption_track"] })
        )
    );
    let undone = s.go("edit_undo", json!({}));
    assert_eq!(
        (&undone["label"], &undone["changes"]),
        (
            &json!("voice, music and effects"),
            &json!({ "video_clips": { "removed": 2 }, "audio_clips": { "removed": 12 } })
        )
    );
    let redone = s.go("edit_redo", json!({}));
    assert_eq!(
        (&redone["label"], &redone["changes"]["audio_clips"]),
        (&json!("voice, music and effects"), &json!({ "added": 12 }))
    );

    let list = s.page(json!({ "limit": 50 }));
    let mut steps = list["steps"].as_array().unwrap().clone();
    assert_eq!((&list["total"], list.get("next"), &list["branch"]), (&json!(8), None, &json!("main")));
    // Every step has its time, in order and not before the test began.
    let times: Vec<String> = steps
        .iter_mut()
        .map(|s| s.as_object_mut().unwrap().remove("at").unwrap().as_str().unwrap().to_string())
        .collect();
    assert!(
        times.windows(2).all(|w| w[0] >= w[1]) && times.iter().all(|t| t.len() == 24 && t.starts_with("20") && t.ends_with('Z')),
        "{times:?}"
    );
    let ms: i64 = root.sql().query_row("SELECT at FROM steps WHERE revision = 0", [], |r| r.get(0)).unwrap();
    assert!(ms >= began.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64);
    assert_eq!(
        steps[0],
        json!({ "revision": 7, "kind": "redo", "redoes": 6, "label": "voice, music and effects", "author": "the person", "changes": { "video_clips": { "added": 2 }, "audio_clips": { "added": 12 } } })
    );
    assert_eq!(
        steps[2],
        json!({ "revision": 5, "kind": "undo", "undoes": 2, "label": "a word", "author": "the person", "changes": { "layers": { "removed": 2 }, "cues": { "removed": 1 }, "other": ["audio_tracks", "caption_track"] } })
    );
    assert_eq!(
        steps[4],
        json!({ "revision": 3, "kind": "edit", "author": "the person", "undone": true, "changes": { "video_clips": { "added": 1, "changed": 1 }, "layers": { "removed": 1, "changed": 1 }, "other": ["name"] } })
    );
    assert_eq!(steps[7], json!({ "revision": 0, "kind": "create", "changes": {} }));
    assert!(list.to_string().len() < 3000, "{} bytes", list.to_string().len());

    // In pages, by the revision a page ends at.
    let first = s.page(json!({ "limit": 3 }));
    let second = s.page(json!({ "limit": 3, "before": first["next"] }));
    let third = s.page(json!({ "limit": 3, "before": second["next"] }));
    let revisions: Vec<i64> = [&first, &second, &third]
        .iter()
        .flat_map(|p| p["steps"].as_array().unwrap())
        .map(|s| s["revision"].as_i64().unwrap())
        .collect();
    assert_eq!((revisions, third.get("next")), (vec![7, 6, 5, 4, 3, 2, 1, 0], None));
    assert_eq!(s.page(json!({ "limit": 3, "before": 0 }))["steps"], json!([]));
    for bad in [json!({ "limit": 0 }), json!({ "limit": 501 })] {
        assert_eq!(s.call("history_list", bad).unwrap_err().code, Code::InvalidRequest);
    }
    // A branch has its own line. Without any of these, everything with its operations, as before.
    s.ws.branch_create(P, "other", 1).unwrap();
    assert_eq!(s.page(json!({ "branch": "other" }))["total"], json!(2));
    assert_eq!(s.page(json!({}))["revisions"].as_array().unwrap().len(), 8);

    // A file from before says no times, and nothing makes one up. What each step did is counted again.
    root.sql().execute_batch("DROP TABLE steps").unwrap();
    let again = s.page(json!({ "limit": 50 }));
    assert!(again["steps"].as_array().unwrap().iter().all(|s| s.get("at").is_none()));
    assert_eq!(again["steps"], json!(steps), "all but the times is as it was");
    s.edit(None, json!([{ "op": "set_project_name", "name": "later" }]));
    let mixed = s.page(json!({ "limit": 2 }));
    assert!(mixed["steps"][0]["at"].is_string() && mixed["steps"][1].get("at").is_none());
    s.ws.project_replay(P).unwrap();
}

#[test]
fn an_earlier_state_is_made_again_as_a_step_of_its_own() {
    let root = Root::new("back");
    let mut s = Studio::new(&root);
    let (media, svg) = film(&mut s);
    let full = s.head;
    s.edit(None, json!([{ "op": "add_vector", "id": "a", "svg": svg, "x": 1, "y": 2, "group": "g" }, { "op": "add_vector", "id": "b", "svg": svg, "x": 1, "y": 2 }, { "op": "add_vector", "id": "c", "svg": svg, "x": 1, "y": 2 },
        { "op": "set_group", "group": "g", "keyframes": [{ "property": "scale", "keys": [{ "at": 0, "value": 2 }] }] }]));
    let layered = s.head;
    // The sound goes, a layer goes and comes back on top, one moves, a track is locked and the canvas grows.
    s.edit(None, (0..12).map(|i| json!({ "op": "remove_clip", "id": format!("s{i}") })).collect());
    s.edit(None, json!([{ "op": "remove_layer", "id": "a" }, { "op": "add_vector", "id": "a", "svg": svg, "x": 1, "y": 2 }, { "op": "update_vector", "id": "b", "x": 9 }, { "op": "set_canvas", "width": 80, "height": 40 },
        { "op": "set_track", "stream": "video", "track": 0, "locked": true }, { "op": "add_clip", "id": "new", "media": media, "stream": "audio", "track": 5, "start": 1, "duration": 1 }]));
    let last = s.head;
    let hashes: Vec<String> = (0..=last).map(|r| s.hash(r)).collect();
    for to in [layered, full, 0, last - 1] {
        let before = s.head;
        let was = s.hash(before);
        let done = s.go("edit_undo", json!({ "to": to }));
        assert_eq!(
            (&done["restored_revision"], &done["state_hash"], s.head),
            (&json!(to), &json!(hashes[to as usize]), before + 1)
        );
        assert_eq!(s.hash(s.head), hashes[to as usize]);
        // One step: undo takes it back whole and redo makes it again.
        s.go("edit_undo", json!({}));
        assert_eq!(s.hash(s.head), was);
        s.go("edit_redo", json!({}));
        assert_eq!(s.hash(s.head), hashes[to as usize]);
        s.go("edit_undo", json!({}));
    }
    let done = s.go("edit_undo", json!({ "to": layered }));
    assert_eq!(done["changes"]["audio_clips"], json!({ "added": 12, "removed": 1 }));
    let step = &s.page(json!({ "limit": 1 }))["steps"][0];
    assert_eq!(
        (&step["restores"], &step["label"], &step["kind"]),
        (&json!(layered), &json!(format!("As it was at step {layered}")), &json!("edit"))
    );
    // Everything that came between is still there to go back to.
    s.go("edit_undo", json!({ "to": last }));
    assert_eq!(s.hash(s.head), hashes[last as usize]);
    // And edits go on from it.
    s.go("edit_undo", json!({ "to": full }));
    s.edit(None, json!([{ "op": "move_clip", "id": "s11", "start": 20 }]));

    let e = |s: &mut Studio, to: i64, branch: &str, at: i64| s.call("edit_undo", json!({ "expected_revision": at, "to": to, "branch": branch })).unwrap_err();
    let head = s.head;
    assert!(e(&mut s, head, "main", head).message.contains("changes nothing"));
    assert_eq!(
        (e(&mut s, 999, "main", head).code, e(&mut s, full, "main", 1).code),
        (Code::NotFound, Code::StaleRevision)
    );
    s.ws.branch_create(P, "early", full).unwrap();
    assert!(e(&mut s, last, "early", full).message.contains("not in the history of branch \"early\""));
    let op: Vec<Op> = serde_json::from_value(json!([{ "op": "restore_state", "revision": 0, "patch": { "to": {} } }])).unwrap();
    assert!(s.ws.edit_apply(P, head, &op, None, None).unwrap_err().message.contains("use edit_undo with to"));
    s.ws.project_replay(P).unwrap();
}

/// What is stored of a step back is what differs. One that says it leads back and does not is damage.
#[test]
fn a_step_back_is_stored_small_and_held_to_its_word() {
    let root = Root::new("small");
    let mut s = Studio::new(&root);
    let (_, svg) = film(&mut s);
    s.edit(
        None,
        (0..400)
            .map(|i| json!({ "op": "add_vector", "id": format!("l{i}"), "svg": svg, "x": i, "y": 2 }))
            .collect(),
    );
    let to = s.head;
    s.edit(
        None,
        (0..400).map(|i| json!({ "op": "update_vector", "id": format!("l{i}"), "x": i + 1 })).collect(),
    );
    s.go("edit_undo", json!({ "to": to }));
    let size = |revision: i64| {
        root.sql()
            .query_row("SELECT length(ops), length(inverse) FROM revisions WHERE id = ?1", [revision], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .unwrap()
    };
    let (ops, inverse) = size(s.head);
    assert!(ops < 25_000 && inverse < 25_000, "{ops} and {inverse} bytes for 400 layers moved");
    let head = s.head;
    s.ws.project_replay(P).unwrap();

    // Turned to say it goes back to another revision: refused, however it is read.
    let ops: String = root.sql().query_row("SELECT ops FROM revisions WHERE id = ?1", [head], |r| r.get(0)).unwrap();
    root.sql()
        .execute(
            "UPDATE revisions SET ops = ?2 WHERE id = ?1",
            rusqlite::params![head, ops.replace(&format!("\"revision\":{to}"), "\"revision\":1")],
        )
        .unwrap();
    assert_eq!(s.ws.project_status(P, None).unwrap_err().code, Code::Corrupt);
    assert_eq!(s.ws.project_replay(P).unwrap_err().code, Code::Corrupt);
}
