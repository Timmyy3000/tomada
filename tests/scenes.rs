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
fn a_soft_shadow_has_no_edges_in_it() {
    let mut s = Studio::new("soft");
    s.edit(json!([
        { "op": "add_vector", "id": "wall", "path": "M0 0H192V108H0Z", "fill": "#e9e6df", "x": 0, "y": 0 },
        { "op": "set_scene", "layer": "post", "scene": { "camera": { "eye": [0, 4, 3], "at": [0, 0, 0.6], "fov": 40 }, "ground": { "kind": "shadow" },
            "parts": { "post": { "shape": "box", "size": [0.3, 1.6, 0.3], "at": [0, 0, -0.6], "color": "#4d7ea8" } } } }
    ]));
    let (hash, px) = s.frame(0);
    // On the open floor the brightness goes on evenly from pixel to pixel: every one of 32 hard shadows bent it.
    let light = |x: usize, y: usize| at(&px, x, y).iter().map(|v| *v as i32).sum::<i32>();
    let bends = |a: i32, b: i32, c: i32| (a - 2 * b + c).abs() > 7;
    let floor = || (70..106).flat_map(|y| (3..W - 3).map(move |x| (x, y)));
    let bent = floor().filter(|(x, y)| bends(light(x - 1, *y), light(*x, *y), light(x + 1, *y)) || bends(light(*x, y - 1), light(*x, *y), light(*x, y + 1))).count();
    assert!(bent < 10, "{bent} pixels of the floor stand out from those beside them");
    // And it is a shadow still.
    let (dark, bright) = floor().map(|(x, y)| light(x, y)).fold((765, 0), |(a, b), v| (a.min(v), b.max(v)));
    assert!(bright > dark, "all of the floor is at {dark}");
    s.ws = Workspace::new(&s.root).unwrap();
    assert_eq!(s.frame(0).0, hash);
}

/// A model of one level sheet, 1 wide and deep, that looks so. `picture`: the one picture in the file, a PNG.
fn level_sheet(picture: &[u8], look: Value) -> Vec<u8> {
    let floats = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
    let mut bin = floats(&[-0.5, 0.0, -0.5, 0.5, 0.0, -0.5, 0.5, 0.0, 0.5, -0.5, 0.0, 0.5]);
    bin.extend(floats(&[0.0, 1.0, 0.0].repeat(4)));
    bin.extend(floats(&[0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0]));
    bin.extend([0u16, 2, 1, 0, 3, 2].iter().flat_map(|i| i.to_le_bytes()));
    bin.extend(picture);
    bin.resize(bin.len().next_multiple_of(4), 0);
    let view = |from: usize, len: usize| json!({ "buffer": 0, "byteOffset": from, "byteLength": len });
    let mut text = json!({ "asset": { "version": "2.0" }, "scene": 0, "scenes": [{ "nodes": [0] }], "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 }, "indices": 3, "material": 0 }] }],
        "materials": [look],
        "textures": [{ "source": 0 }], "images": [{ "bufferView": 4, "mimeType": "image/png" }], "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [view(0, 48), view(48, 48), view(96, 32), view(128, 12), view(140, picture.len())],
        "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-0.5, 0, -0.5], "max": [0.5, 0, 0.5] }, { "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC2" }, { "bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR" }] }).to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut file = b"glTF".to_vec();
    [2, 28 + text.len() + bin.len(), text.len()].iter().for_each(|n| file.extend((*n as u32).to_le_bytes()));
    file.extend([b"JSON", &text[..], &(bin.len() as u32).to_le_bytes(), b"BIN\0", &bin].concat());
    file
}

#[test]
fn a_soft_shadow_comes_through_no_wall_and_from_no_bump() {
    let mut s = Studio::new("walls");
    s.edit(json!([{ "op": "add_vector", "id": "wall", "path": "M0 0H192V108H0Z", "fill": "#e9e6df", "x": 0, "y": 0 }]));
    // A floor between four thin walls, from above: little of the sky's light comes down there, and none through them.
    let wall = |size: Value, at: Value| json!({ "shape": "box", "round": 0, "size": size, "at": at, "color": "#808080" });
    s.edit(json!([{ "op": "set_scene", "layer": "yard", "scene": { "camera": { "eye": [0, 6, 0.01], "at": [0, 0, 0], "fov": 20 }, "ground": { "kind": "shadow" }, "parts": {
        "a": wall(json!([0.04, 1, 0.88]), json!([-0.42, 0, 0])), "b": wall(json!([0.04, 1, 0.88]), json!([0.42, 0, 0])),
        "c": wall(json!([0.8, 1, 0.04]), json!([0, 0, -0.42])), "d": wall(json!([0.8, 1, 0.04]), json!([0, 0, 0.42])) } } }]));
    let floor = |px: &[u8], part: usize| {
        let of: Vec<usize> = (44 / part..64 / part).flat_map(|y| (86 / part..106 / part).map(move |x| px[(y * (W / part) + x) * 3 + 1] as usize)).collect();
        of.iter().sum::<usize>() / of.len()
    };
    let whole = floor(&s.frame(0).1, 1);
    assert!((55..87).contains(&whole), "the floor in the yard is at {whole}");
    // A draft has other shadows, with fewer looks, and is as dark there: from playing to rest nothing jumps.
    s.call("render_range", json!({ "start": 0, "end": "1/10", "output": "draft.mkv", "scale": 0.5 })).unwrap();
    let draft = floor(&ffmpeg(&s.root, &["-i", "draft.mkv", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]), 2);
    assert!((55..90).contains(&draft) && draft.abs_diff(whole) < 16, "and at {draft} in a draft, {whole} in the film");
    s.edit(json!([{ "op": "remove_layer", "id": "yard" }]));

    // A level sheet whose picture of bumps leans all of it by 40 degrees: darker, as it takes the light at a slant, but
    // nothing stands in its light.
    let bumps = ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=c=0xd280e1:s=4x4", "-frames:v", "1", "-pix_fmt", "rgb24", "-c:v", "png", "-f", "image2pipe", "-"]);
    let look = json!({ "pbrMetallicRoughness": { "baseColorFactor": [0.6, 0.6, 0.6, 1], "metallicFactor": 0, "roughnessFactor": 0.9 }, "normalTexture": { "index": 0 } });
    std::fs::write(s.root.join("sheet.glb"), level_sheet(&bumps, look)).unwrap();
    let sheet = s.call("asset_import", json!({ "path": "sheet.glb", "kind": "model" })).unwrap()["hash"].clone();
    s.edit(json!([{ "op": "set_scene", "layer": "sheet", "scene": { "camera": { "eye": [0, 2, 1.5], "at": [0, 0.3, 0], "fov": 36 }, "parts": { "m": { "model": sheet, "at": [0, 0.3, 0] } } } }]));
    let lit = at(&s.frame(0).1, W / 2, H / 2);
    assert!((192..210).contains(&lit[1]), "a sheet with nothing above it is at {lit:?}");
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

#[test]
fn a_video_plays_on_a_surface() {
    let mut s = Studio::new("video");
    // A second each of red, green and blue.
    let one = |c: &str| format!("color=c={c}:s=64x36:r=10:d=1");
    let (r, g, b) = (one("0xff0000"), one("0x00ff00"), one("0x0000ff"));
    ffmpeg(&s.root, &["-f", "lavfi", "-i", &r, "-f", "lavfi", "-i", &g, "-f", "lavfi", "-i", &b, "-filter_complex", "concat=n=3", "-c:v", "ffv1", "-pix_fmt", "bgr0", "colours.mkv"]);
    ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=c=0xffff00:s=64x36:r=10:d=3", "-c:v", "ffv1", "-pix_fmt", "bgr0", "new.mkv"]);
    let film = s.call("media_import", json!({ "path": "colours.mkv" })).unwrap()["hash"].as_str().unwrap().to_string();
    let new = s.call("media_import", json!({ "path": "new.mkv" })).unwrap()["hash"].as_str().unwrap().to_string();
    let scene = |video: Value| json!({ "camera": { "eye": [0, 0.5, 3], "at": [0, 0.5, 0] }, "parts": { "screen": { "shape": "box", "size": [1.6, 0.9, 0.05], "glow": 1, "video": video } } });
    s.edit(json!([{ "op": "set_scene", "layer": "a", "scene": scene(json!({ "media": film, "from": "1/2", "start": "1/2", "speed": 2 })) }]));
    let main = |px: &[u8]| {
        let c = at(px, W / 2, H / 2);
        (0..3).max_by_key(|i| c[*i]).map(|i| (i, c[i] > 200)).unwrap()
    };
    let part = s.call("layer_inspect", json!({ "layer": "a" })).unwrap()["parts"][0].clone();
    assert_eq!(part, json!({ "id": "screen", "video_end": tomada::Time::int(3), "video_stops": tomada::Time::new(7, 4).unwrap() }));
    // Red stands for half a second; from there half a second of the file goes by in a quarter.
    let colours: Vec<usize> = [0, 5, 7, 8, 12, 13, 19].map(|k| s.frame(k).1).iter().map(|px| { let (i, bright) = main(px); assert!(bright, "{:?}", at(px, W / 2, H / 2)); i }).collect();
    assert_eq!(colours, [0, 0, 0, 1, 1, 2, 2]);
    // The export has the same pictures, also from the middle, in any order and after a restart.
    let alone: Vec<String> = [3, 9, 15].map(|k| s.frame(k).0).to_vec();
    let range = s.call("render_range", json!({ "start": 0, "end": 2, "output": "out.mkv", "frame_hashes": true, "overwrite": true, "clean": true })).unwrap();
    assert_eq!([3, 9, 15].map(|k| range["frame_hashes"][k].as_str().unwrap().to_string()).to_vec(), alone);
    s.ws = Workspace::new(&s.root).unwrap();
    assert_eq!(s.frame(9).0, alone[1]);
    // Round and round, from its beginning again after three seconds of the file.
    s.edit(json!([{ "op": "set_scene", "layer": "a", "scene": { "parts": { "screen": { "video": { "from": null, "start": null, "speed": 3, "end": "loop" } } } } }]));
    let round: Vec<usize> = [0, 4, 7, 10, 14, 17].map(|k| main(&s.frame(k).1).0).to_vec();
    assert_eq!(round, [0, 1, 2, 0, 1, 2]);

    // The clip gets another file: the scene keeps the old one, and that is said.
    s.edit(json!([{ "op": "add_clip", "id": "take", "media": film, "stream": "video", "track": 1, "start": 0, "duration": 1 }]));
    let said = s.edit(json!([{ "op": "replace_media", "clip": "take", "media": new }]))["notes"].to_string();
    assert!(said.contains("3D scene") && said.contains("screen") && said.contains("still shows the old file"), "{said}");
    // It goes along with the project.
    s.call("project_export", json!({ "output": "copy" })).unwrap();
    let there: Vec<String> = std::fs::read_dir(s.root.join("copy/media")).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(there.iter().any(|f| f.contains("colours")), "{there:?}");
    // A picture is no video, and a file that is gone is named.
    let still = s.refused(json!([{ "op": "set_scene", "layer": "a", "scene": { "parts": { "screen": { "video": { "media": "0123" } } } } }]));
    assert!(still.contains("is not imported"), "{still}");
    let late = s.refused(json!([{ "op": "set_scene", "layer": "a", "scene": { "parts": { "screen": { "video": { "from": 3 } } } } }]));
    assert!(late.contains("ends at 3 s"), "{late}");
    std::fs::rename(s.root.join("colours.mkv"), s.root.join("elsewhere")).unwrap();
    s.ws = Workspace::new(&s.root).unwrap();
    let gone = s.call("render_png", json!({ "frame": 1, "output": "gone.png" })).unwrap_err();
    assert!(gone.message.contains("colours.mkv"), "{gone}");
}

/// Playing with a video on a surface that comes in after a second: it has its decoder before that, and
/// neither it nor the clip below starts another on the way.
#[test]
fn a_video_on_a_surface_plays_live_without_starting_over() {
    let mut s = Studio::new("live");
    ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=black:s=320x180:r=10:d=8,format=gray,geq=lum='40+N*2'", "-c:v", "libx264", "-preset", "veryfast", "-crf", "8", "-g", "20", "-pix_fmt", "yuv420p", "grey.mp4"]);
    let grey = s.call("media_import", json!({ "path": "grey.mp4" })).unwrap()["hash"].as_str().unwrap().to_string();
    s.edit(json!([
        { "op": "remove_clip", "id": "film" },
        { "op": "add_clip", "id": "under", "media": grey, "stream": "video", "start": 0, "duration": 4 },
        { "op": "set_scene", "layer": "a", "scene": { "camera": { "eye": [0, 0.5, 3], "at": [0, 0.5, 0] }, "parts": { "screen": { "shape": "box", "size": [1.6, 0.9, 0.05], "glow": 1, "video": { "media": grey, "from": 4 } } } } },
        { "op": "set_layer", "layer": "a", "start": 1, "duration": 3 }
    ]));
    let sharp: Vec<[u8; 3]> = [12, 20, 35].map(|k| at(&s.frame(k).1, W / 2, H / 2)).to_vec();
    assert!(sharp[0][0] + 10 < sharp[2][0], "it goes on: {sharp:?}");
    s.ws = Workspace::new(&s.root).unwrap();
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.watch_live();
    s.ws.live_playing(true);
    let started = s.ws.frame_decoders_started();
    let mut live = Vec::new();
    for k in 0..40 {
        let px = s.ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        live.push(px[(H / 2 * W + W / 2) * 4]);
        // As the preview does: once a frame is out, what comes next is opened.
        if k % 5 == 0 {
            s.ws.live_ahead(&film, k, || false).unwrap();
        }
        assert!(s.ws.frame_decoders_started() - started <= 2, "frame {k}: {} decoders", s.ws.frame_decoders_started() - started);
    }
    assert_eq!(s.ws.frame_decoders_started() - started, 2);
    for (k, sharp) in [12, 20, 35].into_iter().zip(&sharp) {
        assert!(live[k].abs_diff(sharp[0]) <= 2, "frame {k}: {} and {sharp:?}", live[k]);
    }
}

#[test]
fn an_effect_sheet_of_a_scene_shows_its_video() {
    let mut s = Studio::new("sheet");
    ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=c=0xff0000:s=64x36:r=10:d=2", "-c:v", "ffv1", "-pix_fmt", "bgr0", "red.mkv"]);
    let red = s.call("media_import", json!({ "path": "red.mkv" })).unwrap()["hash"].as_str().unwrap().to_string();
    s.edit(json!([{ "op": "set_scene", "layer": "a", "scene": { "camera": { "eye": [0, 0.5, 1.5], "at": [0, 0.5, 0] }, "parts": { "screen": { "shape": "box", "size": [1.6, 0.9, 0.05], "glow": 1, "video": { "media": red } } } } }]));
    s.call("effect_test", json!({ "effect": "glow", "layer": "a", "output": "sheet.png" })).unwrap();
    let sheet = ffmpeg(&s.root, &["-i", "sheet.png", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let red = sheet.chunks_exact(3).filter(|p| p[0] > 180 && p[1] < 80 && p[2] < 80).count();
    assert!(red > 1000, "{red} red pixels on the sheet");
}

/// Playing on through a loop's beginning, a held end and a scene that nobody sees: no frame waits for a
/// decoder, and none is opened for what is behind a clip.
#[test]
fn loops_held_ends_and_covered_scenes_play_live() {
    let mut s = Studio::new("live-ends");
    ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=black:s=320x180:r=10:d=1.5,format=gray,geq=lum='40+N*8'", "-c:v", "libx264", "-preset", "veryfast", "-crf", "8", "-g", "15", "-pix_fmt", "yuv420p", "short.mp4"]);
    let short = s.call("media_import", json!({ "path": "short.mp4" })).unwrap()["hash"].as_str().unwrap().to_string();
    let scene = |end: &str| json!({ "camera": { "eye": [0, 0.5, 3], "at": [0, 0.5, 0] }, "parts": { "screen": { "shape": "box", "size": [1.6, 0.9, 0.05], "glow": 1, "video": { "media": short, "end": end } } } });
    s.edit(json!([
        { "op": "remove_clip", "id": "film" },
        { "op": "add_vector", "id": "long", "path": "M0 0H1V1H0Z", "x": 0, "y": 0, "start": 0, "duration": 6 },
        { "op": "set_scene", "layer": "a", "scene": scene("loop") }
    ]));
    for end in ["loop", "hold"] {
        if end == "hold" {
            s.edit(json!([{ "op": "set_scene", "layer": "a", "scene": scene("hold") }]));
        }
        let mut ws = Workspace::without_cache(&s.root).unwrap();
        let film = ws.live_film(P, None).unwrap();
        ws.watch_live();
        ws.live_playing(true);
        for k in 0..55 {
            let opened = ws.frame_decoders_started();
            ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
            assert!(k == 0 || ws.frame_decoders_started() == opened, "{end}: frame {k} waited for a decoder");
            if k % 5 == 0 {
                ws.live_ahead(&film, k, || false).unwrap();
            }
        }
        // Held, there is nothing more to open but one that stands by.
        assert!(end == "loop" || ws.frame_decoders_started() <= 2, "{}", ws.frame_decoders_started());
    }
    // Under a clip that fills the picture.
    let green = s.call("media_import", json!({ "path": "film.mkv" })).unwrap()["hash"].as_str().unwrap().to_string();
    s.edit(json!([{ "op": "add_clip", "id": "over", "media": green, "stream": "video", "start": 0, "duration": 2 }, { "op": "set_layer", "layer": "a", "below_track": 0, "duration": 2 }]));
    let mut ws = Workspace::without_cache(&s.root).unwrap();
    let film = ws.live_film(P, None).unwrap();
    ws.watch_live();
    for k in 0..15 {
        ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        ws.live_ahead(&film, k, || false).unwrap();
    }
    assert_eq!(ws.frame_decoders_started(), 1, "that of the clip alone");
}

#[test]
fn a_draft_is_the_same_film_smaller_and_changes_nothing_of_the_full_one() {
    let mut s = Studio::new("draft");
    s.edit(json!([
        { "op": "set_scene", "layer": "a", "scene": { "camera": { "eye": [0, 0.8, 4], "at": [0, 0.5, 0] }, "ground": { "kind": "table" }, "parts": { "box": { "shape": "box", "size": [0.8, 0.8, 0.8], "color": "#e02020" }, "ball": { "shape": "ball", "size": [0.5, 0.5, 0.5], "at": [0.9, 0, 0], "color": "#2020e0" } } } },
        { "op": "set_keyframes", "layer": "a", "property": "scene", "param": "box.turn", "keys": [{ "at": 0, "value": [0, 0, 0] }, { "at": 2, "value": [0, 90, 0] }] },
        { "op": "set_shutter", "layer": "a", "shutter": 180 },
        { "op": "add_text", "id": "t", "text": "DRAFT", "font": "DM Sans Bold", "size_px": 24, "x": 10, "y": 30, "color": "#ffffff" }
    ]));
    let range = |s: &mut Studio, output: &str, more: Value| {
        let mut args = json!({ "start": 0, "end": "2/5", "output": output, "frame_hashes": true, "overwrite": true, "clean": true });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        s.call("render_range", args).unwrap()
    };
    let pixels = |s: &Studio, file: &str, size: &str| ffmpeg(&s.root, &["-i", file, "-vf", &format!("scale={size}:flags=area"), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let full = range(&mut s, "full.mkv", json!({}));
    let draft = range(&mut s, "draft.mkv", json!({ "scale": 0.33 }));
    assert_eq!((&draft["width"], &draft["height"], &draft["end_frame"], &draft["audio_sha256"]), (&json!(64), &json!(36), &full["end_frame"], &full["audio_sha256"]));
    assert!(draft["draft"].as_str().unwrap().contains("The finished film is 192x108") && full["draft"].is_null(), "{draft}");
    // Frame for frame the film, but for what is coarser in the scene.
    let (large, small) = (pixels(&s, "full.mkv", "64:36"), pixels(&s, "draft.mkv", "64:36"));
    assert_eq!(large.len(), small.len());
    let off: u64 = large.iter().zip(&small).map(|(a, b)| a.abs_diff(*b) as u64).sum();
    assert!(off < 4 * large.len() as u64, "{} on average", off as f64 / large.len() as f64);
    assert_ne!(draft["frame_hashes"][0], draft["frame_hashes"][3], "it moves");

    // A scene that is moved and made smaller as a layer, in a group, beside another and with an effect file, is where it is in the film.
    s.edit(json!([
        { "op": "set_scene", "layer": "a", "scene": { "ground": { "kind": "none" }, "parts": { "ball": null } } },
        { "op": "set_keyframes", "layer": "a", "property": "position", "keys": [{ "at": 0, "value": { "x": 50, "y": -20 } }, { "at": 1, "value": { "x": 20, "y": 10 } }] },
        { "op": "set_keyframes", "layer": "a", "property": "scale", "keys": [{ "at": 0, "value": 0.6 }] },
        { "op": "add_effect", "layer": "a", "effect": "colour_adjust", "params": { "temperature": 0.1 } },
        { "op": "set_layer", "layer": "a", "group": "both" },
        { "op": "set_group", "group": "both", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": -14, "y": 6 } }] }, { "property": "scale", "keys": [{ "at": 0, "value": 1.2 }] }] },
        { "op": "set_scene", "layer": "b", "scene": { "camera": { "eye": [0, 0.5, 4], "at": [0, 0.5, 0] }, "parts": { "ball": { "shape": "ball", "size": [0.4, 0.4, 0.4], "color": "#2020e0", "at": [-0.9, 0, 0] } } } }
    ]));
    let boxed = |px: &[u8], k: usize, wanted: fn(&[u8]) -> bool| {
        let frame = &px[k * 64 * 36 * 3..][..64 * 36 * 3];
        let at: Vec<(usize, usize)> = frame.chunks_exact(3).enumerate().filter(|(_, p)| wanted(p)).map(|(i, _)| (i % 64, i / 64)).collect();
        assert!(at.len() > 8, "it is there: {} pixels", at.len());
        [at.iter().map(|p| p.0).min(), at.iter().map(|p| p.0).max(), at.iter().map(|p| p.1).min(), at.iter().map(|p| p.1).max()].map(Option::unwrap)
    };
    let film = range(&mut s, "moved.mkv", json!({}));
    for (file, more) in [("moved-draft.mkv", json!({ "scale": 0.33 })), ("moved-draft.mp4", json!({ "scale": 0.33, "quality": "high" }))] {
        range(&mut s, file, more);
        let (large, small) = (pixels(&s, "moved.mkv", "64:36"), pixels(&s, file, "64:36"));
        for k in [0, 3] {
            let red: fn(&[u8]) -> bool = |p| p[0] > 110 && p[1] < 90 && p[2] < 90;
            let blue: fn(&[u8]) -> bool = |p| p[2] > 110 && p[0] < 90 && p[1] < 90;
            for wanted in [red, blue] {
                let (a, b) = (boxed(&large, k, wanted), boxed(&small, k, wanted));
                assert!(a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 1), "{file}, frame {k}: {a:?} in the film, {b:?} in the draft");
            }
        }
    }
    let full = film;

    // The same engine draws the full film as before, also with the cache.
    assert_eq!(range(&mut s, "again.mkv", json!({}))["frame_hashes"], full["frame_hashes"]);
    assert_eq!(range(&mut s, "again.mkv", json!({ "scale": 1 }))["frame_hashes"], full["frame_hashes"]);
    range(&mut s, "draft.mp4", json!({ "scale": 0.5, "clean": false }));
    assert_eq!(range(&mut s, "again.mkv", json!({ "clean": false }))["frame_hashes"], full["frame_hashes"]);
    for wrong in [0.0, 0.05, 1.5, -1.0] {
        let e = s.call("render_range", json!({ "output": "no.mp4", "scale": wrong })).unwrap_err();
        assert!(e.message.contains("scale is from 0.1 to 1"), "{e}");
    }
}

#[test]
fn every_pixel_of_the_film_counts_in_a_draft() {
    let mut s = Studio::new("lines");
    // Lines one pixel wide, across and down, at distances that meet every place of a smaller grid.
    let path: String = (0..26).map(|i| format!("M{} 0h1v108h-1z", 3 + i * 7)).chain((0..9).map(|i| format!("M0 {}h192v1h-192z", 5 + i * 11))).collect();
    s.edit(json!([{ "op": "add_vector", "id": "back", "path": "M0 0H192V108H0Z", "fill": "#000000" }, { "op": "add_vector", "id": "lines", "path": path, "fill": "#ffffff" }]));
    let full = s.frame(0).1;
    for scale in [0.52, 0.36, 0.2, 0.1] {
        let made = s.call("render_range", json!({ "start": 0, "end": "1/10", "output": "lines.mkv", "overwrite": true, "scale": scale })).unwrap();
        let (w, h) = (made["width"].as_u64().unwrap() as usize, made["height"].as_u64().unwrap() as usize);
        let draft = ffmpeg(&s.root, &["-i", "lines.mkv", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
        assert_eq!(draft.len(), w * h * 3);
        // How much of pixel `k` of the film lies under pixel `i` of the draft.
        let under = |i: usize, k: usize, ratio: f64| (((i + 1) as f64 * ratio).min((k + 1) as f64) - (i as f64 * ratio).max(k as f64)).max(0.0);
        let (across, down) = (W as f64 / w as f64, H as f64 / h as f64);
        for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
            let mean: f64 = (0..H).flat_map(|b| (0..W).map(move |a| (a, b))).filter(|(a, b)| under(x, *a, across) > 0.0 && under(y, *b, down) > 0.0).map(|(a, b)| under(x, a, across) * under(y, b, down) * at(&full, a, b)[0] as f64).sum::<f64>() / (across * down);
            let got = draft[(y * w + x) * 3] as f64;
            assert!((got - mean).abs() <= 1.5, "scale {scale} at {x}, {y}: {got}, and the film has {mean} there");
        }
    }
}

#[test]
fn a_long_export_says_so_before_it_begins() {
    let s = Studio::new("long");
    let mut ws = Workspace::new(&s.root).unwrap();
    let mut call = |tool: &str, mut args: Value| {
        args["project"] = json!("long.toma");
        ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap())
    };
    call("project_create", json!({ "width": W, "height": H, "frame_rate": 30 })).unwrap();
    // Five minutes: a scene that moves in the middle, and before and after it a title alone.
    call("edit_apply", json!({ "expected_revision": 0, "ops": [
        { "op": "add_text", "id": "t", "text": "LONG", "font": "DM Sans Bold", "size_px": 24, "x": 10, "y": 30, "start": 0, "duration": 300 },
        { "op": "set_scene", "layer": "a", "scene": { "ground": { "kind": "table" }, "parts": { "box": { "shape": "box", "color": "#e02020" }, "ball": { "shape": "ball", "at": [1, 0, 0] } } } },
        { "op": "set_layer", "layer": "a", "start": 2, "duration": 296 },
        { "op": "set_keyframes", "layer": "a", "property": "scene", "param": "box.turn", "keys": [{ "at": 0, "value": [0, 0, 0] }, { "at": 296, "value": [0, 3000, 0] }] }
    ] })).unwrap();
    let began = std::time::Instant::now();
    // With a graphics card it is no long export.
    let software = call("render_png", json!({ "frame": 0, "output": "one.png" })).unwrap()["adapter"]["software"] == json!(true);
    if software {
        let e = call("render_range", json!({ "output": "whole.mkv", "minutes": 1 })).unwrap_err();
        assert!(e.code == Code::InvalidRequest && e.message.contains("Nothing was drawn") && e.message.contains("Tell the person"), "{e}");
        assert!(e.message.contains("on this computer, which draws without a graphics card") && e.message.contains("scale: 0.33"), "{e}");
        assert!(began.elapsed().as_secs() < 60, "{:?} to find out", began.elapsed());
    }
    assert!(std::fs::read_dir(&s.root).unwrap().all(|f| !f.unwrap().file_name().to_string_lossy().contains("whole.mkv")), "nothing is left behind");

    // What was drawn to find out is in no film: the same frames with an estimate, with the cache, and without one.
    let part = |more: Value| {
        let mut args = json!({ "start": 1, "end": "5/2", "output": "part.mkv", "overwrite": true, "frame_hashes": true });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let first = call("render_range", part(json!({}))).unwrap();
    let clean = call("render_range", part(json!({ "minutes": 0, "clean": true }))).unwrap();
    assert_eq!(first["frame_hashes"], clean["frame_hashes"]);
    // All of it is in the cache now, so nothing is long about it.
    let again = call("render_range", part(json!({ "minutes": 1 }))).unwrap();
    assert_eq!((&again["frame_hashes"], &again["reuse"]["rendered"]), (&first["frame_hashes"], &json!(0)));
}

/// Films of layers alone, or with a scene between two shots, have no hole where there is no clip.
#[test]
fn only_a_picture_with_nothing_in_it_is_said_to_be_empty() {
    let mut s = Studio::new("gap");
    let ball = json!({ "parts": { "ball": { "shape": "ball" } } });
    let warned = |s: &mut Studio| -> Vec<String> {
        let seen = s.call("timeline_inspect", json!({})).unwrap();
        seen["warnings"].as_array().unwrap().iter().filter_map(|w| w.as_str()).filter(|w| w.contains("empty")).map(String::from).collect()
    };
    // The film ends after two seconds, the scene goes on for two more.
    s.edit(json!([{ "op": "set_scene", "layer": "ball", "scene": ball }, { "op": "set_layer", "layer": "ball", "start": 1, "duration": 3 }]));
    assert!(warned(&mut s).is_empty());
    // It comes half a second after the clip has gone, and something else holds the end.
    s.edit(json!([{ "op": "set_layer", "layer": "ball", "start": "5/2", "duration": 1 }, { "op": "add_vector", "id": "back", "path": "M0 0H9V9H0Z", "fill": "#ffffff", "start": 4, "duration": 1 }]));
    assert_eq!(warned(&mut s), ["the picture is empty in frames 20 .. 25: no video clip and no layer shows there, so it is black", "the picture is empty in frames 35 .. 40: no video clip and no layer shows there, so it is black"]);
    let made = s.call("render_range", json!({ "output": "gap.mkv" })).unwrap();
    assert_eq!(made["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains("empty")).count(), 2);
    // One that is hidden shows nothing.
    s.edit(json!([{ "op": "set_layer", "layer": "ball", "hidden": true }]));
    assert_eq!(warned(&mut s), ["the picture is empty in frames 20 .. 40: no video clip and no layer shows there, so it is black"]);
    // One without an end is there all the time.
    s.edit(json!([{ "op": "add_vector", "id": "all", "path": "M0 0H9V9H0Z", "fill": "#ffffff" }]));
    assert!(warned(&mut s).is_empty());
}

/// The length a film was to have is a goal: that it ends elsewhere is said by the edit, the timeline and the export.
#[test]
fn a_film_that_misses_its_target_says_so() {
    let mut s = Studio::new("target");
    let missed = |done: &Value, list: &str| done[list].as_array().into_iter().flatten().filter_map(|n| n.as_str()).find(|n| n.contains("its target")).map(String::from);
    let done = s.edit(json!([{ "op": "set_target_duration", "duration": "43/20" }]));
    let said = "the film ends at 2.000 s, 0.150 s (2 frames) before its target of 2.150 s; the target is a goal and adds nothing: to fill it, make the last clip or layer longer";
    assert_eq!(missed(&done, "notes").as_deref(), Some(said));
    let seen = s.call("timeline_inspect", json!({})).unwrap();
    assert_eq!((missed(&seen, "warnings").as_deref(), &seen["frames"]), (Some(said), &json!(20)));
    assert_eq!(missed(&s.call("render_range", json!({ "output": "all.mkv" })).unwrap(), "warnings").as_deref(), Some(said));
    // A part of it is as long as was asked.
    assert_eq!(missed(&s.call("render_range", json!({ "output": "part.mkv", "end": 1 })).unwrap(), "warnings"), None);
    // Far from it while the film grows, that is no news. Near it, it is, on both sides, and exactly there it is done.
    let layer = |to: &str| json!([{ "op": "set_layer", "layer": "last", "duration": to }]);
    s.edit(json!([{ "op": "set_target_duration", "duration": 30 }]));
    assert_eq!(missed(&s.edit(json!([{ "op": "add_vector", "id": "last", "path": "M0 0H9V9H0Z", "fill": "#ffffff", "start": 0, "duration": 9 }])), "notes"), None);
    let after = s.edit(layer("61/2"));
    assert!(missed(&after, "notes").unwrap().contains("0.500 s (5 frames) after its target of 30.000 s; the target is a goal and cuts nothing"));
    assert_eq!(missed(&s.edit(layer("30")), "notes"), None);
    assert_eq!(missed(&s.call("timeline_inspect", json!({})).unwrap(), "warnings"), None);
}

/// Copies of one part, each with a colour or a cell of a sheet of its own, and cells that go on with time.
#[test]
fn one_part_is_seen_at_many_places_each_with_its_own_picture() {
    let mut s = Studio::new("copies");
    // Four cells: red, green, blue, white.
    ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=red:s=64x64", "-f", "lavfi", "-i", "color=lime:s=64x64", "-f", "lavfi", "-i", "color=blue:s=64x64", "-f", "lavfi", "-i", "color=white:s=64x64", "-filter_complex", "[0][1]hstack[a];[2][3]hstack[b];[a][b]vstack", "-frames:v", "1", "-pix_fmt", "rgb24", "sheet.png"]);
    let sheet = s.call("asset_import", json!({ "path": "sheet.png", "kind": "image" })).unwrap()["hash"].as_str().unwrap().to_string();
    // Two by two, right in front: each fills a quarter of the picture's height, and glows as it is.
    s.edit(json!([
        { "op": "set_scene", "layer": "wall", "scene": { "camera": { "eye": [0, 1, 10], "at": [0, 1, 0], "fov": 30 },
            "parts": { "tile": { "shape": "box", "size": [1, 1, 0.01], "round": 0, "glow": 1, "picture": sheet, "sheet": { "columns": 2, "rows": 2 }, "copies": { "grid": { "count": [2, 2, 1] } } } } } },
        { "op": "set_layer", "layer": "wall", "start": 0, "duration": 2 }
    ]));
    let quarters = |px: &[u8]| [(86, 44), (106, 44), (86, 64), (106, 64)].map(|(x, y)| at(px, x, y).map(|v| v > 128));
    let (red, green, blue, white) = ([true, false, false], [false, true, false], [false, false, true], [true; 3]);
    let still = s.frame(3);
    assert_eq!(quarters(&still.1), [red, green, blue, white]);
    let film = |c: [u8; 3]| c.iter().zip(GREEN).all(|(a, b)| a.abs_diff(b) < 8);
    assert!(film(at(&still.1, 20, 54)));
    // Each goes on by one a second.
    let done = s.edit(json!([{ "op": "set_keyframes", "layer": "wall", "property": "scene", "param": "tile.cell", "keys": [{ "at": 0, "value": 0 }, { "at": 2, "value": 2 }] }]));
    assert!(done["notes"].to_string().find("never").is_none(), "{done}");
    assert_eq!(s.frame(3).0, still.0);
    assert_eq!(quarters(&s.frame(13).1), [green, blue, white, red]);
    // With two cells to a copy it stays within its own.
    s.edit(json!([{ "op": "set_scene", "layer": "wall", "scene": { "parts": { "tile": { "sheet": { "frames": 2 } } } } }]));
    assert_eq!(quarters(&s.frame(3).1), [red, blue, red, blue]);
    assert_eq!(quarters(&s.frame(13).1), [green, white, green, white]);
    assert!(s.refused(json!([{ "op": "set_scene", "layer": "wall", "scene": { "parts": { "tile": { "sheet": null } } } }])).contains("has no sheet"));
    // Colours in turn, that glow too, and a place's own before them.
    s.edit(json!([
        { "op": "clear_keyframes", "layer": "wall", "property": "scene", "param": "tile.cell" },
        { "op": "set_scene", "layer": "wall", "scene": { "parts": { "tile": { "picture": null, "sheet": null, "color": "#ff0000", "copies": { "colors": ["#0000ff", "#00ff00"], "grid": null,
            "places": [{ "at": [-0.5, 1, 0] }, { "at": [0.5, 1, 0] }, { "at": [-0.5, 0, 0], "color": "#ffffff" }, { "at": [0.5, 0, 0], "turn": [0, 180, 0], "scale": 0.5 }] } } } } }
    ]));
    let px = s.frame(3).1;
    assert_eq!(quarters(&px)[..3], [blue, green, white]);
    // The last is half as large and stands on the ground: below its middle it is there, above it the film.
    assert!(at(&px, 106, 70)[1] > 128 && film(at(&px, 106, 58)), "{:?} {:?}", at(&px, 106, 70), at(&px, 106, 58));
}
#[test]
fn a_camera_over_the_top_is_the_same_alone_and_in_a_range() {
    let mut s = Studio::new("over");
    s.edit(json!([
        { "op": "set_scene", "layer": "street", "scene": { "camera": { "at": [0, 0, 0] }, "parts": {
            "front": { "shape": "box", "size": [0.4, 0.2, 0.4], "at": [0, 0, 1], "color": "#e02020" }, "back": { "shape": "box", "size": [0.4, 0.2, 0.4], "at": [0, 0, -1], "color": "#2020e0" } } } },
        { "op": "set_keyframes", "layer": "street", "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [0, 5, 3] }, { "at": 2, "value": [0, 5, -3] }] }
    ]));
    // What an edit says of it, once, and not when a roll rights it.
    let eyes = |s: &mut Studio, more: Value| s.edit(json!([{ "op": "set_keyframes", "layer": "street", "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [0, 5, 3] }, { "at": 2, "value": more }] }]))["notes"].to_string();
    assert!(!eyes(&mut s, json!([0, 5, 1])).contains("upside down"));
    let said = eyes(&mut s, json!([0, 5, -3]));
    assert!(said.contains("street") && said.contains("upside down from 1.") && said.contains("camera.roll"), "{said}");
    let moved = s.edit(json!([{ "op": "set_scene", "layer": "street", "scene": { "camera": { "fov": 31 } } }]));
    assert!(!moved["notes"].to_string().contains("upside down"), "told once");
    s.edit(json!([{ "op": "set_scene", "layer": "street", "scene": { "camera": { "fov": 30 } } }]));
    // Red stays below the middle and blue above it, all the way: the picture never turns round.
    let mut alone = Vec::new();
    for k in [19, 0, 9, 10, 11, 5, 15] {
        let (hash, px) = s.frame(k);
        let rows = |of: usize| (0..W * H).filter(|i| px[i * 3 + of] > 110 && px[i * 3 + 2 - of] < 90).map(|i| i / W).collect::<Vec<_>>();
        let middle = |rows: Vec<usize>| rows.iter().sum::<usize>() as f64 / rows.len() as f64;
        let (red, blue) = (middle(rows(0)), middle(rows(2)));
        assert!(red > blue + 15.0, "frame {k}: red at {red}, blue at {blue}");
        alone.push((k as usize, hash));
    }
    let range = s.call("render_range", json!({ "start": 0, "end": 2, "output": "out.mkv", "frame_hashes": true, "overwrite": true })).unwrap();
    for (k, hash) in alone {
        assert_eq!(range["frame_hashes"][k], json!(hash), "frame {k}");
    }
    // A roll is one of its values, and nothing is stored of one that is not there.
    let turned = s.frame(5).0;
    s.edit(json!([{ "op": "set_scene", "layer": "street", "scene": { "camera": { "roll": 90 } } }]));
    assert_ne!(s.frame(5).0, turned);
    s.edit(json!([{ "op": "set_scene", "layer": "street", "scene": { "camera": { "roll": 0 } } }]));
    assert_eq!(s.frame(5).0, turned);
}

/// Paints a square of the canvas red where the camera it follows sees the place (0.6, 0, 0.4).
const MARK: &str = r#"/* tomada effect
{ "name": "mark", "version": "1.0.0", "description": "A dot at one place of a scene.", "use_when": "In tests.", "fails_when": "Elsewhere.",
  "kind": "generator", "inputs": ["camera"] }
*/
fn effect(uv: vec2f) -> vec4f {
    let at = seen(vec3f(0.6, 0.0, 0.4));
    // The way there and the way back are one.
    let back = camera.eye + ray(at.xy) * length(vec3f(0.6, 0.0, 0.4) - camera.eye);
    let true_way = distance(back, vec3f(0.6, 0.0, 0.4)) < 0.01;
    let there = length((uv - at.xy) * size) < 3.0 && at.z > 0.0 && true_way;
    return vec4f(1.0, 0.0, 0.0, select(0.0, 1.0, there));
}
"#;

#[test]
fn an_effect_sees_through_the_camera_of_the_scene_it_follows() {
    let mut s = Studio::new("follows");
    s.call("effect_create", json!({ "source": MARK })).unwrap();
    let refused = |s: &mut Studio, ops: Value| s.call("edit_apply", json!({ "expected_revision": s.head, "ops": ops })).unwrap_err().message;
    let scene = json!({ "op": "set_scene", "layer": "room", "scene": { "camera": { "at": [0, 0, 0], "fov": 40, "roll": 20 }, "parts": { "dot": { "shape": "ball", "size": [0.16, 0.16, 0.16], "at": [0.6, -0.08, 0.4], "color": "#2020e0" } } } });
    let keys = json!({ "op": "set_keyframes", "layer": "room", "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [0, 3, 4] }, { "at": 1, "value": [0.2, 4, -3], "ease": "smooth" }] });
    // What it follows may come after it in one edit; it needs one, and one that is a scene.
    assert!(refused(&mut s, json!([{ "op": "add_vector", "id": "dot", "effect": "mark" }])).contains("say which with follow"));
    assert!(refused(&mut s, json!([{ "op": "add_vector", "id": "dot", "effect": "mark", "follow": "room" }])).contains("there is no such layer"));
    assert!(refused(&mut s, json!([scene, { "op": "add_vector", "id": "dot", "effect": "sparks", "follow": "room" }])).contains("takes no camera"));
    s.edit(json!([{ "op": "add_vector", "id": "dot", "effect": "mark", "follow": "room" }, scene, keys, { "op": "set_layer", "layer": "room", "start": "1/2" }]));
    // Over the scene, to be seen on its ball.
    s.edit(json!([{ "op": "remove_layer", "id": "dot" }, { "op": "add_vector", "id": "dot", "effect": "mark", "follow": "room" }]));
    // Red lies on the blue ball all along the move, over the top too, before it begins and after it is done.
    let middle = |px: &[u8], of: usize| {
        let on: Vec<usize> = (0..W * H).filter(|i| px[i * 3 + of] > 120 && px[i * 3 + 2 - of] < 90).collect();
        assert!(!on.is_empty(), "nothing of colour {of}");
        (on.iter().map(|i| i % W).sum::<usize>() as f64 / on.len() as f64, on.iter().map(|i| i / W).sum::<usize>() as f64 / on.len() as f64)
    };
    let mut hashes = Vec::new();
    for k in [19, 5, 10, 8, 12, 15] {
        let (hash, px) = s.frame(k);
        let red = middle(&px, 0);
        s.edit(json!([{ "op": "set_layer", "layer": "dot", "hidden": true }]));
        let blue = middle(&s.frame(k).1, 2);
        s.edit(json!([{ "op": "set_layer", "layer": "dot", "hidden": false }]));
        assert!((red.0 - blue.0).abs() < 2.0 && (red.1 - blue.1).abs() < 2.0, "frame {k}: red at {red:?}, blue at {blue:?}");
        hashes.push((k as usize, hash));
    }
    let range = s.call("render_range", json!({ "start": 0, "end": 2, "output": "out.mkv", "frame_hashes": true, "overwrite": true, "clean": true })).unwrap();
    hashes.iter().for_each(|(k, hash)| assert_eq!(range["frame_hashes"][k], json!(hash), "frame {k}"));
    // Hidden, the scene still lends its camera, and so it does to its follower drawn alone.
    let red = [12, 8].map(|k| middle(&s.frame(k).1, 0));
    s.edit(json!([{ "op": "set_layer", "layer": "room", "hidden": true }]));
    assert_eq!([12, 8].map(|k| middle(&s.frame(k).1, 0)), red);
    // What its camera does then is a change that was expected.
    let hidden = s.head;
    s.edit(json!([{ "op": "set_scene", "layer": "room", "scene": { "camera": { "fov": 50 } } }]));
    let told = s.call("render_compare", json!({ "a": hidden, "b": s.head, "start": "1/2", "end": 1 })).unwrap();
    assert!(told["unexpected_frames"] == json!([]) && told["affected_frames"] != json!([]), "{told}");
    s.edit(json!([{ "op": "set_scene", "layer": "room", "scene": { "camera": { "fov": 40 } } }]));
    s.call("render_png", json!({ "frame": 12, "only": [{ "layer": "dot" }], "output": "alone.png" })).unwrap();
    // It cannot be taken away from under it, but with it, and undo brings both back.
    let said = refused(&mut s, json!([{ "op": "remove_layer", "id": "room" }]));
    assert!(said.contains("\"dot\"") && said.contains("follows the camera of \"room\"") && said.contains("remove_effect"), "{said}");
    let before = s.frame(12).0;
    s.edit(json!([{ "op": "remove_layer", "id": "room" }, { "op": "remove_layer", "id": "dot" }]));
    s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!(s.frame(12).0, before);
    // Another scene to follow, on a clip as well, and back again.
    s.edit(json!([{ "op": "set_scene", "layer": "other", "scene": { "camera": { "eye": [0, 0, 9], "at": [0, 0, 0] } } }, { "op": "update_effect", "layer": "dot", "id": "dot", "follow": "other" }, { "op": "add_effect", "clip": "film", "effect": "mark", "id": "m", "follow": "room" }]));
    assert_ne!(s.frame(12).0, before);
    s.edit(json!([{ "op": "update_effect", "clip": "film", "id": "m", "follow": "other" }]));
    let both = s.frame(12).0;
    for _ in 0..2 {
        s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    }
    assert_eq!(s.frame(12).0, before);
    assert_ne!(both, before);
    // An effect that begins to follow a scene changes only the frames it is on.
    s.edit(json!([{ "op": "remove_layer", "id": "dot" }, { "op": "split_clip", "id": "film", "at": 1, "new_id": "rest" }]));
    let without = s.head;
    s.edit(json!([{ "op": "add_effect", "clip": "film", "effect": "mark", "id": "m", "follow": "room" }]));
    let told = s.call("render_compare", json!({ "a": without, "b": s.head, "start": "4/5", "end": "6/5" })).unwrap();
    assert!(told["unexpected_frames"] == json!([]) && told["affected_frames"] == json!([[8, 10]]), "{told}");
    assert_eq!(s.call("project_replay", json!({})).unwrap()["head_revision"], json!(s.head));
}

/// What an engine before this one had no room for is stored with a field that it doesn't know, so that it refuses
/// the project and doesn't fail when it draws. A scene that would fit there is stored as it always was.
#[test]
fn a_scene_too_large_for_older_engines_says_so_in_the_project() {
    let mut s = Studio::new("large");
    let balls = |n: usize| (0..n).map(|i| (format!("b{i}"), json!({ "shape": "ball", "scale": 0.1, "at": [i % 8, i / 8, 0] }))).collect::<serde_json::Map<String, Value>>();
    let large = |s: &mut Studio| s.call("project_status", json!({ "detail": "full" })).unwrap()["state"].to_string().contains("\"large\"");
    s.edit(json!([{ "op": "set_scene", "layer": "crowd", "scene": { "parts": balls(40) } }, { "op": "set_layer", "layer": "crowd", "start": 0, "duration": 2 }]));
    assert!(!large(&mut s));
    // 64 balls as fine as they once were have 1.3 million triangles. What the agent says of it itself doesn't count.
    let done = s.edit(json!([{ "op": "set_scene", "layer": "crowd", "scene": { "parts": balls(64), "large": false } }]));
    assert!(large(&mut s) && done["ops"][0]["scene"]["large"] == json!(true), "{done}");
    let used = s.call("layer_inspect", json!({ "layer": "crowd" })).unwrap()["scene_use"].clone();
    assert!(used["triangles"].as_u64().unwrap() < 100_000 && used["full"].is_null(), "{used}");
    s.frame(3);
    let none: serde_json::Map<String, Value> = (40..64).map(|i| (format!("b{i}"), Value::Null)).collect();
    s.edit(json!([{ "op": "set_scene", "layer": "crowd", "scene": { "parts": none } }]));
    assert!(!large(&mut s));
}

/// More videos than an engine had room for before: each read small, shown at its place, and alike in a preview and an export.
#[test]
fn a_wall_of_six_videos_plays() {
    let mut s = Studio::new("six");
    let colors = ["red", "lime", "blue", "white", "yellow", "cyan"];
    let mut parts = serde_json::Map::new();
    for (i, color) in colors.iter().enumerate() {
        // Each turns black after a second.
        let file = format!("v{i}.mp4");
        ffmpeg(&s.root, &["-f", "lavfi", "-i", &format!("color={color}:s=640x360:r=10:d=1[a];color=black:s=640x360:r=10:d=1[b];[a][b]concat"), "-c:v", "libx264", "-pix_fmt", "yuv420p", &file]);
        let media = s.call("media_import", json!({ "path": file })).unwrap()["hash"].as_str().unwrap().to_string();
        parts.insert(format!("p{i}"), json!({ "shape": "box", "size": [1.6, 0.9, 0.02], "round": 0, "glow": 1, "at": [(i % 3) as f64 * 1.7 - 1.7, 1.0 - (i / 3) as f64, 0], "video": { "media": media } }));
    }
    s.edit(json!([
        { "op": "set_scene", "layer": "wall", "scene": { "camera": { "eye": [0, 0.95, 5], "at": [0, 0.95, 0] }, "parts": parts } },
        { "op": "set_layer", "layer": "wall", "start": 0, "duration": 2 }
    ]));
    // An engine that has room for four knows no such field, and says that the project is too new.
    let state = s.call("project_status", json!({ "detail": "full" })).unwrap()["state"].to_string();
    assert!(state.contains("\"large\":true"), "{state}");
    let lit = |px: &[u8]| (0..6).map(|i| at(px, 96 + (i % 3) * 68 - 68, if i / 3 == 0 { 30 } else { 74 }).map(|v| v > 128)).collect::<Vec<_>>();
    let (_, now) = s.frame(5);
    assert_eq!(lit(&now), [[true, false, false], [false, true, false], [false, false, true], [true; 3], [true, true, false], [false, true, true]]);
    assert_eq!(lit(&s.frame(15).1), [[false; 3]; 6]);
    s.call("render_range", json!({ "output": "out.mkv" })).unwrap();
    let film = ffmpeg(&s.root, &["-i", "out.mkv", "-vf", "select=eq(n\\,5)", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    assert!(film.iter().zip(&now).all(|(a, b)| a.abs_diff(*b) <= 1));
}

/// 41 pictures from a camera are one scene, and an engine from before that is told by a field that it doesn't know.
#[test]
fn forty_one_photographs_fit_into_one_scene() {
    let mut s = Studio::new("photographs");
    let mut parts = serde_json::Map::new();
    for i in 0..41 {
        ffmpeg(&s.root, &["-f", "lavfi", "-i", &format!("color=0x{:02x}80{:02x}:s=1800x1200", i * 6, 255 - i * 6), "-frames:v", "1", "p.png"]);
        let hash = s.call("asset_import", json!({ "path": "p.png", "kind": "image" })).unwrap()["hash"].as_str().unwrap().to_string();
        parts.insert(format!("p{i}"), json!({ "shape": "box", "size": [0.9, 0.6, 0.02], "at": [i % 8, (i / 8) as f64 * 0.7, 0], "picture": hash, "glow": 1 }));
    }
    let done = s.edit(json!([{ "op": "set_scene", "layer": "wall", "scene": { "parts": parts } }, { "op": "set_layer", "layer": "wall", "start": 0, "duration": 2 }]));
    let scene = &done["ops"][0]["scene"];
    assert!(scene["more_pictures"] == json!(true) && scene.get("large").is_none(), "{scene}");
    let used = s.call("layer_inspect", json!({ "layer": "wall" })).unwrap()["scene_use"].clone();
    assert!(used["picture_pixels"].as_u64().unwrap() < 20_000_000 && used["full"].is_null(), "{used}");
    s.frame(3);
    let none: serde_json::Map<String, Value> = (30..41).map(|i| (format!("p{i}"), Value::Null)).collect();
    s.edit(json!([{ "op": "set_scene", "layer": "wall", "scene": { "parts": none } }]));
    assert!(!s.call("project_status", json!({ "detail": "full" })).unwrap()["state"].to_string().contains("more_pictures"));
}

/// A page that lies on a table shows its picture on top, the right way up, and has its own colour elsewhere.
#[test]
fn a_page_on_a_table_shows_its_picture_on_top() {
    let mut s = Studio::new("page");
    // Red above blue.
    ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=red:s=64x32", "-f", "lavfi", "-i", "color=blue:s=64x32", "-filter_complex", "[0][1]vstack", "-frames:v", "1", "-pix_fmt", "rgb24", "page.png"]);
    let page = s.call("asset_import", json!({ "path": "page.png", "kind": "image" })).unwrap()["hash"].as_str().unwrap().to_string();
    s.edit(json!([{ "op": "set_scene", "layer": "desk", "scene": { "camera": { "eye": [0, 3, 3], "at": [0, 0, 0], "fov": 40 },
        "parts": { "page": { "shape": "box", "size": [2, 0.4, 2], "round": 0, "glow": 1, "color": "#00ff00", "picture": page, "side": "top" } } } }, { "op": "set_layer", "layer": "desk", "start": 0, "duration": 2 }]));
    let px = s.frame(3).1;
    let main = |x: usize, y: usize| { let c = at(&px, x, y); (0..3).max_by_key(|i| c[*i]).unwrap() };
    // Far from the viewer the upper half, near the lower one, and below it the front of the box in its colour.
    assert_eq!([main(96, 36), main(96, 60), main(96, 80)], [0, 2, 1], "{:?}", [at(&px, 96, 36), at(&px, 96, 60), at(&px, 96, 80)]);
}

/// How much white there is over the green of the film, at 1.0 nothing else: the mean of a few pixels round there, as a
/// clear thing has a fine grain.
fn white(px: &[u8], w: usize, x: usize, y: usize) -> f64 {
    let all: Vec<f64> = (y - 4..y + 4).flat_map(|y| (x - 4..x + 4).map(move |x| px[(y * w + x) * 3] as f64)).collect();
    (all.iter().sum::<f64>() / all.len() as f64 - GREEN[0] as f64) / (255.0 - GREEN[0] as f64)
}

#[test]
fn what_lies_behind_shows_through_what_is_clear() {
    let mut s = Studio::new("clear");
    // White, there to 30 %. And white on the left with nothing on the right.
    let mut png = |name: &str, alpha: &dyn Fn(usize) -> u8| {
        std::fs::write(s.root.join("raw"), (0..64 * 64).flat_map(|i| [255, 255, 255, alpha(i % 64)]).collect::<Vec<u8>>()).unwrap();
        ffmpeg(&s.root, &["-f", "rawvideo", "-pix_fmt", "rgba", "-s", "64x64", "-i", "raw", name]);
        s.call("asset_import", json!({ "path": name, "kind": "image" })).unwrap()["hash"].clone()
    };
    let (faint, half) = (png("faint.png", &|_| 77), png("half.png", &|x| if x < 32 { 255 } else { 0 }));
    let pane = |picture: &Value, z: f64| json!({ "shape": "box", "size": [1, 1, 0.01], "round": 0, "picture": picture, "color": "#ff0000", "glow": 1, "clear": true, "at": [0, 0, z] });
    let camera = json!({ "eye": [0, 0.5, 4], "at": [0, 0.5, 0], "fov": 30 });
    let there = std::cell::Cell::new(false);
    let show = |s: &mut Studio, parts: Value| {
        if there.replace(true) {
            s.edit(json!([{ "op": "remove_layer", "id": "glass" }]));
        }
        s.edit(json!([{ "op": "set_scene", "layer": "glass", "scene": { "camera": camera, "parts": parts } }]));
        s.frame(0).1
    };
    // One, and several behind each other, that let through what the ones before them do.
    for (parts, wanted, off) in [
        (json!({ "a": pane(&faint, 0.0) }), 0.3, 0.02),
        (json!({ "a": pane(&faint, 0.0), "b": pane(&faint, -0.2) }), 0.51, 0.08),
        (json!({ "a": pane(&faint, 0.0), "b": pane(&faint, -0.2), "c": pane(&faint, 0.2) }), 0.66, 0.1),
    ] {
        let there = white(&show(&mut s, parts), W, W / 2, H / 2);
        assert!((there - wanted).abs() < off, "{there} for {wanted}");
    }
    // Copies of one part are told apart too.
    let mut many = pane(&faint, 0.0);
    many["copies"] = json!({ "grid": { "count": [1, 1, 5], "step": [1, 1, 0.15] } });
    let there = white(&show(&mut s, json!({ "a": many })), W, W / 2, H / 2);
    assert!((there - 0.83).abs() < 0.07, "{there} of five");
    // A picture of four rows that ends in nothing at its top: there it has nothing of its other end.
    std::fs::write(s.root.join("raw"), (0..16).flat_map(|i| [255, 255, 255, if i < 8 { 0 } else { 255 }]).collect::<Vec<u8>>()).unwrap();
    ffmpeg(&s.root, &["-f", "rawvideo", "-pix_fmt", "rgba", "-s", "4x4", "-i", "raw", "low.png"]);
    let low = s.call("asset_import", json!({ "path": "low.png", "kind": "image" })).unwrap()["hash"].clone();
    let px = show(&mut s, json!({ "a": pane(&low, 0.0) }));
    let (top, end) = (at(&px, W / 2, H / 2 - 24), at(&px, W / 2, H / 2 + 20));
    assert!(top.iter().zip(at(&px, 4, 4)).all(|(a, b)| a.abs_diff(b) <= 2) && end == [255; 3], "{top:?} at its top, {end:?} at its end");
    // Where there is nothing of it, all that lies behind shows, and none of the part's colour.
    let px = show(&mut s, json!({ "a": pane(&half, 0.0) }));
    assert_eq!((at(&px, W / 2 - 12, H / 2), at(&px, W / 2 + 12, H / 2)), ([255; 3], at(&px, 4, 4)));
    let mut solid = pane(&half, 0.0);
    solid["clear"] = Value::Null;
    let red = at(&show(&mut s, json!({ "a": solid })), W / 2 + 12, H / 2);
    assert!(red[0] > red[1] + 40, "{red:?}");

    // Glass: a box with one half-clear colour is there on every side, whichever is seen, and a ball all round. On a named
    // side a picture is alone, and the edit says that the others aren't drawn.
    for (turn, shape, more, there, said) in [
        ([0, 0, 0], "box", json!({}), 0.3, false),
        ([0, 90, 0], "box", json!({}), 0.3, false),
        ([90, 0, 0], "box", json!({}), 0.3, false),
        ([0, 180, 0], "ball", json!({ "wrap": true }), 0.3, false),
        ([0, 0, 0], "box", json!({ "side": "front" }), 0.3, true),
        ([0, 90, 0], "box", json!({ "side": "bottom" }), 0.0, true),
    ] {
        let mut part = pane(&faint, 0.0);
        part["size"] = json!([1, 1, 1]);
        part["turn"] = json!(turn);
        // Tipped over it goes round the middle of its lower side.
        part["at"] = json!([0, if turn[0] == 0 { 0.0 } else { 0.5 }, 0]);
        part["shape"] = json!(shape);
        part.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        s.edit(json!([{ "op": "remove_layer", "id": "glass" }]));
        let done = s.edit(json!([{ "op": "set_scene", "layer": "glass", "scene": { "camera": camera, "parts": { "a": part } } }])).to_string();
        let is = white(&s.frame(0).1, W, W / 2, H / 2);
        assert!((is - there).abs() < 0.02 && done.contains("take two parts") == said, "{shape} {turn:?} {more}: {is}, {done}");
    }

    // Without any picture `opacity` does it, on every side; with one it multiplies what is there, and where the picture
    // isn't clear for the part, the part's colour is as clear as all of it.
    let white_box = |turn: Value, more: Value| {
        let mut part = json!({ "shape": "box", "size": [1, 1, 1], "at": [0, if turn[0] == json!(0) { 0.0 } else { 0.5 }, 0], "turn": turn, "color": "#ffffff", "glow": 10, "opacity": 0.3 });
        part.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "a": part })
    };
    for (turn, more, there) in [
        ([0, 0, 0], json!({}), 0.3),
        ([0, 90, 0], json!({}), 0.3),
        ([90, 0, 0], json!({}), 0.3),
        ([0, 180, 0], json!({ "shape": "ball" }), 0.3),
        ([0, 0, 0], json!({ "opacity": 0.5, "picture": faint, "clear": true, "glow": 1 }), 0.15),
        ([0, 0, 0], json!({ "opacity": 0.5, "picture": faint, "clear": true, "glow": 1, "sheet": { "columns": 2, "rows": 2 } }), 0.15),
    ] {
        let is = white(&show(&mut s, white_box(json!(turn), more.clone())), W, W / 2, H / 2);
        assert!((is - there).abs() < 0.025, "{turn:?} {more}: {is} for {there}");
    }
    // Copies let through what the ones before them do, and a draft has eight steps of it.
    let copies = json!({ "size": [1, 1, 0.01], "copies": { "grid": { "count": [1, 1, 2], "step": [1, 1, 0.2] } } });
    let there = white(&show(&mut s, white_box(json!([0, 0, 0]), copies)), W, W / 2, H / 2);
    assert!((there - 0.51).abs() < 0.08, "{there} of two");
    show(&mut s, white_box(json!([0, 0, 0]), json!({})));
    s.call("render_range", json!({ "start": 0, "end": "1/10", "output": "glass.mkv", "scale": 0.5 })).unwrap();
    let px = ffmpeg(&s.root, &["-i", "glass.mkv", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let there = white(&px, W / 2, W / 4, H / 4);
    assert!((there - 0.25).abs() < 0.025, "{there} in a draft");
    let mut painted = |opacity: f64| white(&show(&mut s, white_box(json!([0, 0, 0]), json!({ "opacity": opacity, "picture": faint, "glow": 1 }))), W, W / 2, H / 2);
    let (whole, half) = (painted(1.0), painted(0.5));
    assert!(whole > 0.6 && (half / whole - 0.5).abs() < 0.03, "{half} of {whole}");

    // A draft has fewer steps, and no grain that would show with them.
    show(&mut s, json!({ "a": pane(&faint, 0.0) }));
    s.call("render_range", json!({ "start": 0, "end": "1/10", "output": "draft.mkv", "scale": 0.5 })).unwrap();
    let px = ffmpeg(&s.root, &["-i", "draft.mkv", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let there = white(&px, W / 2, W / 4, H / 4);
    assert!((there - 0.25).abs() < 0.02, "{there} in a draft");

    // It takes as much of the light as there is of it.
    let mut under = |clear: Option<bool>| {
        let mut parts = json!({ "floor": { "shape": "box", "size": [4, 0.1, 4], "at": [0, -0.1, 0], "color": "#ffffff", "rough": 1 } });
        if let Some(clear) = clear {
            parts["lid"] = json!({ "shape": "box", "size": [1.6, 0.01, 1.6], "round": 0, "picture": faint, "clear": clear, "at": [0, 0.8, 0] });
        }
        s.edit(json!([{ "op": "remove_layer", "id": "glass" }]));
        s.edit(json!([{ "op": "set_scene", "layer": "glass", "scene": { "camera": { "eye": [0, 0.4, 4], "at": [0, 0, 0], "fov": 20 }, "parts": parts } }]));
        at(&s.frame(0).1, W / 2, H / 2)[1]
    };
    let (dark, some, light) = (under(Some(false)), under(Some(true)), under(None));
    assert!(dark + 20 < some && some + 8 < light, "{dark}, {some} and {light}");
}

#[test]
fn a_clear_thing_that_moves_is_blurred_all_along_its_way() {
    let mut s = Studio::new("clear-blur");
    std::fs::write(s.root.join("raw"), [255u8, 255, 255, 77].repeat(16)).unwrap();
    ffmpeg(&s.root, &["-f", "rawvideo", "-pix_fmt", "rgba", "-s", "4x4", "-i", "raw", "faint.png"]);
    let faint = s.call("asset_import", json!({ "path": "faint.png", "kind": "image" })).unwrap()["hash"].clone();
    // Sixteen small ones one below the other, each in an order of its own, that go to the right by a third of the
    // picture in the time the shutter is open.
    let parts: serde_json::Map<String, Value> = (0..16).map(|k| (format!("p{k:02}"), json!({ "shape": "box", "round": 0, "size": [0.1, 0.05, 0.001], "picture": faint, "glow": 1, "clear": true, "at": [0, 0.97 - k as f64 * 0.0625, 0] }))).collect();
    s.edit(json!([{ "op": "set_scene", "layer": "glass", "scene": { "camera": { "eye": [0, 0.5, 4], "at": [0, 0.5, 0], "fov": 30 }, "parts": parts } }]));
    let keys: Vec<Value> = (0..16).map(|k| json!({ "op": "set_keyframes", "layer": "glass", "property": "scene", "param": format!("p{k:02}.at"), "keys": [{ "at": 0, "value": [-6, 0.97 - k as f64 * 0.0625, 0] }, { "at": 1, "value": [6, 0.97 - k as f64 * 0.0625, 0] }] })).collect();
    s.edit(json!(keys));
    s.edit(json!([{ "op": "set_shutter", "layer": "glass", "shutter": 360 }]));
    let px = s.frame(5).1;
    for k in 0..16 {
        let y = ((0.5 - (0.995 - k as f64 * 0.0625 - 0.5) / (2.0 * 4.0 * 15f64.to_radians().tan())) * H as f64) as usize;
        let row: Vec<f64> = (0..W).map(|x| at(&px, x, y)[0] as f64 - GREEN[0] as f64).map(|v| v.max(0.0)).collect();
        let all: f64 = row.iter().sum();
        let middle = row.iter().enumerate().map(|(x, v)| x as f64 * v).sum::<f64>() / all;
        let thirds: Vec<f64> = (0..3).map(|t| row[W / 2 - 30 + t * 20..W / 2 - 10 + t * 20].iter().sum::<f64>() / all).collect();
        assert!(all > 100.0 && (middle - W as f64 / 2.0).abs() < 6.0 && thirds.iter().all(|t| *t > 0.15), "{k}: {middle}, {thirds:?}, {all}");
    }
}

#[test]
fn a_model_is_as_clear_as_its_file_says_where_that_is_asked_for() {
    let mut s = Studio::new("clear-model");
    let dot = ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=c=white:s=4x4", "-frames:v", "1", "-pix_fmt", "rgb24", "-c:v", "png", "-f", "image2pipe", "-"]);
    let mut shown = |mode: &str, alpha: f64, clear: bool, opacity: f64| {
        let look = json!({ "name": "Pane", "alphaMode": mode, "pbrMetallicRoughness": { "baseColorFactor": [1, 1, 1, alpha], "baseColorTexture": { "index": 0 } }, "emissiveFactor": [1, 1, 1] });
        std::fs::write(s.root.join("pane.glb"), level_sheet(&dot, look)).unwrap();
        let file = s.call("asset_import", json!({ "path": "pane.glb", "kind": "model" })).unwrap();
        let mut part = json!({ "model": file["hash"], "at": [0, 0.3, 0], "opacity": opacity });
        if clear {
            part["clear"] = json!(true);
        }
        // Taken away first: of a part that stays as it is nothing is said again.
        s.edit(json!([{ "op": "set_scene", "layer": "m", "scene": { "camera": { "eye": [0, 2, 1.5], "at": [0, 0.3, 0], "fov": 36 }, "parts": { "m": null } } }]));
        let done = s.edit(json!([{ "op": "set_scene", "layer": "m", "scene": { "parts": { "m": part } } }])).to_string();
        let said = if done.contains("as solid as the rest") { "solid" } else if done.contains("clear changes nothing") { "nothing" } else { "" };
        (file["clear_materials"] == json!(["Pane"]), said, white(&s.frame(0).1, W, W / 2, H / 2))
    };
    // What glows as white as this is not quite 255 in the picture.
    let full = shown("OPAQUE", 1.0, false, 1.0).2;
    assert!(full > 0.9, "{full}");
    for ((mode, alpha, clear), (named, said, there)) in [
        (("BLEND", 0.3, false), (true, "solid", 1.0)),
        (("BLEND", 0.3, true), (true, "", 0.3)),
        // Cut out, it is there or not.
        (("MASK", 0.3, true), (true, "", 0.0)),
        (("MASK", 0.7, true), (true, "", 1.0)),
        // Said to be clear, with nothing that makes it so.
        (("BLEND", 1.0, false), (false, "", 1.0)),
        (("OPAQUE", 0.3, true), (false, "nothing", 1.0)),
    ] {
        // `opacity` multiplies all of that.
        for opacity in [1.0, 0.5] {
            let is = shown(mode, alpha, clear, opacity);
            assert!((is.0, is.1) == (named, said) && (is.2 - there * full * opacity).abs() < 0.03, "{mode} {alpha} {clear} {opacity}: {is:?}");
        }
    }
}
