//! Text that changes with time and stays one line to edit: a number that
//! counts and words that come on the beat. Needs a graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::{AssetKind, CacheConfig, Code, Request, Time, Workspace};

const P: &str = "telling.toma";
const W: usize = 960;
const H: usize = 120;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Studio {
    ws: Workspace,
    head: i64,
    font: String,
    _root: Root,
}

impl Studio {
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-telling-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut ws = Workspace::with_cache(&dir, CacheConfig { dir: Some(dir.join("cache")), ..Default::default() }).unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
        let font = ws.asset_import(P, "DM Sans", AssetKind::Font).unwrap().hash;
        Studio { ws, head: 0, font, _root: Root(dir) }
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).expect("a call a client may send");
        self.ws.execute(request)
    }

    fn try_edit(&mut self, ops: Value) -> tomada::Result<Value> {
        self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops }))
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.try_edit(ops).unwrap();
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn undo(&mut self, tool: &str) {
        self.head = self.call(tool, json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    /// A line of text from 1 s to 5 s, with `more` in the op.
    fn text(&self, id: &str, text: &str, more: Value) -> Value {
        let mut op = json!({ "op": "add_text", "id": id, "text": text, "font": self.font, "size_px": 40, "x": 10, "y": 80, "start": 1, "duration": 4 });
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        op
    }

    /// The pixels of a frame, the same from the cache as without it.
    fn frame(&mut self, k: i64) -> Vec<u8> {
        let (_, clean) = self.ws.render_frame_pixels_clean(P, None, k).unwrap();
        for _ in 0..2 {
            assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        }
        clean
    }

    /// How bright the brightest pixel of each column between two is.
    fn lit(rgb: &[u8], from: f64, to: f64) -> u8 {
        (from as usize..to as usize).flat_map(|x| (0..H).map(move |y| rgb[(y * W + x) * 3])).max().unwrap()
    }

    /// Where each word of a line lies, by a named range.
    fn boxes(&mut self, layer: &str, words: &[&str]) -> Vec<(f64, f64)> {
        words
            .iter()
            .map(|w| {
                let seen = self.call("layer_inspect", json!({ "layer": layer, "range": w })).unwrap();
                let b = &seen["ranges"][0]["rects"][0];
                (b["x0"].as_f64().unwrap(), b["x1"].as_f64().unwrap())
            })
            .collect()
    }
}

#[test]
fn a_number_counts_with_ordinary_keys() {
    let mut s = Studio::new("count");
    // Each number as it is without keys, for what a frame is to show.
    let still = |s: &mut Studio, value: f64, decimals: u32| {
        s.edit(json!([s.text("n", "{number} %", json!({ "number": { "value": value, "decimals": decimals } }))]));
        let rgb = s.frame(60);
        s.undo("edit_undo");
        rgb
    };
    let shows: Vec<Vec<u8>> = [0.0, 25.0, 50.0, 100.0].map(|v| still(&mut s, v, 0)).into();
    assert!(shows.windows(2).all(|w| w[0] != w[1]));

    s.edit(json!([s.text("n", "{number} %", json!({ "number": { "decimals": 0 } })),
        { "op": "set_keyframes", "layer": "n", "property": "number", "keys": [{ "at": 0, "value": 0 }, { "at": 2, "value": 100 }] }]));
    // It appears at 1 s: 0 there, a quarter at half a second, 100 from 3 s on.
    for (k, want) in [(30, 0), (45, 1), (60, 2), (90, 3), (140, 3)] {
        assert!(s.frame(k) == shows[want], "frame {k}");
    }
    assert!(s.frame(29).iter().all(|v| *v == 0), "not there yet");
    // The whole count is drawn, and holding it costs no frames.
    let range = s.ws.render_range(P, "count.mkv", None, Some(Time::int(1)), Some(Time::int(5)), false, true).unwrap();
    let hashes = range.frame_hashes.unwrap();
    let kinds: std::collections::HashSet<&String> = hashes.iter().collect();
    assert_eq!(kinds.len(), 61, "61 numbers from 0 to 100 at 30 frames a second for 2 s");

    // Asked about a frame, the layer says what it reads there.
    let seen = s.call("layer_inspect", json!({ "layer": "n", "frame": 60 })).unwrap();
    let read: String = seen["shaping"]["clusters"].as_array().unwrap().iter().map(|c| c["text"].as_str().unwrap()).collect();
    assert_eq!(read, "50 %");

    // The words round it are edited like any others, and the count goes on.
    let done = s.edit(json!([{ "op": "update_text", "id": "n", "text": "of {number}" }, { "op": "edit_text", "id": "n", "start": 0, "end": 2, "text": "up to" }]));
    assert_eq!(done["layers"][0]["layer"], json!("n"));
    let state = s.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["layers"][0].clone();
    assert_eq!((&state["text"], &state["keyframes"][0]["property"]), (&json!("up to {number}"), &json!("number")));
    assert!(s.frame(60) != s.frame(90));
    for tool in ["edit_undo", "edit_undo", "edit_redo", "edit_undo"] {
        s.undo(tool);
    }
    s.call("project_replay", json!({})).unwrap();

    // Its digits are equally wide, so what follows stands still.
    let mut at = Vec::new();
    for v in [11, 47, 88] {
        s.edit(json!([s.text("w", "{number} %", json!({ "number": { "value": v }, "ranges": [{ "id": "sign", "start": 9, "end": 10 }] }))]));
        at.push(s.boxes("w", &["sign"])[0].0);
        s.undo("edit_undo");
    }
    assert!(at.iter().all(|x| (x - at[0]).abs() < 0.01), "{at:?}");
}

/// The last key is at the layer's end, where no frame is: the last frame shows its number.
#[test]
fn a_count_ends_on_its_last_number() {
    for (name, rate) in [("30", Time::int(30)), ("23.976", Time::new(24000, 1001).unwrap())] {
        let mut s = Studio::new(&format!("arrives-{name}"));
        s.ws.project_create_timeline("r.toma", W as u32, H as u32, rate, None).unwrap();
        let font = s.ws.asset_import("r.toma", "DM Sans", tomada::AssetKind::Font).unwrap().hash;
        let mut head = 0;
        let mut edit = |s: &mut Studio, ops: Value| {
            head = s.ws.edit_apply("r.toma", head, &serde_json::from_value::<Vec<tomada::Op>>(ops).unwrap(), None, None).unwrap().revision;
        };
        let read = |s: &mut Studio, frame: i64| s.ws.layer_inspect_at("r.toma", "n", None, frame).unwrap().text;
        let count = |more: Value| {
            let mut op = json!({ "op": "add_text", "id": "n", "text": "{number}", "number": {}, "font": font, "size_px": 40, "x": 10, "y": 80 });
            op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!([op, { "op": "set_keyframes", "layer": "n", "property": "number", "keys": [{ "at": 0, "value": 0 }, { "at": 4, "value": 100 }] }])
        };
        // With an end of its own, and to the end of the timeline, which another layer makes.
        let to_end = json!([{ "op": "add_vector", "id": "long", "path": "M0 0H1V1Z", "start": 0, "duration": 5 }]);
        edit(&mut s, count(json!({ "start": 1, "duration": 4 })));
        let last = Time::int(5).times(rate).unwrap().ceil() - 1;
        assert_eq!((read(&mut s, last).as_str(), read(&mut s, last - 1).as_str()), ("100", "98"), "{name}");
        // Preview, cache, a film and its frames are one picture, and it is that of the number itself.
        let (_, clean) = s.ws.render_frame_pixels_clean("r.toma", None, last).unwrap();
        assert!(s.ws.render_frame_pixels("r.toma", None, last).unwrap().1 == clean);
        let film = s.ws.live_film("r.toma", None).unwrap();
        let live = s.ws.live_frame(&film, last, (W as u32, H as u32)).unwrap();
        let live: Vec<u8> = live.chunks_exact(live.len() / (W * H)).flat_map(|p| p[..3].to_vec()).collect();
        assert!(live.iter().zip(&clean).all(|(a, b)| a.abs_diff(*b) <= 2));
        let hashes = s.ws.render_range("r.toma", &format!("{name}.mkv"), None, None, None, false, true).unwrap().frame_hashes.unwrap();
        assert_eq!(hashes[last as usize], tomada::state::sha256_hex(&clean));
        // Cut in the middle it stops where it is, and drawn out again it arrives, or holds.
        edit(&mut s, json!([{ "op": "set_layer", "layer": "n", "duration": 2 }]));
        let middle = Time::int(3).times(rate).unwrap().ceil() - 1;
        assert_eq!(read(&mut s, middle), "49", "{name}");
        edit(&mut s, json!([{ "op": "set_layer", "layer": "n", "duration": 4 }]));
        assert_eq!(read(&mut s, last), "100");
        edit(&mut s, json!([{ "op": "set_layer", "layer": "n", "duration": 6 }]));
        assert_eq!((read(&mut s, last).as_str(), read(&mut s, last + 1).as_str()), ("99", "100"), "with more to come it goes on as it was");
        // Without an end it goes to that of the timeline, and that one can move.
        edit(&mut s, json!([{ "op": "remove_layer", "id": "n" }]));
        edit(&mut s, to_end);
        edit(&mut s, count(json!({ "start": 1 })));
        assert_eq!(read(&mut s, last), "100");
        s.ws.render_frame_pixels("r.toma", None, last).unwrap();
        edit(&mut s, json!([{ "op": "set_layer", "layer": "long", "duration": 8 }]));
        assert_eq!(read(&mut s, last), "99", "the timeline goes on, and so does the count");
        assert!(s.ws.render_frame_pixels("r.toma", None, last).unwrap().1 == s.ws.render_frame_pixels_clean("r.toma", None, last).unwrap().1);
        s.ws.project_replay("r.toma").unwrap();
    }
}

/// 999 to 1,000 and a number below nothing, written three ways.
#[test]
fn thousands_are_set_apart() {
    let mut s = Studio::new("thousands");
    let plain = |s: &mut Studio, text: &str| {
        s.edit(json!([s.text("p", text, json!({ "number": { "value": 0 } }))]));
        let seen = s.call("layer_inspect", json!({ "layer": "p" })).unwrap();
        s.undo("edit_undo");
        seen["text"].as_str().unwrap().to_string()
    };
    assert_eq!(plain(&mut s, "{number} films"), "0 films");
    for (separator, below, at) in [(json!(","), "-1,250.5 films", "1,000.0 films"), (json!("."), "-1.250,5 films", "1.000,0 films"), (json!(" "), "-1\u{a0}250.5 films", "1\u{a0}000.0 films"), (Value::Null, "-1250.5 films", "1000.0 films")] {
        s.edit(json!([s.text("n", "{number} films", json!({ "number": { "decimals": 1, "separator": separator }, "word_times": [0, 1] })),
            { "op": "set_keyframes", "layer": "n", "property": "number", "keys": [{ "at": 0, "value": -1250.5 }, { "at": 1, "value": 999 }, { "at": 2, "value": 1000 }] }]));
        let read = |s: &mut Studio, frame: i64| s.call("layer_inspect", json!({ "layer": "n", "frame": frame })).unwrap()["text"].as_str().unwrap().to_string();
        assert_eq!((read(&mut s, 30).as_str(), read(&mut s, 60).as_str(), read(&mut s, 90).as_str()), (below, if separator == json!(".") { "999,0 films" } else { "999.0 films" }, at));
        // The number is one word however it is written: the second comes at its own time.
        let films = s.frame(59);
        assert!(films != s.frame(65), "{separator}");
        s.call("project_replay", json!({})).unwrap();
        s.undo("edit_undo");
    }
    // The longest there is has room to be laid out in.
    s.edit(json!([s.text("n", &format!("{}{{number}}", "a".repeat(480)), json!({ "number": { "decimals": 6, "separator": "," } }))]));
    let op = s.text("m", &format!("{}{{number}}", "a".repeat(495)), json!({ "number": { "decimals": 6, "separator": "," } }));
    assert!(s.try_edit(json!([op])).unwrap_err().message.contains("1 to 512 characters"));
}

/// Places in the reply are those an edit takes, though the number reads shorter or longer.
#[test]
fn an_inspection_counts_as_an_edit_does() {
    let mut s = Studio::new("places");
    s.edit(json!([s.text("n", "up {number} new bars", json!({ "number": { "value": 1250, "separator": "," }, "ranges": [{ "id": "new", "start": 12, "end": 15 }, { "id": "count", "start": 3, "end": 11 }] }))]));
    let stored = "up {number} new bars";
    for args in [json!({ "layer": "n" }), json!({ "layer": "n", "frame": 40 })] {
        let seen = s.call("layer_inspect", args).unwrap();
        assert_eq!(seen["text"], json!("up 1,250 new bars"));
        for c in seen["shaping"]["clusters"].as_array().unwrap() {
            let (from, to) = (c["start"].as_u64().unwrap() as usize, c["end"].as_u64().unwrap() as usize);
            let text = c["text"].as_str().unwrap();
            assert!(&stored[from..to] == text || (from, to) == (3, 11) && "1,250".contains(text), "{c}");
        }
        for r in seen["ranges"].as_array().into_iter().flatten() {
            let want = if r["id"] == json!("new") { (12, 15) } else { (3, 11) };
            assert_eq!((r["start"].as_u64().unwrap(), r["end"].as_u64().unwrap()), want, "{r}");
        }
    }
    let seen = s.call("layer_inspect", json!({ "layer": "n" })).unwrap();
    let place = |letter: &str| seen["shaping"]["clusters"].as_array().unwrap().iter().find(|c| c["text"] == json!(letter)).unwrap()["start"].as_u64().unwrap();
    s.edit(json!([{ "op": "edit_text", "id": "n", "start": place("b"), "end": place("s") + 1, "text": "songs" }]));
    assert_eq!(s.call("layer_inspect", json!({ "layer": "n" })).unwrap()["text"], json!("up 1,250 new songs"));
}

/// What a camera zooms on is there at every number.
#[test]
fn a_camera_looks_beside_a_number_not_at_it() {
    let mut s = Studio::new("camera");
    let look = |target: Value| json!({ "camera": { "target": target, "scale": { "base": 1, "tracks": [{ "amount": 3, "start": 0, "duration": 2, "ease": "linear" }] } } });
    let ranges = json!([{ "id": "digits", "start": 0, "end": 8 }, { "id": "sign", "start": 9, "end": 10 }]);
    let count = json!({ "op": "set_keyframes", "layer": "n", "property": "number", "keys": [{ "at": 0, "value": 100 }, { "at": 2, "value": 0 }] });
    for target in [json!({ "cluster": 4 }), json!({ "text": "1" }), json!({ "text": "-" }), json!({ "range": "digits" })] {
        let op = s.text("n", "{number} %", json!({ "number": {}, "ranges": ranges, "motion": look(target.clone()) }));
        let e = s.try_edit(json!([op])).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains("the number changes"), "{target}: {}", e.message);
    }
    // Not by the back door either: the camera is there first, and then the number.
    s.edit(json!([s.text("n", "100 %", json!({ "motion": look(json!({ "cluster": 1 })) }))]));
    let e = s.try_edit(json!([{ "op": "update_text", "id": "n", "text": "{number} %", "number": {} }])).unwrap_err();
    assert!(e.message.contains("the number changes"), "{}", e.message);
    s.undo("edit_undo");
    for target in [json!({ "text": "%" }), json!({ "range": "sign" })] {
        s.edit(json!([s.text("n", "{number} %", json!({ "number": {}, "ranges": ranges, "motion": look(target) })), count]));
        s.ws.render_range(P, "zoom.mkv", None, Some(Time::int(1)), Some(Time::int(4)), true, true).unwrap();
        s.undo("edit_undo");
    }
}

#[test]
fn words_come_on_the_beat_in_one_line() {
    let mut s = Studio::new("words");
    let words = ["these", "five", "words", "land", "here"];
    let line = words.join(" ");
    let ranges = |line: &str, words: &[&str]| -> Value { words.iter().map(|w| { let i = line.find(w).unwrap(); json!({ "id": w, "start": i, "end": i + w.len() }) }).collect() };
    s.edit(json!([s.text("plain", &line, json!({}))]));
    let whole = s.frame(140);
    s.undo("edit_undo");
    s.edit(json!([s.text("line", &line, json!({ "word_times": [0, "1/2", 1, "3/2", 2], "ranges": ranges(&line, &words) }))]));
    let boxes = s.boxes("line", &words);
    // Each on its beat, over a tenth of a second, and nothing beside it moves.
    for (i, (x0, x1)) in boxes.iter().enumerate() {
        let beat = 30 + 15 * i as i64;
        let shown = |s: &mut Studio, k: i64| Studio::lit(&s.frame(k), *x0, *x1);
        assert_eq!([shown(&mut s, beat - 1), shown(&mut s, beat), shown(&mut s, beat + 3)], [0, 0, 255], "{}", words[i]);
        let half = shown(&mut s, beat + 1);
        assert!((60..=110).contains(&half), "{}: {half} a third of the way", words[i]);
    }
    assert!(s.frame(93) == whole, "with every word there it is the plain line");

    // Another word: those after it make room, and each keeps its beat.
    s.edit(json!([{ "op": "edit_text", "id": "line", "start": 6, "end": 10, "text": "seventeen" }]));
    let new = ["these", "seventeen", "words", "land", "here"];
    s.edit(json!([{ "op": "update_text", "id": "line", "size_px": 30, "ranges": ranges(&new.join(" "), &new) }]));
    let moved = s.boxes("line", &new);
    assert!(moved.windows(2).all(|w| w[0].1 < w[1].0), "{moved:?}");
    for (i, (x0, x1)) in moved.iter().enumerate() {
        let beat = 30 + 15 * i as i64;
        assert_eq!([beat, beat + 3].map(|k| Studio::lit(&s.frame(k), *x0, *x1)), [0, 255], "{}", new[i]);
    }
    // One word more comes with the last; one fewer leaves its time unused.
    s.edit(json!([{ "op": "update_text", "id": "line", "text": "these seventeen words land here now", "ranges": [{ "id": "now", "start": 32, "end": 35 }] }]));
    let (x0, x1) = s.boxes("line", &["now"])[0];
    assert_eq!([89, 93].map(|k| Studio::lit(&s.frame(k), x0, x1)), [0, 255]);
    s.edit(json!([{ "op": "update_text", "id": "line", "text": "these four", "ranges": [] }]));
    let sheet = s.call("render_sheet", json!({ "of": "line" })).unwrap();
    assert!(sheet["frames"].as_array().unwrap().iter().any(|f| f["frame"] == json!(48) && f["why"][0] == json!("word 2 of line")), "{}", sheet["frames"]);
    s.edit(json!([{ "op": "update_text", "id": "line", "word_times": [] }]));
    let layer = s.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["layers"][0].clone();
    assert!(layer.get("word_times").is_none(), "taken away it is a plain line");
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn both_go_with_everything_else_a_text_takes() {
    let mut s = Studio::new("all");
    s.edit(json!([
        s.text("t", "we made {number} films", json!({ "number": { "decimals": 1 }, "word_times": [0, "1/3", "2/3", 1], "group": "page",
            "motion": { "squash": { "base": 0.5, "tracks": [{ "amount": 0.5, "start": 0, "duration": 1, "stagger": "1/20", "ease": "linear" }] } } })),
        { "op": "set_keyframes", "layer": "t", "property": "number", "keys": [{ "at": 0, "value": -1.5 }, { "at": 3, "value": 12, "ease": "ease_out" }] },
        { "op": "set_keyframes", "layer": "t", "property": "position", "keys": [{ "at": 0, "value": { "x": 10, "y": 60 } }, { "at": 2, "value": { "x": 40, "y": 90 } }] },
        { "op": "set_group", "group": "page", "keyframes": [{ "property": "scale", "keys": [{ "at": 1, "value": 1 }, { "at": 4, "value": 1.3 }] }] },
        { "op": "add_effect", "layer": "t", "effect": "glow" },
    ]));
    // Frames are what the project says, in any order and from the cache.
    let seen: Vec<Vec<u8>> = [130, 31, 45, 52, 100, 45].map(|k| s.frame(k)).into();
    assert!(seen[2] == seen[5] && seen[1] != seen[2] && seen[2] != seen[3]);
    s.edit(json!([{ "op": "set_motion", "layer": "t", "motion": null }]));
    for k in [35, 60, 100] {
        s.frame(k);
    }
    // Moved in time, it does the same later.
    let before = s.frame(52);
    s.edit(json!([{ "op": "set_group", "group": "page", "keyframes": [{ "property": "scale", "keys": [] }] }]));
    let plain = s.frame(52);
    s.edit(json!([{ "op": "set_layer", "layer": "t", "start": 2 }]));
    assert!(s.frame(82) == plain && before != plain);
}

#[test]
fn what_cannot_be_is_refused_with_the_way_to_do_it() {
    let mut s = Studio::new("refused");
    let no = |s: &mut Studio, op: Value, why: &str| {
        let e = s.try_edit(json!([op])).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(why), "{why}: {}", e.message);
    };
    let op = s.text("a", "{number} %", json!({}));
    no(&mut s, op, "has no number: give number");
    let op = s.text("a", "a hundred", json!({ "number": {} }));
    no(&mut s, op, "holds {number} once");
    let op = s.text("a", "{number} of {number}", json!({ "number": {} }));
    no(&mut s, op, "holds {number} once");
    let op = s.text("a", "{number}", json!({ "number": { "decimals": 9 } }));
    no(&mut s, op, "0 to 6 decimals");
    let op = s.text("a", "one two", json!({ "word_times": [0, -1] }));
    no(&mut s, op, "0 or later");
    s.edit(json!([s.text("n", "{number}", json!({ "number": {} })), s.text("t", "plain", json!({})),
        { "op": "set_keyframes", "layer": "n", "property": "number", "keys": [{ "at": 0, "value": 1 }] }]));
    no(&mut s, json!({ "op": "set_keyframes", "layer": "t", "property": "number", "keys": [{ "at": 0, "value": 1 }] }), "no number for keys");
    no(&mut s, json!({ "op": "set_keyframes", "layer": "n", "property": "number", "keys": [{ "at": 0, "value": { "x": 1, "y": 2 } }] }), "is a number");
    no(&mut s, json!({ "op": "update_text", "id": "n", "number": null, "text": "1" }), "clear those keys first");
    no(&mut s, json!({ "op": "edit_text", "id": "n", "start": 2, "end": 4, "text": "" }), "holds {number} once");
    no(&mut s, json!({ "op": "set_group", "group": "g", "keyframes": [{ "property": "number", "keys": [{ "at": 0, "value": 1 }] }] }), "group");
    s.edit(json!([{ "op": "clear_keyframes", "layer": "n", "property": "number" }, { "op": "update_text", "id": "n", "number": null, "text": "1" }]));
}
