//! As many keys as motion capture has, on a layer, on the parts of a drawing and in a 3D scene,
//! typed or out of a table.

use std::path::PathBuf;
use std::time::Instant;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const P: &str = "film.toma";
/// A minute at 24 a second, for 26 joints of three values.
const ROWS: usize = 1440;
const JOINTS: usize = 26;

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
    fn new(name: &str) -> Stage {
        let dir = std::env::temp_dir().join(format!("tomada-many-keys-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut s = Stage { ws: Workspace::new(&root).unwrap(), root, head: 0 };
        s.call("project_create", json!({ "width": 320, "height": 180, "frame_rate": 24 })).unwrap();
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}")))
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap();
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn refused(&mut self, op: Value, code: Code, needle: &str) {
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": [op] })).unwrap_err();
        assert!(e.code == code && e.message.contains(needle), "{e}");
    }

    fn state(&mut self) -> Value {
        self.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone()
    }

    fn file(&self, name: &str, holds: &str) {
        std::fs::write(self.root.join(name), holds).unwrap();
    }

    /// A drawing with so many parts, `j0` and on.
    fn figure(&mut self, parts: usize) {
        let all: String = (0..parts).map(|i| format!("<path id=\"j{i}\" d=\"M{} 10h8v20h-8z\" fill=\"#ff8800\"/>", i * 10)).collect();
        self.file("figure.svg", &format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 300 100\">{all}</svg>"));
        let hash = self.call("asset_import", json!({ "path": "figure.svg", "kind": "svg" })).unwrap()["hash"].clone();
        self.edit(json!([{ "op": "add_vector", "id": "figure", "svg": hash, "x": 0, "y": 0, "start": 0, "duration": 60 }]));
    }
}

fn value(row: usize, column: usize) -> f64 {
    ((row * 7 + column * 13) % 200) as f64 / 10.0
}

/// The example of the request: a minute of 26 joints, turned and moved. It goes in as one edit,
/// moves the picture, is taken back in one step and is there again after opening.
#[test]
fn a_minute_of_motion_capture_goes_on_a_drawing() {
    let mut s = Stage::new("capture");
    s.figure(JOINTS);
    let bare = s.state();
    let head: String = (0..JOINTS).map(|j| format!(",j{j}.rotation,j{j}.scale,j{j}.x,j{j}.y")).collect();
    let rows: String = (0..ROWS).map(|r| format!("{r}{}\n", (0..JOINTS).map(|j| format!(",{},1,{},{}", value(r, j), value(r, j + 40), value(r, j + 80))).collect::<String>())).collect();
    s.file("walk.csv", &format!("frame{head}\n{rows}"));
    let began = Instant::now();
    let done = s.edit(json!([{ "op": "load_keys", "layer": "figure", "file": "walk.csv", "fps": 24 }]));
    let edit = began.elapsed();
    // What the reply says of it is short.
    let said = done.to_string();
    assert!(said.len() < 20_000, "{} bytes", said.len());
    assert!(said.contains("1440 keys"));
    let state = s.state();
    let part = &state["layers"][0]["figure"]["parts"]["j3"]["keyframes"];
    assert_eq!(part.as_array().unwrap().iter().map(|l| l["keys"].as_array().unwrap().len()).collect::<Vec<_>>(), [ROWS, ROWS, ROWS]);
    let turns = part.as_array().unwrap().iter().find(|l| l["property"] == "rotation").unwrap();
    assert_eq!((&turns["keys"][25]["at"], &turns["keys"][25]["value"]), (&json!("25/24"), &json!(value(25, 3))));

    let began = Instant::now();
    s.call("render_png", json!({ "frame": 700, "output": "a.png" })).unwrap();
    s.call("render_png", json!({ "frame": 701, "output": "b.png" })).unwrap();
    let drawn = began.elapsed();
    assert_ne!(std::fs::read(s.root.join("a.png")).unwrap(), std::fs::read(s.root.join("b.png")).unwrap());

    // Another edit beside it.
    let began = Instant::now();
    s.edit(json!([{ "op": "set_layer", "layer": "figure", "start": 1 }]));
    let beside = began.elapsed();
    let mut undone = Vec::new();
    for _ in 0..2 {
        let began = Instant::now();
        s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
        undone.push(began.elapsed());
    }
    assert_eq!(s.state(), bare);
    s.head = s.call("edit_redo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!(s.state(), state);
    s.ws = Workspace::new(&s.root).unwrap();
    let began = Instant::now();
    assert_eq!(s.state(), state);
    let opened = began.elapsed();
    s.call("project_replay", json!({})).unwrap();
    let size = std::fs::metadata(s.root.join(P)).unwrap().len();
    eprintln!("edit {edit:?}, two pictures {drawn:?}, an edit beside {beside:?}, undo {undone:?}, opened {opened:?}, project {} MB", size >> 20);
    assert!(size < 100 << 20, "the project has {size} bytes");
}

/// The same table and the same keys typed are one edit; blanks are no keys.
#[test]
fn a_table_is_the_same_as_its_keys_typed() {
    let mut s = Stage::new("typed");
    s.figure(2);
    s.file("t.csv", "time,rotation,j1.x,j1.y,j1.opacity\n0,0,1,2,1\n0.5,90,,,0.25\n1.25,45,-3,4,\n");
    s.edit(json!([{ "op": "load_keys", "layer": "figure", "file": "t.csv", "start": "1/2" }]));
    let read = s.state();
    s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    s.edit(json!([
        { "op": "set_keyframes", "layer": "figure", "property": "rotation", "keys": [{ "at": "1/2", "value": 0 }, { "at": 1, "value": 90 }, { "at": "7/4", "value": 45 }] },
        { "op": "set_keyframes", "layer": "figure", "part": "j1", "property": "position", "keys": [{ "at": "1/2", "value": { "x": 1, "y": 2 } }, { "at": "7/4", "value": { "x": -3, "y": 4 } }] },
        { "op": "set_keyframes", "layer": "figure", "part": "j1", "property": "opacity", "keys": [{ "at": "1/2", "value": 1 }, { "at": 1, "value": 0.25 }] }
    ]));
    assert_eq!(s.state(), read);
}

/// The joints of a 3D scene, three numbers a key.
#[test]
fn a_scene_takes_a_table_too() {
    let mut s = Stage::new("scene");
    let parts: serde_json::Map<String, Value> = (0..JOINTS).map(|i| (format!("j{i}"), json!({ "shape": "ball", "at": [i, 0, 0] }))).collect();
    s.edit(json!([{ "op": "set_scene", "layer": "body", "scene": { "parts": parts } }, { "op": "set_layer", "layer": "body", "duration": 60 }]));
    let head: String = (0..JOINTS).map(|j| format!(",j{j}.turn.x,j{j}.turn.y,j{j}.turn.z")).collect();
    let rows: String = (0..ROWS).map(|r| format!("{r}{}\n", (0..JOINTS * 3).map(|c| format!(",{}", value(r, c))).collect::<String>())).collect();
    s.file("body.csv", &format!("frame{head}\n{rows}"));
    let began = Instant::now();
    s.edit(json!([{ "op": "load_keys", "layer": "body", "file": "body.csv", "fps": 24 }]));
    eprintln!("scene edit {:?}", began.elapsed());
    let state = s.state();
    let lanes = state["layers"][0]["keyframes"].as_array().unwrap();
    assert_eq!((lanes.len(), lanes[0]["keys"].as_array().unwrap().len()), (JOINTS, ROWS));
    s.file("no.csv", "frame,nobody.turn.x,nobody.turn.y,nobody.turn.z\n0,1,2,3\n");
    s.refused(json!({ "op": "load_keys", "layer": "body", "file": "no.csv", "fps": 24 }), Code::InvalidRequest, "line 2, column 2: the scene has no part <the name in that column>");
    // One number of a part, and of what is no part.
    s.file("one.csv", "time,j0.scale,light.turn,opacity\n0,1,0,1\n1,2,90,0.5\n");
    s.edit(json!([{ "op": "load_keys", "layer": "body", "file": "one.csv" }]));
    let state = s.state();
    let lanes = state["layers"][0]["keyframes"].as_array().unwrap();
    let of = |what: &str| lanes.iter().find(|l| l["param"] == what || (l["param"].is_null() && l["property"] == what)).unwrap_or_else(|| panic!("no {what}"))["keys"][1]["value"].clone();
    assert_eq!([of("j0.scale"), of("light.turn"), of("opacity")], [json!(2.0), json!(90.0), json!(0.5)]);
}

#[test]
fn what_does_not_fit_changes_nothing() {
    let mut s = Stage::new("refused");
    s.figure(1);
    let load = |file: &str| json!({ "op": "load_keys", "layer": "figure", "file": file, "fps": 24 });
    s.file("bad.csv", "frame,rotation\n0,password-1234\n");
    let e = s.call("edit_apply", json!({ "expected_revision": s.head, "ops": [load("bad.csv")] })).unwrap_err();
    assert!(e.message.contains("line 2, column 2") && !e.message.contains("password"), "{e}");
    s.refused(load("missing.csv"), Code::NotFound, "missing.csv");
    s.refused(load("../outside.csv"), Code::UnsafePath, "");
    s.file("keys.txt", "frame,rotation\n0,1\n");
    assert!(s.call("edit_apply", json!({ "expected_revision": s.head, "ops": [load("keys.txt")] })).is_err());
    s.file("part.csv", "frame,nobody.rotation\n0,1\n");
    s.refused(load("part.csv"), Code::InvalidRequest, "line 1, column 2: layer \"figure\" has no part <the name in that column>");
    s.file("much.csv", "frame,opacity\n0,7\n");
    s.refused(load("much.csv"), Code::InvalidRequest, "line 2, column 2");
    s.file("large.csv", &"0".repeat((8 << 20) + 1));
    s.refused(load("large.csv"), Code::InvalidRequest, "larger than 8 MB");
    // More for one property than it holds, typed.
    let keys: Vec<Value> = (0..=16_384).map(|i| json!({ "at": format!("{i}/24"), "value": i % 90 })).collect();
    s.refused(json!({ "op": "set_keyframes", "layer": "figure", "property": "rotation", "keys": keys }), Code::InvalidOp, "at most 16384 keys");
    s.refused(json!({ "op": "set_keyframes", "layer": "figure", "part": "j0", "property": "rotation", "keys": keys }), Code::InvalidOp, "at most 16384 keys");
    assert_eq!(s.head, 1);
    // An edit after a table is named by its own place in the batch, and a table that is there already is left out.
    s.file("good.csv", "frame,rotation,opacity,j0.x,j0.y\n0,1,1,0,0\n9,2,0.5,3,4\n");
    let e = s.call("edit_apply", json!({ "expected_revision": 1, "ops": [load("good.csv"), { "op": "remove_layer", "id": "none" }] })).unwrap_err();
    assert!(e.message.starts_with("ops[1]"), "{e}");
    s.edit(json!([load("good.csv")]));
    // Few keys leave nothing in the project that an engine from before many doesn't know.
    assert_eq!(s.state()["layers"][0].get("many_keys"), None);
    s.refused(load("good.csv"), Code::InvalidOp, "load_keys changes nothing");
}

/// Five seconds have few keys in each lane and many in all: the reply is short for them too.
#[test]
fn the_reply_to_a_short_table_is_short() {
    let mut s = Stage::new("short");
    s.figure(JOINTS);
    let head: String = (0..JOINTS).map(|j| format!(",j{j}.rotation,j{j}.x,j{j}.y")).collect();
    let rows: String = (0..120).map(|r| format!("{r}{}\n", (0..JOINTS * 3).map(|c| format!(",{}", value(r, c))).collect::<String>())).collect();
    s.file("walk.csv", &format!("frame{head}\n{rows}"));
    let said = s.edit(json!([{ "op": "load_keys", "layer": "figure", "file": "walk.csv", "fps": 24 }])).to_string();
    assert!(said.len() < 50_000 && said.contains("\"120 keys\""), "{} bytes", said.len());
    // What an agent types itself comes back as it was.
    let few = s.edit(json!([{ "op": "set_keyframes", "layer": "figure", "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 9 }] }]));
    assert_eq!(few["ops"][0]["keys"].as_array().unwrap().len(), 2);
}

/// Every other edit of such a layer stores what it changed and not all the keys once more.
#[test]
fn an_edit_beside_many_keys_is_small() {
    let mut s = Stage::new("beside");
    s.figure(JOINTS);
    let head: String = (0..JOINTS).map(|j| format!(",j{j}.rotation")).collect();
    let rows: String = (0..ROWS).map(|r| format!("{r}{}\n", (0..JOINTS).map(|c| format!(",{}", value(r, c))).collect::<String>())).collect();
    s.file("walk.csv", &format!("frame{head}\n{rows}"));
    s.edit(json!([{ "op": "load_keys", "layer": "figure", "file": "walk.csv", "fps": 24 }]));
    let (loaded, state) = (s.head, s.state());
    // Said, so that an engine from before there could be so many doesn't take a stored state for its own.
    assert_eq!(state["layers"][0]["many_keys"], true);
    let stored = |s: &Stage| -> i64 { rusqlite::Connection::open(s.root.join(P)).unwrap().query_row("SELECT sum(length(ops) + length(inverse)) FROM revisions", [], |r| r.get(0)).unwrap() };
    let before = stored(&s);
    let mut states = vec![state.clone()];
    for op in [
        json!({ "op": "set_layer", "layer": "figure", "hidden": true }),
        json!({ "op": "set_layer", "layer": "figure", "start": 1 }),
        json!({ "op": "add_effect", "layer": "figure", "id": "soft", "effect": "blur", "radius": 2 }),
        json!({ "op": "set_figure", "layer": "figure", "parts": { "j0": { "pivot": [4, 12] } } }),
        json!({ "op": "set_keyframes", "layer": "figure", "part": "j1", "property": "opacity", "keys": [{ "at": 0, "value": 0.5 }] }),
    ] {
        s.edit(json!([op]));
        states.push(s.state());
    }
    while let Some(want) = states.pop() {
        assert!(s.state() == want, "after {} steps", states.len());
        if !states.is_empty() {
            s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
        }
    }
    let grown = stored(&s) - before;
    assert!(grown < 100_000, "{grown} bytes for ten small edits");
    for _ in 0..5 {
        s.head = s.call("edit_redo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    }
    s.call("edit_undo", json!({ "expected_revision": s.head, "from": loaded + 1 })).unwrap();
    s.ws = Workspace::new(&s.root).unwrap();
    assert!(s.state() == state);
    s.call("project_replay", json!({})).unwrap();
}

/// A layer could have 4,096 keys and its parts as many again before there could be more. A project with
/// such a layer is what it was, to the bit of its stored state.
#[test]
fn as_many_as_there_could_be_before_leave_no_mark() {
    let mut s = Stage::new("before");
    s.figure(1);
    let keys = |n: usize| (0..n).map(|i| json!({ "at": format!("{i}/24"), "value": i % 90 })).collect::<Vec<_>>();
    let set = |part: Value, n: usize| json!({ "op": "set_keyframes", "layer": "figure", "part": part, "property": "rotation", "keys": keys(n) });
    s.edit(json!([set(Value::Null, 4096), set(json!("j0"), 4096)]));
    assert_eq!(s.state()["layers"][0].get("many_keys"), None);
    // One more in either, and it is said; taken back, it isn't.
    for part in [Value::Null, json!("j0")] {
        s.edit(json!([set(part, 4097)]));
        assert_eq!(s.state()["layers"][0]["many_keys"], true);
        s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
        assert_eq!(s.state()["layers"][0].get("many_keys"), None);
    }
    s.call("project_replay", json!({})).unwrap();
}
