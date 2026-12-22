//! A frame in parts, for an app that moves things under a hand: everything but
//! some items, those alone, where each lies, and the files they are drawn from.
//! Every call goes in as the JSON a client sends. Needs ffmpeg and a graphics adapter.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tomada::{AssetKind, CacheConfig, Code, Op, Request, Time, Workspace};

#[path = "../examples/make_media.rs"]
mod make_media;

const P: &str = "parts.toma";
const W: usize = 320;
const H: usize = 180;
const FONT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fonts/Inter-Bold.otf");

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-parts-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(FONT, dir.join("font.otf")).unwrap();
        std::fs::write(
            dir.join("dot.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0H40V20H0Z" fill="#ff8000"/></svg>"##,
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

/// RGBA of a PNG the engine wrote.
struct Picture {
    width: usize,
    data: Vec<u8>,
}

fn read(path: &Path) -> Picture {
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut data = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut data).unwrap();
    if info.color_type == png::ColorType::Rgb {
        data = data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    }
    Picture {
        width: info.width as usize,
        data,
    }
}

struct Studio {
    ws: Workspace,
    root: PathBuf,
    head: i64,
    font: String,
    svg: String,
}

impl Studio {
    fn new(root: &Root) -> Studio {
        let mut ws = Workspace::with_cache(
            &root.0,
            CacheConfig {
                dir: Some(root.0.join("cache")),
                ..Default::default()
            },
        )
        .unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
        let font = ws.asset_import(P, "font.otf", AssetKind::Font).unwrap().hash;
        let svg = ws.asset_import(P, "dot.svg", AssetKind::Svg).unwrap().hash;
        Studio {
            ws,
            root: root.0.clone(),
            head: 0,
            font,
            svg,
        }
    }

    fn edit(&mut self, ops: Value) {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        self.head = self.ws.edit_apply(P, self.head, &ops, None, None).unwrap().revision;
    }

    fn call(&mut self, name: &str, mut arguments: Value) -> tomada::Result<Value> {
        arguments["project"] = json!(P);
        let request: Request = serde_json::from_value(json!({ "tool": name, "args": arguments })).expect("a call a client may send");
        self.ws.execute(request)
    }

    fn png(&mut self, more: Value) -> (Value, Picture) {
        let mut call = json!({ "output": "part.png", "overwrite": true });
        call.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let made = self.call("render_png", call).unwrap();
        (made, read(&self.root.join("part.png")))
    }

    fn boxes(&mut self, frame: i64) -> Vec<Value> {
        self.call("layer_inspect", json!({ "frame": frame })).unwrap()["items"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// The largest difference in a channel between the frame and its two
    /// parts laid over each other, the upper one moved by `by`.
    fn apart(&mut self, frame: i64, items: &Value, by: (i64, i64), whole: &Picture) -> i32 {
        let (_, rest) = self.png(json!({ "frame": frame, "without": items }));
        let (made, part) = self.png(json!({ "frame": frame, "only": items }));
        let mut laid = rest.data;
        let (x0, y0) = (made["region"]["x0"].as_i64().unwrap() + by.0, made["region"]["y0"].as_i64().unwrap() + by.1);
        for (i, px) in part.data.chunks_exact(4).enumerate() {
            let (x, y) = (x0 + (i % part.width) as i64, y0 + (i / part.width) as i64);
            if (0..W as i64).contains(&x) && (0..H as i64).contains(&y) {
                let at = (y as usize * W + x as usize) * 4;
                for c in 0..3 {
                    let a = px[3] as f64 / 255.0;
                    laid[at + c] = (px[c] as f64 * a + laid[at + c] as f64 * (1.0 - a)).round() as u8;
                }
            }
        }
        laid.iter().zip(&whole.data).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap()
    }
}

#[test]
fn a_frame_comes_apart_and_goes_together_again() {
    let root = Root::new("apart");
    make_media::plate(&root.0, W as u32, H as u32, 2);
    let mut s = Studio::new(&root);
    let clip = s.ws.media_import(P, "plate.mp4").unwrap().hash;
    let (font, svg) = (s.font.clone(), s.svg.clone());
    s.edit(json!([
        { "op": "add_clip", "id": "under", "media": clip, "stream": "video", "track": 0, "start": 0, "duration": 2 },
        { "op": "add_clip", "id": "small", "media": clip, "stream": "video", "track": 1, "start": 0, "duration": 2 },
        { "op": "set_transform", "clip": "small", "scale": 0.4, "x": -60, "y": 30, "rotation": 12, "opacity": 0.8 },
        { "op": "add_effect", "clip": "small", "effect": "blur", "radius": 4 },
        { "op": "add_vector", "id": "dot", "svg": svg, "x": 200, "y": 40, "scale": 2, "opacity": 0.5 },
        { "op": "add_text", "id": "word", "text": "Tomada", "font": font, "size_px": 48, "x": 60, "y": 90, "color": "#ffe0c0" },
        { "op": "set_keyframes", "layer": "word", "property": "rotation", "keys": [{ "at": 0, "value": -20 }, { "at": 2, "value": 20 }] } ]));
    let (_, whole) = s.png(json!({ "frame": 12 }));
    // The word alone, both layers, all but the lowest clip, and that clip with everything.
    for items in [
        json!([{ "layer": "word" }]),
        json!([{ "layer": "word" }, { "layer": "dot" }]),
        json!([{ "layer": "word" }, { "layer": "dot" }, { "clip": "small" }]),
        json!([{ "clip": "under" }, { "layer": "word" }, { "layer": "dot" }, { "clip": "small" }]),
    ] {
        let off = s.apart(12, &items, (0, 0), &whole);
        assert!(off <= 2, "{items}: off by {off}");
    }

    // Moved by whole pixels, the picture is what the edit gives: a layer, and a clip with its blur and turn.
    let moved = [
        (
            json!([{ "layer": "word" }]),
            json!({ "op": "update_text", "id": "word", "x": 77, "y": 85 }),
            (17, -5),
        ),
        (
            json!([{ "layer": "word" }, { "layer": "dot" }, { "clip": "small" }]),
            json!([
            { "op": "update_text", "id": "word", "x": 70, "y": 97 }, { "op": "update_vector", "id": "dot", "x": 210, "y": 47 }, { "op": "set_transform", "clip": "small", "x": -50, "y": 37 }]),
            (10, 7),
        ),
    ];
    for (items, op, by) in moved {
        let before = s.head;
        s.edit(if op.is_array() { op } else { json!([op]) });
        let (_, after) = s.png(json!({ "frame": 12 }));
        s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
        assert!(s.head > before);
        let off = s.apart(12, &items, by, &after);
        assert!(off <= 3, "{items}: off by {off}");
    }

    // What was not asked for is not there, and the place is right.
    let (made, part) = s.png(json!({ "frame": 12, "only": [{ "layer": "dot" }] }));
    assert_eq!(
        (&made["region"], &made["width"], &made["height"]),
        (&json!({ "x0": 200, "y0": 40, "x1": 280, "y1": 80 }), &json!(80), &json!(40))
    );
    assert!(
        part.data
            .chunks_exact(4)
            .all(|p| (126..=129).contains(&p[3]) && p[0] >= 253 && (126..=130).contains(&p[1]) && p[2] <= 2),
        "half see-through, in its own colour"
    );
    assert!(made.get("clipped").is_none());
    s.edit(json!([{ "op": "update_vector", "id": "dot", "x": 300 }]));
    assert_eq!(s.png(json!({ "frame": 12, "only": [{ "layer": "dot" }] })).0["clipped"], json!(true));

    // Hidden stays hidden; at rest works too; the second look at the same parts draws nothing.
    s.edit(json!([{ "op": "set_layer", "layer": "dot", "hidden": true }]));
    let (made, clear) = s.png(json!({ "frame": 12, "only": [{ "layer": "dot" }] }));
    assert!(made.get("region").is_none() && clear.data == [0; 4]);
    assert!(s.png(json!({ "only": [{ "layer": "word" }] })).0["region"].is_object());
    assert_eq!(s.png(json!({ "frame": 12, "only": [{ "clip": "small" }] })).0["reuse"]["rendered"], json!(1));
    assert_eq!(s.png(json!({ "frame": 12, "only": [{ "clip": "small" }] })).0["reuse"]["reused"], json!(1));

    for (call, code, says) in [
        (json!({ "frame": 12, "only": [{ "layer": "nope" }] }), Code::NotFound, "no layer \"nope\""),
        (
            json!({ "frame": 12, "without": [{ "clip": "word" }] }),
            Code::NotFound,
            "no video clip \"word\"",
        ),
        (
            json!({ "frame": 12, "only": [{ "layer": "word" }], "without": [{ "layer": "dot" }] }),
            Code::InvalidRequest,
            "not both",
        ),
        (json!({ "only": [{ "clip": "small" }] }), Code::InvalidRequest, "give frame"),
        (
            json!({ "frame": 60, "without": [{ "clip": "under" }, { "clip": "small" }] }),
            Code::InvalidRequest,
            "0 .. 60",
        ),
    ] {
        let mut call = call;
        call["output"] = json!("no.png");
        let e = s.call("render_png", call.clone()).unwrap_err();
        assert!(e.code == code && e.message.contains(says), "{call}: {e}");
    }
    // The last frame is still one when everything that reached it is left out.
    s.png(json!({ "frame": 59, "without": [{ "clip": "under" }, { "clip": "small" }] }));
}

#[test]
fn everything_that_shows_has_a_box_in_order() {
    let root = Root::new("boxes");
    make_media::plate(&root.0, W as u32, H as u32, 2);
    let mut s = Studio::new(&root);
    let clip = s.ws.media_import(P, "plate.mp4").unwrap().hash;
    let (font, svg) = (s.font.clone(), s.svg.clone());
    let dot = |id: &str, more: Value| {
        let mut op = json!({ "op": "add_vector", "id": id, "svg": svg, "x": 100, "y": 50 });
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        op
    };
    s.edit(json!([
        { "op": "add_clip", "id": "under", "media": clip, "stream": "video", "track": 0, "start": 0, "duration": 2 },
        { "op": "add_clip", "id": "small", "media": clip, "stream": "video", "track": 1, "start": 0, "duration": 2 },
        { "op": "set_transform", "clip": "small", "scale": 0.5, "x": 40, "y": -10, "rotation": 90 },
        dot("turned", json!({})), dot("late", json!({ "start": 1 })), dot("hidden", json!({})), dot("clear", json!({ "opacity": 0 })), dot("behind", json!({ "below_track": 0 })), dot("between", json!({ "below_track": 1 })),
        { "op": "add_text", "id": "word", "text": "Tomada", "font": font, "size_px": 40, "x": 20, "y": 90 },
        { "op": "set_layer", "layer": "hidden", "hidden": true },
        { "op": "set_layer", "layer": "between", "locked": true },
        { "op": "set_keyframes", "layer": "turned", "property": "rotation", "keys": [{ "at": 0, "value": 90 }] },
        { "op": "set_keyframes", "layer": "turned", "property": "scale", "keys": [{ "at": 0, "value": 2 }] },
        { "op": "set_keyframes", "layer": "word", "property": "rotation", "keys": [{ "at": 0, "value": 30 }] } ]));
    let near = |a: &Value, b: Value| {
        a.to_string() == b.to_string()
            || a.as_array()
                .unwrap()
                .iter()
                .flat_map(|p| p.as_array().unwrap())
                .zip(b.as_array().unwrap().iter().flat_map(|p| p.as_array().unwrap()))
                .all(|(a, b)| (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 1e-6)
    };
    let seen = s.boxes(3);
    let names: Vec<&str> = seen.iter().map(|b| b.get("layer").or(b.get("clip")).unwrap().as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["word", "turned", "small", "between", "under"],
        "topmost first; late, hidden, clear and behind are not to be seen"
    );
    // 40 x 20 twice as large and a quarter turn round its middle at (120, 60).
    assert!(near(&seen[1]["corners"], json!([[140, 20], [140, 100], [100, 100], [100, 20]])), "{}", seen[1]);
    assert_eq!(seen[2]["kind"], Value::Null);
    // 160 x 90 round (200, 80), a quarter turn.
    assert!(near(&seen[2]["corners"], json!([[245, 0], [245, 160], [155, 160], [155, 0]])), "{}", seen[2]);
    assert_eq!(
        (&seen[3]["locked"], &seen[3]["kind"], &seen[3]["bounds"]),
        (&json!(true), &json!("vector"), &json!({ "x0": 100.0, "y0": 50.0, "x1": 140.0, "y1": 70.0 }))
    );
    // The bounds are where the ink is, for each as `layer_inspect` measures it alone.
    for b in seen.iter().filter(|b| b.get("layer").is_some()) {
        let alone = s.call("layer_inspect", json!({ "frame": 3, "layer": b["layer"] })).unwrap();
        for (edge, slack) in [("x0", (0.0, 1.0)), ("y0", (0.0, 1.0)), ("x1", (-1.0, 0.0)), ("y1", (-1.0, 0.0))] {
            let off = alone["ink_bounds"][edge].as_f64().unwrap() - b["bounds"][edge].as_f64().unwrap();
            assert!((-slack.1 - 0.01..=-slack.0 + 0.01).contains(&off), "{} {edge}: off by {off}", b["layer"]);
        }
    }
    assert_eq!(s.boxes(40).iter().filter(|b| b["layer"] == "late").count(), 1);
    // At rest, without a frame.
    let rest = s.call("layer_inspect", json!({})).unwrap();
    assert!(rest.get("frame").is_none() && rest["items"].as_array().unwrap().iter().any(|b| b["layer"] == "late"));
    assert_eq!(s.call("layer_inspect", json!({ "path": "path-1" })).unwrap_err().code, Code::InvalidRequest);
}

#[test]
fn a_hundred_boxes_come_quickly() {
    let root = Root::new("speed");
    let mut s = Studio::new(&root);
    let (font, svg) = (s.font.clone(), s.svg.clone());
    let ops: Value = (0..1000).map(|i| if i % 2 == 0 {
        json!({ "op": "add_text", "id": format!("l{i}"), "text": format!("Some words {i}"), "font": font, "size_px": 20, "x": i % 200, "y": 20 + i % 150, "start": i / 100, "duration": 1 })
    } else {
        json!({ "op": "add_vector", "id": format!("l{i}"), "svg": svg, "x": i % 200, "y": i % 150, "start": i / 100, "duration": 1 })
    }).collect();
    for part in ops.as_array().unwrap().chunks(500) {
        s.edit(json!(part));
    }
    let keys: Value = (300..400)
        .map(
            |i| json!({ "op": "set_keyframes", "layer": format!("l{i}"), "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 45 }] }),
        )
        .collect();
    s.edit(keys);
    let took = (0..5)
        .map(|_| {
            let began = std::time::Instant::now();
            assert_eq!(s.boxes(100).len(), 100);
            began.elapsed()
        })
        .min()
        .unwrap();
    println!("100 boxes of 1000 layers: {took:?}");
    assert!(took.as_millis() < 150, "{took:?}");
}

#[test]
fn an_embedded_file_is_read_back_by_its_hash() {
    let root = Root::new("asset");
    let mut s = Studio::new(&root);
    let (font, svg) = (s.font.clone(), s.svg.clone());
    let got = s.call("asset_read", json!({ "asset": svg })).unwrap();
    assert_eq!(
        (got["text"].as_str().unwrap(), &got["kind"], &got["name"]),
        (
            std::fs::read_to_string(root.0.join("dot.svg")).unwrap().as_str(),
            &json!("svg"),
            &json!("dot.svg")
        )
    );
    let got = s.call("asset_read", json!({ "asset": font })).unwrap();
    assert!(got.get("text").is_none() && got["data"] == json!(tomada::audio::base64(&std::fs::read(FONT).unwrap())));
    for no in ["", "font.otf", &"0".repeat(64)] {
        assert_eq!(s.call("asset_read", json!({ "asset": no })).unwrap_err().code, Code::NotFound, "{no:?}");
    }
}
