//! `timeline_inspect` with `find`: where words are in a film, and when they show. Needs no graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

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

impl Desk {
    fn new(name: &str) -> Desk {
        let root = std::env::temp_dir().join(format!("tomada-find-words-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut d = Desk { ws: Workspace::without_cache(&root).unwrap(), root, head: 0 };
        d.call("project_create", json!({ "width": 160, "height": 90, "frame_rate": 10 })).unwrap();
        d
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap())
    }

    fn edit(&mut self, ops: Value) {
        self.head = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap()["revision"].as_i64().unwrap();
    }

    fn find(&mut self, args: Value) -> Value {
        self.call("timeline_inspect", args).unwrap()
    }

    fn ids(&mut self, args: Value) -> Vec<String> {
        self.find(args)["found"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap().to_string()).collect()
    }
}

fn text(id: &str, text: &str, time: Value) -> Value {
    let mut op = json!({ "op": "add_text", "id": id, "text": text, "font": "DM Sans 700", "size_px": 18, "x": 8, "y": 20, "color": "#ffffff" });
    op.as_object_mut().unwrap().extend(time.as_object().unwrap().clone());
    op
}

fn film(name: &str) -> Desk {
    let mut d = Desk::new(name);
    d.edit(json!([
        text("late", "And every\nPENNY counts", json!({ "start": 6, "duration": 2 })),
        text("early", "Every penny", json!({ "start": 1, "duration": 2 })),
        text("other", "Nothing here", json!({ "start": 0, "duration": 8 })),
        text("always", "a penny", json!({})),
        text("gone", "every penny", json!({ "start": 3, "duration": 1 })),
        { "op": "set_layer", "layer": "gone", "hidden": true },
        { "op": "set_scene", "layer": "room", "scene": { "parts": { "sign": { "word": "Penny", "font": "DM Sans 700" }, "ball": { "shape": "ball" } } } },
        { "op": "set_layer", "layer": "room", "start": 4, "duration": 2 },
        { "op": "add_cue", "id": "c1", "start": 2, "end": 3, "text": "I saved every" },
        { "op": "add_cue", "id": "c2", "start": 3, "end": 4, "text": "penny, really." }
    ]));
    d
}

#[test]
fn words_are_found_with_where_and_when_they_show() {
    let mut d = film("all");
    let all = d.find(json!({ "find": "every penny" }));
    assert_eq!(
        all,
        json!({ "revision": d.head, "total": 4, "found": [
            { "kind": "text", "id": "early", "text": "Every penny", "start": "1", "end": "3", "first_frame": 10 },
            { "kind": "caption", "id": "c1", "until": "c2", "text": "I saved every penny, really.", "start": "2", "end": "4", "first_frame": 20 },
            { "kind": "text", "id": "gone", "text": "every penny", "start": "3", "end": "4", "first_frame": 30, "hidden": true },
            { "kind": "text", "id": "late", "text": "And every PENNY counts", "start": "6", "end": "8", "first_frame": 60 }
        ] })
    );
    let one = d.find(json!({ "find": "penny" }));
    let of = |id: &str| one["found"].as_array().unwrap().iter().find(|f| f["id"] == id).unwrap().clone();
    assert_eq!(of("room"), json!({ "kind": "word", "id": "room", "part": "sign", "text": "Penny", "start": "4", "end": "6", "first_frame": 40 }));
    assert_eq!(of("always"), json!({ "kind": "text", "id": "always", "text": "a penny", "start": "0", "first_frame": 0 }));
    // The words lie in the second caption alone.
    assert_eq!(of("c2"), json!({ "kind": "caption", "id": "c2", "text": "penny, really.", "start": "3", "end": "4", "first_frame": 30 }));
}

#[test]
fn a_stretch_of_the_film_narrows_it() {
    let mut d = film("stretch");
    assert_eq!(d.ids(json!({ "find": "penny", "start": 5 })), ["always", "room", "late"]);
    assert_eq!(d.ids(json!({ "find": "every penny", "end": 1 })), Vec::<String>::new());
    assert_eq!(d.ids(json!({ "find": "every penny", "start": 1, "end": "11/10" })), ["early"]);
}

#[test]
fn an_edit_later_the_old_words_are_found_where_they_were() {
    let mut d = film("revision");
    let before = d.head;
    d.edit(json!([{ "op": "update_text", "id": "early", "text": "Every pound" }]));
    assert!(!d.ids(json!({ "find": "every penny" })).contains(&"early".to_string()));
    assert_eq!(d.ids(json!({ "find": "every pound" })), ["early"]);
    assert!(d.ids(json!({ "find": "every penny", "revision": before })).contains(&"early".to_string()));
}

#[test]
fn there_is_an_end_to_what_is_given_and_what_is_asked() {
    let mut d = Desk::new("many");
    d.edit(Value::Array((0..70).map(|i| text(&format!("t{i}"), "same words", json!({ "start": i, "duration": 1 }))).collect()));
    let all = d.find(json!({ "find": "same words" }));
    assert_eq!((all["total"].as_u64(), all["found"].as_array().unwrap().len()), (Some(70), 50));
    for wrong in [String::new(), " \n ".into(), "a".repeat(201)] {
        let e = d.call("timeline_inspect", json!({ "find": wrong })).unwrap_err();
        assert!(e.code == Code::InvalidRequest && e.message.contains("1 to 200"), "{e}");
    }
    // Without it, the whole timeline as ever.
    assert_eq!(d.find(json!({}))["frames"], json!(700));
}
