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
    let numbers = |v: &Value| {
        v.as_array()
            .unwrap()
            .iter()
            .flat_map(|p| p.as_array().unwrap())
            .map(|n| n.as_f64().unwrap())
            .collect::<Vec<_>>()
    };
    let near = |a: &Value, b: Value| numbers(a).len() == numbers(&b).len() && numbers(a).iter().zip(numbers(&b)).all(|(a, b)| (a - b).abs() < 1e-6);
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

/// How long this thread has run, where the system says; else the time.
fn on_cpu() -> std::time::Duration {
    static BEGAN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let ran = std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()
        .and_then(|s| s.split(' ').next()?.parse().ok());
    ran.map_or_else(|| BEGAN.get_or_init(std::time::Instant::now).elapsed(), std::time::Duration::from_nanos)
}

/// A hundred boxes in under 50 ms of work, of layers that were not looked at before, also with a font as
/// large as one for Chinese or Japanese; and a thousand once they were.
#[test]
fn a_hundred_boxes_come_quickly() {
    for large in [false, true] {
        let root = Root::new(if large { "speed-large" } else { "speed" });
        if large {
            let mut font = std::fs::read(FONT).unwrap();
            font.resize(14 << 20, 0);
            std::fs::write(root.0.join("font.otf"), font).unwrap();
        }
        let mut s = Studio::new(&root);
        let (font, svg) = (s.font.clone(), s.svg.clone());
        let word = |i: usize| {
            if i % 2 == 0 {
                json!({ "op": "add_text", "id": format!("l{i}"), "text": format!("Some words {i}"), "font": font, "size_px": 20, "x": i % 200, "y": 20 + i % 150, "start": i / 100, "duration": 1 })
            } else {
                json!({ "op": "add_vector", "id": format!("l{i}"), "svg": svg, "x": i % 200, "y": i % 150, "start": i / 100, "duration": 1 })
            }
        };
        for from in [0, 500] {
            s.edit((from..from + 500).map(word).collect());
        }
        s.edit((0..1000).filter(|i| i % 10 < 3).map(|i| json!({ "op": "set_keyframes", "layer": format!("l{i}"), "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 45 }] })).collect());
        let mut time = |s: &mut Studio, frame: i64, count: usize| {
            let began = on_cpu();
            assert_eq!(s.boxes(frame).len(), count);
            on_cpu() - began
        };
        // Each second shows another hundred, so none is known from before. The first call reads the project.
        time(&mut s, 0, 100);
        let new = (1..8).map(|second| time(&mut s, second * 30, 100)).min().unwrap();
        println!("100 new boxes of 1000 layers, {} font: {new:?}", if large { "a large" } else { "a small" });
        assert!(new.as_millis() < 50, "{new:?}");
        s.edit(
            (0..1000)
                .map(|i| json!({ "op": "set_layer", "layer": format!("l{i}"), "start": 0 }))
                .collect::<Value>(),
        );
        let first = time(&mut s, 3, 1000);
        let again = (0..5).map(|_| time(&mut s, 3, 1000)).min().unwrap();
        println!("1000 boxes: first {first:?}, again {again:?}");
        assert!(again.as_millis() < 50, "{again:?}");
    }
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

/// What the frame has, taken apart run by run in its order and laid together again.
fn in_runs(s: &mut Studio, frame: i64, selected: &[Value]) -> i32 {
    let (_, whole) = s.png(json!({ "frame": frame }));
    let mut order: Vec<Value> = s
        .boxes(frame)
        .iter()
        .map(|b| {
            if b.get("layer").is_some() {
                json!({ "layer": b["layer"] })
            } else {
                json!({ "clip": b["clip"] })
            }
        })
        .collect();
    order.reverse();
    // Runs of selected and not selected, lowest first; the lowest run is drawn as it is.
    let mut runs: Vec<Vec<Value>> = Vec::new();
    for item in &order {
        match runs.last_mut().filter(|r| selected.contains(&r[0]) == selected.contains(item)) {
            Some(run) => run.push(item.clone()),
            None => runs.push(vec![item.clone()]),
        }
    }
    let rest: Vec<Value> = runs[1..].concat();
    let mut laid = s.png(json!({ "frame": frame, "without": rest })).1.data;
    for run in &runs[1..] {
        let (made, part) = s.png(json!({ "frame": frame, "only": run }));
        assert!(made.get("between").is_none(), "a run is unbroken: {made}");
        let Some(x0) = made["region"]["x0"].as_u64() else { continue };
        let y0 = made["region"]["y0"].as_u64().unwrap();
        for (i, px) in part.data.chunks_exact(4).enumerate() {
            let at = ((y0 as usize + i / part.width) * W + x0 as usize + i % part.width) * 4;
            let a = px[3] as f64 / 255.0;
            for c in 0..3 {
                laid[at + c] = (px[c] as f64 * a + laid[at + c] as f64 * (1.0 - a)).round() as u8;
            }
        }
    }
    laid.iter().zip(&whole.data).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap()
}

const HALF: &str = r#"/* tomada effect
{ "name": "half", "version": "1.0.0", "description": "Half as strong", "use_when": "in a test", "fails_when": "never", "kind": "filter", "inputs": ["picture"], "params": [] }
*/
fn effect(uv: vec2f) -> vec4f { let c = sample(uv); return vec4f(c.gbr, c.a * 0.5); }
"#;

/// Every kind of thing a frame can have, selected with something in between, over and under it.
#[test]
fn a_selection_with_gaps_says_so_and_goes_together_in_runs() {
    let root = Root::new("runs");
    make_media::plate(&root.0, W as u32, H as u32, 2);
    let mut s = Studio::new(&root);
    let clip = s.ws.media_import(P, "plate.mp4").unwrap().hash;
    let (font, svg) = (s.font.clone(), s.svg.clone());
    s.ws.effect_create(P, Some(HALF), None).unwrap();
    let text = |id: &str, x: i32, y: i32| json!({ "op": "add_text", "id": id, "text": "Tomada", "font": font, "size_px": 48, "x": x, "y": y });
    s.edit(json!([
        { "op": "add_clip", "id": "under", "media": clip, "stream": "video", "track": 0, "start": 0, "duration": 2 },
        { "op": "add_clip", "id": "shape", "media": clip, "stream": "video", "track": 1, "start": 0, "duration": 2 },
        { "op": "set_mask", "clip": "shape", "mask": { "path": "M20 20H200V120H20Z", "feather": 6 } },
        { "op": "add_clip", "id": "matte", "media": clip, "stream": "video", "track": 2, "start": 0, "duration": 2 },
        { "op": "set_mask", "clip": "matte", "mask": { "matte": clip } },
        { "op": "set_transform", "clip": "matte", "scale": 0.6, "x": 50, "y": 20 },
        { "op": "add_effect", "clip": "matte", "effect": "half" },
        { "op": "add_vector", "id": "low", "svg": svg, "x": 40, "y": 40, "scale": 3, "below_track": 1 },
        { "op": "add_vector", "id": "mid", "svg": svg, "x": 150, "y": 60, "scale": 3, "below_track": 2, "opacity": 0.7 },
        text("word", 60, 90),
        { "op": "set_motion", "layer": "word", "motion": { "depth": { "base": 300, "tracks": [{ "amount": -300, "start": 0, "duration": 1, "ease": "linear" }] }, "opacity": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": 1, "stagger": "1/20", "ease": "linear" }] }, "blur": { "base": 2 } } },
        { "op": "add_effect", "layer": "mid", "effect": "half" },
        { "op": "add_vector", "id": "top", "svg": svg, "x": 100, "y": 80, "opacity": 0.5 },
        { "op": "add_cue", "id": "cue", "start": 1, "end": 2, "text": "words over all" } ]));
    let l = |id: &str| json!({ "layer": id });
    let c = |id: &str| json!({ "clip": id });
    for (frame, selected, between, above) in [
        (15, vec![l("word")], vec![], vec![l("top")]),
        (15, vec![l("low"), l("word")], vec![c("shape"), l("mid"), c("matte")], vec![l("top")]),
        (15, vec![c("shape"), l("mid")], vec![], vec![c("matte"), l("word"), l("top")]),
        (15, vec![c("matte"), l("low")], vec![c("shape"), l("mid")], vec![l("word"), l("top")]),
        (
            15,
            vec![c("under"), l("top")],
            vec![l("low"), c("shape"), l("mid"), c("matte"), l("word")],
            vec![],
        ),
    ] {
        let made = s.png(json!({ "frame": frame, "only": selected })).0;
        let listed = |key: &str| made.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        assert_eq!((listed("between"), listed("above")), (between, above), "{selected:?}");
        let off = in_runs(&mut s, frame, &selected);
        assert!(off <= 4, "{selected:?}: off by {off}");
    }
    // With a caption on, it is in the first picture and a selection under it comes out over it: only there.
    let (_, rest) = s.png(json!({ "frame": 40, "without": [l("top")] }));
    let (_, whole) = s.png(json!({ "frame": 40 }));
    let differ: Vec<usize> = rest
        .data
        .chunks_exact(4)
        .zip(whole.data.chunks_exact(4))
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(i, _)| i)
        .collect();
    assert!(
        !differ.is_empty() && differ.iter().all(|i| (100..140).contains(&(i % W)) && (80..100).contains(&(i / W))),
        "nothing but the layer went"
    );
    // Nothing yet to be seen of the text: it takes no click, and is not between or above.
    assert!(!s.boxes(0).iter().any(|b| b["layer"] == "word"));
    assert!(s.png(json!({ "frame": 0, "only": [c("matte")] })).0["above"] == json!([l("top")]));
    let e = s.call("render_png", json!({ "output": "no.png", "frame": 1, "only": [] })).unwrap_err();
    assert!(e.code == Code::InvalidRequest && e.message.contains("only names nothing"), "{e}");
}

/// In a dissolve both clips are there past their own edges, alone and without the other.
#[test]
fn a_clip_in_a_dissolve_is_there_alone() {
    let root = Root::new("dissolve");
    make_media::plate(&root.0, W as u32, H as u32, 2);
    let mut s = Studio::new(&root);
    let clip = s.ws.media_import(P, "plate.mp4").unwrap().hash;
    let svg = s.svg.clone();
    s.edit(json!([
        { "op": "add_vector", "id": "low", "svg": svg, "x": 100, "y": 80, "scale": 4, "below_track": 0 },
        { "op": "add_clip", "id": "a", "media": clip, "stream": "video", "track": 0, "start": 0, "duration": 1 },
        { "op": "add_clip", "id": "b", "media": clip, "stream": "video", "track": 0, "start": 1, "source_in": "1/2", "duration": 1 },
        { "op": "set_transform", "clip": "a", "scale": 0.7, "x": -30 },
        { "op": "set_transform", "clip": "b", "scale": 0.7, "x": 30, "y": 10, "opacity": 0.9 },
        { "op": "add_transition", "transition": "dissolve", "from": "a", "to": "b", "before": "1/3", "after": "1/3" } ]));
    // 20 to 40, the cut at 30.
    for frame in [21, 25, 29, 30, 33, 39] {
        for id in ["a", "b"] {
            let made = s.png(json!({ "frame": frame, "only": [{ "clip": id }] })).0;
            assert!(made["region"].is_object(), "clip {id} at {frame}");
            let off = in_runs(&mut s, frame, &[json!({ "clip": id })]);
            assert!(off <= 3, "clip {id} at {frame}: off by {off}");
        }
        let (_, alone) = s.png(json!({ "frame": frame, "without": [{ "clip": "b" }] }));
        assert!(
            alone.data[(90 * W + 60) * 4] > 0 || alone.data[(90 * W + 60) * 4 + 1] > 0 || alone.data[(90 * W + 60) * 4 + 2] > 0,
            "a is there at {frame} without b"
        );
    }
    // At its first moment the clip coming in is not to be seen, and takes no click.
    let names = |s: &mut Studio, k| s.boxes(k).iter().filter_map(|b| b["clip"].as_str().map(String::from)).collect::<Vec<_>>();
    assert_eq!(
        (names(&mut s, 20), names(&mut s, 21), names(&mut s, 41)),
        (vec!["a".to_string()], vec!["b".to_string(), "a".to_string()], vec!["b".to_string()])
    );
    s.edit(json!([{ "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": "1/3", "value": 1 }] }]));
    assert_eq!((names(&mut s, 0), names(&mut s, 1)), (vec![], vec!["a".to_string()]));
}

#[test]
fn a_picture_comes_back_in_the_reply() {
    let root = Root::new("look");
    let mut s = Studio::new(&root);
    let svg = s.svg.clone();
    s.edit(json!([{ "op": "add_vector", "id": "a", "svg": svg, "x": 5, "y": 3, "start": 0, "duration": 1 }]));
    let project = json!(P);
    let ask = |s: &mut Studio, args: Value| {
        let mut args = args;
        args["project"] = project.clone();
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "render_png", "arguments": args } });
        tomada::mcp::handle(&mut s.ws, &call).unwrap()["result"].clone()
    };
    let files = || std::fs::read_dir(&root.0).unwrap().count();
    let before = files();
    let seen = ask(&mut s, json!({ "frame": 1 }));
    assert_eq!(seen["isError"], json!(false), "{seen}");
    assert_eq!(files(), before, "nothing is written");
    // The picture is an image, once, and its words are the only other part.
    let content = seen["content"].as_array().unwrap();
    assert_eq!((content.len(), &content[1]["type"], &content[1]["mimeType"]), (2, &json!("image"), &json!("image/png")));
    assert!(seen.get("structuredContent").is_none());
    let said: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
    assert!(said.get("path").is_none() && said.get("file_sha256").is_none() && said["picture"].get("data").is_none(), "{said}");
    assert_eq!(said["picture"], json!({ "width": said["width"], "height": said["height"], "scale": 1.0 }), "a small canvas is whole");

    // With a file: the same pixels in it, the reply as it always was, and the picture beside it when asked.
    let kept = ask(&mut s, json!({ "frame": 1, "output": "kept.png" }));
    assert_eq!(kept["content"].as_array().unwrap().len(), 1);
    assert_eq!(kept["structuredContent"]["pixels_sha256"], said["pixels_sha256"]);
    assert!(kept["structuredContent"].get("picture").is_none());
    let file = std::fs::read(root.0.join("kept.png")).unwrap();
    let both = ask(&mut s, json!({ "frame": 1, "output": "both.png", "picture": true, "scale": 0.5 }));
    let words: Value = serde_json::from_str(both["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!((&words["picture"]["scale"], words["file_sha256"].is_string()), (&json!(0.5), true));
    assert_eq!(std::fs::read(root.0.join("both.png")).unwrap(), file, "the file is whole");

    // A part of it, at full size, has the pixels of that part.
    let png = image_of(&file);
    let part = s.call("render_png", json!({ "frame": 1, "region": { "x0": 3, "y0": 2, "x1": 9, "y1": 6 } })).unwrap();
    assert_eq!(part["picture"]["region"], json!({ "x0": 3, "y0": 2, "x1": 9, "y1": 6 }));
    let cut = image_of(&decoded(part["picture"]["data"].as_str().unwrap()));
    assert_eq!((cut.width, cut.height), (6, 4));
    for y in 0..4usize {
        for x in 0..6usize {
            let at = ((y + 2) * png.width as usize + x + 3) * 4;
            assert_eq!(cut.data[(y * 6 + x) * 4..][..4], png.data[at..at + 4]);
        }
    }
    for (bad, why) in [
        (json!({ "picture": false }), "give output"),
        (json!({ "scale": 2 }), "scale is"),
        (json!({ "region": { "x0": 9000, "y0": 0, "x1": 9001, "y1": 1 } }), "no pixel"),
        (json!({ "only": [{ "layer": "a" }], "region": { "x0": 0, "y0": 0, "x1": 1, "y1": 1 } }), "leave region out"),
    ] {
        let e = s.call("render_png", bad).unwrap_err();
        assert!(e.message.contains(why), "{}", e.message);
    }
}

fn image_of(png: &[u8]) -> tomada::image::Rgba {
    tomada::image::decode_png(png).unwrap()
}

fn decoded(base64: &str) -> Vec<u8> {
    let digit = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|d| *d == c).unwrap_or(0) as u32;
    let mut out = Vec::new();
    for four in base64.as_bytes().chunks(4) {
        let n = four.iter().fold(0, |n, c| n << 6 | digit(*c));
        out.extend_from_slice(&n.to_be_bytes()[1..]);
    }
    let pad = base64.bytes().rev().take_while(|c| *c == b'=').count();
    out.truncate(out.len() - pad);
    out
}
