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
    assert!(keys.contains("\"at\":\"1/2\""), "twice as soon at the top");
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
        (json!({ "y": "x", "x": [1, 1] }), "apart at least"),
        (json!({ "y": "x", "color": "blue" }), "no colour"),
    ] {
        let e = b.plot(op.clone()).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(says), "{op}: {e}");
    }
    assert!(b.layers().is_empty());
}

/// The middle of the pixels of the point, which is orange.
fn dot(pixels: &[u8]) -> Option<(f64, f64)> {
    let all: Vec<(usize, usize)> = (0..W * 540).filter(|i| pixels[3 * i..][..3] == [0xff, 0x5a, 0x36]).map(|i| (i % W, i / W)).collect();
    let n = all.len() as f64;
    (n > 20.0).then(|| (all.iter().map(|p| p.0 as f64).sum::<f64>() / n, all.iter().map(|p| p.1 as f64).sum::<f64>() / n))
}

#[test]
fn the_point_is_on_the_curve_in_every_frame() {
    let mut b = Board::new("tip");
    b.plot(json!({ "y": "sin(20*x)", "frame": frame(), "draw": 3, "duration": 5 })).unwrap();
    for k in 11..40 {
        let (x, y) = dot(&b.frame(k)).unwrap_or_else(|| panic!("frame {k}"));
        let at = ((k - 10) as f64 / 30.0).min(1.0);
        let want = (100.0 + 800.0 * at, 250.0 - 150.0 * (20.0 * at * 2.0 * std::f64::consts::PI).sin());
        assert!((x - want.0).abs() < 1.5 && (y - want.1).abs() < 1.5, "frame {k}: {x} {y}, not {want:?}");
    }
    // A wave of twenty rounds is drawn in one line, as far as the point and no farther.
    let half = b.frame(25);
    assert!((110..490).all(|x| blue(&half, x) > 0) && (512..890).all(|x| blue(&half, x) == 0));
}

#[test]
fn a_graph_that_was_moved_stays_where_it_is() {
    let mut b = Board::new("moved");
    b.plot(json!({ "y": "sin(x)", "frame": frame(), "draw": 2, "duration": 4 })).unwrap();
    let edit = |b: &mut Board, ops: Value| b.head = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}"))["revision"].as_i64().unwrap();
    edit(&mut b, json!([{ "op": "move_group", "group": "g", "by": 2 }, { "op": "move_group", "group": "g", "dx": 40, "dy": -20 }]));
    let places = |b: &mut Board| b.layers().iter().filter(|l| !l["id"].as_str().unwrap().starts_with("g-y")).map(|l| (l["id"].clone(), l["start"].clone(), l["duration"].clone())).collect::<Vec<_>>();
    let was = places(&mut b);
    b.plot(json!({ "y": "cos(x)" })).unwrap();
    assert_eq!(places(&mut b), was);
    // The first point of a cosine is at the top, and the frame has gone along.
    let (x, y) = dot(&b.frame(30)).unwrap();
    assert!((x - 140.0).abs() < 1.5 && (y - 80.0).abs() < 1.5, "{x} {y}");
    // And once more, for what it was asked with is where it is now.
    b.plot(json!({ "color": "#ff00ff" })).unwrap();
    assert_eq!(places(&mut b), was);
    // Under another name it is the same graph.
    edit(&mut b, json!([{ "op": "rename_group", "group": "g", "to": "card/intro" }]));
    b.head = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": [{ "op": "set_plot", "group": "card/intro", "y": "x" }] })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!((places(&mut b), b.layer("g-formula")["text"].clone()), (was, json!("y = x")));
}

#[test]
fn what_lies_between_its_layers_stays_there() {
    let mut b = Board::new("order");
    b.plot(json!({ "y": "x", "x": [0, 4], "draw": 2, "duration": 4 })).unwrap();
    let names = |b: &mut Board| b.layers().iter().map(|l| l["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let at = names(&mut b).iter().position(|n| n == "g-curve").unwrap();
    b.head = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": [{ "op": "add_vector", "id": "mine", "index": at, "path": "M0 0H50V50H0Z", "fill": "#ff0000" }, { "op": "set_layer", "layer": "g-value", "hidden": true }] })).unwrap()["revision"].as_i64().unwrap();
    let was = names(&mut b);
    b.plot(json!({ "y": "x^2-1" })).unwrap();
    let now = names(&mut b);
    let mine = |all: &[String]| (all.iter().position(|n| n == "mine").unwrap(), all.iter().position(|n| n == "g-curve").unwrap(), all.iter().position(|n| n == "g-axes").unwrap());
    let ((m, c, a), (m0, c0, a0)) = (mine(&now), mine(&was));
    assert!(a < m && m + 1 == c && a0 < m0 && m0 + 1 == c0, "{was:?} {now:?}");
    assert_eq!(b.layer("g-value")["hidden"], true);
}

#[test]
fn any_length_of_a_film_will_do() {
    let mut b = Board::new("lengths");
    for (start, draw, duration) in [("1001/30000", "121121/24000", "20"), ("0", "101101/30000", "20"), ("1/7", "22/7", "20"), ("0", "1/50", "2"), ("0", "69", "80"), ("0", "3600", "3700")] {
        b.plot(json!({ "y": "sin(x)", "start": start, "draw": draw, "duration": duration })).unwrap_or_else(|e| panic!("{draw}: {e}"));
        b.frame(15);
    }
    // One longer than the graph is there is no graph that anybody sees whole.
    let e = b.plot(json!({ "draw": 5, "duration": 3 })).unwrap_err();
    assert!(e.message.contains("shorter draw"), "{e}");
    // A very large number is asked about, and the engine goes on.
    for y in ["10^17", "exp(50)", "1/x"] {
        let e = b.plot(json!({ "y": y, "x": [-4, 4] })).unwrap_err();
        assert!(e.message.contains("say with range"), "{y}: {e}");
    }
    b.plot(json!({ "y": "e^x", "x": [0, 2] })).unwrap();
    assert_eq!(b.layer("g-formula")["text"], "y = e^x");
}

#[test]
fn a_graph_that_was_changed_by_hand_is_found_and_kept() {
    let mut b = Board::new("hand");
    let edit = |b: &mut Board, ops: Value| b.head = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}"))["revision"].as_i64().unwrap();
    // A layer of somebody else is not taken for a part of a graph there is none of.
    edit(&mut b, json!([{ "op": "add_text", "id": "g-value", "group": "g", "text": "Mine", "font": "DM Sans 700", "size_px": 30, "x": 9, "y": 40 }]));
    let e = b.plot(json!({ "y": "x" })).unwrap_err();
    assert!(e.message.contains("not of the graph"), "{e}");
    edit(&mut b, json!([{ "op": "remove_layer", "id": "g-value" }]));
    b.plot(json!({ "y": "sin(x)", "start": 1, "draw": 2, "duration": 6 })).unwrap();
    let times = |b: &mut Board, id: &str| (b.layer(id)["start"].clone(), b.layer(id)["duration"].clone());
    // The title earlier: the graph stays where it is.
    edit(&mut b, json!([{ "op": "set_layer", "layer": "g-formula", "start": 0 }]));
    b.plot(json!({ "color": "#ff00ff" })).unwrap();
    assert_eq!((times(&mut b, "g-axes"), times(&mut b, "g-curve")), ((json!("1"), json!("6")), (json!("2"), json!("5"))));
    // Its start cut off, the curve begins where it begins.
    edit(&mut b, json!([{ "op": "trim_group", "group": "g", "edge": "start", "to": 3 }]));
    let was = times(&mut b, "g-curve");
    b.plot(json!({ "color": "#4cc9f0" })).unwrap();
    assert_eq!(times(&mut b, "g-curve"), was);
    // One layer in another group, all of them under a track: so it stays, for new labels too.
    edit(&mut b, json!([{ "op": "set_layer", "layer": "g-formula", "group": "titles" }]));
    let all: Vec<Value> = b.layers().iter().map(|l| json!({ "op": "set_layer", "layer": l["id"], "below_track": 1 })).collect();
    edit(&mut b, json!(all));
    let few = b.layers().len();
    b.plot(json!({ "range": [-9, 9], "x": [-20, 20] })).unwrap();
    assert_eq!(b.layer("g-formula")["group"], "titles");
    assert!(b.layers().len() != few && b.layers().iter().all(|l| l["below_track"] == 1));
    // Out of any group it is still the graph of its name.
    edit(&mut b, json!([{ "op": "rename_group", "group": "g", "to": null }]));
    b.plot(json!({ "y": "cos(x)" })).unwrap();
    assert_eq!((b.layer("g-curve")["group"].clone(), b.layer("g-formula")["text"].clone()), (json!("g"), json!("y = cos(x)")));
}

#[test]
fn another_canvas_moves_the_graph_once() {
    let mut b = Board::new("canvas");
    b.plot(json!({ "y": "sin(x)", "draw": 2, "duration": 4 })).unwrap();
    let edit = |b: &mut Board, ops: Value| b.head = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}"))["revision"].as_i64().unwrap();
    edit(&mut b, json!([{ "op": "set_canvas", "width": 1200, "height": 700 }]));
    let place = |b: &mut Board| b.call("layer_inspect", json!({ "layer": "g-axes" })).unwrap()["ink_bounds"].clone();
    let was = place(&mut b);
    b.plot(json!({ "color": "#ff00ff" })).unwrap();
    let now = place(&mut b);
    for k in ["x0", "x1", "y0", "y1"] {
        assert!((was[k].as_f64().unwrap() - now[k].as_f64().unwrap()).abs() < 8.0, "{was} {now}");
    }
}

#[test]
fn status_says_what_is_a_graph() {
    let mut b = Board::new("listed");
    let graphs = |b: &mut Board| b.call("project_status", json!({ "detail": "full" })).unwrap()["graphs"].clone();
    let edit = |b: &mut Board, ops: Value| b.head = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}"))["revision"].as_i64().unwrap();
    // A group somebody made themselves, called as a graph's layers are.
    edit(&mut b, json!([
        { "op": "add_vector", "id": "mine-curve", "group": "mine", "path": "M0 0H50V50H0Z" },
        { "op": "add_vector", "id": "mine-axes", "group": "mine", "path": "M0 0H50V50H0Z" },
        { "op": "add_text", "id": "mine-value", "group": "mine", "text": "7", "font": "DM Sans 700", "size_px": 30, "x": 9, "y": 40 },
    ]));
    assert!(graphs(&mut b).is_null(), "none, and so nothing is said");
    b.plot(json!({ "y": " sin( x )", "frame": frame(), "draw": 2 })).unwrap();
    let status = b.call("project_status", json!({ "detail": "full" })).unwrap();
    let ids: Vec<Value> = b.layers().iter().map(|l| l["id"].clone()).collect();
    let numbers: Vec<&Value> = ids.iter().filter(|id| id.as_str().unwrap().starts_with("g-x") || id.as_str().unwrap().starts_with("g-y")).collect();
    assert!(numbers.len() > 8);
    assert_eq!(status["graphs"], json!([{ "group": "g", "y": "sin( x )", "frame": { "x": 100.0, "y": 100.0, "width": 800.0, "height": 300.0 }, "axes": "g-axes", "curves": ["g-curve"], "points": ["g-point"], "values": ["g-value"], "formulas": ["g-formula"], "numbers": numbers }]));
    // It is no part of the state, nor of the short answers.
    assert!(status["state"].get("graphs").is_none());
    for detail in [Value::Null, json!("start")] {
        assert!(b.call("project_status", json!({ "detail": detail })).unwrap().get("graphs").is_none());
    }
    // What was deleted or put elsewhere is not in it, and under another name it is the same.
    edit(&mut b, json!([{ "op": "remove_layer", "id": "g-point" }, { "op": "set_layer", "layer": "g-formula", "group": "titles" }, { "op": "rename_group", "group": "g", "to": "card/wave" }]));
    let g = graphs(&mut b)[0].clone();
    assert_eq!((&g["group"], &g["points"], &g["formulas"], &g["curves"]), (&json!("card/wave"), &json!([]), &json!([]), &json!(["g-curve"])));
    // A second one, and then one without its curve, which is none.
    b.call("edit_apply", json!({ "expected_revision": b.head, "ops": [{ "op": "set_plot", "group": "two", "y": format!("x{}", "+x".repeat(200)) }] })).unwrap();
    b.head += 1;
    let both = graphs(&mut b);
    assert_eq!(both.as_array().unwrap().len(), 2);
    let y = both[1]["y"].as_str().unwrap();
    assert!(y.chars().count() == 120 && y.ends_with('…'), "{y}");
    edit(&mut b, json!([{ "op": "remove_layer", "id": "g-curve" }]));
    assert_eq!(graphs(&mut b).as_array().unwrap().len(), 1);
    // An earlier step has what it had.
    let then = b.call("project_status", json!({ "detail": "full", "revision": 2 })).unwrap();
    assert_eq!(then["graphs"], status["graphs"]);
}

#[test]
fn a_strangers_drawing_is_no_graph_and_no_trouble() {
    let mut b = Board::new("strangers");
    let mut ops = Vec::new();
    let add = |b: &mut Board, ops: &mut Vec<Value>, n: usize, desc: &str| {
        std::fs::write(b.root.join("s.svg"), format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 9 9\">{desc}<path d=\"M0 0H9V{n}Z\"/></svg>")).unwrap();
        let svg = b.call("asset_import", json!({ "path": "s.svg", "kind": "svg" })).unwrap()["hash"].clone();
        ops.push(json!({ "op": "add_vector", "id": format!("s{n}-curve"), "group": format!("s{n}"), "svg": svg }));
    };
    let far = format!("<!--{}--><desc>plot {{\"y\":\"x\"}}</desc>", "é".repeat(20_000));
    let long = format!("<desc>plot {{\"y\":\"{}\"}}</desc>", "(".repeat(400));
    let huge = format!("<desc>plot {{\"y\":\"x{}\"}}</desc>", "+x".repeat(3_000));
    let deep = format!("<desc>plot {}</desc>", "[".repeat(9_000));
    for (n, desc) in ["", "<desc>plot </desc>", "<desc>plot {}</desc>", "<desc>plot {\"y\":7}</desc>", "<desc>plot {\"y\":\"system(x)\"}</desc>", "<desc>plot {\"y\":\"x\",\"z\":1}</desc>", "<desc>a plot of x</desc>", "<desc>plot {\"y\":\"\"}</desc>", &far, &long, &huge, &deep].iter().enumerate() {
        add(&mut b, &mut ops, n + 1, desc);
    }
    // Hundreds of drawings that say nothing.
    for n in 100..500 {
        ops.push(json!({ "op": "add_vector", "id": format!("s{n}-curve"), "group": format!("s{n}"), "path": format!("M0 0H{n}V9Z") }));
    }
    b.call("edit_apply", json!({ "expected_revision": 0, "ops": ops })).unwrap();
    b.head = 1;
    let began = std::time::Instant::now();
    let status = b.call("project_status", json!({ "detail": "full" })).unwrap();
    assert!(status.get("graphs").is_none(), "{}", status["graphs"]);
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    // A real one among them is found, whatever they are.
    b.plot(json!({ "y": "x^2" })).unwrap();
    let graphs = b.call("project_status", json!({ "detail": "full" })).unwrap()["graphs"].clone();
    assert_eq!((graphs.as_array().unwrap().len(), &graphs[0]["y"]), (1, &json!("x^2")));
}

#[test]
fn a_graph_says_where_it_is_now() {
    let mut b = Board::new("where");
    let place = |b: &mut Board| b.call("project_status", json!({ "detail": "full" })).unwrap()["graphs"][0]["frame"].clone();
    let edit = |b: &mut Board, ops: Value| b.head = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}"))["revision"].as_i64().unwrap();
    b.plot(json!({ "y": "sin(x)", "frame": frame(), "draw": 2 })).unwrap();
    edit(&mut b, json!([{ "op": "move_group", "group": "g", "dx": 40, "dy": -20 }]));
    let moved = json!({ "x": 140.0, "y": 80.0, "width": 800.0, "height": 300.0 });
    assert_eq!(place(&mut b), moved);
    // A new formula begins its layers anew, and the graph has not moved.
    b.plot(json!({ "y": "cos(x)" })).unwrap();
    assert_eq!(place(&mut b), moved);
    edit(&mut b, json!([{ "op": "move_group", "group": "g", "dx": 1, "dy": 1 }]));
    assert_eq!(place(&mut b), json!({ "x": 141.0, "y": 81.0, "width": 800.0, "height": 300.0 }));
    // What keys of the group do comes after it.
    edit(&mut b, json!([{ "op": "set_group", "group": "g", "keyframes": [{ "property": "scale", "keys": [{ "at": 0, "value": 0.5 }] }, { "property": "position", "keys": [{ "at": 0, "value": { "x": 90, "y": 0 } }] }] }]));
    assert_eq!(place(&mut b)["x"], 141.0);
    // The title may stand anywhere. The curve away from its axes, there is no one place.
    edit(&mut b, json!([{ "op": "update_text", "id": "g-formula", "x": 5 }]));
    assert_eq!(place(&mut b)["x"], 141.0);
    edit(&mut b, json!([{ "op": "update_vector", "id": "g-curve", "x": 300 }]));
    assert!(place(&mut b).is_null());
    b.plot(json!({ "frame": frame() })).unwrap();
    assert_eq!(place(&mut b)["x"], 100.0);
    edit(&mut b, json!([{ "op": "set_keyframes", "layer": "g-axes", "property": "scale", "keys": [{ "at": 0, "value": 2 }] }]));
    assert!(place(&mut b).is_null());
}

#[test]
fn a_graph_can_do_without_its_formula_point_and_value() {
    let mut b = Board::new("without");
    let ids = |b: &mut Board| -> Vec<String> { b.layers().iter().map(|l| l["id"].as_str().unwrap().to_string()).filter(|id| ["g-formula", "g-curve", "g-point", "g-value"].contains(&id.as_str())).collect() };
    b.plot(json!({ "y": "sin(x)", "frame": frame(), "draw": 2, "duration": 6 })).unwrap();
    assert_eq!(ids(&mut b), ["g-curve", "g-formula", "g-point", "g-value"]);
    let whole = b.frame(40);
    b.plot(json!({ "point": false, "value": false })).unwrap();
    assert_eq!(ids(&mut b), ["g-curve", "g-formula"]);
    // It stays so, and each comes back when it is asked for, to its place.
    b.plot(json!({ "y": "cos(x)", "formula": false })).unwrap();
    assert_eq!(ids(&mut b), ["g-curve"]);
    let graph = b.call("project_status", json!({ "detail": "full" })).unwrap()["graphs"][0].clone();
    assert!(graph["points"] == json!([]) && graph["values"] == json!([]) && graph["formulas"] == json!([]) && graph["y"] == "cos(x)" && graph["frame"]["x"] == 100.0, "{graph}");
    let bare = b.frame(40);
    assert!(dot(&bare).is_none() && blue(&bare, 500) > 0);
    b.plot(json!({ "y": "sin(x)", "point": true })).unwrap();
    assert_eq!(ids(&mut b), ["g-curve", "g-point"]);
    b.plot(json!({ "formula": true, "value": true })).unwrap();
    assert!(b.frame(40) == whole, "all of it is what it was");
    // One that is without them from the first.
    b.head = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": [{ "op": "set_plot", "group": "h", "y": "x", "formula": false, "point": false, "value": false }] })).unwrap()["revision"].as_i64().unwrap();
    assert!(b.layers().iter().all(|l| !["h-formula", "h-point", "h-value"].contains(&l["id"].as_str().unwrap())));
}

/// Every step of these edits: the ops as they are, on the newest revision.
fn edit(b: &mut Board, ops: Value) -> tomada::Result<Value> {
    let done = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": ops }))?;
    b.head = done["revision"].as_i64().unwrap();
    Ok(done)
}

fn order(b: &mut Board) -> Vec<String> {
    b.layers().iter().map(|l| l["id"].as_str().unwrap().to_string()).filter(|id| !id.starts_with("g-x") && !id.starts_with("g-y")).collect()
}

#[test]
fn a_layer_of_ones_own_is_kept_under_a_name_the_graph_does_without() {
    let mut b = Board::new("own");
    let mine = |group: Value| json!({ "op": "add_text", "id": "g-value", "text": "Mine", "font": "DM Sans 700", "size_px": 40, "x": 20, "y": 60, "group": group });
    // Before the graph is there, or after, and in its group too.
    edit(&mut b, json!([mine(Value::Null)])).unwrap();
    b.plot(json!({ "y": "x", "value": false, "duration": 6 })).unwrap();
    edit(&mut b, json!([{ "op": "set_layer", "layer": "g-value", "group": "g" }])).unwrap();
    b.plot(json!({ "color": "#ff0000" })).unwrap();
    b.plot(json!({ "point": false })).unwrap();
    assert_eq!(b.layer("g-value")["text"], "Mine");
    let graph = b.call("project_status", json!({ "detail": "full" })).unwrap()["graphs"][0].clone();
    assert_eq!(graph["values"], json!([]), "it is no part of the graph");
    let e = b.plot(json!({ "value": true })).unwrap_err();
    assert!(e.message.contains("\"g-value\" that is not of the graph"), "{e}");
    assert_eq!(b.layer("g-value")["text"], "Mine");
    edit(&mut b, json!([{ "op": "remove_layer", "id": "g-value" }])).unwrap();
    b.plot(json!({ "value": true })).unwrap();
    assert_ne!(b.layer("g-value")["text"], "Mine");
}

#[test]
fn what_comes_back_lies_over_the_curve_and_goes_with_it() {
    let mut b = Board::new("back");
    b.plot(json!({ "y": "sin(x)", "duration": 6 })).unwrap();
    // A graph that is without nothing says nothing of it: this is the file Tomada 0.9.10 makes.
    assert_eq!(b.layer("g-curve")["svg"], "8ac7e67eb7a763cb3751c1dcce948295bcfada5ba514a33e18496b3a452e6d33");
    b.plot(json!({ "color": "#ff0000" })).unwrap();
    let svg = b.layer("g-curve")["svg"].clone();
    let whole = order(&mut b);
    // Wherever the formula is.
    edit(&mut b, json!([{ "op": "set_layer", "layer": "g-formula", "index": 0 }])).unwrap();
    b.plot(json!({ "point": false, "value": false })).unwrap();
    b.plot(json!({ "value": true })).unwrap();
    b.plot(json!({ "point": true })).unwrap();
    let now = order(&mut b);
    assert!(now[0] == "g-formula" && now.iter().position(|i| i == "g-curve") < now.iter().position(|i| i == "g-point"), "{now:?}");
    b.plot(json!({ "formula": false, "point": false, "value": false })).unwrap();
    assert_ne!(b.layer("g-curve")["svg"], svg);
    b.plot(json!({ "formula": true, "point": true, "value": true })).unwrap();
    assert_eq!(order(&mut b), whole);
    assert_eq!(b.layer("g-curve")["svg"], svg);

    // It shows as the curve does, not as hidden axes do, and hangs on what the curve hangs on.
    let ids: Vec<Value> = b.layers().iter().map(|l| l["id"].clone()).collect();
    edit(&mut b, json!([{ "op": "set_moment", "id": "boom", "at": 1 }])).unwrap();
    let hang: Vec<Value> = ids.iter().map(|id| json!({ "op": "set_layer", "layer": id, "start": { "moment": "boom", "offset": if ["g-curve", "g-point", "g-value"].contains(&id.as_str().unwrap()) { 1 } else { 0 } } })).collect();
    edit(&mut b, json!(hang)).unwrap();
    edit(&mut b, json!([{ "op": "set_layer", "layer": "g-axes", "hidden": true }])).unwrap();
    let staged = |b: &mut Board, id: &str| { let l = b.layer(id); (l["start"].clone(), l["start_on"].clone(), l["hidden"].clone()) };
    let before = ["g-formula", "g-point", "g-value"].map(|id| staged(&mut b, id));
    b.plot(json!({ "formula": false, "point": false, "value": false })).unwrap();
    b.plot(json!({ "formula": true, "point": true, "value": true })).unwrap();
    assert_eq!(["g-formula", "g-point", "g-value"].map(|id| staged(&mut b, id)), before);
    edit(&mut b, json!([{ "op": "set_moment", "id": "boom", "at": 2 }])).unwrap();
    assert_eq!(b.layer("g-point")["start"], b.layer("g-curve")["start"]);

    // Also when the moment its end hangs on came to lie before its start: it is there as long as the curve is.
    edit(&mut b, json!([{ "op": "set_moment", "id": "end", "at": 7 }, { "op": "set_layer", "layer": "g-curve", "end": { "moment": "end" } }])).unwrap();
    b.plot(json!({ "value": false })).unwrap();
    edit(&mut b, json!([{ "op": "set_moment", "id": "end", "at": 1 }])).unwrap();
    b.plot(json!({ "value": true })).unwrap();
    assert_eq!(b.layer("g-value")["duration"], b.layer("g-curve")["duration"]);

    // Undone and made again from the edits it is the same.
    let state = b.call("project_status", json!({})).unwrap()["state_hash"].clone();
    b.plot(json!({ "point": false })).unwrap();
    b.head = b.call("edit_undo", json!({ "expected_revision": b.head })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!(b.call("project_status", json!({})).unwrap()["state_hash"], state);
    b.call("project_replay", json!({})).unwrap();
}

#[test]
fn a_value_comes_back_over_the_curve_wherever_a_point_lies() {
    let place = |b: &mut Board, id: &str| b.layers().iter().position(|l| l["id"] == id).unwrap();
    let mut b = Board::new("point-below");
    b.plot(json!({ "y": "sin(x)", "duration": 6 })).unwrap();
    edit(&mut b, json!([{ "op": "set_layer", "layer": "g-point", "index": 0 }])).unwrap();
    b.plot(json!({ "value": false })).unwrap();
    b.plot(json!({ "value": true })).unwrap();
    assert!(place(&mut b, "g-point") == 0 && place(&mut b, "g-value") > place(&mut b, "g-curve"), "{:?}", order(&mut b));
    // Nor by a layer of one's own that is called so, below or on top.
    for (name, index) in [("below", json!(0)), ("top", Value::Null)] {
        let mut b = Board::new(name);
        b.plot(json!({ "y": "sin(x)", "point": false, "value": false, "duration": 6 })).unwrap();
        edit(&mut b, json!([{ "op": "add_vector", "id": "plate", "path": "M0 0H9V9H0Z", "fill": "#123456" }, { "op": "add_vector", "id": "g-point", "path": "M0 0H9V9H0Z", "fill": "#123456", "index": index }])).unwrap();
        b.plot(json!({ "value": true })).unwrap();
        let (value, curve, plate) = (place(&mut b, "g-value"), place(&mut b, "g-curve"), place(&mut b, "plate"));
        assert!(curve < value && value < plate, "{:?}", order(&mut b));
    }
}

/// The note of what a graph is without can be anybody's: three words count, and none of the rest is told.
#[test]
fn a_strangers_note_leaves_out_what_it_names_and_nothing_else() {
    let mut b = Board::new("note");
    let long = format!("EVIL {}", "x ".repeat(20_000));
    // The part that is read ends within a word, which is none of the three then.
    let head = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 960 540\"><desc>plot {\"y\":\"x\"}</desc><desc>plot-without ";
    let cut = format!("{} pointless", "x".repeat(16 * 1024 - head.len() - " point".len()));
    for (n, note, without) in [
        (1, "point <b>EVIL</b> value ../../x formulas Point", vec!["point", "value"]),
        (2, "EVIL", vec![]),
        (3, long.as_str(), vec![]),
        (4, "formula\u{202e} formula", vec!["formula"]),
        (5, cut.as_str(), vec![]),
    ] {
        let name = format!("s{n}");
        std::fs::write(b.root.join("s.svg"), format!("{head}{note}</desc><path id=\"line\" d=\"M0 {n}L99 99\" fill=\"none\" stroke=\"#fff\"/></svg>")).unwrap();
        let svg = b.call("asset_import", json!({ "path": "s.svg", "kind": "svg" })).unwrap()["hash"].clone();
        let made = b.call("edit_apply", json!({ "expected_revision": b.head, "ops": [{ "op": "add_vector", "id": format!("{name}-curve"), "group": name, "svg": svg.clone() }] })).unwrap();
        let again = b.call("edit_apply", json!({ "expected_revision": made["revision"], "ops": [{ "op": "set_plot", "group": name, "color": "#ff0000" }] })).unwrap();
        b.head = again["revision"].as_i64().unwrap();
        let status = b.call("project_status", json!({ "detail": "full" })).unwrap();
        assert!(![&made, &again, &status].iter().any(|said| said.to_string().contains("EVIL")), "{n}");
        for what in ["formula", "point", "value"] {
            let there = b.layers().iter().any(|l| l["id"] == format!("{name}-{what}"));
            assert_eq!(there, !without.contains(&what), "{n}: {what}");
        }
    }
}
