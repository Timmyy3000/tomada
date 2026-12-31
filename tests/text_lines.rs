//! A text layer with more than one line: where the lines lie, and that what is told letter by
//! letter and word by word goes on through them.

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
    fn new(name: &str) -> Stage {
        let dir = std::env::temp_dir().join(format!("tomada-text-lines-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut s = Stage { ws: Workspace::new(&root).unwrap(), root, head: 0 };
        s.call("project_create", json!({ "width": 640, "height": 360, "frame_rate": 10 })).unwrap();
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}")))
    }

    fn edit(&mut self, ops: Value) {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}: {ops}"));
        self.head = done["revision"].as_i64().unwrap();
    }

    fn refused(&mut self, op: Value, needle: &str) {
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": [op] })).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(needle), "{e}");
    }

    fn seen(&mut self, layer: &str) -> Value {
        self.call("layer_inspect", json!({ "layer": layer })).unwrap()
    }

    fn at(&mut self, layer: &str, frame: i64) -> Value {
        self.call("layer_inspect", json!({ "layer": layer, "frame": frame })).unwrap()
    }

    fn state(&mut self) -> Value {
        self.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone()
    }

    fn pixels(&mut self, frame: i64) -> Vec<u8> {
        self.call("render_png", json!({ "frame": frame, "output": "a.png", "overwrite": true })).unwrap();
        std::fs::read(self.root.join("a.png")).unwrap()
    }
}

fn text(id: &str, text: &str, y: f64, more: Value) -> Value {
    let mut op = json!({ "op": "add_text", "id": id, "text": text, "font": "DM Sans 700", "size_px": 50, "x": 320, "y": y, "align": "center", "duration": 5 });
    for (k, v) in more.as_object().unwrap() {
        op[k] = v.clone();
    }
    op
}

fn n(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

/// Two lines are the picture two layers would be, in every alignment.
#[test]
fn lines_lie_where_layers_of_one_line_would() {
    for align in ["left", "center", "right"] {
        let mut s = Stage::new(align);
        let more = json!({ "align": align });
        s.edit(json!([text("one", "Cut the film", 100.0, more.clone()), text("two", "not corners", 180.0, more)]));
        let apart = s.pixels(0);
        let boxes = [s.seen("one"), s.seen("two")];
        s.edit(json!([{ "op": "remove_layer", "id": "one" }, { "op": "remove_layer", "id": "two" }, text("both", "Cut the film\nnot corners", 100.0, json!({ "align": align, "line_height": 1.6 }))]));
        assert!(s.pixels(0) == apart, "{align}");
        let both = s.seen("both");
        for (edge, least) in [("x0", true), ("y0", true), ("x1", false), ("y1", false)] {
            let of = boxes.iter().map(|b| n(&b["line_box"][edge]));
            let want = if least { of.fold(f64::INFINITY, f64::min) } else { of.fold(f64::NEG_INFINITY, f64::max) };
            assert!((n(&both["line_box"][edge]) - want).abs() < 1e-6, "{edge}");
        }
    }
}

#[test]
fn letters_and_words_go_on_from_line_to_line() {
    let mut s = Stage::new("told");
    // One letter a frame: "ab" and then "cd".
    let motion = json!({ "opacity": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": 0, "ease": "linear", "stagger": "1/10" }] } });
    s.edit(json!([text("letters", "ab\ncd", 100.0, json!({ "motion": motion }))]));
    let shown = |v: &Value| v["motion"]["clusters"].as_array().unwrap().iter().map(|e| n(&e["opacity"])).collect::<Vec<_>>();
    assert_eq!(shown(&s.at("letters", 0)), [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(shown(&s.at("letters", 2)), [1.0, 1.0, 1.0, 0.0]);
    let whole = s.at("letters", 4)["ink_bounds"].clone();
    // At its end it lies as it does at rest.
    s.edit(json!([{ "op": "set_motion", "layer": "letters", "motion": null }]));
    assert_eq!(s.seen("letters")["ink_bounds"], whole);
    // Spacing that moves is worked out for each line by itself.
    let spread = json!({ "tracking": { "base": 10, "tracks": [] } });
    s.edit(json!([{ "op": "set_motion", "layer": "letters", "motion": spread }]));
    let wide = s.pixels(0);
    s.edit(json!([{ "op": "set_motion", "layer": "letters", "motion": null }, { "op": "update_text", "id": "letters", "tracking_px": 10 }]));
    assert!(s.pixels(0) == wide);

    s.edit(json!([{ "op": "remove_layer", "id": "letters" }, text("words", "one two\nthree", 100.0, json!({ "word_times": [0, 1, 2] }))]));
    let first = s.at("words", 5)["ink_bounds"].clone();
    let second = s.at("words", 15)["ink_bounds"].clone();
    let third = s.at("words", 25)["ink_bounds"].clone();
    assert!(n(&second["x1"]) > n(&first["x1"]) + 20.0 && n(&second["y1"]) < 120.0, "{first} {second}");
    assert!(n(&third["y1"]) > 150.0, "{third}");
}

#[test]
fn a_break_is_edited_measured_and_taken_back() {
    let mut s = Stage::new("edited");
    s.edit(json!([text("t", "Cut the film", 100.0, json!({ "ranges": [{ "id": "film", "start": 8, "end": 12 }] }))]));
    let one = s.state();
    s.edit(json!([{ "op": "update_text", "id": "t", "text": "Cut the\nfilm" }]));
    let two = s.state();
    // An engine from before there were lines has to see that it doesn't know this.
    assert_eq!((one["layers"][0].get("line_height"), &two["layers"][0]["line_height"]), (None, &json!(1.2)));
    let range = &s.seen("t")["ranges"][0];
    assert_eq!((&range["text"], range["rects"].as_array().unwrap().len()), (&json!("film"), 1));
    assert!((n(&range["rects"][0]["y1"]) - n(&range["rects"][0]["y0"])) < 80.0);
    // A range over the break has a box in each line.
    s.edit(json!([{ "op": "set_range", "layer": "t", "range": "over", "start": 4, "end": 12 }]));
    assert_eq!(s.seen("t")["ranges"][1]["rects"].as_array().unwrap().len(), 2);
    s.edit(json!([{ "op": "update_text", "id": "t", "line_height": 2 }]));
    assert_eq!(s.state()["layers"][0]["line_height"], 2.0);
    let undo = |s: &mut Stage| s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    (undo(&mut s), undo(&mut s));
    assert_eq!(s.state(), two);
    undo(&mut s);
    assert_eq!(s.state(), one);
    s.head = s.call("edit_redo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    s.ws = Workspace::new(&s.root).unwrap();
    assert_eq!(s.state(), two);
    s.call("project_replay", json!({})).unwrap();
    // The distance that is meant when none is given is the same said and not said.
    s.edit(json!([{ "op": "update_text", "id": "t", "line_height": 1.5 }]));
    s.edit(json!([{ "op": "update_text", "id": "t", "line_height": 1.2 }]));
    assert_eq!(s.state(), two);

    // Without its break it is as it was before there was one, by either way to change words.
    s.edit(json!([{ "op": "edit_text", "id": "t", "start": 7, "end": 8, "text": " " }]));
    assert_eq!(s.state()["layers"][0].get("line_height"), None);
    s.edit(json!([{ "op": "edit_text", "id": "t", "start": 7, "end": 8, "text": "\n" }]));
    assert_eq!(s.state()["layers"][0]["line_height"], 1.2);

    // A space left before the break doesn't move the line.
    let tidy = s.pixels(0);
    s.edit(json!([{ "op": "update_text", "id": "t", "text": "Cut the \nfilm" }]));
    assert!(s.pixels(0) == tidy);
    s.refused(text("no", " \n ", 100.0, json!({})), "nothing to show");

    // An empty line leaves its room.
    s.edit(json!([text("gap", "a\n\nb", 100.0, json!({}))]));
    assert!((n(&s.seen("gap")["line_box"]["y1"]) - n(&s.seen("gap")["line_box"]["y0"])) > 120.0 + 50.0);
    s.refused(text("no", "\n", 100.0, json!({})), "nothing to show");
    s.refused(text("no", "a\r\nb", 100.0, json!({})), "U+000D");
    s.refused(text("no", "a\nb", 100.0, json!({ "line_height": 0 })), "line_height");
}
