//! Many frames on one sheet: each cell is that frame of the film, made small,
//! wherever it lies and however it was obtained. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;

use serde_json::{json, Value};
use tomada::contract::PixelRect;
use tomada::{image, picture, AssetKind, CacheConfig, Code, Op, Request, Time, Workspace};

#[path = "../examples/make_media.rs"]
mod make_media;

const P: &str = "sheet.toma";
const W: u32 = 320;
const H: u32 = 180;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Eight seconds: a video as it is, then the same smaller with a line turning over it, then a gap with the line alone.
fn film(name: &str) -> (Root, Workspace) {
    let dir = std::env::temp_dir().join(format!("tomada-sheet-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root(dir.canonicalize().unwrap());
    make_media::plate(&root.0, W, H, 8);
    std::fs::write(
        root.0.join("dot.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0H40V20H0Z" fill="#ff8000"/></svg>"##,
    )
    .unwrap();
    let cache = CacheConfig {
        dir: Some(root.0.join("cache")),
        ..Default::default()
    };
    let mut ws = Workspace::with_cache(&root.0, cache).unwrap();
    ws.project_create_timeline(P, W, H, Time::int(30), None).unwrap();
    let media = ws.media_import(P, "plate.mp4").unwrap().hash;
    let svg = ws.asset_import(P, "dot.svg", AssetKind::Svg).unwrap().hash;
    let ops: Vec<Op> = serde_json::from_value(json!([
        { "op": "add_clip", "id": "a", "media": media, "stream": "video", "track": 0, "start": 0, "duration": 2 },
        { "op": "add_clip", "id": "b", "media": media, "stream": "video", "track": 0, "start": 2, "source_in": 3, "duration": 4 },
        { "op": "set_transform", "clip": "b", "scale": 0.7 },
        { "op": "add_vector", "id": "dot", "svg": svg, "x": 100, "y": 60, "start": 3, "duration": 5 },
        { "op": "set_keyframes", "layer": "dot", "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 5, "value": 300 }] },
    ]))
    .unwrap();
    ws.edit_apply(P, 0, &ops, None, None).unwrap();
    (root, ws)
}

fn call(ws: &mut Workspace, mut args: Value) -> tomada::Result<Value> {
    args["project"] = json!(P);
    let request: Request = serde_json::from_value(json!({ "tool": "render_sheet", "args": args })).expect("a call a client may send");
    ws.execute(request)
}

fn frames(of: &Value) -> Vec<i64> {
    of["frames"].as_array().unwrap().iter().map(|f| f["frame"].as_i64().unwrap()).collect()
}

/// Every cell of a sheet written to `file` against the frame rendered by itself, reduced alike.
fn check(root: &Root, said: &Value, file: &str, part: PixelRect) {
    let sheet = image::decode_png(&std::fs::read(root.0.join(file)).unwrap()).unwrap();
    let n = |k: &str| said[k].as_u64().unwrap() as u32;
    let (cw, ch, columns) = (n("cell_width"), n("cell_height"), n("columns"));
    assert_eq!((sheet.width, sheet.height), (n("width"), n("height")));
    let mut alone = Workspace::without_cache(&root.0).unwrap();
    let pitch = ((sheet.width - 8) / columns, ch + 28);
    for (i, k) in frames(said).into_iter().enumerate() {
        let (_, rgb) = alone.render_frame_pixels_clean(P, None, k).unwrap();
        let want = picture::sized(W, &rgb, 3, part, (cw, ch));
        let (left, top) = (8 + i as u32 % columns * pitch.0, 8 + i as u32 / columns * pitch.1);
        for y in 0..ch {
            let at = ((top + y) * sheet.width + left) as usize * 4;
            let row: Vec<u8> = sheet.data[at..at + cw as usize * 4].chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            assert_eq!(row, want[(y * cw * 3) as usize..((y + 1) * cw * 3) as usize], "frame {k}, row {y}");
        }
        // Its words are under it.
        let words = (0..20u32 * cw).any(|p| sheet.data[(((top + ch + p / cw) * sheet.width + left + p % cw) * 4) as usize] > 150);
        assert!(words, "frame {k} has no words");
    }
}

const WHOLE: PixelRect = PixelRect { x0: 0, y0: 0, x1: W, y1: H };

#[test]
fn each_picture_is_its_frame() {
    let (root, mut ws) = film("each");
    // Out of order, one twice, neighbours, far apart, and on every kind of frame there is.
    let these = json!([200, 3, 4, 58, 59, 60, 61, 95, 3, 179, 180, 239, 0]);
    let said = call(&mut ws, json!({ "frames": these, "output": "s.png" })).unwrap();
    assert_eq!(json!(frames(&said)), these);
    assert_eq!((&said["frames"][0]["time"], said.get("picture")), (&json!("20/3"), None));
    assert_eq!(said["reuse"], json!({ "mode": "incremental", "reused": 0, "rendered": 12, "direct": 0 }));
    check(&root, &said, "s.png", WHOLE);
    // From the cache it is the same sheet; so it is without one.
    let again = call(&mut ws, json!({ "frames": these, "output": "t.png" })).unwrap();
    assert_eq!((&again["reuse"]["reused"], &again["pixels_sha256"]), (&json!(12), &said["pixels_sha256"]));
    let clean = call(&mut ws, json!({ "frames": these, "output": "u.png", "clean": true })).unwrap();
    assert_eq!(clean["pixels_sha256"], said["pixels_sha256"]);
    // Some from the cache and some not.
    let mixed = call(&mut ws, json!({ "frames": [94, 95, 96, 100, 179, 185], "output": "v.png" })).unwrap();
    assert_eq!((&mixed["reuse"]["reused"], &mixed["reuse"]["rendered"]), (&json!(2), &json!(4)));
    check(&root, &mixed, "v.png", WHOLE);
    // A range after it draws the frames that were passed by.
    let range = ws.render_range(P, "r.mkv", None, Some(Time::int(3)), Some(Time::int(4)), false, true).unwrap();
    let clean = ws.render_range_clean(P, "c.mkv", None, Some(Time::int(3)), Some(Time::int(4)), false, true).unwrap();
    assert_eq!(range.frame_hashes, clean.frame_hashes);
}

#[test]
fn a_range_is_shown_at_intervals() {
    let (root, mut ws) = film("range");
    let said = call(&mut ws, json!({ "output": "all.png" })).unwrap();
    assert_eq!(frames(&said), (0..12).map(|i| i * 20).collect::<Vec<_>>());
    let said = call(&mut ws, json!({ "start": 1, "end": 4, "every": "1/2", "output": "some.png" })).unwrap();
    assert_eq!(frames(&said), [30, 45, 60, 75, 90, 105]);
    let part = PixelRect { x0: 60, y0: 30, x1: 200, y1: 110 };
    let said = call(&mut ws, json!({ "start": 3, "end": 5, "every": 1, "region": part, "output": "part.png" })).unwrap();
    assert_eq!((&said["cell_width"], &said["scale"], &said["region"]), (&json!(140), &json!(1.0), &json!(part)));
    check(&root, &said, "part.png", part);

    for (bad, why) in [
        (json!({ "every": "1/30" }), "every 0.2 seconds or more"),
        (json!({ "every": "1/31" }), "shorter than a frame"),
        (json!({ "frames": [] }), "1 to 60 frames"),
        (json!({ "frames": [240] }), "outside the timeline"),
        (json!({ "frames": [1], "every": 1 }), "not both"),
        (json!({ "start": 9 }), "holds no frames"),
        (json!({ "picture": false }), "give output"),
    ] {
        let e = call(&mut ws, bad).unwrap_err();
        assert_eq!(e.code, Code::InvalidRequest);
        assert!(e.message.contains(why), "{}", e.message);
    }
}

#[test]
fn the_sheet_comes_back_in_the_reply() {
    let (root, mut ws) = film("reply");
    let before = std::fs::read_dir(&root.0).unwrap().count();
    let ask = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "render_sheet", "arguments": { "project": P, "every": 1 } } });
    let reply = tomada::mcp::handle(&mut ws, &ask).unwrap()["result"].clone();
    assert_eq!(reply["content"][1]["type"], json!("image"), "{}", reply["content"][0]);
    let words: Value = serde_json::from_str(reply["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!((frames(&words).len(), &words["picture"]["width"]), (8, &words["width"]));
    assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), before, "nothing is written");
}

fn why(of: &Value) -> Vec<(i64, Vec<String>)> {
    let list = of["frames"].as_array().unwrap().iter();
    list.map(|f| (f["frame"].as_i64().unwrap(), serde_json::from_value(f["why"].clone()).unwrap())).collect()
}

#[test]
fn the_frames_that_matter_are_found() {
    let (_root, mut ws) = film("moments");
    let edit = |ws: &mut Workspace, at: i64, ops: Value| {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        ws.edit_apply(P, at, &ops, None, None).unwrap();
    };
    let said = |ws: &mut Workspace, args: Value| {
        let mut args = args;
        (args["output"], args["overwrite"]) = (json!("m.png"), json!(true));
        call(ws, args).unwrap()
    };
    let is = |frame: i64, why: &[&str]| (frame, why.iter().map(|w| w.to_string()).collect::<Vec<_>>());
    // a: 0 to 60, b: 60 to 180, and the film goes on with the layer to 240.
    let cuts = said(&mut ws, json!({ "moments": "cuts" }));
    assert_eq!(why(&cuts), [is(0, &["first of a"]), is(59, &["last of a", "before b"]), is(60, &["after a", "first of b"]), is(179, &["last of b"]), is(180, &["after b"])]);
    // A dissolve is seen before, in its middle and after, and not at the cut.
    edit(&mut ws, 1, json!([{ "op": "add_transition", "id": "t", "transition": "dissolve", "from": "a", "to": "b", "before": "1/3", "after": "1/3" }]));
    let cuts = said(&mut ws, json!({ "moments": "cuts", "end": 3 }));
    assert_eq!(why(&cuts), [is(0, &["first of a"]), is(49, &["before t"]), is(60, &["middle of t"]), is(70, &["after t"])]);

    // The layer turns from 90 to 240, with a key beyond its end.
    let own = said(&mut ws, json!({ "of": "dot" }));
    assert_eq!(why(&own), [is(90, &["first of dot", "rotation key of dot"]), is(239, &["last of dot"])]);
    // In a group that moves, and with a clip that has keys.
    edit(&mut ws, 2, json!([
        { "op": "set_layer", "layer": "dot", "group": "page/card" },
        { "op": "set_group", "group": "page", "keyframes": [{ "property": "scale", "keys": [{ "at": 4, "value": 1 }, { "at": 5, "value": 2 }] }] },
        { "op": "set_keyframes", "clip": "b", "property": "opacity", "keys": [{ "at": 1, "value": 1 }, { "at": 2, "value": 0.5 }] },
    ]));
    let keys = said(&mut ws, json!({ "moments": "keys" }));
    assert_eq!(why(&keys), [
        is(60, &["first of b"]),
        is(90, &["first of dot", "rotation key of dot", "opacity key of b"]),
        is(120, &["scale key of page", "opacity key of b"]),
        is(150, &["scale key of page"]),
        is(179, &["last of b"]),
        is(239, &["last of dot"]),
    ]);
    for of in ["page", "page/card", "dot"] {
        assert_eq!(frames(&said(&mut ws, json!({ "of": of }))), [90, 120, 150, 239], "{of}");
    }
    assert_eq!(frames(&said(&mut ws, json!({ "of": "b", "moments": "keys" }))), [60, 90, 120, 179]);
    assert_eq!(frames(&said(&mut ws, json!({ "moments": "all", "start": 4, "end": 6 }))), [120, 150, 179]);

    // Letters one by one: from the first that moves to the last that stops.
    ws.asset_import(P, "DM Sans", AssetKind::Font).unwrap();
    let font = ws.project_status(P, None).unwrap().assets.into_iter().find(|a| a.kind == AssetKind::Font).unwrap().hash;
    edit(&mut ws, 3, json!([
        { "op": "add_text", "id": "word", "text": "a bcd", "font": font, "size_px": 30, "x": 50, "y": 50, "start": 1, "duration": 3 },
        { "op": "set_motion", "layer": "word", "motion": { "opacity": { "base": 0, "tracks": [{ "amount": 1, "start": "1/2", "duration": "1/3", "stagger": "1/10", "ease": "linear" }] } } },
    ]));
    assert_eq!(why(&said(&mut ws, json!({ "of": "word" }))), [is(30, &["first of word"]), is(45, &["motion of word"]), is(64, &["motion of word"]), is(119, &["last of word"])]);

    // More than fit: the rest begins where it says.
    let many: Vec<Value> = (0..100).map(|i| json!({ "at": format!("{i}/30"), "value": 1.0 + i as f64 / 100.0 })).collect();
    edit(&mut ws, 4, json!([{ "op": "set_keyframes", "layer": "dot", "property": "scale", "keys": many }]));
    let first = said(&mut ws, json!({ "of": "dot" }));
    assert_eq!((frames(&first).len(), &first["next_start"]), (60, &json!("5")));
    let rest = said(&mut ws, json!({ "of": "dot", "start": first["next_start"] }));
    assert_eq!((frames(&rest)[0], rest.get("next_start")), (150, None));

    for (bad, code, why) in [
        (json!({ "of": "nobody" }), Code::NotFound, "no layer, clip or group"),
        (json!({ "of": "a", "moments": "keys" }), Code::InvalidRequest, "nothing of that kind happens"),
        (json!({ "moments": "cuts", "every": 1 }), Code::InvalidRequest, "chooses the frames itself"),
        (json!({ "of": "dot", "frames": [1] }), Code::InvalidRequest, "chooses the frames itself"),
    ] {
        let e = call(&mut ws, bad).unwrap_err();
        assert!(e.code == code && e.message.contains(why), "{}", e.message);
    }
}

/// Sheets of a film with everything a frame can be made of, against each frame alone.
fn check_film(root: &Root, ws: &mut Workspace, these: &[i64], file: &str) {
    let said = call(ws, json!({ "frames": these, "output": file, "clean": true })).unwrap();
    check(root, &said, file, WHOLE);
}

#[test]
fn dissolves_mattes_and_large_clips_are_as_in_their_frames() {
    let (root, mut ws) = film("rich");
    let ff = |args: &[&str]| {
        let done = std::process::Command::new("ffmpeg").current_dir(&root.0).args(["-v", "error", "-nostdin", "-y"]).args(args).status().unwrap();
        assert!(done.success(), "{args:?}");
    };
    // Too large to wait for each other in memory, so they are not read ahead in a range.
    for (name, hue) in [("large1.mp4", "0"), ("large2.mp4", "120")] {
        ff(&["-f", "lavfi", "-i", &format!("testsrc2=s=6144x3456:r=30:d=3,hue=h={hue}"), "-c:v", "libx264", "-preset", "ultrafast", "-g", "30", "-pix_fmt", "yuv420p", name]);
    }
    ff(&["-f", "lavfi", "-i", "color=c=black:s=320x180:r=30:d=8,format=gray,geq=lum='255*lt(X,40*T)'", "-c:v", "ffv1", "matte.mkv"]);
    let hash = |ws: &mut Workspace, f: &str| ws.media_import(P, f).unwrap().hash;
    let (one, two, matte) = (hash(&mut ws, "large1.mp4"), hash(&mut ws, "large2.mp4"), hash(&mut ws, "matte.mkv"));
    let ops: Vec<Op> = serde_json::from_value(json!([
        { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "a", "to": "b", "before": "1/2", "after": "1/2" },
        { "op": "set_mask", "clip": "a", "mask": { "matte": matte } },
        { "op": "add_clip", "id": "one", "media": one, "stream": "video", "track": 1, "start": 0, "duration": 3 },
        { "op": "set_transform", "clip": "one", "scale": 0.3, "x": -100, "y": -50 },
        { "op": "add_clip", "id": "two", "media": two, "stream": "video", "track": 2, "start": 1, "duration": 2 },
        { "op": "set_transform", "clip": "two", "scale": 0.3, "x": 100, "y": 50 },
    ]))
    .unwrap();
    ws.edit_apply(P, 1, &ops, None, None).unwrap();
    check_film(&root, &mut ws, &[2, 20, 46, 55, 60, 70, 74, 80, 88, 100], "rich.png");

    // A cancel is heeded while a decoder is on its way to a frame far ahead.
    let job = tomada::Job::new();
    ws.set_job(job.clone());
    let stop = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(700));
        job.cancel();
        std::time::Instant::now()
    });
    let ended = call(&mut ws, json!({ "frames": [1, 88], "clean": true }));
    let took = stop.join().unwrap().elapsed();
    if let Err(e) = ended {
        assert_eq!(e.code, Code::Cancelled, "{}", e.message);
        assert!(took < std::time::Duration::from_secs(2), "{took:?} after the cancel");
    }
}

#[test]
fn what_no_picture_shows_does_not_stop_a_sheet() {
    let (root, mut ws) = film("between");
    std::fs::copy(root.0.join("plate.mp4"), root.0.join("gone.mkv")).unwrap();
    let mut bytes = std::fs::read(root.0.join("gone.mkv")).unwrap();
    bytes.push(0);
    std::fs::write(root.0.join("gone.mkv"), bytes).unwrap();
    let gone = ws.media_import(P, "gone.mkv").unwrap().hash;
    // Between the frames asked for: a clip whose file is no longer there, over the others and with a matte that is not either.
    let ops: Vec<Op> = serde_json::from_value(json!([
        { "op": "add_clip", "id": "lost", "media": gone, "stream": "video", "track": 3, "start": "4/3", "duration": "2/3" },
        { "op": "set_mask", "clip": "lost", "mask": { "matte": gone } },
    ]))
    .unwrap();
    ws.edit_apply(P, 1, &ops, None, None).unwrap();
    std::fs::remove_file(root.0.join("gone.mkv")).unwrap();
    check_film(&root, &mut ws, &[0, 39, 60, 100], "between.png");
    // One that shows it says so.
    let e = call(&mut ws, json!({ "frames": [0, 45, 100] })).unwrap_err();
    assert!(e.message.contains("gone.mkv"), "{}", e.message);
}

#[test]
fn visual_measures_video_and_motion_in_canvas_pixels() {
    let (_root, mut ws) = film("visual");
    let args = json!({"visual":true,"of":"a","frames":[60,59,59]});
    let measured = call(&mut ws, args.clone()).unwrap();
    assert_eq!(frames(&measured), [59, 60]);
    assert_eq!(measured["target"], json!({"clip":"a"}));
    assert!(measured["frames"][0]["target_contribution"]["changed_pixels"].as_u64().unwrap() > 0);
    assert_eq!(measured["frames"][1]["target_contribution"]["changed_pixels"], 0);
    assert!(measured["frames"][0].get("change_from_previous").is_none());
    let a = ws.render_frame_pixels_clean(P, None, 59).unwrap().1;
    let b = ws.render_frame_pixels_clean(P, None, 60).unwrap().1;
    let count = a.chunks_exact(3).zip(b.chunks_exact(3)).filter(|(a, b)| a != b).count();
    assert_eq!(measured["frames"][1]["change_from_previous"]["changed_pixels"], count);
    let mut clean = args;
    clean["clean"] = json!(true);
    assert_eq!(call(&mut ws, clean).unwrap(), measured);
    let global = call(&mut ws, json!({"visual":true,"frames":[59,60]})).unwrap();
    assert_eq!(global["frames"][1]["change_from_previous"], measured["frames"][1]["change_from_previous"]);
    assert!(global["frames"][1].get("target_contribution").is_none());
    for bad in [
        json!({"visual":true,"output":"missing.png"}),
        json!({"visual":true,"picture":true}),
        json!({"visual":true,"of":"missing"}),
    ] {
        assert!(call(&mut ws, bad).is_err());
    }
}

#[test]
fn visual_detects_a_covered_layer_and_rechecks_after_edit() {
    let dir = std::env::temp_dir().join(format!("tomada-visual-cover-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let root = Root(dir.canonicalize().unwrap());
    let mut ws = Workspace::without_cache(&root.0).unwrap();
    ws.project_create_timeline(P, 64, 36, Time::int(30), None).unwrap();
    let ops: Vec<Op> = serde_json::from_value(json!([
        {"op":"add_vector","id":"badge","path":"M0 0H20V10H0Z","fill":"#ffffff","x":10,"y":10,"start":"1/10","duration":1},
        {"op":"add_vector","id":"wipe","path":"M0 0H64V36H0Z","fill":"#000000","start":0,"duration":"1/5"}
    ]))
    .unwrap();
    ws.edit_apply(P, 0, &ops, None, None).unwrap();
    let ask = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"render_sheet","arguments":{"project":P,"visual":true,"of":"badge","frames":[2,3,4,5,6,7],"region":{"x0":12,"y0":12,"x1":16,"y1":17}}}});
    let before = tomada::mcp::handle(&mut ws, &ask).unwrap()["result"].clone();
    assert_eq!(before["isError"], false, "{before}");
    assert_eq!(before["content"].as_array().unwrap().len(), 1);
    let t = &before["structuredContent"]["frames"];
    for sample in &t.as_array().unwrap()[..4] {
        assert_eq!(sample["target_contribution"]["changed_pixels"], 0);
        assert!(sample["target_contribution"]["bounds"].is_null());
    }
    assert_eq!(
        t[4]["target_contribution"],
        json!({"changed_pixels":20,"peak_channel_delta":255,"mean_max_delta":255.0,"percent_at_least_16":100.0,"bounds":{"x0":12,"y0":12,"x1":16,"y1":17}})
    );
    assert_eq!(t[5]["change_from_previous"]["changed_pixels"], 0);
    let fix: Op = serde_json::from_value(json!({"op":"set_layer","layer":"wipe","duration":"1/10"})).unwrap();
    ws.edit_apply(P, 1, &[fix], None, None).unwrap();
    let after = tomada::mcp::handle(&mut ws, &ask).unwrap();
    assert_eq!(after["result"]["structuredContent"]["frames"][1]["target_contribution"]["changed_pixels"], 20);
    let mut pinned = ask;
    pinned["params"]["arguments"]["revision"] = json!(1);
    assert_eq!(
        tomada::mcp::handle(&mut ws, &pinned).unwrap()["result"]["structuredContent"],
        before["structuredContent"]
    );
}

#[test]
fn visual_defaults_to_the_target_even_when_brief_or_hidden() {
    let (_root, mut ws) = film("brief");
    let ops: Vec<Op> = serde_json::from_value(json!([
        {"op":"add_vector","id":"flash","path":"M0 0H50V50H0Z","fill":"#ffffff","start":"7/30","duration":"1/15"},
        {"op":"add_transition","id":"cross","transition":"dissolve","from":"a","to":"b","before":"1/2","after":"1/2"}
    ]))
    .unwrap();
    ws.edit_apply(P, 1, &ops, None, None).unwrap();
    let ask = json!({"visual":true,"of":"flash"});
    let brief = call(&mut ws, ask.clone()).unwrap();
    assert_eq!(frames(&brief), [7, 8]);
    assert_eq!(brief["target_hidden"], false);
    assert_eq!(brief["frames"][0]["target_scheduled"], true);
    assert!(brief["frames"][0]["target_contribution"]["changed_pixels"].as_u64().unwrap() > 0);
    let at = call(&mut ws, json!({"visual":true,"of":"a","moments":"cuts"})).unwrap();
    let middle = at["frames"].as_array().unwrap().iter().find(|f| f["frame"] == 60).unwrap();
    assert_eq!(middle["target_scheduled"], true);
    assert_eq!(middle["why"], json!(["middle of cross"]));
    assert!(middle["target_contribution"]["changed_pixels"].as_u64().unwrap() > 0);
    let hide: Op = serde_json::from_value(json!({"op":"set_layer","layer":"flash","hidden":true})).unwrap();
    ws.edit_apply(P, 2, &[hide], None, None).unwrap();
    let hidden = call(&mut ws, ask).unwrap();
    assert_eq!(hidden["target_hidden"], true);
    assert_eq!(hidden["frames"][1]["target_contribution"]["changed_pixels"], 0);
}
