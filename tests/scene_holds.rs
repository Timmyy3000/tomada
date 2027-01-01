//! Layers that hold on to a point of a 3D scene, from an agent's edit to the picture. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const W: usize = 192;
const H: usize = 108;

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
    /// A black film with an empty 3D scene `room`, whose camera goes from 10 away to 5 away in a second
    /// and looks at the origin all the time, 30 degrees high.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-holds-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let mut s = Studio { ws: Workspace::new(&root).unwrap(), root, head: 0 };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 10 })).unwrap();
        s.edit(json!([
            { "op": "set_scene", "layer": "room", "scene": { "camera": { "eye": [0, 0, 10], "at": [0, 0, 0], "fov": 30 }, "parts": { "far": { "shape": "ball", "size": [0.01, 0.01, 0.01], "at": [0, 0, -50] } } } },
            { "op": "set_layer", "layer": "room", "start": 0, "duration": 2 },
            way(10.0, 5.0)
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

    fn undo(&mut self) {
        self.head = self.call("edit_undo", json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    /// Frame `k`: its hash and its pixels.
    fn frame(&mut self, k: i64) -> (String, Vec<u8>) {
        let done = self.call("render_png", json!({ "frame": k, "output": "out.png", "overwrite": true })).unwrap();
        let out = Command::new("ffmpeg").current_dir(&self.root).args(["-v", "error", "-i", "out.png", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output().expect("run ffmpeg");
        (done["pixels_sha256"].as_str().unwrap().to_string(), out.stdout)
    }

    /// Where the red of frame `k` is: its middle and how much of it there is, in pixels.
    fn red(&mut self, k: i64) -> Option<(f64, f64, f64)> {
        let (_, px) = self.frame(k);
        let red = |i: usize| f64::from(px[i * 3].saturating_sub(px[i * 3 + 1])) / 255.0;
        let sum = (0..W * H).map(red).sum::<f64>();
        let mean = |of: &dyn Fn(usize) -> f64| (0..W * H).map(|i| red(i) * (of(i) + 0.5)).sum::<f64>() / sum;
        (sum > 1.0).then(|| (mean(&|i| (i % W) as f64), mean(&|i| (i / W) as f64), sum))
    }

    fn held(&mut self, layer: &str, k: i64) -> Value {
        self.call("layer_inspect", json!({ "layer": layer, "frame": k })).unwrap()["pose"]["held"].clone()
    }
}

/// The camera goes straight on, from so far away to so far away.
fn way(from: f64, to: f64) -> Value {
    json!({ "op": "set_keyframes", "layer": "room", "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [0, 0, from] }, { "at": 1, "value": [0, 0, to], "ease": "linear" }] })
}

/// A red square, 10 pixels wide, with its middle at 25, 25.
fn square(id: &str) -> Value {
    json!({ "op": "add_vector", "id": id, "path": "M0 0H10V10H0Z", "fill": "#ff0000", "x": 20, "y": 20, "start": 0, "duration": 2 })
}

fn hold(id: &str, at: [f64; 3]) -> Value {
    json!({ "op": "set_layer", "layer": id, "follow": { "scene": "room", "at": at } })
}

/// How many pixels are 1 so far away from a camera that sees 30 degrees.
fn one(away: f64) -> f64 {
    H as f64 / 2.0 / 15f64.to_radians().tan() / away
}

fn near(a: Option<(f64, f64, f64)>, b: (f64, f64, f64)) {
    let a = a.expect("it is to be seen");
    assert!((a.0 - b.0).abs() < 0.15 && (a.1 - b.1).abs() < 0.15 && (a.2 - b.2).abs() < 0.03 * b.2 + 1.0, "{a:?} is not {b:?}");
}

#[test]
fn a_layer_moves_and_grows_with_the_camera_and_comes_back() {
    let mut s = Studio::new("moves");
    s.edit(json!([square("a")]));
    let free = s.frame(5).0;
    let done = s.edit(json!([hold("a", [1.0, 0.5, 0.0])]));
    let said = done["notes"].to_string();
    assert!(said.contains("OVER the scene") && said.contains("x and y do not count"), "{said}");
    // It has its own size when it first shows, and the point is its middle in every frame.
    near(s.red(0), (96.0 + one(10.0), 54.0 - 0.5 * one(10.0), 100.0));
    near(s.red(5), (96.0 + one(7.5), 54.0 - 0.5 * one(7.5), 100.0 * (10f64 / 7.5).powi(2)));
    near(s.red(12), (96.0 + one(5.0), 54.0 - 0.5 * one(5.0), 400.0));
    let held = s.held("a", 12);
    assert!(held["scene"] == json!("room") && (held["at"][0].as_f64().unwrap() - 96.0 - one(5.0)).abs() < 1e-6 && (held["scale"].as_f64().unwrap() - 2.0).abs() < 1e-4, "{held}");

    // Only the camera changes, and no old picture is taken for the new one.
    let before = s.frame(5).0;
    s.edit(json!([way(10.0, 20.0)]));
    assert_ne!(s.frame(5).0, before);
    near(s.red(5), (96.0 + one(15.0), 54.0 - 0.5 * one(15.0), 100.0 * (10f64 / 15.0).powi(2)));
    // Told as such between the two revisions, though nothing of the scene itself is to be seen in either.
    s.undo();
    s.edit(json!([{ "op": "set_layer", "layer": "room", "hidden": true }]));
    s.edit(json!([way(10.0, 20.0)]));
    let compared = s.call("render_compare", json!({ "a": s.head - 1, "b": s.head, "start": "1/2", "end": "3/5" })).unwrap();
    assert_eq!((&compared["differing_frames"], &compared["unexpected_frames"]), (&json!([[5, 6]]), &json!([])), "{compared}");
    s.undo();
    s.undo();
    assert_eq!(s.frame(5).0, before);
    // Without its scene, or alone, it is where it is with it.
    let png = |s: &mut Studio, args: Value| s.call("render_png", args).unwrap();
    let hidden = png(&mut s, json!({ "frame": 5, "output": "w.png", "without": [{ "layer": "room" }] }));
    assert_eq!(hidden["pixels_sha256"], json!(before));
    let alone = png(&mut s, json!({ "frame": 5, "output": "o.png", "only": [{ "layer": "a" }] }));
    assert!((alone["region"]["x0"].as_f64().unwrap() - (96.0 + one(7.5) - 5.0 / 0.75)).abs() < 2.5, "{alone}");

    // Let go, it is where it was, to the bit.
    s.edit(json!([{ "op": "set_layer", "layer": "a", "follow": null }]));
    assert_eq!(s.frame(5).0, free);
    s.undo();
    assert_eq!(s.frame(5).0, before);
}

/// In the preview it is where an export has it: at rest, from frame to frame, and after a jump there and back.
#[test]
fn the_preview_has_it_where_an_export_has_it() {
    let mut s = Studio::new("preview");
    s.edit(json!([square("a"), hold("a", [1.0, 0.5, 0.0]), square("b"), { "op": "set_layer", "layer": "b", "group": "sign" }, { "op": "set_group", "group": "sign", "follow": { "scene": "room", "at": [-1, 0, 0] } }]));
    // As the live engine opens it: one of its own, without a cache.
    let mut ws = Workspace::without_cache(&s.root).unwrap();
    let film = ws.live_film("film.toma", None).unwrap();
    ws.live_prepare(&film, || false);
    for k in [0, 1, 2, 3, 12, 5, 0] {
        let live = ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        let still = s.ws.render_frame_pixels_clean("film.toma", None, k).unwrap().1;
        let off = live.chunks(4).flat_map(|p| &p[..3]).zip(&still).map(|(a, b)| a.abs_diff(*b));
        assert_eq!((live.len() / 4 * 3, off.clone().max(), off.filter(|d| *d > 0).count()), (still.len(), Some(0), 0), "frame {k}: its size, the largest difference and how many there are");
    }
}

#[test]
fn what_it_does_itself_comes_on_top() {
    let mut s = Studio::new("own");
    s.edit(json!([square("a"), hold("a", [0.0, 0.0, 0.0])]));
    // Ten pixels to the right of where it rests, and half as large: on the sheet, which is twice as large at the end.
    s.edit(json!([
        { "op": "set_keyframes", "layer": "a", "property": "position", "keys": [{ "at": 0, "value": { "x": 30, "y": 20 } }] },
        { "op": "set_keyframes", "layer": "a", "property": "scale", "keys": [{ "at": 0, "value": 0.5 }] }
    ]));
    near(s.red(12), (96.0 + 20.0, 54.0, 100.0));
    // Effects and the opacity work on it there.
    s.edit(json!([{ "op": "set_keyframes", "layer": "a", "property": "opacity", "keys": [{ "at": 0, "value": 0.5 }] }, { "op": "add_effect", "layer": "a", "id": "soft", "effect": "blur", "radius": 1 }]));
    near(s.red(12), (96.0 + 20.0, 54.0, 50.0));

    // A group with both in it moves them once, and one with the layer alone moves that.
    s.edit(json!([{ "op": "remove_effect", "layer": "a", "id": "soft" }, { "op": "clear_keyframes", "layer": "a", "property": "opacity" }, { "op": "set_layer", "layer": "a", "group": "all" }, { "op": "set_layer", "layer": "room", "group": "all" },
        { "op": "set_group", "group": "all", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": -30, "y": 10 } }] }] }]));
    near(s.red(12), (96.0 + 20.0 - 30.0, 64.0, 100.0));
    s.edit(json!([{ "op": "set_layer", "layer": "a", "group": null }]));
    near(s.red(12), (96.0 + 20.0 - 30.0, 64.0, 100.0));
    s.edit(json!([{ "op": "set_layer", "layer": "a", "group": "all" }, { "op": "set_layer", "layer": "room", "group": null }]));
    near(s.red(12), (96.0 + 20.0 - 30.0, 64.0, 100.0));
}

#[test]
fn a_group_holds_on_as_one() {
    let mut s = Studio::new("group");
    s.edit(json!([square("a"), square("b"), { "op": "update_vector", "id": "b", "x": 160, "y": 80 },
        { "op": "set_layer", "layer": "a", "group": "sign" }, { "op": "set_layer", "layer": "b", "group": "sign" },
        { "op": "set_group", "group": "sign", "follow": { "scene": "room", "at": [0, 0, 0] } }]));
    let rest = s.red(0).unwrap();
    near(Some(rest), (95.0, 55.0, 200.0));
    // Twice as large about the middle of the canvas, which lies on the point: both have left the picture but for their near corners.
    let end = s.held("a", 12);
    assert!((end["scale"].as_f64().unwrap() - 2.0).abs() < 1e-4 && end["at"] == json!([96.0, 54.0]), "{end}");
    s.edit(json!([way(10.0, 20.0)]));
    near(s.red(12), (95.5, 54.5, 50.0));
    // Blurred as a whole while the camera goes, and still when it stands.
    let (still, going) = (s.frame(12).0, s.frame(5).0);
    s.edit(json!([{ "op": "set_shutter", "group": "sign", "shutter": 360 }]));
    assert_ne!(s.frame(5).0, going);
    assert_eq!(s.frame(12).0, still);

    let e = s.refused(json!([hold("a", [0.0, 0.0, 0.0])]));
    assert!(e.contains("so does layer \"a\" in it"), "{e}");
    let e = s.refused(json!([{ "op": "set_layer", "layer": "room", "group": "sign" }]));
    assert!(e.contains("only texts and drawings") && e.contains("\"room\""), "{e}");
}

#[test]
fn the_camera_going_blurs_it() {
    let mut s = Studio::new("shutter");
    s.edit(json!([{ "op": "set_keyframes", "layer": "room", "property": "scene", "param": "camera.at", "keys": [{ "at": 0, "value": [0, 0, 0] }, { "at": 1, "value": [2, 0, 0], "ease": "linear" }] }, square("a"), hold("a", [1.0, 0.0, 0.0])]));
    let wide = |s: &mut Studio| {
        let (_, px) = s.frame(5);
        (0..W).filter(|x| px[(54 * W + x) * 3] > 8).count()
    };
    let sharp = wide(&mut s);
    s.edit(json!([{ "op": "set_shutter", "layer": "a", "shutter": 360 }]));
    assert!(wide(&mut s) > sharp + 3, "{} and {sharp}", wide(&mut s));
}

#[test]
fn behind_hidden_trimmed_and_gone() {
    let mut s = Studio::new("gone");
    s.edit(json!([square("a"), hold("a", [0.0, 0.0, 6.0])]));
    // The camera goes by the point at 0.8 s.
    assert!(s.red(5).is_some());
    assert!(s.red(9).is_none());
    assert_eq!(s.held("a", 9)["at"], json!(null));
    let e = s.refused(json!([{ "op": "set_layer", "layer": "a", "follow": { "scene": "room", "at": [0, 0, 11] } }]));
    assert!(e.contains("behind the camera") && e.contains("unit"), "{e}");
    s.edit(json!([{ "op": "set_layer", "layer": "a", "follow": { "scene": "room", "at": [0, 0, 11], "unit": 20 } }]));
    assert!(s.red(5).is_none());

    // A hidden scene goes on lending its camera.
    s.edit(json!([hold("a", [1.0, 0.0, 0.0])]));
    let seen = s.red(5).unwrap();
    s.edit(json!([{ "op": "set_layer", "layer": "room", "hidden": true }]));
    near(s.red(5), seen);
    let done = s.edit(json!([{ "op": "set_layer", "layer": "room", "hidden": false, "duration": 1 }]));
    assert!(done["notes"].to_string().contains("the camera stands as at its first or last moment"), "{done}");
    near(s.red(15), (96.0 + one(5.0), 54.0, 400.0));

    let e = s.refused(json!([{ "op": "remove_layer", "id": "room" }]));
    assert!(e.contains("layer \"a\" holds on to a point of \"room\"") && e.contains("follow null"), "{e}");
    // Both go in one, and undo brings them back as they were.
    let (was, _) = s.frame(5);
    s.edit(json!([{ "op": "remove_layer", "id": "room" }, { "op": "remove_layer", "id": "a" }]));
    s.undo();
    assert_eq!(s.frame(5).0, was);
    s.edit(json!([{ "op": "remove_layer", "id": "a" }]));
    s.undo();
    assert_eq!(s.frame(5).0, was);
}

#[test]
fn a_follow_is_one_of_two_forms() {
    let mut s = Studio::new("forms");
    s.edit(json!([square("a")]));
    let read = |follow: Value| serde_json::from_value::<Request>(json!({ "tool": "edit_apply", "args": { "project": "film.toma", "expected_revision": 1, "ops": [{ "op": "set_layer", "layer": "a", "follow": follow }] } }));
    for (follow, why) in [
        (json!({ "scene": "room", "at": [0, 0, 0], "x": 3 }), "don't belong together"),
        (json!({ "clip": "c", "x": 1, "y": 2, "at": 1, "unit": 5 }), "don't belong together"),
        (json!({ "scene": "room" }), "something is missing"),
        (json!({ "scene": "room", "at": 3 }), "at:"),
        (json!({ "scene": "room", "at": [0, 0, 0], "behind": true }), "unknown field `behind`"),
        (json!({ "clip": "c", "x": 1, "y": 2, "at": 1, "turn": [0, 0, 0] }), "don't belong together"),
    ] {
        let e = read(follow.clone()).unwrap_err().to_string();
        assert!(e.contains(why), "{follow}: {e}");
        assert!(why.contains("unknown") || e.contains("clip, x, y and at") && e.contains("scene, at"), "{e}");
    }
    assert!(s.refused(json!([{ "op": "set_layer", "layer": "a", "follow": { "scene": "a", "at": [0, 0, 0] } }])).contains("is no 3D scene"));
    assert!(s.refused(json!([{ "op": "set_layer", "layer": "a", "follow": { "scene": "hall", "at": [0, 0, 0] } }])).contains("is not there"));
    assert!(s.refused(json!([{ "op": "set_layer", "layer": "room", "follow": { "scene": "room", "at": [0, 0, 0] } }])).contains("3D scene itself"));
    assert!(s.refused(json!([{ "op": "set_layer", "layer": "a", "follow": { "scene": "room", "at": [0, 0, 0], "unit": 0 } }])).contains("unit"));
}

#[test]
fn a_hidden_scene_in_the_same_group_moves_it_once() {
    let mut s = Studio::new("shared");
    let all = |keys: Value| json!({ "op": "set_group", "group": "all", "keyframes": [{ "property": "position", "keys": keys }] });
    s.edit(json!([square("a"), hold("a", [0.0, 0.0, 0.0]), { "op": "set_layer", "layer": "a", "group": "all" }, { "op": "set_layer", "layer": "room", "group": "all" },
        all(json!([{ "at": 0, "value": { "x": -30, "y": 10 } }]))]));
    let place = (66.0, 64.0, 400.0);
    let both = |s: &mut Studio| {
        near(s.red(12), place);
        let shown = s.frame(12).0;
        let without = s.call("render_png", json!({ "frame": 12, "output": "w.png", "overwrite": true, "without": [{ "layer": "room" }] })).unwrap();
        assert_eq!(without["pixels_sha256"], json!(shown));
        s.edit(json!([{ "op": "set_layer", "layer": "room", "hidden": true }]));
        assert_eq!(s.frame(12).0, shown);
        s.edit(json!([{ "op": "set_layer", "layer": "room", "hidden": false }]));
    };
    both(&mut s);
    // A group that holds on, in the group that moves both; as one with a blur of its own too.
    s.edit(json!([{ "op": "set_layer", "layer": "a", "follow": null, "group": "all/sign" }, { "op": "update_vector", "id": "a", "x": 91, "y": 49 },
        { "op": "set_group", "group": "all/sign", "follow": { "scene": "room", "at": [0, 0, 0] } }]));
    both(&mut s);
    s.edit(json!([{ "op": "set_shutter", "group": "all/sign", "shutter": 180 }]));
    both(&mut s);
}

#[test]
fn what_would_lose_or_spoil_a_hold_is_refused_or_told() {
    let mut s = Studio::new("spoil");
    s.edit(json!([square("a"), square("b"), { "op": "set_layer", "layer": "a", "group": "sign" }, { "op": "set_group", "group": "sign", "follow": { "scene": "room", "at": [0, 0, 0] } }, hold("b", [1.0, 0.0, 0.0])]));
    let e = s.refused(json!([{ "op": "rename_group", "group": "sign", "to": null }]));
    assert!(e.contains("holds on to a point") && e.contains("follow null"), "{e}");
    let e = s.refused(json!([{ "op": "move_group", "group": "sign", "dx": 5 }]));
    assert!(e.contains("give follow another at"), "{e}");
    // Another name is no new hold.
    let done = s.edit(json!([{ "op": "rename_group", "group": "sign", "to": "board" }]));
    assert!(!done["notes"].to_string().contains("OVER the scene"), "{done}");
    // Another x does nothing, and that is told. With position keys that stay, it does something.
    let was = s.frame(5).0;
    let done = s.edit(json!([{ "op": "update_vector", "id": "b", "x": 60 }]));
    assert!(done["notes"].to_string().contains("Another x or y does not move \\\"b\\\""), "{done}");
    assert_eq!(s.frame(5).0, was);
    let done = s.edit(json!([{ "op": "update_vector", "id": "a", "x": 60 }]));
    assert!(!done["notes"].to_string().contains("Another x or y"), "{done}");
    // Another canvas shifts all layers by itself.
    let done = s.edit(json!([{ "op": "set_canvas", "width": 108, "height": 192 }]));
    assert!(!done["notes"].to_string().contains("Another x or y"), "{done}");
    s.undo();
    // The camera moves it, so its blur is no blur of nothing.
    let done = s.edit(json!([{ "op": "set_shutter", "layer": "b", "shutter": 180 }]));
    assert!(!done["notes"].to_string().contains("nothing of it blurs"), "{done}");

    // A group with nothing left in it keeps no scene.
    s.edit(json!([square("c"), { "op": "remove_layer", "id": "a" }, { "op": "remove_layer", "id": "b" }, { "op": "remove_layer", "id": "room" }]));
    near(s.red(5), (25.0, 25.0, 100.0));
    s.undo();
    assert!(s.red(5).unwrap().2 > 200.0);
}

/// A label lies over all parts, also over glass and what is clear in front of its place, and is as red there as without.
#[test]
fn a_label_lies_over_glass_in_front_of_it() {
    let mut s = Studio::new("glass");
    s.edit(json!([square("label"), hold("label", [0.0, 0.0, 0.0])]));
    let alone = s.red(0).unwrap();
    let raw = [255u8, 255, 255, 128].repeat(16);
    std::fs::write(s.root.join("raw"), raw).unwrap();
    assert!(Command::new("ffmpeg").current_dir(&s.root).args(["-v", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", "4x4", "-i", "raw", "half.png"]).status().unwrap().success());
    let half = s.call("asset_import", json!({ "path": "half.png", "kind": "image" })).unwrap()["hash"].clone();
    for (what, part) in [
        ("glass", json!({ "shape": "box", "color": "#ffffff", "opacity": 0.5 })),
        ("clear", json!({ "shape": "box", "picture": half, "clear": true })),
        ("both", json!({ "shape": "box", "picture": half, "clear": true, "opacity": 0.5 })),
        ("solid", json!({ "shape": "box", "color": "#ffffff" })),
    ] {
        let mut part = part;
        (part["size"], part["at"], part["glow"]) = (json!([4, 4, 0.01]), json!([0, -2, 1]), json!(1));
        s.edit(json!([{ "op": "set_scene", "layer": "room", "scene": { "parts": { "pane": part } } }]));
        let (_, px) = s.frame(0);
        let beside = px[(H / 2 * W + W / 2 + 25) * 3..][..3].to_vec();
        assert!(beside[0] > 40 && beside[0] == beside[1], "{what}: the pane is there: {beside:?}");
        near(s.red(0), alone);
        s.edit(json!([{ "op": "set_scene", "layer": "room", "scene": { "parts": { "pane": null } } }]));
    }
}

#[test]
fn a_clip_and_a_scene_do_not_both_move_it() {
    let mut s = Studio::new("clip");
    let made = Command::new("ffmpeg").current_dir(&s.root).args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=192x108:r=10:d=2", "-pix_fmt", "yuv420p", "v.mp4"]).status().unwrap();
    assert!(made.success());
    let media = s.ws.media_import("film.toma", "v.mp4").unwrap().hash;
    s.edit(json!([{ "op": "add_clip", "id": "c", "media": media, "stream": "video", "track": 0, "start": 0, "duration": 2 }, square("a"), square("b"), { "op": "set_layer", "layer": "b", "group": "sign" }]));
    let on = json!({ "clip": "c", "x": 96, "y": 54, "at": 0 });
    let to_clip = |id: &str| json!([{ "op": "set_layer", "layer": id, "follow": on }]);
    s.edit(to_clip("a"));
    s.edit(json!([{ "op": "set_group", "group": "sign", "follow": on }]));

    let e = s.refused(json!([hold("a", [0.0, 0.0, 0.0])]));
    assert!(e.contains("clear_keyframes"), "{e}");
    s.edit(json!([{ "op": "clear_keyframes", "layer": "a", "property": "position" }, hold("a", [0.0, 0.0, 0.0])]));
    let sign = |keys: Value| json!([{ "op": "set_group", "group": "sign", "follow": { "scene": "room", "at": [0, 0, 0] }, "keyframes": keys }]);
    let e = s.refused(sign(json!([])));
    assert!(e.contains("position keys []"), "{e}");
    let done = s.edit(sign(json!([{ "property": "position", "keys": [] }])));
    assert!(done["notes"].to_string().contains("OVER the scene") && !done["notes"].to_string().contains("x and y"), "{done}");

    // And back: only once they have let go.
    let e = s.refused(to_clip("a"));
    assert!(e.contains("let go of it first"), "{e}");
    let e = s.refused(json!([{ "op": "set_group", "group": "sign", "follow": on }]));
    assert!(e.contains("let go of it first"), "{e}");
    let e = s.refused(to_clip("b"));
    assert!(e.contains("goes with its camera"), "{e}");
    s.edit(json!([{ "op": "set_layer", "layer": "a", "follow": null }]));
    s.edit(to_clip("a"));

    // Nor by a detour: in a group that holds on, or let go of the clip first.
    let e = s.refused(json!([{ "op": "set_layer", "layer": "a", "group": "sign" }]));
    assert!(e.contains("layer \"a\" in it follows a clip"), "{e}");
    s.edit(json!([{ "op": "set_layer", "layer": "a", "follow": null }]));
    let done = s.edit(json!([hold("a", [0.0, 0.0, 0.0])]));
    assert!(done["notes"].to_string().contains("still has position keys"), "{done}");
}

/// Give the newest edit of the film other ops, stored as if an edit had made them.
fn forge(s: &Studio, ops: &Value) {
    let conn = tomada::store::open(&s.root.join("film.toma")).unwrap();
    let (_, mut state, _) = tomada::store::replay(&conn, Some(s.head - 1)).unwrap();
    for (i, op) in serde_json::from_value::<Vec<tomada::Op>>(ops.clone()).unwrap().iter().enumerate() {
        tomada::state::apply(&mut state, op, s.head, i, None).unwrap();
    }
    conn.execute("UPDATE revisions SET ops = ?1, state_hash = ?2 WHERE id = ?3", rusqlite::params![ops.to_string(), tomada::state::state_hash(&state), s.head]).unwrap();
}

/// What somebody writes into the file by hand has been through no edit: it is told, and draws nothing.
#[test]
fn a_forged_hold_is_a_plain_error() {
    let mut s = Studio::new("forged");
    s.edit(json!([square("a"), square("b"), { "op": "set_layer", "layer": "b", "group": "sign" }]));
    s.edit(json!([{ "op": "set_project_name", "name": "to be forged" }]));
    let layer = |follow: Value| json!([{ "op": "set_layer", "layer": "a", "follow": follow }]);
    let group = |follow: Value| json!([{ "op": "set_group", "group": "sign", "follow": follow }]);
    let mut cases = Vec::new();
    for (at, unit) in [(0.0, 0.0), (0.0, -5.0), (0.0, 1e-300), (0.0, 1e300), (1e300, 10.0), (-1e300, 10.0)] {
        let follow = json!({ "scene": "room", "at": [at, 0.0, 0.0], "unit": unit });
        cases.extend([(layer(follow.clone()), "is not as an edit makes it"), (group(follow), "is not as an edit makes it")]);
    }
    for turn in [1e300, -36_001.0] {
        let follow = json!({ "scene": "room", "at": [0, 0, 0], "unit": 10, "turn": [0.0, turn, 0.0] });
        cases.extend([(layer(follow.clone()), "is not as an edit makes it"), (group(follow), "is not as an edit makes it")]);
    }
    let room = json!({ "scene": "room", "at": [0, 0, 0], "unit": 10 });
    cases.push((json!([{ "op": "set_layer", "layer": "room", "follow": room }]), "or holds on itself"));
    // And what holds on to such a one, by itself or with the scene in its own group.
    cases.push((json!([{ "op": "set_layer", "layer": "room", "follow": room }, { "op": "set_layer", "layer": "a", "follow": room }]), "or holds on itself"));
    cases.push((json!([{ "op": "set_layer", "layer": "room", "group": "sign" }, { "op": "set_group", "group": "sign", "follow": room }]), "or holds on itself"));
    cases.push((layer(json!({ "scene": "hall", "at": [0, 0, 0], "unit": 10 })), "no 3D scene of the film"));
    for (ops, why) in cases {
        forge(&s, &ops);
        let plain = |e: tomada::Error| assert!(e.code == Code::Corrupt && e.message.contains(why), "{ops}: {e}");
        plain(s.call("render_png", json!({ "frame": 5, "output": "bad.png" })).unwrap_err());
        let film = s.ws.live_film("film.toma", None).unwrap();
        s.ws.live_prepare(&film, || false);
        plain(s.ws.live_frame(&film, 5, (W as u32, H as u32)).unwrap_err());
        // No edit is built on it either.
        let e = s.refused(json!([square("c")]));
        assert!(e.contains("follow:") || e.contains("holds on to") || e.contains("can't hold on to"), "{ops}: {e}");
    }
    // Let go of, or given a point as it should be, the film is whole again.
    forge(&s, &layer(json!({ "scene": "room", "at": [0, 0, 0], "unit": 0 })));
    s.edit(json!([hold("a", [0.0, 0.0, 0.0])]));
    assert!(s.red(5).is_some());
}

/// In a scene of a film that begins later there: as the scene alone, each time it is shown, by itself, in a group and in one
/// that is blurred as a whole. And no edit in the scene takes away what something holds on to.
#[test]
fn in_a_scene_of_a_film_it_holds_on_as_alone() {
    let mut s = Studio::new("inside");
    let inside = |s: &mut Studio, ops: Value| -> tomada::Result<Value> {
        let done = s.call("edit_apply", json!({ "expected_revision": s.head, "sequence": "part", "ops": ops }))?;
        s.head = done["revision"].as_i64().unwrap();
        Ok(done)
    };
    // The film has a `room` and an `a` of its own, which hold on elsewhere.
    s.edit(json!([square("a"), hold("a", [-2.0, 0.0, 0.0]), { "op": "set_sequence", "id": "part" }]));
    inside(&mut s, json!([
        { "op": "set_scene", "layer": "room", "scene": { "camera": { "eye": [0, 0, 10], "at": [0, 0, 0], "fov": 30 }, "parts": { "far": { "shape": "ball", "size": [0.01, 0.01, 0.01], "at": [0, 0, -50] } } } },
        { "op": "set_layer", "layer": "room", "start": "1/2", "duration": 2 },
        way(10.0, 5.0),
        square("a"), hold("a", [1.0, 0.5, 0.0]),
        square("b"), { "op": "set_layer", "layer": "b", "group": "sign" }, { "op": "set_group", "group": "sign", "follow": { "scene": "room", "at": [2, -0.5, 0] } }
    ])).unwrap();
    // From 2.3 s on, and once more without its first 0.4 s.
    s.edit(json!([
        { "op": "add_clip", "id": "first", "media": "sequence:part", "stream": "video", "track": 0, "start": "23/10", "source_in": 0, "duration": 2 },
        { "op": "add_clip", "id": "again", "media": "sequence:part", "stream": "video", "track": 0, "start": 5, "source_in": "4/10", "duration": "16/10" }
    ]));
    let alone = |s: &mut Studio, k: i64| s.call("render_png", json!({ "frame": k, "sequence": "part", "output": "alone.png", "overwrite": true })).unwrap()["pixels_sha256"].as_str().unwrap().to_string();
    let same = |s: &mut Studio, what: &str| {
        for k in [0, 5, 7, 9, 12, 19] {
            let own = alone(s, k);
            assert_eq!(s.frame(23 + k).0, own, "{what}: frame {k}");
            if k >= 4 {
                assert_eq!(s.frame(50 + k - 4).0, own, "{what}: frame {k}, shown again");
            }
        }
    };
    same(&mut s, "as made");
    let was = s.frame(32).0;
    assert_ne!(s.frame(32).0, s.frame(35).0, "the camera goes");
    inside(&mut s, json!([{ "op": "set_shutter", "group": "sign", "shutter": 360 }])).unwrap();
    assert_ne!(s.frame(32).0, was);
    same(&mut s, "blurred as a whole");
    inside(&mut s, json!([{ "op": "set_layer", "layer": "room", "hidden": true }])).unwrap();
    same(&mut s, "with its scene hidden");
    let was = s.frame(32).0;
    inside(&mut s, json!([way(10.0, 20.0)])).unwrap();
    assert_ne!(s.frame(32).0, was, "another camera takes it along");
    same(&mut s, "with another camera");
    // The film's own is where it was.
    near(s.red(5), (96.0 - 2.0 * one(7.5), 54.0, 100.0 * (10f64 / 7.5).powi(2)));

    let e = inside(&mut s, json!([{ "op": "remove_layer", "id": "room" }])).unwrap_err();
    assert!(e.code == Code::InvalidOp && e.message.contains("layer \"a\", group \"sign\" hold on to a point of \"room\""), "{e}");
}
