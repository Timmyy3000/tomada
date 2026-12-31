//! Layers and groups that lie in a 3D scene, from an agent's edit to the picture. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const W: usize = 192;
const H: usize = 108;
/// Pixels of the canvas that are 1 in the scenes.
const UNIT: f64 = 20.0;

struct Studio {
    ws: Workspace,
    root: PathBuf,
    head: i64,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Studio {
    /// A black film with an empty 3D scene `room`, whose camera stands at `eye`, looks at the origin and sees 40 degrees.
    fn new(name: &str, eye: [f64; 3]) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-lying-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut s = Studio { ws: Workspace::new(&root).unwrap(), root, head: 0 };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 10 })).unwrap();
        s.edit(json!([
            room(eye, json!({ "shape": "ball", "size": [0.01, 0.01, 0.01], "at": [0, -50, -50] })),
            { "op": "set_layer", "layer": "room", "start": 0, "duration": 2 }
        ]));
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!("film.toma");
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}")))
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}: {ops}"));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn refused(&mut self, ops: Value) -> String {
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_err();
        assert!(e.code == Code::InvalidOp, "{e}");
        e.message
    }

    /// Frame `k`: its hash and its pixels.
    fn frame(&mut self, k: i64) -> (String, Vec<u8>) {
        let done = self.call("render_png", json!({ "frame": k, "output": "out.png", "overwrite": true })).unwrap();
        let out = Command::new("ffmpeg").current_dir(&self.root).args(["-v", "error", "-i", "out.png", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output().expect("run ffmpeg");
        (done["pixels_sha256"].as_str().unwrap().to_string(), out.stdout)
    }

    /// The middle of one colour in frame `k`, and how many pixels of it there are.
    fn spot(&mut self, k: i64, channel: usize) -> Option<(f64, f64, f64)> {
        let (_, px) = self.frame(k);
        let of = |i: usize| f64::from(px[i * 3 + channel].saturating_sub(px[i * 3 + (channel + 1) % 3])) / 255.0;
        let sum = (0..W * H).map(of).sum::<f64>();
        let mean = |place: &dyn Fn(usize) -> usize| (0..W * H).map(|i| of(i) * (place(i) as f64 + 0.5)).sum::<f64>() / sum;
        (sum > 1.0).then(|| (mean(&|i| i % W), mean(&|i| i / W), sum))
    }
}

/// The scene, with this one thing in it.
fn room(eye: V, part: Value) -> Value {
    json!({ "op": "set_scene", "layer": "room", "scene": { "camera": { "eye": eye, "at": [0, 0, 0], "fov": 40 }, "ground": { "kind": "none" }, "parts": { "one": part } } })
}

type V = [f64; 3];

/// Where a camera at `eye` that looks at the origin sees a point, worked out here by itself.
fn seen(eye: V, p: V) -> (f64, f64) {
    let unit = |v: V| { let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt(); [v[0] / l, v[1] / l, v[2] / l] };
    let cross = |a: V, b: V| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: V, b: V| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let ahead = unit([-eye[0], -eye[1], -eye[2]]);
    let right = unit(cross(ahead, [0.0, 1.0, 0.0]));
    let up = cross(right, ahead);
    let way = [p[0] - eye[0], p[1] - eye[1], p[2] - eye[2]];
    let one = H as f64 / 2.0 / 20f64.to_radians().tan() / dot(way, ahead);
    (W as f64 / 2.0 + one * dot(way, right), H as f64 / 2.0 - one * dot(way, up))
}

/// Middle and size of what four corners show, a corner after the other.
fn quad(c: [(f64, f64); 4]) -> (f64, f64, f64) {
    let (mut a, mut x, mut y) = (0.0, 0.0, 0.0);
    for i in 0..4 {
        let (p, q) = (c[i], c[(i + 1) % 4]);
        let part = p.0 * q.1 - q.0 * p.1;
        (a, x, y) = (a + part / 2.0, x + (p.0 + q.0) * part / 6.0, y + (p.1 + q.1) * part / 6.0);
    }
    (x / a, y / a, a.abs())
}

/// Of a square of the floor, so large each way, with its middle at `x`, `z`.
fn on_floor(eye: V, (x, z): (f64, f64), wide: f64) -> (f64, f64, f64) {
    let h = wide / 2.0;
    quad([(x - h, z - h), (x + h, z - h), (x + h, z + h), (x - h, z + h)].map(|(x, z)| seen(eye, [x, 0.0, z])))
}

fn near(a: Option<(f64, f64, f64)>, b: (f64, f64, f64)) {
    let a = a.expect("it is to be seen");
    assert!((a.0 - b.0).abs() < 0.25 && (a.1 - b.1).abs() < 0.25 && (a.2 - b.2).abs() < 0.04 * b.2 + 1.5, "{a:?} is not {b:?}");
}

/// A square of so many pixels, wherever it rests.
fn square(id: &str, side: f64, color: &str) -> Value {
    json!({ "op": "add_vector", "id": id, "path": format!("M0 0H{side}V{side}H0Z"), "fill": color, "x": 10, "y": 10, "start": 0, "duration": 2 })
}

fn lay(id: &str, at: V, turn: V) -> Value {
    json!({ "op": "set_layer", "layer": id, "follow": { "scene": "room", "at": at, "unit": UNIT, "turn": turn } })
}

const FLAT: V = [-90.0, 0.0, 0.0];
const EYE: V = [3.0, 4.0, 8.0];

#[test]
fn a_layer_lies_in_the_scene_and_the_camera_sees_it_there() {
    let mut s = Studio::new("lies", EYE);
    s.edit(json!([square("a", 40.0, "#ff0000")]));
    let done = s.edit(json!([lay("a", [1.0, 0.0, 0.5], FLAT)]));
    assert!(done["notes"].to_string().contains("OVER the scene"), "{}", done["notes"]);
    near(s.spot(3, 0), on_floor(EYE, (1.0, 0.5), 2.0));
    // Where it is told to be is where it is.
    let told = s.call("layer_inspect", json!({ "layer": "a", "frame": 3 })).unwrap();
    let corners = [(0.0, -0.5), (2.0, -0.5), (2.0, 1.5), (0.0, 1.5)].map(|(x, z)| seen(EYE, [x, 0.0, z]));
    let left = corners.iter().map(|c| c.0).fold(f64::MAX, f64::min);
    assert!((told["outline_bounds"]["x0"].as_f64().unwrap() - left).abs() < 0.01, "{told}");
    let at = seen(EYE, [1.0, 0.0, 0.5]);
    assert!((told["pose"]["anchor"][0].as_f64().unwrap() - at.0).abs() < 0.01 && (told["ink_bounds"]["x0"].as_f64().unwrap() - left).abs() < 1.6, "{told}");
    // Another camera is another picture, and it is right there too.
    let before = s.frame(3).0;
    s.edit(json!([room([-6.0, 3.0, 5.0], json!({ "shape": "ball", "size": [0.01, 0.01, 0.01], "at": [0, -50, -50] }))]));
    assert_ne!(s.frame(3).0, before);
    near(s.spot(3, 0), on_floor([-6.0, 3.0, 5.0], (1.0, 0.5), 2.0));
}

#[test]
fn it_lies_as_a_part_of_the_scene_with_the_same_turn_does() {
    let turn = [-50.0, 35.0, 20.0];
    let mut s = Studio::new("part", EYE);
    s.edit(json!([room(EYE, json!({ "shape": "box", "size": [2.0, 1.0, 0.001], "at": [0.5, 0.2, 0.0], "turn": turn, "color": "#ff0000" }))]));
    let part = s.spot(3, 0).expect("the part shows");
    s.edit(json!([
        { "op": "set_layer", "layer": "room", "hidden": true },
        { "op": "add_vector", "id": "a", "path": "M0 0H40V20H0Z", "fill": "#ff0000", "x": 10, "y": 10, "start": 0, "duration": 2 },
        // A box has the middle of its lower side at its place.
        { "op": "set_layer", "layer": "a", "anchor": { "x": 0.5, "y": 1.0 } },
        lay("a", [0.5, 0.2, 0.0], turn)
    ]));
    let layer = s.spot(3, 0).expect("the layer shows, though its scene is hidden");
    assert!((part.0 - layer.0).abs() < 0.4 && (part.1 - layer.1).abs() < 0.4, "{part:?} {layer:?}");
}

/// Red on the left half and blue on the right, 40 pixels wide.
fn two() -> Value {
    json!([
        { "op": "add_vector", "id": "red", "path": "M0 0H20V40H0Z", "fill": "#ff0000", "x": 76, "y": 34, "start": 0, "duration": 2 },
        { "op": "add_vector", "id": "blue", "path": "M0 0H20V40H0Z", "fill": "#0000ff", "x": 96, "y": 34, "start": 0, "duration": 2 },
        { "op": "group_range", "group": "card", "layers": ["red", "blue"] }
    ])
}

fn lay_group(turn: V) -> Value {
    json!([{ "op": "set_group", "group": "card", "follow": { "scene": "room", "at": [0, 0, 0], "unit": UNIT, "turn": turn } }])
}

#[test]
fn from_behind_it_is_mirrored_and_from_its_edge_it_is_nothing() {
    let mut s = Studio::new("behind", [0.0, 0.0, 8.0]);
    s.edit(two());
    s.edit(lay_group([0.0, 0.0, 0.0]));
    let (red, blue) = (s.spot(3, 0).unwrap(), s.spot(3, 2).unwrap());
    assert!(red.0 < 96.0 && blue.0 > 96.0 && (red.2 - blue.2).abs() < 2.0, "{red:?} {blue:?}");
    s.edit(lay_group([0.0, 180.0, 0.0]));
    let behind = (s.spot(3, 0).unwrap(), s.spot(3, 2).unwrap());
    assert!((behind.0 .0 - blue.0).abs() < 0.1 && (behind.1 .0 - red.0).abs() < 0.1, "{behind:?}");
    s.edit(lay_group([0.0, 90.0, 0.0]));
    assert!(s.spot(3, 0).is_none() && s.spot(3, 2).is_none(), "from its edge");
}

#[test]
fn what_reaches_past_the_camera_ends_there() {
    // Low over a floor that goes on far behind the camera.
    let eye = [0.0, 1.0, 6.0];
    let mut s = Studio::new("past", eye);
    s.edit(json!([square("a", 800.0, "#ff0000"), lay("a", [0.0, 0.0, 0.0], FLAT)]));
    let (_, px) = s.frame(3);
    let red = |x: usize, y: usize| px[(y * W + x) * 3];
    // The far edge is 20 behind the origin, and all under it is floor down to the edge of the picture.
    let far = seen(eye, [0.0, 0.0, -20.0]).1;
    for y in 0..H {
        let there = red(W / 2, y);
        assert!(if (y as f64) < far - 1.0 { there == 0 } else { (y as f64) < far + 1.0 || there == 255 }, "row {y} has {there}, and the far edge is at {far}");
    }
    // All of it behind the camera: nothing, and no error.
    s.edit(json!([lay("a", [0.0, 0.0, 60.0], FLAT)]));
    assert!(s.spot(3, 0).is_none());
}

#[test]
fn a_group_is_one_sheet_with_its_own_keys_and_effects_on_it() {
    let mut s = Studio::new("group", EYE);
    s.edit(two());
    s.edit(lay_group(FLAT));
    let half = |x: f64| quad([(x, -1.0), (x + 1.0, -1.0), (x + 1.0, 1.0), (x, 1.0)].map(|(x, z)| seen(EYE, [x, 0.0, z])));
    near(s.spot(3, 0), half(-1.0));
    near(s.spot(3, 2), half(0.0));
    // Its keys move it on the floor: 20 pixels of it are 1 there.
    s.edit(json!([{ "op": "set_group", "group": "card", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": 20, "y": 0 } }] }] }]));
    near(s.spot(3, 0), half(0.0));
    // And one in it goes on the sheet.
    s.edit(json!([{ "op": "set_keyframes", "layer": "red", "property": "position", "keys": [{ "at": 0, "value": { "x": 56, "y": 34 } }] }]));
    near(s.spot(3, 0), half(-1.0));
    // A blur of the whole keeps its middle, and is of no harm to the rest.
    s.edit(json!([{ "op": "add_effect", "group": "card", "effect": "blur", "radius": 6 }]));
    let soft = s.spot(3, 2).unwrap();
    assert!((soft.0 - half(1.0).0).abs() < 1.5, "{soft:?}");
}

#[test]
fn a_moving_camera_blurs_what_lies_there_when_its_shutter_is_open() {
    let mut s = Studio::new("shutter", EYE);
    s.edit(json!([
        square("a", 40.0, "#ff0000"),
        lay("a", [0.0, 0.0, 0.0], FLAT),
        { "op": "set_keyframes", "layer": "room", "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [-6, 4, 8] }, { "at": 1, "value": [6, 4, 8], "ease": "linear" }] }
    ]));
    let sharp = s.spot(5, 0).unwrap();
    s.edit(json!([{ "op": "set_shutter", "layer": "a", "shutter": 360 }]));
    let (_, px) = s.frame(5);
    let soft = s.spot(5, 0).unwrap();
    assert!((sharp.0 - soft.0).abs() < 0.3 && (sharp.2 - soft.2).abs() < 0.03 * sharp.2, "{sharp:?} {soft:?}");
    let between = (0..W * H).filter(|i| (20..235).contains(&px[i * 3])).count();
    assert!(between > 60, "{between} pixels are between");
}

#[test]
fn a_turn_that_is_none_is_refused_or_a_plain_error() {
    let mut s = Studio::new("refused", EYE);
    s.edit(json!([square("a", 40.0, "#ff0000")]));
    let said = s.refused(json!([lay("a", [0.0; 3], [40_000.0, 0.0, 0.0])]));
    assert!(said.contains("turn is [x, y, z] in degrees"), "{said}");
    // Out of the size it shows at, as for a sign.
    s.edit(json!([{ "op": "set_layer", "layer": "a", "follow": { "scene": "room", "at": [0, 0, 0], "turn": FLAT } }]));
    let conn = tomada::store::open(&s.root.join("film.toma")).unwrap();
    let stored = serde_json::to_string(&tomada::store::replay(&conn, None).unwrap().1).unwrap();
    assert!(stored.contains("\"unit\":") && stored.contains("\"turn\":[-90"), "{stored}");
    // Undone, it is where it was.
    s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    near(s.spot(3, 0), (30.0, 30.0, 1600.0));
}
