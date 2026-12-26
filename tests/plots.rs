//! A formula as a graph that draws itself, made anew when it changes. Needs a graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const P: &str = "film.toma";
const W: usize = 960;

struct Board {
    ws: Workspace,
    root: PathBuf,
    head: i64,
}

impl Drop for Board {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Board {
    fn new(name: &str) -> Board {
        let dir = std::env::temp_dir().join(format!("tomada-plots-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut s = Board { ws: Workspace::new(&root).unwrap(), root, head: 0 };
        s.call("project_create", json!({ "width": W, "height": 540, "frame_rate": 10 })).unwrap();
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}")))
    }

    fn plot(&mut self, op: Value) -> tomada::Result<Value> {
        let mut op = op;
        op["op"] = json!("set_plot");
        op["group"] = json!("g");
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": [op] }))?;
        self.head = done["revision"].as_i64().unwrap();
        Ok(done)
    }

    fn layers(&mut self) -> Vec<Value> {
        self.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["layers"].as_array().unwrap().clone()
    }

    fn layer(&mut self, id: &str) -> Value {
        self.layers().into_iter().find(|l| l["id"] == id).unwrap_or_else(|| panic!("{id}"))
    }

    fn frame(&mut self, k: i64) -> Vec<u8> {
        let clean = self.ws.render_frame_pixels_clean(P, None, k).unwrap().1;
        assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        clean
    }
}

/// How many pixels of the curve's colour a column of the picture has, under the formula, which has it too.
fn blue(pixels: &[u8], x: usize) -> usize {
    (96..540).filter(|y| pixels[3 * (y * W + x)..][..3] == [0x4c, 0xc9, 0xf0]).count()
}

/// The box of the examples: x from 100 to 900, y from 400 up to 100.
fn frame() -> Value {
    json!({ "x": 100, "y": 100, "width": 800, "height": 300 })
}

#[test]
fn a_graph_draws_itself_with_its_point_at_the_tip() {
    let mut b = Board::new("draws");
    let done = b.plot(json!({ "y": "sin(x)", "frame": frame(), "draw": 4, "duration": 6 })).unwrap();
    assert!(done["ops"].as_array().unwrap().len() == 1 && done.to_string().len() < 4_000, "the reply is short: {}", done.to_string().len());
    let text = b.layer("g-formula")["text"].clone();
    assert_eq!(text, "y = sin(x)");
    let labels: Vec<Value> = b.layers().iter().filter(|l| l["id"].as_str().unwrap().starts_with("g-x")).map(|l| l["text"].clone()).collect();
    assert!(labels.contains(&json!("π/2")) && labels.contains(&json!("2π")), "{labels:?}");
    // Half of the time is half of the way to the right.
    let half = b.frame(30);
    assert!(blue(&half, 300) > 0 && blue(&half, 480) > 0 && blue(&half, 520) == 0 && blue(&half, 800) == 0);
    let whole = b.frame(55);
    assert!(blue(&whole, 800) > 0);
    let at = |b: &mut Board, layer: &str, frame: i64| b.call("layer_inspect", json!({ "layer": layer, "frame": frame })).unwrap();
    let point = at(&mut b, "g-point", 20).to_string();
    // A quarter of the way it is at the top: x 300, y 100, less its radius of 7.
    let keys = b.layer("g-point")["keyframes"][0]["keys"].clone();
    let there = keys.as_array().unwrap().iter().find(|k| k["at"] == "1").unwrap()["value"].clone();
    assert_eq!(there, json!({ "x": 293.0, "y": 93.0 }), "{point}");
}

#[test]
fn a_change_needs_only_what_changes() {
    let mut b = Board::new("change");
    b.plot(json!({ "y": "sin(x)", "frame": frame(), "start": 1, "draw": 4, "duration": 7, "color": "#4cc9f0" })).unwrap();
    b.call("edit_apply", json!({ "expected_revision": 1, "ops": [{ "op": "add_text", "id": "mine", "group": "g", "text": "Look", "font": "DM Sans 700", "size_px": 40, "x": 20, "y": 500 }] })).unwrap();
    b.head = 2;
    let before = b.layers();
    b.plot(json!({ "y": "sin(2x)" })).unwrap();
    let after = b.layers();
    let ids = |l: &[Value]| l.iter().map(|l| (l["id"].clone(), l["start"].clone())).collect::<Vec<_>>();
    assert_eq!(ids(&before), ids(&after), "the same layers at the same times, and the other one stays");
    assert_eq!(b.layer("g-formula")["text"], "y = sin(2x)");
    let keys = b.layer("g-value")["keyframes"].to_string();
    assert!(keys.contains("\"1/2\""), "twice as soon at the top");
    let whole = b.frame(65);
    b.head = b.call("edit_undo", json!({ "expected_revision": b.head })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!(b.layers(), before);
    assert!(b.frame(65) != whole);
}

#[test]
fn where_there_is_no_value_there_is_no_line() {
    let mut b = Board::new("gaps");
    // 1/x and tan x have poles; the square root begins at 0.
    for (y, x, range, free) in [("1/x", json!([-4, 4]), json!([-5, 5]), 500), ("tan(x)", json!([0, "pi"]), json!([-3, 3]), 500), ("sqrt(x)", json!([-4, 4]), json!([0, 2]), 300)] {
        b.plot(json!({ "y": y, "x": x, "range": range, "frame": frame(), "draw": 2, "duration": 5 })).unwrap_or_else(|e| panic!("{y}: {e}"));
        let whole = b.frame(40);
        assert_eq!(blue(&whole, free), 0, "{y} draws nothing at {free}");
        assert!((100..900).filter(|x| blue(&whole, *x) > 0).count() > 300 && blue(&whole, 800) > 0, "{y} is drawn where it is");
        // No column is crossed from top to bottom.
        assert!((100..900).all(|x| blue(&whole, x) < 150), "{y} has no upright line");
    }
    for frame in 0..35 {
        b.frame(frame);
    }
}

#[test]
fn what_is_no_formula_is_refused() {
    let mut b = Board::new("refused");
    for (op, says) in [
        (json!({}), "a new one needs y"),
        (json!({ "y": "system(x)" }), "something unknown at character 1"),
        (json!({ "y": "sin x" }), "needs brackets"),
        (json!({ "y": "x".repeat(501) }), "at most 500"),
        (json!({ "y": "sqrt(-1-x^2)" }), "no value anywhere"),
        (json!({ "y": "exp(x^3)" }), "say with range"),
        (json!({ "y": "x", "x": [3, 1] }), "from the smaller to the larger"),
        (json!({ "y": "x", "x": [0, "x"] }), "no x in it"),
        (json!({ "y": "x", "range": [50, 60] }), "nothing of"),
        (json!({ "y": "x", "color": "blue" }), "no colour"),
    ] {
        let e = b.plot(op.clone()).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(says), "{op}: {e}");
    }
    assert!(b.layers().is_empty());
}
