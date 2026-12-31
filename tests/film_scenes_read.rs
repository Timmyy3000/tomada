//! What the reading calls say of a film with scenes: the list, the finder, what lies where, one thing alone or left out,
//! and the captions file. Needs a graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{Request, Workspace};

const P: &str = "film.toma";

struct Desk {
    root: PathBuf,
    ws: Workspace,
    head: i64,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Desk {
    /// Ten frames a second. The scene `a` runs for 6 s and holds two texts, a block and two captions. The film shows
    /// its seconds 1 to 5 from 3 s on, over a text of its own. No clip shows the scene `b`.
    fn new(name: &str) -> Desk {
        let root = std::env::temp_dir().join(format!("tomada-scenes-read-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let mut d = Desk { ws: Workspace::without_cache(&root).unwrap(), root, head: 0 };
        d.call("project_create", json!({ "width": 160, "height": 90, "frame_rate": 10 })).unwrap();
        d.edit(None, json!([{ "op": "set_sequence", "id": "a", "name": "The start" }, { "op": "set_sequence", "id": "b" }]));
        d.edit(Some("a"), json!([
            text("first", "Saved a penny", 0, 2, 20),
            text("title", "Every penny", 2, 4, 40),
            { "op": "add_vector", "id": "block", "path": "M0 0H50V40H0Z", "fill": "#3366aa", "x": 90, "y": 40, "start": 0, "duration": 6 },
            { "op": "add_cue", "id": "c1", "start": 2, "end": 3, "text": "What a penny" },
            { "op": "add_cue", "id": "c2", "start": 5, "end": 6, "text": "buys today" }
        ]));
        d.edit(Some("b"), json!([text("spare", "A spare penny", 1, 1, 40)]));
        d.edit(None, json!([
            text("own", "Penny film", 0, 9, 70),
            { "op": "add_clip", "id": "shown", "media": "sequence:a", "stream": "video", "track": 0, "start": 3, "source_in": 1, "duration": 4 },
            { "op": "add_cue", "id": "last", "start": 8, "end": 9, "text": "The end" }
        ]));
        d
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).expect("a call a client may send"))
    }

    fn edit(&mut self, sequence: Option<&str>, ops: Value) {
        self.head = self.call("edit_apply", json!({ "expected_revision": self.head, "sequence": sequence, "ops": ops })).unwrap()["revision"].as_i64().unwrap();
    }

    fn png(&mut self, more: Value) -> Vec<u8> {
        let mut args = json!({ "output": "look.png", "overwrite": true });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.call("render_png", args).unwrap();
        std::fs::read(self.root.join("look.png")).unwrap()
    }
}

fn text(id: &str, text: &str, start: i64, duration: i64, y: i64) -> Value {
    json!({ "op": "add_text", "id": id, "text": text, "font": "DM Sans 700", "size_px": 18, "x": 8, "y": y, "color": "#ffffff", "start": start, "duration": duration })
}

#[test]
fn the_list_of_scenes_says_what_is_in_each_and_where_it_shows() {
    let mut d = Desk::new("list");
    let all = d.call("timeline_inspect", json!({})).unwrap();
    assert_eq!(
        all["sequences"],
        json!([
            { "id": "a", "name": "The start", "duration": "6", "layers": 3, "clips": 0, "sounds": 0, "cues": 2, "placed": ["shown"] },
            { "id": "b", "name": "b", "duration": "2", "layers": 1, "clips": 0, "sounds": 0, "cues": 0 }
        ])
    );
    let short = d.call("project_status", json!({})).unwrap();
    assert_eq!(short["sequences"], json!([{ "id": "a", "name": "The start" }, { "id": "b", "name": "b" }]));
}

#[test]
fn words_in_a_scene_are_found_when_the_film_shows_them() {
    let mut d = Desk::new("find");
    let found = d.call("timeline_inspect", json!({ "find": "penny" })).unwrap();
    assert_eq!(
        found["found"],
        json!([
            { "kind": "text", "id": "own", "text": "Penny film", "start": "0", "end": "9", "first_frame": 0 },
            // No clip shows it: by the clock of its scene.
            { "kind": "text", "sequence": "b", "id": "spare", "text": "A spare penny", "start": "1", "end": "2", "first_frame": 10, "hidden": true },
            // Cut off by where the clip begins.
            { "kind": "text", "sequence": "a", "id": "first", "text": "Saved a penny", "start": "3", "end": "4", "first_frame": 30 },
            { "kind": "text", "sequence": "a", "id": "title", "text": "Every penny", "start": "4", "end": "7", "first_frame": 40 },
            { "kind": "caption", "sequence": "a", "id": "c1", "text": "What a penny", "start": "4", "end": "5", "first_frame": 40 }
        ])
    );
    // Its clip hidden with its track, they are too; in a stretch of the film, only what shows in it.
    d.edit(None, json!([{ "op": "set_track", "stream": "video", "track": 0, "hidden": true }]));
    let found = d.call("timeline_inspect", json!({ "find": "penny", "start": 5 })).unwrap();
    let of: Vec<_> = found["found"].as_array().unwrap().iter().map(|f| (f["id"].as_str().unwrap(), f["hidden"] == true)).collect();
    assert_eq!(of, [("own", false), ("title", true)]);
}

/// A scene is one thing in the film: its clip. Inside, each of its own things is one.
#[test]
fn a_scene_is_one_thing_in_the_frame() {
    let mut d = Desk::new("boxes");
    let ids = |v: Value| -> Vec<String> { v["items"].as_array().unwrap().iter().map(|i| i["layer"].as_str().or(i["clip"].as_str()).unwrap().to_string()).collect() };
    let film = d.call("layer_inspect", json!({ "frame": 45 })).unwrap();
    let shown = film["items"].as_array().unwrap().iter().find(|i| i["clip"] == "shown").unwrap();
    assert_eq!(shown["corners"], json!([[0.0, 0.0], [160.0, 0.0], [160.0, 90.0], [0.0, 90.0]]));
    assert_eq!(ids(film), ["own", "shown"]);
    let inside = d.call("layer_inspect", json!({ "frame": 25, "sequence": "a" })).unwrap();
    let mut inside = ids(inside);
    inside.sort();
    assert_eq!(inside, ["block", "title"]);

    // Left out, all of it goes, its captions too; before it shows, there is nothing to leave out.
    let empty = d.png(json!({ "frame": 20 }));
    let with = d.png(json!({ "frame": 45 }));
    let without = d.png(json!({ "frame": 45, "without": [{ "clip": "shown" }] }));
    assert!(with != empty, "the scene shows");
    assert!(without == empty, "nothing of the scene is left");
    // Alone, it is there without the text of the film.
    let alone = d.call("render_png", json!({ "output": "only.png", "frame": 45, "only": [{ "clip": "shown" }] })).unwrap();
    assert!(alone["region"].is_object(), "{alone}");
}

#[test]
fn the_captions_file_has_those_of_the_scenes_as_the_film_shows_them() {
    let mut d = Desk::new("captions");
    d.call("captions_export", json!({ "output": "film.srt" })).unwrap();
    let made = std::fs::read_to_string(d.root.join("film.srt")).unwrap().replace("\r\n", "\n");
    // The second of the scene begins at 7 s, where its clip has ended.
    assert_eq!(made.trim(), "1\n00:00:04,000 --> 00:00:05,000\nWhat a penny\n\n2\n00:00:08,000 --> 00:00:09,000\nThe end");
}

/// Graphs of the same name in the film and in a scene are two.
#[test]
fn a_graph_in_a_scene_is_listed_with_that_scene() {
    let mut d = Desk::new("graphs");
    let plot = |group: &str| json!([{ "op": "set_plot", "group": group, "y": "sin(x)", "duration": 5 }]);
    d.edit(None, plot("wave"));
    d.edit(Some("b"), plot("wave"));
    let graphs = d.call("project_status", json!({ "detail": "full" })).unwrap()["graphs"].clone();
    let of = |i: usize| (graphs[i]["sequence"].clone(), graphs[i]["group"].clone(), graphs[i]["curves"].clone());
    assert_eq!((graphs.as_array().unwrap().len(), of(0), of(1)), (2, (Value::Null, json!("wave"), json!(["wave-curve"])), (json!("b"), json!("wave"), json!(["wave-curve"]))));
}

/// A graph in a scene stays without what it was asked to be without, and a layer of one's own that is called like such a
/// part is no part of it, though the film has a whole graph of the same name.
#[test]
fn a_graph_in_a_scene_stays_without_what_it_is_without() {
    let mut d = Desk::new("without");
    let plot = |more: Value| {
        let mut op = json!({ "op": "set_plot", "group": "g" });
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!([op])
    };
    let graphs = |d: &mut Desk| {
        let all = d.call("project_status", json!({ "detail": "full" })).unwrap();
        let of = |scene: Value| all["graphs"].as_array().unwrap().iter().find(|g| g["sequence"] == scene).unwrap().clone();
        let layers = all["state"]["sequences"].as_array().unwrap().iter().find(|s| s["id"] == "b").unwrap()["layers"].as_array().unwrap().clone();
        (of(Value::Null), of(json!("b")), layers)
    };
    d.edit(None, plot(json!({ "y": "sin(x)", "duration": 5 })));
    d.edit(Some("b"), plot(json!({ "y": "x", "duration": 5, "point": false, "value": false })));
    let mut mine = text("g-value", "Mine", 0, 5, 60);
    mine["group"] = json!("g");
    d.edit(Some("b"), json!([mine]));
    let film = graphs(&mut d).0;
    let own = |layers: &[Value]| layers.iter().find(|l| l["id"] == "g-value").unwrap().clone();
    let kept = own(&graphs(&mut d).2);
    for (change, y) in [(json!({ "color": "#ff0000" }), "x"), (json!({ "y": "cos(x)" }), "cos(x)"), (json!({ "draw": 2 }), "cos(x)")] {
        d.edit(Some("b"), plot(change));
        let (now_film, graph, layers) = graphs(&mut d);
        assert_eq!((&graph["y"], &graph["curves"], &graph["points"], &graph["values"], &graph["formulas"]), (&json!(y), &json!(["g-curve"]), &json!([]), &json!([]), &json!(["g-formula"])));
        assert!(!layers.iter().any(|l| l["id"] == "g-point"));
        assert_eq!(own(&layers), kept);
        assert_eq!(now_film, film);
    }
    assert_eq!((&film["points"], &film["values"]), (&json!(["g-point"]), &json!(["g-value"])));
}

/// What an app reads after an edit: the scene that changed, and by the marks that the others did not.
#[test]
fn only_the_scenes_that_are_wanted_come_whole() {
    let mut d = Desk::new("short");
    let full = |d: &mut Desk, scenes: Value| {
        let mut args = json!({ "detail": "full" });
        if !scenes.is_null() {
            args["scenes"] = scenes;
        }
        d.call("project_status", args).unwrap()
    };
    let ids = |s: &Value| s["state"]["sequences"].as_array().into_iter().flatten().map(|s| s["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let (all, one, none) = (full(&mut d, Value::Null), full(&mut d, json!(["b"])), full(&mut d, json!([])));
    assert_eq!((ids(&all), ids(&one), ids(&none).len()), (vec!["a".into(), "b".into()], vec!["b".to_string()], 0));
    assert_eq!(one["state"]["sequences"][0], all["state"]["sequences"][1]);
    let marks = all["scenes"].as_array().unwrap().clone();
    assert_eq!((marks[0]["id"].clone(), marks[0]["name"].clone(), marks[1]["id"].clone()), (json!("a"), json!("The start"), json!("b")));
    // All else is the same, the list of all scenes too.
    for mut short in [one, none] {
        short["state"].as_object_mut().unwrap().remove("sequences");
        let mut all = all.clone();
        all["state"].as_object_mut().unwrap().remove("sequences");
        assert_eq!(short, all);
    }
    // An edit in one changes its mark alone, and so does a new name. One in the film changes none.
    let mut now = |d: &mut Desk| full(d, json!([]))["scenes"].as_array().unwrap().clone();
    d.edit(Some("b"), json!([text("more", "More", 1, 1, 20)]));
    let after = now(&mut d);
    assert!(after[0] == marks[0] && after[1]["hash"] != marks[1]["hash"]);
    d.edit(None, json!([text("on-top", "On top", 1, 1, 20)]));
    assert_eq!(now(&mut d), after);
    d.edit(None, json!([{ "op": "set_sequence", "id": "a", "name": "Another" }]));
    assert!(now(&mut d)[0]["hash"] != marks[0]["hash"]);

    let said = d.call("project_status", json!({ "detail": "full", "scenes": ["c"] })).unwrap_err();
    assert!(said.message.contains("there are a, b"), "{said}");
    let said = d.call("project_status", json!({ "scenes": ["a"] })).unwrap_err();
    assert!(said.message.contains("detail full"), "{said}");
}

#[test]
fn a_timeline_file_with_scenes_is_refused() {
    let mut d = Desk::new("otio");
    let e = d.call("timeline_export", json!({ "output": "film.otio" })).unwrap_err();
    assert!(e.message.contains("can't hold scenes yet"), "{e}");
}
