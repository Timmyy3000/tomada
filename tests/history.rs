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
    s.ws.set_author(Some("tomada-desktop"));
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
    let eight: Vec<String> = (0..8).map(|i| format!("add_clip s{i}")).chain(["and 6 more".to_string()]).collect();
    // An undo and the edit it took back say the same.
    let word = steps[5]["did"].clone();
    assert!(word[0].as_str().unwrap().starts_with("add_"), "{word}");
    assert_eq!(
        steps[0],
        json!({ "revision": 7, "parent": 6, "kind": "redo", "redoes": 6, "label": "voice, music and effects", "did": eight, "author": "tomada-desktop", "changes": { "video_clips": { "added": 2 }, "audio_clips": { "added": 12 } } })
    );
    assert_eq!(
        steps[2],
        json!({ "revision": 5, "parent": 4, "kind": "undo", "undoes": 2, "label": "a word", "did": word, "author": "tomada-desktop", "changes": { "layers": { "removed": 2 }, "cues": { "removed": 1 }, "other": ["audio_tracks", "caption_track"] } })
    );
    assert_eq!(
        steps[4],
        json!({ "revision": 3, "parent": 2, "kind": "edit", "did": ["update_vector a (x)", "remove_layer b", "split_clip v0", "set_project_name (name)"], "author": "tomada-desktop", "undone": true, "changes": { "video_clips": { "added": 1, "changed": 1 }, "layers": { "removed": 1, "changed": 1 }, "other": ["name"] } })
    );
    assert_eq!(steps[7], json!({ "revision": 0, "kind": "create", "changes": {} }));
    assert!(list.to_string().len() < 4000, "{} bytes", list.to_string().len());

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
    // Where it is already it stays, and that is no error.
    let same = s.call("edit_undo", json!({ "expected_revision": head, "to": head, "batch_id": "same" })).unwrap();
    assert_eq!((&same["revision"], &same["state_hash"], &same["changes"]), (&json!(head), &json!(s.hash(head)), &json!({})));
    assert!(same["notes"][0].as_str().unwrap().contains("nothing changed"), "{same}");
    assert_eq!(s.page(json!({ "limit": 1 }))["steps"][0]["revision"], json!(head), "no step was made");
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

fn undone(s: &mut Studio) -> Vec<i64> {
    let list = s.page(json!({ "limit": 50 }));
    let mut out: Vec<i64> = list["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["undone"] == json!(true))
        .map(|s| s["revision"].as_i64().unwrap())
        .collect();
    out.reverse();
    out
}

/// What the app's Redo does with a step back once another edit has ended the engine's own redo.
#[test]
fn an_undone_step_back_is_made_again_under_a_key_after_another_edit() {
    let root = Root::new("again");
    let mut s = Studio::new(&root);
    film(&mut s);
    let to = s.head;
    s.edit(None, json!([{ "op": "remove_clip", "id": "s0" }]));
    let root_step = s.go("edit_undo", json!({ "to": to }))["revision"].clone();
    s.go("edit_undo", json!({}));
    s.edit(None, json!([{ "op": "set_track", "track": 9, "muted": true }]));
    let at = s.head;
    assert_eq!(
        s.call("edit_redo", json!({ "expected_revision": at })).unwrap_err().code,
        Code::NothingToRedo
    );
    let key = format!("again-{root_step}-x");
    let ask = json!({ "expected_revision": at, "to": to, "batch_id": key });
    let done = s.go("edit_undo", ask.clone());
    assert_eq!((&done["retried"], s.hash(at + 1)), (&json!(false), s.hash(to)));
    let step = s.page(json!({ "limit": 1 }))["steps"][0].clone();
    assert_eq!(
        (&step["batch_id"], &step["restores"], &step["parent"]),
        (&json!(key), &json!(to), &json!(at))
    );

    // Asked again, also after more edits, it is the same step. The key is taken for anything else.
    s.edit(None, json!([{ "op": "set_project_name", "name": "on" }]));
    let head = s.head;
    let mut again = s.call("edit_undo", ask).unwrap();
    assert_eq!(again["retried"].take(), json!(true));
    let mut first = done.clone();
    first["retried"].take();
    assert_eq!((again, s.ws.project_status(P, None).unwrap().revision), (first, head));
    for other in [json!({ "expected_revision": at, "to": 0, "batch_id": key }), json!({ "expected_revision": head, "to": to, "batch_id": key })] {
        assert_eq!(s.call("edit_undo", other).unwrap_err().code, Code::BatchConflict);
    }
    let name: Vec<Op> = serde_json::from_value(json!([{ "op": "set_project_name", "name": "x" }])).unwrap();
    assert_eq!(
        s.ws.edit_apply(P, head, &name, Some(&key), None).unwrap_err().code,
        Code::BatchConflict
    );
    for bad in [json!({ "expected_revision": head, "batch_id": "k" }), json!({ "expected_revision": head, "to": to, "batch_id": "" })] {
        assert_eq!(s.call("edit_undo", bad).unwrap_err().code, Code::InvalidRequest);
    }
    // Undo takes that step back like any other.
    s.go("edit_undo", json!({}));
    s.go("edit_undo", json!({}));
    assert_eq!(s.hash(s.head), s.hash(at));
    s.ws.project_replay(P).unwrap();
}

#[test]
fn undone_says_what_is_not_there_now() {
    let root = Root::new("undone");
    let mut s = Studio::new(&root);
    let name = |s: &mut Studio, n: &str| s.edit(None, json!([{ "op": "set_project_name", "name": n }]));
    name(&mut s, "a");
    name(&mut s, "b");
    s.go("edit_undo", json!({})); // 3 takes back 2
    assert_eq!(undone(&mut s), [2]);
    s.go("edit_redo", json!({})); // 4 makes it again
    assert_eq!(undone(&mut s), [0; 0]);
    s.go("edit_undo", json!({})); // 5 takes back 4, and with it 2
    assert_eq!(undone(&mut s), [2, 4]);
    s.go("edit_redo", json!({})); // 6
    assert_eq!(undone(&mut s), [0; 0]);
    s.go("edit_undo", json!({})); // 7
    s.go("edit_undo", json!({})); // 8 takes back 1
    assert_eq!(undone(&mut s), [1, 2, 4, 6]);
    s.go("edit_undo", json!({ "to": 2 })); // 9: 1 and 2 are there again
    assert_eq!(undone(&mut s), [4, 6]);
    s.go("edit_undo", json!({})); // 10 takes that back
    assert_eq!(undone(&mut s), [1, 2, 4, 6, 9]);
}

#[test]
fn a_step_back_minds_the_sign_of_nothing() {
    let root = Root::new("zero");
    let mut s = Studio::new(&root);
    let (_, svg) = film(&mut s);
    s.edit(None, json!([{ "op": "add_vector", "id": "a", "svg": svg, "x": 0.0, "y": 2 }]));
    let plus = s.head;
    s.edit(None, json!([{ "op": "update_vector", "id": "a", "x": -0.0, "y": 3 }]));
    let minus = s.head;
    assert_ne!(s.hash(plus), s.hash(minus), "the hash sees the sign");
    for to in [plus, minus] {
        s.go("edit_undo", json!({ "to": to }));
        assert_eq!(s.hash(s.head), s.hash(to));
    }
    s.ws.project_replay(P).unwrap();
}

/// A file from before counts were noted, with no snapshot to begin at.
#[test]
fn paging_back_makes_an_old_history_again_once() {
    let root = Root::new("once");
    let mut s = Studio::new(&root);
    for i in 0..60 {
        s.edit(None, json!([{ "op": "set_project_name", "name": format!("n{i}") }]));
    }
    root.sql().execute_batch("DROP TABLE steps; DROP TABLE snapshots").unwrap();
    let began = tomada::store::steps();
    let mut before = json!(null);
    let mut seen = 0;
    loop {
        let page = s.page(json!({ "limit": 7, "before": before }));
        for step in page["steps"].as_array().unwrap() {
            let changes = if step["revision"] == json!(0) { json!({}) } else { json!({ "other": ["name"] }) };
            assert_eq!(step["changes"], changes);
            seen += 1;
        }
        match page.get("next") {
            Some(next) => before = next.clone(),
            None => break,
        }
    }
    let made = tomada::store::steps() - began;
    assert_eq!(seen, 61);
    assert!(made <= 61, "{made} steps made again to list 61");
}

/// The history hash of every revision of a project with one line, as the engine makes it.
fn sums(sql: &rusqlite::Connection) -> Vec<Vec<u8>> {
    use sha2::{Digest, Sha256};
    let mut q = sql.prepare("SELECT id, parent, ops, state_hash FROM revisions ORDER BY id").unwrap();
    let rows: Vec<(i64, Option<i64>, String, String)> = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut sum = Sha256::digest(&rows[0].3).to_vec();
    rows.iter()
        .map(|(id, parent, ops, hash)| {
            let mark = Sha256::new()
                .chain_update(id.to_le_bytes())
                .chain_update(parent.unwrap_or(-1).to_le_bytes())
                .chain_update((ops.len() as u64).to_le_bytes())
                .chain_update(ops)
                .chain_update(hash)
                .finalize();
            sum = Sha256::new().chain_update(&sum).chain_update(mark).finalize().to_vec();
            sum.clone()
        })
        .collect()
}

#[test]
fn a_step_that_cannot_be_made_again_hides_no_row() {
    let root = Root::new("broken");
    let mut s = Studio::new(&root);
    for i in 0..40 {
        s.edit(None, json!([{ "op": "set_project_name", "name": format!("n{i}") }]));
    }
    // Step 10 no longer leads where it led, as if this engine read it otherwise; the snapshot after it still holds.
    let sql = root.sql();
    let snap: i64 = sql.query_row("SELECT min(revision) FROM snapshots", [], |r| r.get(0)).unwrap();
    assert!((11..40).contains(&snap), "{snap}");
    sql.execute("UPDATE revisions SET ops = replace(ops, 'n9', 'other') WHERE id = 10", []).unwrap();
    let sum = sums(&sql)[snap as usize].clone();
    sql.execute("UPDATE snapshots SET sum = ?2 WHERE revision = ?1", rusqlite::params![snap, sum]).unwrap();
    sql.execute_batch("DROP TABLE steps").unwrap();
    s.ws.project_status(P, None).expect("the project opens from its snapshot");

    let mut before = json!(null);
    let mut uncounted = Vec::new();
    let mut seen = 0;
    loop {
        let page = s.page(json!({ "limit": 9, "before": before }));
        for step in page["steps"].as_array().unwrap() {
            seen += 1;
            if step.get("changes").is_none() {
                uncounted.push(step["revision"].as_i64().unwrap());
            }
        }
        match page.get("next") {
            Some(next) => before = next.clone(),
            None => break,
        }
    }
    uncounted.reverse();
    assert_eq!((seen, uncounted), (41, (10..=snap).collect::<Vec<_>>()));
    // And in one page it is the same.
    let all = s.page(json!({ "limit": 50 }));
    assert_eq!(
        all["steps"].as_array().unwrap().iter().filter(|s| s.get("changes").is_none()).count() as i64,
        snap - 9
    );
}

#[test]
fn a_step_without_a_label_says_what_it_did() {
    let root = Root::new("did");
    let mut s = Studio::new(&root);
    let (_, svg) = film(&mut s);
    s.edit(None, json!([{ "op": "add_vector", "id": "a", "svg": svg, "x": 1, "y": 2 }, { "op": "update_vector", "id": "a", "x": 3 }, { "op": "update_vector", "id": "a", "y": 3 }, { "op": "set_track", "track": 1, "muted": true }, { "op": "set_project_name", "name": "n" }]));
    s.edit(None, (0..12).map(|i| json!({ "op": "remove_clip", "id": format!("s{i}") })).collect());
    s.go("edit_undo", json!({}));
    let steps = s.page(json!({ "limit": 10 }))["steps"].clone();
    let many = json!(["remove_clip s0", "remove_clip s1", "remove_clip s2", "remove_clip s3", "remove_clip s4", "remove_clip s5", "remove_clip s6", "remove_clip s7", "and 4 more"]);
    assert_eq!((&steps[0]["did"], &steps[1]["did"]), (&many, &many), "an undo says what it took back");
    assert_eq!(steps[2]["did"], json!(["add_vector a", "update_vector a (x, y)", "set_track 1 (muted)", "set_project_name (name)"]));
    // One with a label has them beside it, and the first step did nothing.
    assert!(steps[3]["label"].is_string() && steps[3]["did"].is_array() && steps[4].get("did").is_none());
}

/// Whoever tells a person what an undo did reads it here: the fields that changed, and no others.
#[test]
fn a_step_names_the_fields_it_changed() {
    let root = Root::new("fields");
    let mut s = Studio::new(&root);
    let (media, _) = film(&mut s);
    let font = s.call("asset_import", json!({ "path": "DM Sans", "kind": "font" })).unwrap()["hash"].clone();
    let video = json!({ "op": "add_effect", "clip": "v0", "effect": "colour_adjust", "id": "look" });
    s.edit(Some("a title"), json!([{ "op": "add_text", "id": "subtitle", "text": "one", "font": font, "size_px": 20, "x": 5, "y": 30, "color": "#ffffff" }, video]));
    assert!(!media.is_empty());
    let mut did = |s: &mut Studio, label: Option<&str>, ops: Value| {
        s.edit(label, ops);
        let of = |s: &mut Studio| s.page(json!({ "limit": 1 }))["steps"][0]["did"].clone();
        let made = of(s);
        s.go("edit_undo", json!({}));
        assert_eq!(of(s), made, "an undo says the same");
        made
    };
    // The size is given and is what it was.
    let text = json!([{ "op": "update_text", "id": "subtitle", "color": "#ff0000", "size_px": 20, "y": 40 }]);
    assert_eq!(did(&mut s, Some("make it red"), text), json!(["update_text subtitle (color, y)"]));
    let look = json!([{ "op": "update_effect", "clip": "v0", "id": "look", "params": { "temperature": 2, "contrast": 1 } }, { "op": "set_transform", "clip": "v0", "scale": 0.5, "opacity": 1 }]);
    assert_eq!(did(&mut s, None, look), json!(["update_effect v0 (temperature)", "set_transform v0 (scale)"]));
    let keys = |property: &str, value: Value| json!({ "op": "set_keyframes", "clip": "v0", "property": property, "keys": [{ "at": 0, "value": value }] });
    let keyed = json!([keys("scale", json!(1)), keys("opacity", json!(0.5)), { "op": "set_keyframe", "clip": "v0", "property": "effect", "effect": "look", "param": "exposure", "at": 0, "value": 1 }]);
    assert_eq!(did(&mut s, None, keyed), json!(["set_keyframes v0 (scale, opacity)", "set_keyframe v0 (exposure)"]));
    assert_eq!(did(&mut s, None, json!([{ "op": "set_mask", "clip": "v0", "mask": { "path": "M0 0H9V9Z" } }, { "op": "move_clip", "id": "v0", "start": 90 }])), json!(["set_mask v0", "move_clip v0"]));
}
