//! `project_status` with `detail: "start"`: what an agent needs before its
//! first edit, in one short reply. Needs ffmpeg and no graphics adapter.

use serde_json::{json, Value};
use tomada::{AssetKind, Op, Request, Time, Workspace};

#[path = "../examples/make_media.rs"]
mod make_media;

const P: &str = "film.toma";

struct Root(std::path::PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn call(ws: &mut Workspace, tool: &str, mut args: Value) -> Value {
    args["project"] = json!(P);
    let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).expect("a call a client may send");
    ws.execute(request).unwrap()
}

fn new(name: &str) -> (Root, Workspace) {
    let dir = std::env::temp_dir().join(format!("tomada-first-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("box.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0H40V20H0Z" fill="#ff0000"/></svg>"##,
    )
    .unwrap();
    let ws = Workspace::without_cache(&dir).unwrap();
    (Root(dir), ws)
}

#[test]
fn one_call_says_what_there_is() {
    let (root, mut ws) = new("film");
    make_media::plate(&root.0, 64, 36, 4);
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let media = ws.media_import(P, "plate.mp4").unwrap().hash;
    let svg = ws.asset_import(P, "box.svg", AssetKind::Svg).unwrap().hash;
    let font = ws.asset_import(P, "DM Sans", AssetKind::Font).unwrap().hash;
    let long = "words ".repeat(40);
    let ops: Vec<Op> = serde_json::from_value(json!([
        { "op": "add_clip", "id": "late", "media": media, "stream": "video", "track": 0, "start": 2, "duration": "3/2", "source_in": 1 },
        { "op": "add_clip", "id": "early", "media": media, "stream": "video", "track": 0, "start": 0, "duration": 2 },
        { "op": "add_clip", "id": "sound", "media": media, "stream": "audio", "track": 0, "start": 0, "duration": 2 },
        { "op": "add_text", "id": "title", "text": long, "font": font, "size_px": 4, "x": 1, "y": 9, "start": 0, "duration": 1, "group": "page" },
        { "op": "add_vector", "id": "box", "svg": svg, "x": 1, "y": 1 },
        { "op": "set_layer", "layer": "box", "hidden": true },
        { "op": "add_cue", "id": "c", "start": 0, "end": 1, "text": "hello" },
    ]))
    .unwrap();
    ws.edit_apply(P, 0, &ops, None, None).unwrap();

    let said = call(&mut ws, "project_status", json!({ "detail": "start" }));
    assert_eq!((&said["head_revision"], &said["canvas"]["width"]), (&json!(1), &json!(64)));
    assert_eq!(
        (&said["timeline"]["duration"], &said["timeline"]["frames"], &said["counts"]["cues"]),
        (&json!("7/2"), &json!(105), &json!(1))
    );
    let ids: Vec<&str> = said["clips"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["early", "sound", "late"], "as they play");
    assert_eq!(
        said["clips"][2],
        json!({ "id": "late", "stream": "video", "track": 0, "start": "2", "duration": "3/2", "source_in": "1", "file": "plate.mp4" })
    );
    assert_eq!(
        said["layers"],
        json!([
            { "id": "title", "kind": "text", "text": long[..80], "start": "0", "duration": "1", "group": "page" },
            { "id": "box", "kind": "vector", "svg": "box.svg", "hidden": true },
        ])
    );
    let file = &said["media"][0];
    assert_eq!((&file["name"], &file["hash"], &file["width"], &file["sound"]), (&json!("plate.mp4"), &json!(media), &json!(64), &json!(true)));
    assert!(said["assets"].as_array().unwrap().contains(&json!({ "name": "DMSans-600.ttf", "kind": "font", "hash": font })));
    // Every name it gives is one the next call takes.
    for name in said["bundled_fonts"].as_array().unwrap() {
        let name = name.as_str().unwrap().split(" 400").next().unwrap();
        call(&mut ws, "asset_import", json!({ "path": name, "kind": "font" }));
    }
    let effects: Vec<&str> = said["effects"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert!(effects.contains(&"blur") && effects.contains(&"colour_adjust"), "{effects:?}");
    for name in effects {
        call(&mut ws, "effect_read", json!({ "effect": name }));
    }
    assert!(said.get("more").is_none());
}

#[test]
fn a_large_project_stays_short() {
    let (_root, mut ws) = new("large");
    ws.project_create(P, 640, 360).unwrap();
    let empty = call(&mut ws, "project_status", json!({ "detail": "start" }));
    assert_eq!((&empty["layers"], empty.get("clips")), (&json!([]), None));
    let svg = ws.asset_import(P, "box.svg", AssetKind::Svg).unwrap().hash;
    let ops: Vec<Op> = serde_json::from_value((0..500).map(|i| json!({ "op": "add_vector", "id": format!("l{i}"), "svg": svg, "x": i, "y": 1 })).collect()).unwrap();
    ws.edit_apply(P, 0, &ops, None, None).unwrap();
    let said = call(&mut ws, "project_status", json!({ "detail": "start" }));
    assert_eq!((said["layers"].as_array().unwrap().len(), &said["more"]), (40, &json!({ "layers": 460 })));
    assert!(said.to_string().len() < 8_000, "{} bytes", said.to_string().len());
    // At an earlier revision it is what was there then.
    assert_eq!(call(&mut ws, "project_status", json!({ "detail": "start", "revision": 0 }))["layers"], json!([]));
}

/// What a 3D scene is made of is named where it is listed: whoever is to change the wall finds the wall.
#[test]
fn a_scene_names_its_parts() {
    let (_root, mut ws) = new("scene");
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let mut parts = serde_json::Map::new();
    for name in (0..12).map(|i| format!("ring{i}")).chain(["wall".into(), "cell".into()]) {
        parts.insert(name, json!({ "shape": "ball" }));
    }
    let ops: Vec<Op> = serde_json::from_value(json!([
        { "op": "set_scene", "layer": "vessel", "scene": { "parts": parts } },
        { "op": "add_vector", "id": "flat", "path": "M0 0H9V9H0Z" }
    ]))
    .unwrap();
    ws.edit_apply(P, 0, &ops, None, None).unwrap();
    let said = call(&mut ws, "project_status", json!({ "detail": "start" }));
    let layer = |id: &str| said["layers"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap().clone();
    assert_eq!((&layer("vessel")["parts"], layer("vessel").get("more_parts")), (&json!(["cell", "wall", "ring0 … ring11 (12)"]), None));
    assert_eq!(layer("flat").get("parts"), None);
}
