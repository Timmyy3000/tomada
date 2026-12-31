//! Keys on the colour of a text and on the fill and the stroke of a drawing. Needs a graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const P: &str = "film.toma";
const W: usize = 200;

/// A red card with a blue outline, a green dot in a group of its own, and a bar painted with a gradient.
const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><defs><linearGradient id="g"><stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#000000"/></linearGradient></defs><path id="card" d="M10 10H90V50H10Z" fill="#ff0000" stroke="#0000ff" stroke-width="8"/><g id="dots"><path id="dot" d="M120 10H160V50H120Z" fill="#00ff00"/></g><path id="bar" d="M10 70H190V90H10Z" fill="url(#g)"/></svg>"##;

struct Stage {
    ws: Workspace,
    root: PathBuf,
    head: i64,
    font: Value,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Stage {
    fn new(name: &str) -> Stage {
        let dir = std::env::temp_dir().join(format!("tomada-colour-keys-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        std::fs::write(root.join("d.svg"), DRAWING).unwrap();
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/Inter-Bold.otf"), root.join("f.otf")).unwrap();
        let mut s = Stage { ws: Workspace::new(&root).unwrap(), root, head: 0, font: Value::Null };
        s.call("project_create", json!({ "width": W, "height": 100, "frame_rate": 10 })).unwrap();
        s.font = s.call("asset_import", json!({ "path": "f.otf", "kind": "font" })).unwrap()["hash"].clone();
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
        assert_eq!(e.code, Code::InvalidOp, "{e}");
        assert!(e.message.contains(needle), "{}", e.message);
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

    /// A line so large that 100, 50 is inside its one letter.
    fn text(&mut self, more: Value) {
        let mut op = json!({ "op": "add_text", "id": "t", "text": "I", "font": self.font, "size_px": 400, "x": 100, "y": 195, "align": "center", "color": "#ff0000", "start": 1, "duration": 4 });
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.edit(json!([op]));
    }

    fn drawing(&mut self) {
        let svg = self.call("asset_import", json!({ "path": "d.svg", "kind": "svg" })).unwrap()["hash"].clone();
        self.edit(json!([{ "op": "add_vector", "id": "d", "svg": svg, "start": 0, "duration": 5 }]));
    }
}

fn at(pixels: &[u8], x: usize, y: usize) -> [i32; 3] {
    let p = &pixels[3 * (y * W + x)..];
    [p[0] as i32, p[1] as i32, p[2] as i32]
}

fn near(got: [i32; 3], want: [i32; 3], what: &str) {
    assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 1), "{what}: {got:?}, not {want:?}");
}

/// What the way through OKLab gives, worked out here with the powers the engine does without.
fn between(a: [i32; 3], b: [i32; 3], w: f64) -> [i32; 3] {
    let lab = |c: [i32; 3]| {
        let [r, g, b] = c.map(|v| { let v = v as f64 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } });
        let (l, m, s) = ((0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt(), (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt(), (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt());
        [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s, 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s]
    };
    let (p, q) = (lab(a), lab(b));
    let [l, a, b] = [0, 1, 2].map(|i| p[i] + (q[i] - p[i]) * w);
    let (x, y, z) = ((l + 0.3963377774 * a + 0.2158037573 * b).powi(3), (l - 0.1055613458 * a - 0.0638541728 * b).powi(3), (l - 0.0894841775 * a - 1.2914855480 * b).powi(3));
    [4.0767416621 * x - 3.3077115913 * y + 0.2309699292 * z, -1.2684380046 * x + 2.6097574011 * y - 0.3413193965 * z, -0.0041960863 * x - 0.7034186147 * y + 1.7076147010 * z].map(|v| {
        let v = v.clamp(0.0, 1.0);
        ((if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as i32
    })
}

const RED: [i32; 3] = [255, 0, 0];
const BLUE: [i32; 3] = [0, 0, 255];
const GREEN: [i32; 3] = [0, 255, 0];
const YELLOW: [i32; 3] = [255, 255, 0];

#[test]
fn a_text_goes_from_one_colour_to_another() {
    let mut s = Stage::new("text");
    s.text(json!({}));
    let plain = s.frame(20);
    near(at(&plain, 100, 50), RED, "as it was given");
    s.edit(json!([{ "op": "set_keyframes", "layer": "t", "property": "color", "keys": [{ "at": 0, "value": "#ff0000" }, { "at": 1, "value": "#0000ff" }, { "at": 2, "value": "#00FF00", "ease": "smooth" }, { "at": 3, "value": "#ff0000", "ease": "hold" }] }]));
    for (k, want) in [(10, RED), (13, between(RED, BLUE, 0.3)), (15, between(RED, BLUE, 0.5)), (20, BLUE), (23, between(BLUE, GREEN, 0.216)), (30, GREEN), (39, GREEN), (40, RED), (49, RED)] {
        near(at(&s.frame(k), 100, 50), want, &format!("frame {k}"));
    }
    assert!(s.frame(10) == plain, "on a key of its own colour it is the text as given, to the bit");
    // Where it lies has nothing to do with it: the letters are the same, in another colour.
    let (red, mixed) = (s.frame(10), s.frame(15));
    assert!((0..W * 100).all(|i| (red[3 * i] == 0) == (mixed[3 * i] == 0 && mixed[3 * i + 2] == 0)));

    // One key changed, and all of it taken back.
    s.edit(json!([{ "op": "set_keyframe", "layer": "t", "property": "color", "at": 1, "value": "#ffff00" }]));
    near(at(&s.frame(20), 100, 50), YELLOW, "a key of another colour");
    s.step("edit_undo");
    near(at(&s.frame(20), 100, 50), BLUE, "undone");
    s.edit(json!([{ "op": "clear_keyframes", "layer": "t", "property": "color" }]));
    assert!(s.frame(20) == plain);
}

#[test]
fn colour_goes_with_every_other_way_a_text_moves() {
    let keys = json!({ "op": "set_keyframes", "layer": "t", "property": "color", "keys": [{ "at": 0, "value": "#ff0000" }, { "at": 1, "value": "#0000ff" }] });
    let half = between(RED, BLUE, 0.5);
    for (name, text, more) in [
        ("motion", json!({ "motion": { "tracking": { "base": 1 } } }), json!([])),
        ("words", json!({ "word_times": [0] }), json!([])),
        ("moved", json!({}), json!([{ "op": "set_keyframes", "layer": "t", "property": "position", "keys": [{ "at": 0, "value": { "x": 90, "y": 195 } }, { "at": 1, "value": { "x": 110, "y": 195 } }] }])),
        ("effect", json!({}), json!([{ "op": "set_layer", "layer": "t", "blend": "add" }])),
        ("group", json!({ "group": "g" }), json!([{ "op": "set_group", "group": "g", "keyframes": [{ "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": 2, "value": 1.1 }] }] }])),
    ] {
        let mut s = Stage::new(name);
        s.text(text);
        s.edit(json!([keys]));
        if more != json!([]) {
            s.edit(more);
        }
        near(at(&s.frame(15), 100, 50), half, name);
        near(at(&s.frame(20), 100, 50), BLUE, name);
    }
    // It fades with its opacity, over black.
    let mut s = Stage::new("fade");
    s.text(json!({}));
    s.edit(json!([keys, { "op": "set_keyframes", "layer": "t", "property": "opacity", "keys": [{ "at": 0, "value": 0.5 }] }]));
    near(at(&s.frame(20), 100, 50), [0, 0, 128], "half of blue");
}

#[test]
fn a_drawing_changes_its_fill_and_its_stroke() {
    let mut s = Stage::new("drawing");
    s.drawing();
    let plain = s.frame(0);
    near(at(&plain, 50, 30), RED, "the card");
    let keys = |property: &str, part: Value, to: &str| json!({ "op": "set_keyframes", "layer": "d", "part": part, "property": property, "keys": [{ "at": 0, "value": "#ff0000" }, { "at": 1, "value": to }] });
    s.edit(json!([keys("fill", Value::Null, "#0000ff")]));
    let mid = s.frame(5);
    for (x, y) in [(50, 30), (140, 30), (15, 80), (180, 80)] {
        near(at(&mid, x, y), between(RED, BLUE, 0.5), "all that is filled, the gradient too");
    }
    near(at(&mid, 50, 10), BLUE, "its outline keeps its own");
    // The part nearest to a path is the one it follows.
    s.edit(json!([keys("fill", json!("dots"), "#00ff00"), keys("stroke", json!("card"), "#ffff00")]));
    let end = s.frame(10);
    near(at(&end, 140, 30), GREEN, "the dot, of its group");
    near(at(&end, 50, 30), BLUE, "the card, of the whole");
    near(at(&end, 50, 10), YELLOW, "the outline of the card");
    s.edit(json!([keys("fill", json!("dot"), "#ffff00")]));
    near(at(&s.frame(10), 140, 30), YELLOW, "the dot itself, inside its group");

    // It opens again as it was, and undone it is what it was.
    let (state, end) = (s.state(), s.frame(10));
    s.ws = Workspace::new(&s.root).unwrap();
    assert_eq!(s.state(), state);
    assert!(s.frame(10) == end);
    for _ in 0..3 {
        s.step("edit_undo");
    }
    assert!(s.frame(0) == plain && s.frame(10) == plain);
}

#[test]
fn colour_keys_follow_moments_and_cuts() {
    let mut s = Stage::new("moments");
    s.text(json!({}));
    s.edit(json!([{ "op": "set_moment", "id": "hit", "at": 2 }, { "op": "set_keyframes", "layer": "t", "property": "color", "keys": [{ "at": 0, "value": "#ff0000" }, { "at": { "moment": "hit" }, "value": "#0000ff", "ease": "hold" }] }]));
    near(at(&s.frame(19), 100, 50), RED, "before");
    near(at(&s.frame(20), 100, 50), BLUE, "on the moment");
    s.edit(json!([{ "op": "set_moment", "id": "hit", "at": 3 }]));
    near(at(&s.frame(20), 100, 50), RED, "the moment is later");
    near(at(&s.frame(30), 100, 50), BLUE, "and the colour with it");

    // Half a second cut out of the middle of the way: what is left is what it was there. The way from blue
    // to a strong green goes through colours no screen shows, and `back` goes past its key.
    for (name, from, to, ease) in [("cut", "#ff0000", "#0000ff", "linear"), ("strong", "#0000ff", "#80ff00", "linear"), ("back", "#ff2000", "#00f0ff", "back")] {
        let mut s = Stage::new(name);
        s.text(json!({}));
        s.edit(json!([{ "op": "set_keyframes", "layer": "t", "property": "color", "keys": [{ "at": 0, "value": from }, { "at": 2, "value": to, "ease": ease }] }]));
        for (a, b, cut) in [("3/2", "2", 15), ("6/5", "3/2", 12), ("27/10", "14/5", 27)] {
            let long: Vec<_> = (10..35).map(|k| at(&s.frame(k), 100, 50)).collect();
            s.edit(json!([{ "op": "take_out", "clips": [], "stretches": [[a, b]] }]));
            let gone = match a { "3/2" => 5, "6/5" => 3, _ => 1 };
            for k in 10..30 {
                let got = at(&s.frame(k), 100, 50);
                let want = long[if (k as usize) < cut { k as usize - 10 } else { k as usize - 10 + gone }];
                assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 2), "{name}, {a} to {b}, frame {k}: {got:?}, not {want:?}");
            }
            s.step("edit_undo");
        }
    }
}

#[test]
fn what_has_no_such_colour_is_refused_in_words() {
    let mut s = Stage::new("refused");
    s.text(json!({}));
    s.drawing();
    let keys = |layer: &str, property: &str, value: Value| json!({ "op": "set_keyframes", "layer": layer, "property": property, "keys": [{ "at": 0, "value": value }] });
    s.refused(keys("t", "fill", json!("#ff0000")), "its colour is property color");
    s.refused(keys("d", "color", json!("#ff0000")), "property fill and property stroke");
    s.refused(keys("t", "color", json!(1)), "a color key is a colour, #rrggbb");
    s.refused(keys("t", "color", json!("red")), "a color key is a colour, #rrggbb");
    let part = |part: &str, property: &str| json!({ "op": "set_keyframes", "layer": "d", "part": part, "property": property, "keys": [{ "at": 0, "value": "#ff0000" }] });
    s.refused(part("dot", "stroke"), "part \"dot\" of layer \"d\" has no stroke for keys of property stroke to colour: it has a fill");
    s.refused(part("dot", "color"), "a part has no color");
    s.edit(json!([part("dot", "fill")]));
    s.refused(json!({ "op": "update_path", "layer": "d", "path": "dot", "fill": "none" }), "has no fill for keys");
    s.edit(json!([{ "op": "set_layer", "layer": "t", "group": "g" }]));
    s.refused(json!({ "op": "set_group", "group": "g", "keyframes": [{ "property": "color", "keys": [{ "at": 0, "value": "#ff0000" }] }] }), "a group's keyframes set position, scale, rotation and opacity");
}

#[test]
fn a_colour_given_under_its_keys_is_told() {
    let mut s = Stage::new("told");
    s.text(json!({}));
    s.drawing();
    let keys = |layer: &str, property: &str| json!({ "op": "set_keyframes", "layer": layer, "property": property, "keys": [{ "at": 0, "value": "#ff0000" }] });
    let text = |color: &str| json!([{ "op": "update_text", "layer": "t", "color": color }]);
    let path = |color: &str| json!([{ "op": "update_path", "layer": "d", "path": "dot", "fill": color }]);
    for edit in [text("#00ff00"), path("#00ff00")] {
        assert!(!s.edit(edit).to_string().contains("not seen"));
    }
    s.edit(json!([keys("t", "color"), keys("d", "fill")]));
    for (edit, what) in [(text("#0000ff"), "keys of property color"), (path("#0000ff"), "keys of property fill")] {
        let said = s.edit(edit).to_string();
        assert!(said.contains(what), "{said}");
    }
}

#[test]
fn undone_and_done_again_it_is_the_same() {
    let mut s = Stage::new("again");
    s.text(json!({}));
    s.drawing();
    s.edit(json!([{ "op": "set_keyframes", "layer": "t", "property": "color", "keys": [{ "at": 0, "value": "#ff0000" }, { "at": 1, "value": "#0000ff" }] }, { "op": "set_keyframes", "layer": "d", "part": "dot", "property": "fill", "keys": [{ "at": 0, "value": "#ff0000" }, { "at": 2, "value": "#ffff00" }] }]));
    let (state, frame) = (s.state(), s.frame(15));
    s.step("edit_undo");
    assert!(s.state() != state && s.frame(15) != frame);
    s.step("edit_redo");
    assert_eq!(s.state()["layers"], state["layers"]);
    assert!(s.frame(15) == frame);
}
