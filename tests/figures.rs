//! The parts of a drawing: joints, poses, shapes and keys of their own. Needs a graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const P: &str = "film.toma";
const W: usize = 200;

/// An arm of 40 by 8 to the right of its shoulder at 60, 50, with a hand at its end, and a mark that is no part.
const FIGURE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><rect x="10" y="80" width="10" height="10" fill="#0000ff"/><g id="arm"><path id="bone" d="M60 46H100V54H60Z" fill="#ff0000"/><g id="hand"><path id="palm" d="M100 44H112V56H100Z" fill="#00ff00"/></g></g><path id="line" d="M20 20H180" fill="none" stroke="#ffffff" stroke-width="6"/></svg>"##;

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
        let dir = std::env::temp_dir().join(format!("tomada-figures-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        std::fs::write(root.join("f.svg"), FIGURE).unwrap();
        let mut s = Stage { ws: Workspace::new(&root).unwrap(), root, head: 0 };
        s.call("project_create", json!({ "width": W, "height": 100, "frame_rate": 10 })).unwrap();
        let svg = s.call("asset_import", json!({ "path": "f.svg", "kind": "svg" })).unwrap()["hash"].clone();
        s.edit(json!([{ "op": "add_vector", "id": "f", "svg": svg, "start": 0, "duration": 6 }]));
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

    fn refused(&mut self, op: Value) -> String {
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": [op] })).unwrap_err();
        assert_eq!(e.code, Code::InvalidOp, "{e}");
        e.message
    }

    fn step(&mut self, tool: &str) {
        self.head = self.call(tool, json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    fn state(&mut self) -> Value {
        self.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone()
    }

    /// The pixels of a frame, the same from the cache as without it.
    fn frame(&mut self, k: i64) -> Vec<u8> {
        let clean = self.ws.render_frame_pixels_clean(P, None, k).unwrap().1;
        for _ in 0..2 {
            assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        }
        clean
    }

    fn keys(&mut self, part: Option<&str>, property: &str, keys: Value) {
        self.edit(json!([{ "op": "set_keyframes", "layer": "f", "part": part, "property": property, "keys": keys }]));
    }
}

/// What is at a point: r, g or b, w for white, or nothing.
fn at(pixels: &[u8], x: usize, y: usize) -> char {
    match pixels[3 * (y * W + x)..][..3] {
        [255, 0, 0] => 'r',
        [0, 255, 0] => 'g',
        [0, 0, 255] => 'b',
        [255, 255, 255] => 'w',
        _ => '.',
    }
}

const SHOULDER: &str = r#"{ "arm": { "pivot": { "x": 60, "y": 50 } } }"#;

fn shoulder() -> Value {
    serde_json::from_str(SHOULDER).unwrap()
}

#[test]
fn a_part_turns_about_its_joint_and_takes_along_what_is_in_it() {
    let mut s = Stage::new("joint");
    let rest = s.frame(0);
    assert_eq!((at(&rest, 80, 50), at(&rest, 106, 50), at(&rest, 15, 85)), ('r', 'g', 'b'));
    s.edit(json!([{ "op": "set_figure", "layer": "f", "parts": shoulder() }]));
    assert!(s.frame(3) == rest, "a joint alone moves nothing");
    s.keys(Some("arm"), "rotation", json!([{ "at": 0, "value": 0 }, { "at": 1, "value": 90 }]));
    let down = s.frame(10);
    assert_eq!((at(&down, 60, 70), at(&down, 60, 96), at(&down, 80, 50), at(&down, 15, 85)), ('r', 'g', '.', 'b'));
    // The hand turns on its own middle on top of that, and the whole layer moves with all of it.
    s.keys(Some("hand"), "position", json!([{ "at": 0, "value": { "x": 20, "y": 0 } }]));
    assert_eq!((at(&s.frame(0), 106, 50), at(&s.frame(0), 126, 50)), ('.', 'g'));
    s.edit(json!([{ "op": "set_keyframes", "layer": "f", "property": "position", "keys": [{ "at": 0, "value": { "x": 30, "y": 0 } }] }]));
    assert_eq!((at(&s.frame(0), 110, 50), at(&s.frame(0), 156, 50)), ('r', 'g'));
}

#[test]
fn poses_blend_and_a_part_can_have_its_own() {
    let mut s = Stage::new("poses");
    s.edit(json!([{ "op": "set_figure", "layer": "f", "parts": shoulder(), "poses": { "down": { "arm": { "rotation": 90 } }, "up": { "arm": { "rotation": -90 } }, "far": { "hand": { "position": { "x": 20, "y": 0 } } } } }]));
    s.keys(None, "pose", json!([{ "at": 0, "value": "down" }, { "at": 2, "value": "up" }, { "at": 3, "value": "rest" }]));
    let (first, half, last, rest) = (s.frame(0), s.frame(10), s.frame(20), s.frame(30));
    assert_eq!((at(&first, 60, 70), at(&half, 80, 50), at(&last, 60, 30), at(&rest, 80, 50)), ('r', 'r', 'r', 'r'));
    assert!(half == rest, "half way between them it is as drawn");
    // The hand follows its own pose, at the end of an arm that follows the other.
    s.keys(Some("hand"), "pose", json!([{ "at": 0, "value": "far" }]));
    assert_eq!((at(&s.frame(10), 106, 50), at(&s.frame(10), 126, 50)), ('.', 'g'));
    // Keys of the part itself go before any pose.
    s.keys(Some("arm"), "rotation", json!([{ "at": 0, "value": 0 }]));
    assert_eq!(at(&s.frame(0), 80, 50), 'r');
    // The same frame in any order.
    let ahead: Vec<_> = (0..25).map(|k| s.frame(k)).collect();
    for k in (0..25).rev().step_by(3) {
        assert!(s.frame(k) == ahead[k as usize]);
    }
}

#[test]
fn a_path_becomes_another_and_a_stroke_is_drawn_in_part() {
    let mut s = Stage::new("shapes");
    // The same commands, others, and one more piece.
    let shapes = json!({ "tall": "M60 26H100V74H60Z", "round": "M100 50A20 20 0 1 1 60 50A20 20 0 1 1 100 50Z", "two": "M60 46H75V54H60Z M85 46H100V54H85Z" });
    s.edit(json!([{ "op": "set_figure", "layer": "f", "parts": { "bone": { "shapes": shapes } } }]));
    let rest = s.frame(0);
    s.keys(Some("bone"), "shape", json!([{ "at": 0, "value": "rest" }, { "at": 1, "value": "tall" }, { "at": 2, "value": "round" }, { "at": 3, "value": "two" }]));
    assert!(s.frame(0) == rest);
    assert_eq!((at(&s.frame(5), 80, 38), at(&s.frame(5), 80, 32), at(&s.frame(10), 80, 28)), ('r', '.', 'r'));
    let round = s.frame(20);
    assert_eq!((at(&round, 80, 33), at(&round, 63, 34)), ('r', '.'));
    let between = s.frame(15);
    assert_eq!((at(&between, 80, 50), at(&between, 80, 30)), ('r', 'r'));
    assert_eq!((at(&s.frame(30), 65, 50), at(&s.frame(30), 80, 50)), ('r', '.'));
    s.keys(Some("line"), "trim", json!([{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }]));
    assert_eq!((at(&s.frame(0), 30, 20), at(&s.frame(5), 90, 20), at(&s.frame(5), 110, 20), at(&s.frame(10), 170, 20)), ('.', 'w', '.', 'w'));
}

#[test]
fn repeated_keys_are_written_out_and_undone() {
    let mut s = Stage::new("repeat");
    s.edit(json!([{ "op": "set_figure", "layer": "f", "parts": shoulder(), "poses": { "up": { "arm": { "rotation": -90 } } } }]));
    let before = s.state();
    s.edit(json!([{ "op": "set_keyframes", "layer": "f", "part": "arm", "property": "pose", "repeat": 2, "keys": [{ "at": 1, "value": "rest" }, { "at": "3/2", "value": "up" }, { "at": 2, "value": "rest" }] }]));
    let after = s.state();
    let keys: Vec<&Value> = after["layers"][0]["figure"]["parts"]["arm"]["keyframes"][0]["keys"].as_array().unwrap().iter().map(|k| &k["at"]).collect();
    assert_eq!(json!(keys), json!(["1", "3/2", "2", "5/2", "3"]));
    assert!(s.frame(15) == s.frame(25) && s.frame(15) != s.frame(20));
    s.step("edit_undo");
    assert_eq!(s.state(), before);
    s.step("edit_redo");
    assert_eq!(s.state(), after);
    // Taken out of the film, the keys after it come sooner.
    let kept = s.frame(25);
    s.edit(json!([{ "op": "take_out", "stretches": [[0, 1]], "clips": [] }]));
    assert!(s.frame(15) == kept);
    // All of it can go again.
    s.edit(json!([{ "op": "set_keyframes", "layer": "f", "part": "arm", "property": "pose", "keys": [] }, { "op": "set_figure", "layer": "f", "parts": { "arm": null }, "poses": { "up": null } }]));
    assert!(s.state()["layers"][0].get("figure").is_none());
}

#[test]
fn what_is_not_there_is_refused_by_name() {
    let mut s = Stage::new("refused");
    s.edit(json!([{ "op": "add_text", "id": "t", "text": "Hi", "font": "DM Sans 700", "size_px": 20, "x": 10, "y": 90 }]));
    let keys = |part: Value, property: &str, value: Value| json!({ "op": "set_keyframes", "layer": "f", "part": part, "property": property, "keys": [{ "at": 0, "value": value }] });
    for (op, says) in [
        (keys(json!("leg"), "rotation", json!(4)), "arm, bone, hand, palm, line"),
        (keys(json!(null), "pose", json!("up")), "no pose \"up\"; it has rest"),
        (keys(json!("bone"), "shape", json!("open")), "no shape \"open\"; it has rest"),
        (keys(json!(null), "trim", json!(1)), "name it with part"),
        (keys(json!("arm"), "gain", json!(1)), "a part has no gain"),
        (keys(json!("arm"), "rotation", json!("up")), "rotation"),
        (json!({ "op": "set_figure", "layer": "t", "parts": { "arm": {} } }), "is no drawing"),
        (json!({ "op": "set_figure", "layer": "f", "parts": { "arm": { "shapes": { "a": "M0 0H1V1Z" } } } }), "only a path has shapes"),
        (json!({ "op": "set_figure", "layer": "f", "poses": { "up": { "leg": { "rotation": 4 } } } }), "no part \"leg\""),
        (json!({ "op": "set_figure", "layer": "f", "poses": { "rest": {} } }), "rest is the drawing"),
        (json!({ "op": "set_keyframes", "layer": "f", "property": "opacity", "repeat": 2, "keys": [{ "at": 0, "value": 1 }] }), "repeat is for"),
    ] {
        let said = s.refused(op.clone());
        assert!(said.contains(says), "{op}: {said}");
    }
    s.edit(json!([{ "op": "set_layer", "layer": "f", "locked": true }]));
    let e = s.call("edit_apply", json!({ "expected_revision": s.head, "ops": [{ "op": "set_figure", "layer": "f", "parts": shoulder() }] })).unwrap_err();
    assert!(e.message.contains("locked"), "{e}");
}

#[test]
fn keys_of_parts_hang_on_moments() {
    let mut s = Stage::new("moments");
    s.edit(json!([
        { "op": "set_figure", "layer": "f", "parts": shoulder(), "poses": { "up": { "arm": { "rotation": -90 } } } },
        { "op": "set_moment", "id": "hello", "at": 1 },
        { "op": "set_layer", "layer": "f", "start": "1/2" },
        { "op": "set_keyframes", "layer": "f", "part": "arm", "property": "pose", "repeat": 2, "on": { "moment": "hello" }, "keys": [{ "at": 0, "value": "rest" }, { "at": "1/5", "value": "up" }, { "at": "2/5", "value": "rest" }] },
        { "op": "set_keyframes", "layer": "f", "property": "pose", "keys": [{ "at": { "moment": "hello", "offset": "-1/2" }, "value": "rest" }] },
    ]));
    let times = |s: &mut Stage| {
        let f = s.state()["layers"][0]["figure"].clone();
        let of = |l: &Value| l["keyframes"][0]["keys"].as_array().unwrap().iter().map(|k| k["at"].as_str().unwrap().to_string()).collect::<Vec<_>>().join(" ");
        (of(&f["parts"]["arm"]), of(&f))
    };
    // They count from where the layer appears.
    assert_eq!(times(&mut s), ("1/2 7/10 9/10 11/10 13/10".into(), "0".into()));
    let (up, again) = (s.frame(12), s.frame(16));
    assert!(up == again && at(&up, 60, 30) == 'r');
    s.edit(json!([{ "op": "set_moment", "id": "hello", "at": 2 }]));
    assert_eq!(times(&mut s), ("3/2 17/10 19/10 21/10 23/10".into(), "1".into()));
    assert!(s.frame(22) == up && s.frame(12) != up);
    s.step("edit_undo");
    assert!(s.frame(12) == up);
    // Rounds of keys on two moments would tear apart.
    let said = s.refused(json!({ "op": "set_keyframes", "layer": "f", "part": "arm", "property": "pose", "repeat": 2, "keys": [{ "at": { "moment": "hello" }, "value": "rest" }, { "at": 3, "value": "up" }] }));
    assert!(said.contains("all of them on one moment"), "{said}");
    s.edit(json!([{ "op": "remove_moment", "id": "hello" }]));
    assert!(s.frame(12) == up);
}
