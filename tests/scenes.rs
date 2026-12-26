//! A 3D scene as a layer, from an agent's edit to the exported picture. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const P: &str = "film.toma";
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

fn ffmpeg(root: &std::path::Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg").current_dir(root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).output().expect("run ffmpeg");
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

impl Studio {
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-scenes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        ffmpeg(&root, &["-f", "lavfi", "-i", "color=c=0x206020:s=192x108:r=10:d=2", "-c:v", "ffv1", "-pix_fmt", "bgr0", "film.mkv"]);
        let mut s = Studio { ws: Workspace::new(&root).unwrap(), root, head: 0 };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 10 })).unwrap();
        let film = s.call("media_import", json!({ "path": "film.mkv" })).unwrap()["hash"].as_str().unwrap().to_string();
        s.edit(json!([{ "op": "add_clip", "id": "film", "media": film, "stream": "video", "start": 0, "duration": 2 }]));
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

    fn refused(&mut self, ops: Value) -> String {
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_err();
        assert!(e.code == Code::InvalidOp, "{e}");
        e.message
    }

    /// Frame `k`: its hash and its pixels.
    fn frame(&mut self, k: i64) -> (String, Vec<u8>) {
        let done = self.call("render_png", json!({ "frame": k, "output": "out.png", "overwrite": true })).unwrap();
        (done["pixels_sha256"].as_str().unwrap().to_string(), ffmpeg(&self.root, &["-i", "out.png", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]))
    }
}

fn at(px: &[u8], x: usize, y: usize) -> [u8; 3] {
    px[(y * W + x) * 3..][..3].try_into().unwrap()
}

const GREEN: [u8; 3] = [0x20, 0x60, 0x20];

#[test]
fn a_scene_is_made_seen_changed_and_taken_back() {
    let mut s = Studio::new("whole");
    let bare = s.frame(5).0;
    s.edit(json!([
        { "op": "set_scene", "layer": "product", "scene": {
            "camera": { "eye": [0, 0.5, 4], "at": [0, 0.5, 0], "fov": 30 },
            "parts": { "ball": { "shape": "ball", "color": "#e02020", "rough": 0.6 } } } },
        { "op": "set_keyframes", "layer": "product", "property": "scene", "param": "ball.color", "keys": [{ "at": 0, "value": "#e02020" }, { "at": 1, "value": "#e02020" }, { "at": 2, "value": "#2020e0" }] }
    ]));
    let (red, px) = s.frame(5);
    let middle = at(&px, W / 2, H / 2);
    assert!(middle[0] > 120 && middle[1] < 90 && middle[2] < 90, "a red ball in the middle: {middle:?}");
    assert!([(0, 0), (W - 1, 0), (0, H - 1), (30, 54)].iter().all(|(x, y)| at(&px, *x, *y).iter().zip(GREEN).all(|(a, b)| a.abs_diff(b) <= 3)), "the footage round it");
    let late = s.frame(19).1;
    let later = at(&late, W / 2, H / 2);
    assert!(later[2] > later[0], "its keys turn it blue: {later:?}");

    // The same frame after others, in the range an export draws, and in a new process's place.
    assert_eq!(s.frame(5).0, red);
    let range = s.call("render_range", json!({ "start": 0, "end": "4/5", "output": "out.mkv", "frame_hashes": true, "overwrite": true })).unwrap();
    assert_eq!(range["frame_hashes"][5], json!(red), "preview and export are one picture");
    s.ws = Workspace::new(&s.root).unwrap();
    assert_eq!(s.frame(5).0, red);

    // One change, named by its part, and one undo.
    s.edit(json!([{ "op": "clear_keyframes", "layer": "product", "property": "scene", "param": "ball.color" }]));
    let still = s.frame(5).0;
    s.edit(json!([{ "op": "set_scene", "layer": "product", "scene": { "parts": { "ball": { "color": "#1d4ed8" } } } }]));
    let blue = at(&s.frame(5).1, W / 2, H / 2);
    assert!(blue[2] > 100 && blue[0] < 100, "{blue:?}");
    s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!(s.frame(5).0, still);
    s.edit(json!([{ "op": "remove_layer", "id": "product" }]));
    assert_eq!(s.frame(5).0, bare);
    s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!(s.frame(5).0, still);
    assert_eq!(s.call("project_replay", json!({})).unwrap()["head_revision"], json!(s.head));
}

#[test]
fn a_scene_lies_among_the_layers_and_goes_with_them() {
    let mut s = Studio::new("among");
    let scene = json!({ "camera": { "eye": [0, 0.5, 4], "at": [0, 0.5, 0], "fov": 30 }, "parts": { "ball": { "shape": "ball", "color": "#e02020", "rough": 0.6 } } });
    s.edit(json!([
        { "op": "add_vector", "id": "under", "path": "M0 0H192V108H0Z", "fill": "#ffffff", "x": 0, "y": 0 },
        { "op": "set_scene", "layer": "ball", "scene": scene },
        { "op": "add_vector", "id": "over", "path": "M0 0H96V108H0Z", "fill": "#000000", "x": 0, "y": 0 }
    ]));
    let px = s.frame(0).1;
    assert_eq!([at(&px, 5, 50), at(&px, 90, 50), at(&px, 185, 50)], [[0; 3], [0; 3], [255; 3]], "over the ball, and round it what is under");
    assert!(at(&px, 100, 54)[0] > 120 && at(&px, 100, 54)[1] < 90);
    // Moved, faded and with an effect, as any layer.
    s.edit(json!([
        { "op": "remove_layer", "id": "over" },
        { "op": "set_keyframes", "layer": "ball", "property": "position", "keys": [{ "at": 0, "value": { "x": 60, "y": 0 } }] },
        { "op": "set_keyframes", "layer": "ball", "property": "opacity", "keys": [{ "at": 0, "value": 0.5 }] }
    ]));
    let px = s.frame(0).1;
    let moved = at(&px, W / 2 + 60, H / 2);
    assert!(moved[0] > 180 && (90..190).contains(&moved[1]), "half as strong, 60 to the right: {moved:?}");
    assert!(at(&px, W / 2 - 20, H / 2).iter().all(|v| *v >= 252));
    s.edit(json!([{ "op": "add_effect", "layer": "ball", "effect": "blur", "id": "soft", "radius": 6 }]));
    assert_ne!(s.frame(0).1, px);
    // Light that adds up over white stays white.
    s.edit(json!([{ "op": "set_layer", "layer": "ball", "blend": "add" }]));
    assert_eq!(at(&s.frame(0).1, W / 2 + 60, H / 2), [255; 3]);
    s.edit(json!([{ "op": "set_layer", "layer": "ball", "blend": "normal" }]));
    assert_ne!(at(&s.frame(0).1, W / 2 + 60, H / 2), [255; 3]);
    s.edit(json!([{ "op": "set_layer", "layer": "ball", "hidden": true }]));
    assert_eq!(at(&s.frame(0).1, W / 2 + 60, H / 2), [255; 3]);
    let seen = s.call("layer_inspect", json!({ "layer": "ball", "frame": 0 })).unwrap();
    let left = seen["outline_bounds"]["x0"].as_f64().unwrap();
    assert!((left - 131.0).abs() < 8.0, "where the ball is: {left}");
}

#[test]
fn ground_shadow_words_models_and_pictures() {
    let mut s = Studio::new("kinds");
    let picture = {
        ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=c=0x00ff00:s=16x16", "-frames:v", "1", "green.png"]);
        s.call("asset_import", json!({ "path": "green.png", "kind": "image" })).unwrap()["hash"].as_str().unwrap().to_string()
    };
    let screen = json!({ "camera": { "eye": [0, 0.5, 3], "at": [0, 0.5, 0] }, "parts": { "phone": { "shape": "box", "size": [0.6, 1, 0.05], "corner": 0.05, "picture": picture, "glow": 1 } } });
    s.edit(json!([{ "op": "set_scene", "layer": "a", "scene": screen }]));
    let bright = at(&s.frame(0).1, W / 2, H / 2);
    assert!(bright[1] > 235, "a screen shows its picture as it is: {bright:?}");
    // A shadow darkens the footage and nothing else does.
    s.edit(json!([{ "op": "set_scene", "layer": "a", "scene": { "camera": { "eye": [0, 2, 4] }, "ground": { "kind": "shadow" } } }]));
    let px = s.frame(0).1;
    let darker = px.chunks_exact(3).filter(|p| p[1] < 0x58 && p[0] <= 0x22 && p[2] <= 0x22).count();
    assert!(darker > 100, "{darker} pixels in shadow");
    assert!(at(&px, 2, 2).iter().zip(GREEN).all(|(a, b)| a.abs_diff(b) <= 3), "{:?}", at(&px, 2, 2));
    s.edit(json!([{ "op": "set_scene", "layer": "a", "scene": { "ground": { "kind": "table" }, "parts": { "phone": null, "word": { "word": "GO", "font": "DM Sans Bold", "metal": 1, "color": "#f2b84b" } } } }]));
    let table = s.frame(0).1.chunks_exact(3).filter(|p| p.iter().all(|v| *v > 150)).count();
    assert!(table > 500, "{table} pixels of a white table");

    // What is not a model is not taken in, and what is not there is said.
    std::fs::write(s.root.join("bad.glb"), b"glTF\x02\0\0\0nothing").unwrap();
    let e = s.call("asset_import", json!({ "path": "bad.glb", "kind": "model" })).unwrap_err();
    assert!(e.message.contains("the model cannot be used"), "{e}");
    let said = s.refused(json!([{ "op": "set_scene", "layer": "a", "scene": { "parts": { "cup": { "model": "0123" } } } }]));
    assert!(said.contains("not an imported file of kind model"), "{said}");
    let said = s.refused(json!([{ "op": "set_keyframes", "layer": "a", "property": "scene", "param": "cup.turn", "keys": [{ "at": 0, "value": [0, 0, 0] }] }]));
    assert!(said.contains("no part \"cup\""), "{said}");
    let said = s.refused(json!([{ "op": "set_motion", "layer": "a", "motion": { "blur": { "base": 1, "tracks": [] } } }]));
    assert!(said.contains("takes no motion"), "{said}");
    assert!(s.refused(json!([{ "op": "set_scene", "layer": "a", "scene": {} }])).contains("changes nothing"));
}

#[test]
fn a_picture_lies_right_on_what_is_round() {
    let mut s = Studio::new("print");
    // Red and blue above, yellow and nothing below.
    let rgba: Vec<u8> = (0..64 * 64).flat_map(|i| match (i % 64 < 32, i / 64 < 32) {
        (true, true) => [255, 0, 0, 255],
        (false, true) => [0, 0, 255, 255],
        (true, false) => [255, 255, 0, 255],
        (false, false) => [0, 0, 0, 0],
    }).collect();
    std::fs::write(s.root.join("four.rgba"), rgba).unwrap();
    ffmpeg(&s.root, &["-f", "rawvideo", "-pix_fmt", "rgba", "-s", "64x64", "-i", "four.rgba", "four.png"]);
    let picture = s.call("asset_import", json!({ "path": "four.png", "kind": "image" })).unwrap()["hash"].as_str().unwrap().to_string();
    let named = |[r, g, b]: [u8; 3]| {
        let (r, g, b) = (r as i32, g as i32, b as i32);
        match () {
            _ if r > g + 40 && r > b + 40 => "red",
            _ if b > r + 40 && b > g + 40 => "blue",
            _ if r > b + 40 && g > b + 40 => "yellow",
            _ if g > r + 40 && b > r + 40 => "cyan",
            _ => "none of them",
        }
    };
    let cup = json!([[0, 0], [0.4, 0], [0.45, 0.05], [0.5, 1], [0.46, 1], [0.42, 0.08], [0, 0.08]]);
    for thing in [json!({ "shape": "ball" }), json!({ "shape": "cylinder" }), json!({ "profile": cup }), json!({ "shape": "box" })] {
        for (wrap, turn, glow, wanted) in [
            (false, 0, 0, ["red", "blue", "yellow", "cyan"]),
            (false, 0, 1, ["red", "blue", "yellow", "cyan"]),
            (true, 0, 0, ["red", "blue", "yellow", "cyan"]),
            // Behind, its right end comes before its left one; without wrap there is nothing.
            (true, 180, 0, ["blue", "red", "cyan", "yellow"]),
            (false, 180, 0, ["cyan"; 4]),
        ] {
            let flat = thing["shape"] == json!("box");
            if flat && (wrap || turn != 0) {
                continue;
            }
            let mut part = thing.clone();
            for (name, value) in [("picture", json!(picture)), ("wrap", json!(wrap)), ("turn", json!([0, turn, 0])), ("glow", json!(glow)), ("color", json!("#10c0c0")), ("rough", json!(1))] {
                part[name] = value;
            }
            s.edit(json!([{ "op": "set_scene", "layer": "a", "scene": { "camera": { "eye": [0, 0.5, 4], "at": [0, 0.5, 0], "fov": 30 }, "parts": { "it": null } } }]));
            s.edit(json!([{ "op": "set_scene", "layer": "a", "scene": { "parts": { "it": part } } }]));
            let px = s.frame(0).1;
            let four = [(-9, -9), (9, -9), (-9, 9), (9, 9)].map(|(x, y)| at(&px, (W as i32 / 2 + x) as usize, (H as i32 / 2 + y) as usize));
            assert_eq!(four.map(named), wanted, "{thing} wrap {wrap} turn {turn} glow {glow}: {four:?}");
        }
    }
    let said = s.refused(json!([{ "op": "set_scene", "layer": "a", "scene": { "parts": { "it": { "wrap": true } } } }]));
    assert!(said.contains("wrap takes a picture round"), "{said}");
}
