//! Groups of layers: named on the layers, nested, and edited, hidden, locked
//! and moved as one. Every edit goes in as the JSON an agent sends. Needs a
//! graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{AssetKind, CacheConfig, Code, Op, Time, Workspace};

const P: &str = "groups.toma";
const W: usize = 320;
const H: usize = 180;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-groups-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/Inter-Bold.otf"), dir.join("font.otf")).unwrap();
        std::fs::write(
            dir.join("box.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0H40V20H0Z" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        std::fs::write(
            dir.join("line.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M2 10C10 0 30 20 38 10" fill="none" stroke="#00ff00" stroke-width="3"/></svg>"##,
        )
        .unwrap();
        Root(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Studio {
    ws: Workspace,
    head: i64,
    font: String,
    line: String,
}

impl Studio {
    /// Two boxes and a word in `page/card`, a third box in `page` and a fourth in none.
    fn new(root: &Root) -> Studio {
        let cache = CacheConfig {
            dir: Some(root.0.join("cache")),
            ..Default::default()
        };
        let mut ws = Workspace::with_cache(&root.0, cache).unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
        let svg = ws.asset_import(P, "box.svg", AssetKind::Svg).unwrap().hash;
        let line = ws.asset_import(P, "line.svg", AssetKind::Svg).unwrap().hash;
        let font = ws.asset_import(P, "font.otf", AssetKind::Font).unwrap().hash;
        let mut s = Studio { ws, head: 0, font, line };
        let font = s.font.clone();
        s.edit(json!([
            { "op": "add_vector", "id": "a", "svg": svg, "x": 20, "y": 20, "start": 0, "duration": 2, "group": "page/card" },
            { "op": "add_vector", "id": "b", "svg": svg, "x": 80, "y": 20, "start": 1, "duration": 3, "group": "page/card" },
            { "op": "add_text", "id": "word", "text": "Hi", "font": font, "size_px": 40, "x": 40, "y": 120, "start": 0, "duration": 4, "group": "page/card" },
            { "op": "add_vector", "id": "c", "svg": svg, "x": 200, "y": 20, "start": 0, "duration": 3 },
            { "op": "add_vector", "id": "d", "svg": svg, "x": 260, "y": 140, "start": 0, "duration": 4 },
            { "op": "set_layer", "layer": "c", "group": "page" } ]));
        s
    }

    fn try_edit(&mut self, ops: Value) -> tomada::Result<tomada::Commit> {
        let ops: Vec<Op> = serde_json::from_value(ops).expect("ops an agent may send");
        self.ws.edit_apply(P, self.head, &ops, None, None)
    }

    fn edit(&mut self, ops: Value) {
        self.head = self.try_edit(ops).unwrap().revision;
    }

    fn refused(&mut self, op: Value, needle: &str) {
        let e = self.try_edit(json!([op])).expect_err(&format!("{op} should be refused"));
        assert!(e.code == Code::InvalidOp && e.message.contains(needle), "{op}: {}", e.message);
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, Some(self.head)).unwrap().state_hash
    }

    fn state(&mut self) -> Value {
        serde_json::to_value(self.ws.project_status(P, Some(self.head)).unwrap()).unwrap()["state"].clone()
    }

    /// Edit, check that undo gives back the state before to the bit and redo the state after, and stay after it.
    fn there_and_back(&mut self, ops: Value) {
        let before = self.hash();
        self.edit(ops.clone());
        let after = self.hash();
        assert_ne!(before, after, "{ops}");
        self.head = self.ws.edit_undo(P, self.head).unwrap().revision;
        assert_eq!(self.hash(), before, "undo of {ops}");
        self.head = self.ws.edit_redo(P, self.head).unwrap().revision;
        assert_eq!(self.hash(), after, "redo of {ops}");
    }

    fn frame(&mut self, k: i64) -> Vec<u8> {
        let rgb = self.ws.render_frame_pixels(P, Some(self.head), k).unwrap().1;
        assert!(
            rgb == self.ws.render_frame_pixels_clean(P, Some(self.head), k).unwrap().1,
            "frame {k}: cached and clean are one"
        );
        rgb
    }

    /// Whether a pixel is lit.
    fn lit(&mut self, k: i64, at: &[(usize, usize)]) -> Vec<bool> {
        let rgb = self.frame(k);
        at.iter().map(|(x, y)| rgb[(y * W + x) * 3] > 128).collect()
    }

    fn times(&mut self) -> Vec<(String, Value, Value)> {
        let state = self.state();
        let layers = state["layers"].as_array().unwrap();
        layers
            .iter()
            .map(|l| {
                (
                    l["id"].as_str().unwrap().to_string(),
                    l.get("start").cloned().unwrap_or(json!("0")),
                    l["duration"].clone(),
                )
            })
            .collect()
    }

    fn groups(&mut self) -> Value {
        serde_json::to_value(self.ws.timeline_inspect(P, Some(self.head), None, None).unwrap()).unwrap()["groups"].clone()
    }
}

/// The largest difference in a channel, and how many differ by more than 8.
fn apart(a: &[u8], b: &[u8]) -> (i32, usize) {
    let off = a.iter().zip(b).map(|(a, b)| (*a as i32 - *b as i32).abs());
    (off.clone().max().unwrap(), off.filter(|d| *d > 8).count())
}

#[test]
fn a_group_is_what_its_layers_say() {
    let root = Root::new("named");
    let mut s = Studio::new(&root);
    let seen = s.groups();
    assert_eq!(
        seen,
        json!([{ "group": "page", "layers": ["a", "b", "word", "c"], "start": "0", "end": "4" }, { "group": "page/card", "layers": ["a", "b", "word"], "start": "0", "end": "4" }])
    );
    // Renamed with what is in it, moved into another and out, and taken away one step at a time.
    s.there_and_back(json!([{ "op": "set_group", "group": "page/card", "hidden": true }, { "op": "rename_group", "group": "page", "to": "sheet/one" }]));
    assert_eq!(s.state()["layer_groups"], json!([{ "group": "sheet/one/card", "hidden": true }]));
    s.refused(json!({ "op": "rename_group", "group": "sheet/one/card", "to": null }), "is hidden or locked");
    s.there_and_back(json!([{ "op": "set_group", "group": "sheet/one/card", "hidden": false }, { "op": "rename_group", "group": "sheet/one", "to": null }]));
    assert_eq!(
        s.groups()
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["group"].as_str().unwrap().to_string())
            .collect::<Vec<_>>(),
        ["sheet", "sheet/card"]
    );
    s.there_and_back(json!([{ "op": "rename_group", "group": "sheet", "to": null }]));
    let groups: Vec<Value> = s.state()["layers"].as_array().unwrap().iter().map(|l| l["group"].clone()).collect();
    assert_eq!(groups, [json!("card"), json!("card"), json!("card"), Value::Null, Value::Null]);
    // Gone with all in it, and back in their places.
    s.there_and_back(json!([{ "op": "remove_group", "group": "card" }]));
    assert_eq!(s.state()["layers"].as_array().unwrap().len(), 2);
    assert_eq!(s.groups(), Value::Null);
    s.ws.project_replay(P).unwrap();

    for (op, says) in [
        (json!({ "op": "set_layer", "layer": "c", "group": "a//b" }), "is not a group"),
        (json!({ "op": "set_layer", "layer": "c", "group": " a" }), "is not a group"),
        (json!({ "op": "set_layer", "layer": "c", "group": "a/b/c/d/e/f/g/h/i" }), "is not a group"),
        (json!({ "op": "set_layer", "layer": "c", "group": null }), "changes nothing"),
        (json!({ "op": "set_group", "group": "card", "hidden": true }), "no layer is in a group \"card\""),
    ] {
        s.refused(op, says);
    }
    // A name that only begins like another is another.
    s.edit(json!([{ "op": "set_layer", "layer": "c", "group": "pa" }, { "op": "set_layer", "layer": "d", "group": "page" }, { "op": "set_group", "group": "pa", "hidden": true }]));
    assert_eq!(s.lit(10, &[(210, 30), (270, 150)]), [false, true]);
    s.refused(json!({ "op": "rename_group", "group": "pa", "to": "page" }), "is there already");
}

#[test]
fn a_group_moves_and_trims_as_one_edit() {
    let root = Root::new("edits");
    let mut s = Studio::new(&root);
    s.edit(
        json!([{ "op": "set_keyframes", "layer": "a", "property": "position", "keys": [{ "at": 0, "value": { "x": 20, "y": 20 } }] },
        { "op": "set_group", "group": "page/card", "keyframes": [{ "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 0 }] }] }]),
    );
    s.there_and_back(json!([{ "op": "move_group", "group": "page/card", "dx": 5, "dy": 50, "delta_frames": 15 }]));
    let state = s.state();
    assert_eq!(
        (&state["layers"][0]["x"], &state["layers"][0]["keyframes"][0]["keys"][0]["value"]),
        (&json!(25.0), &json!({ "x": 25.0, "y": 70.0 }))
    );
    assert_eq!(
        state["layer_groups"],
        json!([{ "group": "page/card", "anchor": { "x": 5.0, "y": 50.0 }, "keyframes": [{ "property": "rotation", "keys": [{ "at": "1/2", "value": 0.0, "ease": "linear" }, { "at": "3/2", "value": 0.0, "ease": "linear" }] }] }])
    );
    let t = |s: &str, start: &str, duration: &str| (s.to_string(), json!(start), json!(duration));
    assert_eq!(
        s.times(),
        [
            t("a", "1/2", "2"),
            t("b", "3/2", "3"),
            t("word", "1/2", "4"),
            t("c", "0", "3"),
            t("d", "0", "4")
        ]
    );
    assert_eq!(s.lit(20, &[(30, 30), (30, 80)]), [false, true]);
    s.refused(json!({ "op": "move_group", "group": "page", "by": -1 }), "before the timeline starts");
    s.refused(json!({ "op": "move_group", "group": "page", "dx": 0 }), "changes nothing");
    s.refused(json!({ "op": "move_group", "group": "page", "by": 1, "delta_frames": 1 }), "not both");

    // The end cuts what is past it; growing takes along what was at the end; a layer that would be gone stops it.
    s.there_and_back(json!([{ "op": "trim_group", "group": "page", "edge": "end", "to": 2 }]));
    assert_eq!(
        s.times(),
        [
            t("a", "1/2", "3/2"),
            t("b", "3/2", "1/2"),
            t("word", "1/2", "3/2"),
            t("c", "0", "2"),
            t("d", "0", "4")
        ]
    );
    s.edit(json!([{ "op": "set_layer", "layer": "a", "duration": 1 }]));
    s.there_and_back(json!([{ "op": "trim_group", "group": "page", "edge": "end", "delta_frames": 30 }]));
    assert_eq!(
        s.times(),
        [
            t("a", "1/2", "1"),
            t("b", "3/2", "3/2"),
            t("word", "1/2", "5/2"),
            t("c", "0", "3"),
            t("d", "0", "4")
        ]
    );
    s.refused(
        json!({ "op": "trim_group", "group": "page", "edge": "end", "to": 1 }),
        "layer \"b\" is on screen from 3/2 s to 3 s and would be gone",
    );
    s.there_and_back(json!([{ "op": "trim_group", "group": "page/card", "edge": "start", "to": 1 }]));
    assert_eq!(
        s.times(),
        [
            t("a", "1", "1/2"),
            t("b", "3/2", "3/2"),
            t("word", "1", "2"),
            t("c", "0", "3"),
            t("d", "0", "4")
        ]
    );
    s.there_and_back(json!([{ "op": "trim_group", "group": "page/card", "edge": "start", "to": 0 }]));
    assert_eq!(s.times()[..3], [t("a", "0", "3/2"), t("b", "3/2", "3/2"), t("word", "0", "3")]);
    s.ws.project_replay(P).unwrap();
}

#[test]
fn hiding_and_locking_a_group_holds_for_all_in_it() {
    let root = Root::new("shut");
    let mut s = Studio::new(&root);
    let spots = [(30, 30), (90, 30), (210, 30), (270, 150)];
    assert_eq!(s.lit(45, &spots), [true, true, true, true]);
    s.there_and_back(json!([{ "op": "set_group", "group": "page/card", "hidden": true }]));
    assert_eq!(s.lit(45, &spots), [false, false, true, true]);
    s.edit(json!([{ "op": "set_group", "group": "page", "hidden": true }, { "op": "set_group", "group": "page/card", "hidden": false }]));
    assert_eq!(s.lit(45, &spots), [false, false, false, true], "hidden with the group around it");
    let seen = serde_json::to_value(s.ws.timeline_inspect(P, Some(s.head), None, None).unwrap()).unwrap();
    assert_eq!((&seen["hidden_layers"], &seen["frames"]), (&json!(["a", "b", "word", "c"]), &json!(120)));
    s.edit(json!([{ "op": "set_group", "group": "page", "hidden": false }]));

    // Locked: nothing in it, nothing in or out, and the group itself; hide and lock aside, and what is beside it.
    s.edit(json!([{ "op": "set_group", "group": "page/card", "locked": true }]));
    for (op, says) in [
        (
            json!({ "op": "update_vector", "id": "a", "x": 1 }),
            "layer \"a\" is locked with its group \"page/card\"",
        ),
        (json!({ "op": "remove_layer", "id": "b" }), "locked with its group"),
        (json!({ "op": "set_layer", "layer": "a", "group": null }), "locked with its group"),
        (
            json!({ "op": "set_layer", "layer": "d", "group": "page/card/new" }),
            "group \"page/card\" is locked; unlock it first with set_group",
        ),
        (
            json!({ "op": "add_text", "text": "x", "font": s.font.clone(), "size_px": 9, "x": 0, "y": 0, "group": "page/card" }),
            "group \"page/card\" is locked",
        ),
        (
            json!({ "op": "set_group", "group": "page/card", "keyframes": [{ "property": "scale", "keys": [{ "at": 0, "value": 2 }] }] }),
            "is locked",
        ),
        (json!({ "op": "set_group", "group": "page", "anchor": { "x": 1, "y": 1 } }), "is locked"),
        (json!({ "op": "move_group", "group": "page", "dx": 1 }), "is locked"),
        (json!({ "op": "trim_group", "group": "page/card", "edge": "end", "to": 3 }), "is locked"),
        (json!({ "op": "rename_group", "group": "page", "to": "x" }), "is locked"),
        (json!({ "op": "remove_group", "group": "page/card" }), "is locked"),
    ] {
        s.refused(op, says);
    }
    assert_eq!(s.groups()[1]["locked"], json!(true));
    s.edit(json!([{ "op": "set_group", "group": "page/card", "hidden": true }, { "op": "set_layer", "layer": "a", "hidden": true }, { "op": "update_vector", "id": "c", "x": 201 }]));
    // One layer locked by itself holds the group it is in.
    s.edit(json!([{ "op": "set_group", "group": "page/card", "hidden": false, "locked": false }, { "op": "set_layer", "layer": "b", "locked": true }]));
    s.refused(
        json!({ "op": "move_group", "group": "page", "dx": 1 }),
        "layer \"b\" is locked; unlock it first with set_layer",
    );
    s.refused(json!({ "op": "remove_group", "group": "page" }), "layer \"b\" is locked");
    // Locked and edited in one batch, and unlocked and edited.
    let e = s.try_edit(json!([{ "op": "set_layer", "layer": "b", "locked": false }, { "op": "set_group", "group": "page", "locked": true }, { "op": "update_vector", "id": "c", "x": 1 }])).unwrap_err();
    assert!(e.message.starts_with("ops[2]") && e.message.contains("locked with its group"), "{e}");
    s.edit(json!([{ "op": "set_layer", "layer": "b", "locked": false }, { "op": "set_group", "group": "page", "locked": true }, { "op": "set_group", "group": "page", "locked": false }, { "op": "move_group", "group": "page", "dx": 1 }]));
    // The export to another editor says it once.
    s.edit(json!([{ "op": "set_group", "group": "page", "hidden": true }]));
    s.ws.project_replay(P).unwrap();
}

/// Keys on a group move everything in it as one, and draw it as the layers would be drawn if each were put there.
#[test]
fn a_group_is_moved_by_keys_of_its_own() {
    let root = Root::new("keys");
    let mut s = Studio::new(&root);
    let (font, line) = (s.font.clone(), s.line.clone());
    s.edit(json!([{ "op": "remove_layer", "id": "d" }, { "op": "add_vector", "id": "stroke", "svg": line, "x": 200, "y": 90, "group": "page" }]));
    let at_rest = s.frame(45);
    // Twice as large about the middle (160, 90), and moved: a point p goes to 2p - middle + move.
    let push = json!([{ "property": "scale", "keys": [{ "at": 1, "value": 1 }, { "at": 2, "value": 2 }] }, { "property": "position", "keys": [{ "at": 1, "value": { "x": 0, "y": 0 } }, { "at": 2, "value": { "x": 30, "y": 60 } }] }]);
    s.there_and_back(json!([{ "op": "set_group", "group": "page", "keyframes": push }]));
    assert!(s.frame(45) != at_rest);
    let grouped = s.frame(75);
    // The same by hand.
    let to = |x: f64, y: f64| (2.0 * x - 160.0 + 30.0, 2.0 * y - 90.0 + 60.0);
    let mut by_hand =
        vec![json!({ "op": "set_group", "group": "page", "keyframes": [{ "property": "scale", "keys": [] }, { "property": "position", "keys": [] }] })];
    for (id, x, y) in [("b", 80.0, 20.0), ("c", 200.0, 20.0), ("stroke", 200.0, 90.0)] {
        by_hand.push(json!({ "op": "update_vector", "id": id, "x": to(x, y).0, "y": to(x, y).1, "scale": 2 }));
    }
    by_hand.push(json!({ "op": "update_text", "id": "word", "size_px": 80, "x": to(40.0, 120.0).0, "y": to(40.0, 120.0).1 }));
    s.edit(json!(by_hand));
    assert_eq!(s.state().get("layer_groups"), None, "nothing set leaves nothing stored");
    let hand = s.frame(75);
    let (most, many) = apart(&grouped, &hand);
    assert!(most <= 24 && many < 40, "off by {most} in {many} channels");
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;

    // Boxes and measured ink follow, with the group named.
    let boxes = serde_json::to_value(s.ws.boxes(P, Some(s.head), Some(75)).unwrap()).unwrap();
    let b = boxes["items"].as_array().unwrap().iter().find(|b| b["layer"] == "c").unwrap().clone();
    assert_eq!(
        (&b["bounds"], &b["group"]),
        (&json!({ "x0": 270.0, "y0": 10.0, "x1": 350.0, "y1": 50.0 }), &json!("page"))
    );
    let ink = s.ws.layer_inspect_at(P, "b", Some(s.head), 75).unwrap();
    assert_eq!(ink.ink_bounds.map(|r| (r.x0, r.y0, r.x1, r.y1)), Some((30, 10, 110, 50)));

    // A group in a group: the inner turns about its own point, then the outer does its part. Opacity multiplies.
    s.edit(json!([{ "op": "set_group", "group": "page/card", "anchor": { "x": -60, "y": -60 }, "keyframes": [{ "property": "rotation", "keys": [{ "at": 0, "value": 90 }] }, { "property": "opacity", "keys": [{ "at": 0, "value": 0.5 }] }] }]));
    // b's middle (100, 30) is turned about itself: 20 wide and 40 high there, then twice that about the canvas.
    let boxes = serde_json::to_value(s.ws.boxes(P, Some(s.head), Some(75)).unwrap()).unwrap();
    let b = boxes["items"].as_array().unwrap().iter().find(|b| b["layer"] == "b").unwrap().clone();
    let near = |v: &Value, w: f64| (v.as_f64().unwrap() - w).abs() < 1e-6;
    assert!(
        near(&b["bounds"]["x0"], 50.0) && near(&b["bounds"]["y0"], -10.0) && near(&b["bounds"]["x1"], 90.0) && near(&b["bounds"]["y1"], 70.0),
        "{b}"
    );
    let rgb = s.frame(75);
    assert!((126..=129).contains(&rgb[(30 * W + 70) * 3]), "half as strong");
    // A layer in it with a motion and keys of its own goes along.
    s.edit(json!([{ "op": "set_motion", "layer": "word", "motion": { "opacity": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": 1, "ease": "linear" }] } } },
        { "op": "set_keyframe", "layer": "c", "property": "rotation", "at": 0, "value": 10 },
        { "op": "add_text", "id": "late", "text": "late", "font": font, "size_px": 20, "x": 10, "y": 100, "start": 2, "group": "page/card/deep" }]));
    for k in [0, 20, 45, 75, 119] {
        s.frame(k);
    }

    // The canvas grows round it, and it still turns about the same place among its layers.
    let before = s.hash();
    s.edit(json!([{ "op": "set_canvas", "width": W + 40, "height": H + 20 }]));
    let boxes = serde_json::to_value(s.ws.boxes(P, Some(s.head), Some(75)).unwrap()).unwrap();
    let b = boxes["items"].as_array().unwrap().iter().find(|b| b["layer"] == "b").unwrap().clone();
    assert!(near(&b["bounds"]["x0"], 70.0) && near(&b["bounds"]["y0"], 0.0), "{b}");
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    assert_eq!(s.hash(), before);

    for (op, says) in [
        (
            json!({ "op": "set_group", "group": "page", "keyframes": [{ "property": "scale", "keys": [{ "at": 0, "value": -1 }] }] }),
            "scale key must be",
        ),
        (
            json!({ "op": "set_group", "group": "page", "keyframes": [{ "property": "effect", "keys": [] }] }),
            "position, scale, rotation and opacity",
        ),
        (
            json!({ "op": "set_group", "group": "page", "keyframes": [{ "property": "scale", "keys": [{ "at": 1, "value": 1 }, { "at": 1, "value": 2 }] }] }),
            "never two at one time",
        ),
        (json!({ "op": "set_group", "group": "page" }), "needs hidden"),
        (
            json!({ "op": "rename_group", "group": "page/card", "to": null }),
            "moved by keyframes of its own",
        ),
    ] {
        s.refused(op, says);
    }
    s.ws.project_replay(P).unwrap();
}

/// A layer's effects see the layer, and the group carries what they make.
#[test]
fn a_layer_with_effects_goes_along() {
    let root = Root::new("effects");
    let mut s = Studio::new(&root);
    s.edit(json!([{ "op": "add_effect", "layer": "c", "effect": "blur", "radius": 6 }]));
    let still = s.frame(30);
    s.edit(json!([{ "op": "set_group", "group": "page", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": -30, "y": 100 } }] }] }]));
    let moved = s.frame(30);
    // Soft at its edges in both, and the same picture 30 to the left and 100 lower.
    let at = |rgb: &[u8], x: usize, y: usize| rgb[(y * W + x) * 3] as i32;
    let edge = (190..250).map(|x| at(&still, x, 30)).filter(|v| (20..235).contains(v)).count();
    assert!(edge >= 8, "{edge} soft pixels");
    let off = (185..255).flat_map(|x| (8..52).map(move |y| (x, y))).map(|(x, y)| (at(&still, x, y) - at(&moved, x - 30, y + 100)).abs()).max().unwrap();
    assert!(off <= 1, "off by {off}");
    // Faded with its group, after its effects.
    s.edit(json!([{ "op": "set_group", "group": "page", "keyframes": [{ "property": "opacity", "keys": [{ "at": 0, "value": 0.5 }] }] }]));
    let faded = s.frame(30);
    let (full, half) = (at(&moved, 190, 130), at(&faded, 190, 130));
    assert!((half * 2 - full).abs() <= 3, "{half} of {full}");
    s.edit(json!([{ "op": "set_group", "group": "page", "locked": true }]));
    s.refused(json!({ "op": "add_effect", "layer": "c", "effect": "blur", "radius": 1 }), "locked with its group");
}

/// A name and a lock change no picture, and a push that holds still is drawn once.
#[test]
fn a_group_redraws_only_what_it_moves() {
    let root = Root::new("kept");
    let mut s = Studio::new(&root);
    let made = |s: &mut Studio| {
        let r =
            s.ws.render_range(P, "out.mkv", Some(s.head), Some(Time::int(1)), Some(Time::int(2)), true, false)
                .unwrap()
                .reuse;
        (r.rendered, r.reused)
    };
    made(&mut s);
    s.edit(json!([{ "op": "rename_group", "group": "page", "to": "sheet" }, { "op": "set_group", "group": "sheet", "locked": true }]));
    assert_eq!(made(&mut s), (0, 30));
    s.edit(json!([{ "op": "set_group", "group": "sheet", "locked": false }, { "op": "set_group", "group": "sheet", "keyframes": [{ "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": "3/2", "value": 1 }, { "at": 2, "value": 2 }] }] }]));
    let (rendered, reused) = made(&mut s);
    assert_eq!((rendered, reused), (15, 15), "drawn once until 3/2 s");
}
