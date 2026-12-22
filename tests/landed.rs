//! What `edit_apply` says of the layers it changed: where each lies once it
//! has settled, and which edges of the canvas it goes past. Needs a graphics
//! adapter only for the check against ink.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{AssetKind, Request, Time, Workspace};

const P: &str = "landed.toma";

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Studio {
    ws: Workspace,
    head: i64,
    svg: String,
    font: String,
    _root: Root,
}

impl Studio {
    fn new(name: &str, film: bool) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-landed-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("box.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0H40V20H0Z" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        let mut ws = Workspace::without_cache(&dir).unwrap();
        if film {
            ws.project_create_timeline(P, 320, 180, Time::int(30), None).unwrap();
        } else {
            ws.project_create(P, 320, 180).unwrap();
        }
        let svg = ws.asset_import(P, "box.svg", AssetKind::Svg).unwrap().hash;
        let font = ws.asset_import(P, "DM Sans", AssetKind::Font).unwrap().hash;
        Studio { ws, head: 0, svg, font, _root: Root(dir) }
    }

    fn call(&mut self, tool: &str, mut args: Value) -> Value {
        args["project"] = json!(P);
        let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).expect("a call a client may send");
        self.ws.execute(request).unwrap()
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops }));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn put(&self, id: &str, x: f64, y: f64) -> Value {
        json!({ "op": "add_vector", "id": id, "svg": self.svg, "x": x, "y": y })
    }

    fn staged(&self, id: &str, x: f64, y: f64) -> Value {
        let mut op = self.put(id, x, y);
        (op["start"], op["duration"]) = (json!(1), json!(4));
        op
    }
}

fn bounds(x0: f64, y0: f64) -> Value {
    json!({ "x0": x0, "y0": y0, "x1": x0 + 40.0, "y1": y0 + 20.0 })
}

#[test]
fn a_still_layer_is_told_where_it_lies() {
    let mut s = Studio::new("still", false);
    let ops = json!([s.put("in", 10.0, 10.0), s.put("edge", 300.0, -5.0), s.put("out", 400.0, 10.0)]);
    let done = s.edit(ops);
    assert_eq!(
        done["layers"],
        json!([
            { "layer": "in", "bounds": bounds(10.0, 10.0) },
            { "layer": "edge", "bounds": bounds(300.0, -5.0), "leaves": ["top", "right"] },
            { "layer": "out", "bounds": bounds(400.0, 10.0), "leaves": ["right"], "outside": true },
        ])
    );
    // A retry says it again.
    let ask = json!({ "expected_revision": 1, "batch_id": "k", "ops": [{ "op": "update_vector", "id": "in", "x": 12 }] });
    let first = s.call("edit_apply", ask.clone());
    s.head = 2;
    let again = s.call("edit_apply", ask);
    assert_eq!((&again["layers"], &again["retried"]), (&json!([{ "layer": "in", "bounds": bounds(12.0, 10.0) }]), &json!(true)));
    assert_eq!(again["layers"], first["layers"]);
    // Only what an edit changed, and nothing for one that changed no layer.
    let done = s.edit(json!([{ "op": "update_vector", "id": "edge", "x": 100, "y": 50 }]));
    assert_eq!(done["layers"], json!([{ "layer": "edge", "bounds": bounds(100.0, 50.0) }]));
    for ops in [json!([{ "op": "set_project_name", "name": "n" }]), json!([{ "op": "remove_layer", "id": "out" }])] {
        assert!(s.edit(ops).get("layers").is_none());
    }
    // A smaller canvas changes them all.
    let done = s.edit(json!([{ "op": "set_canvas", "width": 120, "height": 90 }]));
    assert_eq!(done["layers"].as_array().unwrap().len(), 2);
    // Layers keep their place from its middle.
    assert_eq!(
        done["layers"],
        json!([{ "layer": "in", "bounds": bounds(-88.0, -35.0), "leaves": ["left", "top"], "outside": true }, { "layer": "edge", "bounds": bounds(0.0, 5.0) }])
    );
}

#[test]
fn a_moving_layer_is_measured_where_it_settles() {
    let mut s = Studio::new("moving", true);
    let keys = |property: &str, keys: Value| json!({ "op": "set_keyframes", "layer": "a", "property": property, "keys": keys });
    // In from the left, at rest from 1/2 to 3 1/2 of its own time, out to the right.
    let at = |x: i32| json!({ "x": x, "y": 50 });
    let slide = json!([{ "at": 0, "value": at(-200) }, { "at": "1/2", "value": at(100) }, { "at": "7/2", "value": at(100) }, { "at": 4, "value": at(500) }]);
    let ops = json!([s.staged("a", 0.0, 50.0), keys("position", slide)]);
    let done = s.edit(ops);
    let told = &done["layers"][0];
    assert_eq!(told["bounds"], bounds(100.0, 50.0));
    assert!((45..=135).contains(&told["frame"].as_i64().unwrap()) && told.get("leaves").is_none(), "{told}");
    // The same as the box asked for at that frame.
    let boxes = s.call("layer_inspect", json!({ "frame": told["frame"] }));
    assert_eq!(boxes["items"][0]["bounds"], told["bounds"]);

    // Its group is moved: the layers in it are told, by where that takes them.
    let ops = json!([{ "op": "set_layer", "layer": "a", "group": "g" }]);
    s.edit(ops);
    let push = json!([{ "at": 0, "value": 1 }, { "at": 2, "value": 4 }]);
    let done = s.edit(json!([{ "op": "set_group", "group": "g", "keyframes": [{ "property": "scale", "keys": push }] }]));
    assert_eq!((done["layers"].as_array().unwrap().len(), &done["layers"][0]["leaves"]), (1, &json!(["left", "top"])));

    let done = s.edit(json!([{ "op": "set_layer", "layer": "a", "hidden": true }]));
    assert_eq!(done["layers"], json!([{ "layer": "a" }]), "hidden: nowhere");
}

#[test]
fn words_and_long_lists() {
    let mut s = Studio::new("words", true);
    let font = s.font.clone();
    let done = s.edit(json!([
        { "op": "add_text", "id": "t", "text": "Far too long for this", "font": font, "size_px": 60, "x": 160, "y": 100, "align": "center", "start": 0, "duration": 2 },
        { "op": "set_motion", "layer": "t", "motion": { "opacity": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": "1/4", "stagger": "1/60", "ease": "linear" }] } } }
    ]));
    let told = &done["layers"][0];
    assert_eq!(told["leaves"], json!(["left", "right"]), "{told}");
    let ink = s.call("layer_inspect", json!({ "layer": "t", "frame": told["frame"] }))["ink_bounds"].clone();
    assert!(ink["x0"] == json!(0) && ink["x1"].as_i64().unwrap() > 300, "{ink}");

    // Letters off the canvas have a place too, all of them.
    let done = s.edit(json!([{ "op": "update_text", "id": "t", "x": 160, "y": 400 }]));
    let told = &done["layers"][0];
    assert_eq!((&told["leaves"], &told["outside"]), (&json!(["left", "right", "bottom"]), &json!(true)), "{told}");

    let many: Vec<Value> = (0..25).map(|i| s.put(&format!("m{i}"), i as f64, 0.0)).collect();
    let done = s.edit(json!(many));
    assert_eq!((done["layers"].as_array().unwrap().len(), &done["more_layers"]), (20, &json!(5)));
}
