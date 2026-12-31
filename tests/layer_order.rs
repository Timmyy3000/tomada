//! The place of a layer in the paint order: given as it is made, whatever makes it, and changed later in one step.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const P: &str = "film.toma";

struct Stage {
    ws: Workspace,
    root: PathBuf,
    head: i64,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Stage {
    /// Two titles, `a` under `b`.
    fn new(name: &str) -> Stage {
        let dir = std::env::temp_dir().join(format!("tomada-layer-order-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut s = Stage { ws: Workspace::new(&root).unwrap(), root, head: 0 };
        s.call("project_create", json!({ "width": 320, "height": 180, "frame_rate": 10 })).unwrap();
        let text = |id: &str| json!({ "op": "add_text", "id": id, "text": id, "font": "DM Sans 700", "size_px": 40, "x": 20, "y": 90, "start": 0, "duration": 5 });
        s.edit(json!([text("a"), text("b")]));
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}")))
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}: {ops}"));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn refused(&mut self, op: Value, needle: &str) {
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": [op] })).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(needle), "{e}");
    }

    fn step(&mut self, tool: &str) {
        self.head = self.call(tool, json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    fn state(&mut self) -> Value {
        self.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone()
    }

    fn order(&mut self) -> Vec<String> {
        self.state()["layers"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap().to_string()).collect()
    }
}

fn scene() -> Value {
    json!({ "parts": { "ball": { "shape": "ball" } } })
}

#[test]
fn whatever_makes_a_layer_takes_its_place() {
    let mut s = Stage::new("made");
    s.edit(json!([{ "op": "set_scene", "layer": "stage", "scene": scene(), "index": 1 }]));
    assert_eq!(s.order(), ["a", "stage", "b"]);
    s.edit(json!([{ "op": "add_vector", "id": "burst", "effect": "sparks", "index": 0 }]));
    assert_eq!(s.order(), ["burst", "a", "stage", "b"]);
    s.edit(json!([{ "op": "add_vector", "id": "bar", "path": "M0 0H40V8H0Z", "index": 2 }]));
    assert_eq!(s.order(), ["burst", "a", "bar", "stage", "b"]);
    s.edit(json!([{ "op": "set_plot", "group": "wave", "y": "sin(x)", "duration": 5, "index": 1 }]));
    let order = s.order();
    assert_eq!((order[0].as_str(), &order[order.len() - 4..]), ("burst", &["a", "bar", "stage", "b"].map(String::from)[..]));
    assert!(order[1..order.len() - 4].iter().all(|id| id.starts_with("wave-")), "{order:?}");
    s.refused(json!({ "op": "set_scene", "layer": "far", "scene": scene(), "index": 99 }), "past the top");
    s.refused(json!({ "op": "set_plot", "group": "far", "y": "x", "index": 99 }), "past the top");
    // Left out, on top as ever.
    s.edit(json!([{ "op": "set_scene", "layer": "last", "scene": scene() }]));
    assert_eq!(s.order().last().unwrap(), "last");
}

#[test]
fn a_layer_moves_in_one_step_and_back() {
    let mut s = Stage::new("moved");
    s.edit(json!([{ "op": "set_scene", "layer": "stage", "scene": scene() }]));
    let before = s.state();
    let moved = |to: usize| json!([{ "op": "set_layer", "layer": "stage", "index": to }]);
    s.edit(moved(0));
    assert_eq!(s.order(), ["stage", "a", "b"]);
    let after = s.state();
    s.step("edit_undo");
    assert_eq!(s.state(), before);
    s.step("edit_redo");
    assert_eq!(s.state(), after);

    // With something else in the same op, and taken back with it.
    s.edit(json!([{ "op": "set_layer", "layer": "stage", "start": 1, "blend": "add", "index": 1 }]));
    let both = s.state();
    assert_eq!(s.order(), ["a", "stage", "b"]);
    assert_eq!((&both["layers"][1]["start"], &both["layers"][1]["blend"]), (&json!("1"), &json!("add")));
    s.step("edit_undo");
    assert_eq!(s.state(), after);
    s.step("edit_redo");
    assert_eq!(s.state(), both);

    // A scene that is there goes along when it is changed.
    s.edit(json!([{ "op": "set_scene", "layer": "stage", "scene": { "parts": { "ball": { "color": "#ff0000" } } }, "index": 2 }]));
    assert_eq!(s.order(), ["a", "b", "stage"]);

    // The whole graph moves, and lies together.
    s.edit(json!([{ "op": "set_plot", "group": "wave", "y": "sin(x)", "duration": 5 }]));
    s.edit(json!([{ "op": "set_plot", "group": "wave", "index": 0 }]));
    let order = s.order();
    assert_eq!(&order[order.len() - 3..], ["a", "b", "stage"]);

    // It is the same after it was opened again, and when every step is played anew.
    let state = s.state();
    s.ws = Workspace::new(&s.root).unwrap();
    assert_eq!(s.state(), state);
    s.call("project_replay", json!({})).unwrap();

    s.refused(json!({ "op": "set_layer", "layer": "a", "index": order.len() }), "the top is");
    s.refused(json!({ "op": "set_layer", "layer": "a", "index": order.len() - 3 }), "changes nothing");
    s.edit(json!([{ "op": "set_layer", "layer": "a", "locked": true }]));
    s.refused(json!({ "op": "set_layer", "layer": "a", "index": 0 }), "locked");

    // Locked with its group: said, as unlocking the layer would not help.
    s.edit(json!([{ "op": "set_layer", "layer": "b", "group": "g" }, { "op": "set_group", "group": "g", "locked": true }]));
    s.refused(json!({ "op": "set_layer", "layer": "b", "index": 0 }), "locked with its group \"g\"; unlock that first with set_group");
    s.edit(json!([{ "op": "set_group", "group": "g", "locked": false }]));

    // In one op it is moved and then locked, or unlocked and then moved.
    let own = |s: &mut Stage, id: &str| (s.order().iter().position(|o| o == id).unwrap(), s.state()["layers"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap()["locked"] == true);
    s.edit(json!([{ "op": "set_layer", "layer": "b", "locked": true, "index": 0 }]));
    assert_eq!(own(&mut s, "b"), (0, true));
    s.edit(json!([{ "op": "set_layer", "layer": "b", "locked": false, "index": 1 }]));
    assert_eq!(own(&mut s, "b"), (1, false));

    // What is so already isn't told as left out when the layer did move.
    s.edit(json!([{ "op": "set_layer", "layer": "b", "hidden": true }]));
    for op in [json!({ "op": "set_layer", "layer": "b", "hidden": true, "index": 0 }), json!({ "op": "set_scene", "layer": "stage", "scene": {}, "index": 0 })] {
        let said = s.edit(json!([op])).to_string();
        assert!(!said.contains("left out"), "{said}");
        assert_eq!(s.order()[0], op["layer"]);
    }
}
