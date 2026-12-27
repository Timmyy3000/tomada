//! A live preview asked for at half or a quarter of its size while it plays and while somebody scrubs: the same picture,
//! softer, with everything in its place. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Film, Request, Workspace};

const P: &str = "film.toma";
const W: u32 = 1280;
const H: u32 = 720;

/// The most a block of 16 x 16 may be off on the mean, of 255: fine patterns come out a little different by every way to
/// make them small. A blur that is too wide, or a thing in the wrong place, is off by far more.
const WORST: f64 = 25.0;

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

impl Studio {
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-quality-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        for (file, source) in [("clip.mp4", "testsrc2=size=1280x720:rate=30:duration=2"), ("other.mp4", "smptebars=size=1280x720:rate=30:duration=2"), ("large.mp4", "testsrc2=size=2560x1440:rate=30:duration=2")] {
            let made = Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", file]).status().expect("run ffmpeg");
            assert!(made.success());
        }
        let made = Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=1600x900:rate=1:duration=1", "-frames:v", "1", "photo.png"]).status().expect("run ffmpeg");
        assert!(made.success());
        let mut ws = Workspace::without_cache(&root).unwrap();
        ws.watch_live();
        let mut s = Studio { ws, root, head: 0 };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 30 }));
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> Value {
        args["project"] = json!(P);
        let ask = serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}"));
        self.ws.execute(ask).unwrap_or_else(|e| panic!("{tool}: {e}"))
    }

    fn media(&mut self, file: &str) -> String {
        self.call("media_import", json!({ "path": file }))["hash"].as_str().unwrap().to_string()
    }

    fn edit(&mut self, ops: Value) {
        self.head = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops }))["revision"].as_i64().unwrap();
    }

    /// Asked for in a viewer of this size: the film, and the size of its pictures while it plays.
    fn asked(&mut self, view: (u32, u32), part: f64) -> (Film, (u32, u32)) {
        self.ws.live_view(view, part);
        let film = self.ws.live_film(P, None).unwrap();
        (film, self.ws.live_size().unwrap())
    }

    /// Frame `k` as it plays at `part` of the size, with that size.
    fn plays(&mut self, k: i64, part: f64) -> ((u32, u32), Vec<u8>) {
        self.plays_in((W, H), k, part)
    }

    fn plays_in(&mut self, view: (u32, u32), k: i64, part: f64) -> ((u32, u32), Vec<u8>) {
        let (film, size) = self.asked(view, part);
        self.ws.live_playing(true);
        self.ws.live_arrive(&film, k).unwrap();
        let out = self.ws.live_frame(&film, k, size).unwrap().to_vec();
        self.ws.live_playing(false);
        assert_eq!(out.len(), (size.0 * size.1 * 4) as usize);
        (size, out)
    }

    /// The film as an export has it.
    fn still(&mut self, k: i64) -> Vec<u8> {
        self.ws.render_frame_pixels_clean(P, Some(self.head), k).unwrap().1
    }
}

/// A picture made so small: each pixel the mean of all it covers, parts of pixels too.
fn made_small(still: &[u8], (from_w, from_h): (u32, u32), (w, h): (u32, u32)) -> Vec<f64> {
    // For each pixel of a side, which it covers and how much of each.
    let covers = |from: u32, to: u32| -> Vec<Vec<(usize, f64)>> {
        let step = f64::from(from) / f64::from(to);
        let of = |i: u32| {
            let (a, b) = (f64::from(i) * step, f64::from(i + 1) * step);
            (a as u32..(b.ceil() as u32).min(from)).map(|p| (p as usize, ((f64::from(p) + 1.0).min(b) - f64::from(p).max(a)) / step)).collect()
        };
        (0..to).map(of).collect()
    };
    let (across, down) = (covers(from_w, w), covers(from_h, h));
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for rows in &down {
        for columns in &across {
            out.extend((0..3).map(|c| rows.iter().flat_map(|(y, a)| columns.iter().map(move |(x, b)| a * b * f64::from(still[(y * from_w as usize + x) * 3 + c]))).sum::<f64>()));
        }
    }
    out
}

/// How far a picture is from the still made as small: on the whole, in the worst block of 16 x 16, and on the whole again
/// from the still a pixel to a side, whichever is least.
fn off(seen: &[u8], still: &[u8], canvas: (u32, u32), size: (u32, u32)) -> (f64, f64, f64) {
    let right = made_small(still, canvas, size);
    let (w, h) = (size.0 as usize, size.1 as usize);
    let moved = |dx: isize, dy: isize| {
        let mut blocks = vec![(0.0, 0u32); w.div_ceil(16) * h.div_ceil(16)];
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let from = ((y as isize + dy) as usize * w + (x as isize + dx) as usize) * 3;
                let block = &mut blocks[y / 16 * w.div_ceil(16) + x / 16];
                block.0 += (0..3).map(|c| (f64::from(seen[(y * w + x) * 4 + c]) - right[from + c]).abs()).sum::<f64>();
                block.1 += 3;
            }
        }
        let worst = blocks.iter().filter(|b| b.1 > 0).map(|b| b.0 / f64::from(b.1)).fold(0.0, f64::max);
        (blocks.iter().map(|b| b.0).sum::<f64>() / f64::from(blocks.iter().map(|b| b.1).sum::<u32>()), worst)
    };
    let (here, worst) = moved(0, 0);
    (here, worst, [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().map(|(x, y)| moved(x, y).0).fold(f64::INFINITY, f64::min))
}

/// Each part of a film by itself, so that a fault in one is not lost among the others.
#[test]
fn a_smaller_picture_has_everything_in_its_place() {
    let mut s = Studio::new("place");
    let (clip, other, photo) = (s.media("clip.mp4"), s.media("other.mp4"), s.media("photo.png"));
    std::fs::write(s.root.join("card.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 400"><linearGradient id="g" x2="1" y2="1"><stop offset="0" stop-color="#f04020"/><stop offset="1" stop-color="#2060f0"/></linearGradient><path fill="url(#g)" d="M0 0H600V400H0Z"/></svg>"##).unwrap();
    let svg = s.call("asset_import", json!({ "path": "card.svg", "kind": "svg" }))["hash"].clone();
    let time = |id: &str| json!({ "op": "set_layer", "layer": id, "start": 0, "duration": 2 });
    let back = json!({ "op": "add_clip", "id": "v", "media": clip, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 2 });
    let text = json!({ "op": "add_text", "id": "t", "text": "In its place", "font": "DM Sans 700", "size_px": 90, "color": "#ffe040", "x": 480, "y": 300, "align": "center", "start": 0, "duration": 2 });
    let vector = json!({ "op": "add_vector", "id": "s", "path": "M0 0H300V200H0Z", "fill": "#30c0ff", "x": 80, "y": 60, "start": 0, "duration": 2 });
    let small = json!({ "op": "set_transform", "clip": "v", "x": 150, "y": -80, "scale": 0.5, "rotation": 20 });
    let film = |more: &[&Value]| Value::Array(more.iter().map(|v| (*v).clone()).collect());
    let scene = json!({ "op": "set_scene", "layer": "d", "scene": { "camera": { "eye": [0.8, 1.6, 5], "at": [0, 0.5, 0], "fov": 30 }, "parts": { "box": { "shape": "box", "size": [1.4, 1, 1], "color": "#e04040" } } } });
    let filmed = json!({ "op": "set_scene", "layer": "d", "scene": { "camera": { "eye": [0.4, 0.6, 3], "at": [0, 0, 0], "fov": 30 }, "parts": { "box": { "shape": "box", "size": [1.6, 0.9, 0.1], "glow": 1, "video": { "media": clip } } } } });
    let next = json!({ "op": "add_clip", "id": "n", "media": other, "stream": "video", "track": 0, "start": 1, "source_in": "1/2", "duration": 1 });
    let back_for_one = json!({ "op": "add_clip", "id": "v", "media": clip, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 1 });
    let photo = json!({ "op": "add_clip", "id": "p", "media": photo, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 2 });
    let moves = |kind: &str, id: &str| json!({ "op": "set_keyframes", kind: id, "property": "position", "keys": [{ "at": 0, "value": { "x": 100, "y": 100 } }, { "at": 1, "value": { "x": 700, "y": 400 } }] });
    let zooms = |group: &str, to: f64| json!({ "op": "set_group", "group": group, "keyframes": [{ "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": 1, "value": to }] }] });
    let looks = [
        ("a clip", film(&[&back])),
        ("a clip turned, half as large", film(&[&back, &small])),
        ("a mask", film(&[&back, &json!({ "op": "set_mask", "clip": "v", "mask": { "path": "M200 100H760V440H200Z", "feather": 20 } })])),
        ("a blurred clip", film(&[&back, &small, &json!({ "op": "add_effect", "clip": "v", "effect": "blur", "id": "e", "radius": 40 })])),
        ("an effect file on a clip", film(&[&back, &small, &json!({ "op": "add_effect", "clip": "v", "effect": "soft_shadow", "id": "e" })])),
        ("words", film(&[&text])),
        ("words that glow", film(&[&text, &json!({ "op": "add_effect", "layer": "t", "effect": "glow", "id": "e", "params": { "radius": 60, "strength": 2 } })])),
        ("words with a shadow, blurred", film(&[&text, &json!({ "op": "add_effect", "layer": "t", "effect": "soft_shadow", "id": "e" }), &json!({ "op": "add_effect", "layer": "t", "effect": "blur", "id": "b", "radius": 12 })])),
        ("a shape", film(&[&back, &vector])),
        ("a group with an effect", film(&[&vector, &text, &json!({ "op": "set_layer", "layer": "s", "group": "g" }), &json!({ "op": "set_layer", "layer": "t", "group": "g" }), &json!({ "op": "add_effect", "group": "g", "effect": "glow", "id": "e", "params": { "radius": 80, "strength": 2 } })])),
        ("a 3D scene", film(&[&scene, &time("d")])),
        ("a video on a 3D scene", film(&[&filmed, &time("d")])),
        ("a picture", film(&[&photo])),
        ("a picture that glows", film(&[&photo, &json!({ "op": "add_effect", "clip": "p", "effect": "glow", "id": "e", "params": { "radius": 60, "strength": 1 } })])),
        ("a blurred picture", film(&[&photo, &json!({ "op": "add_effect", "clip": "p", "effect": "blur", "id": "e", "radius": 40 })])),
        ("a dissolve", film(&[&back_for_one, &next, &json!({ "op": "add_transition", "id": "x", "transition": "dissolve", "from": "v", "to": "n", "before": "1/2", "after": "1/2" })])),
        ("a wipe by an effect file", film(&[&back_for_one, &next, &json!({ "op": "add_transition", "id": "x", "transition": "block_wipe", "from": "v", "to": "n", "before": "1/2", "after": "1/2" })])),
        ("a clip that moves while the shutter is open", film(&[&back, &small, &moves("clip", "v"), &json!({ "op": "set_shutter", "clip": "v", "shutter": 360 })])),
        ("words that move while the shutter is open", film(&[&text, &moves("layer", "t"), &json!({ "op": "set_shutter", "layer": "t", "shutter": 360 })])),
        ("a gradient", film(&[&json!({ "op": "add_vector", "id": "s", "svg": svg, "x": 200, "y": 100, "start": 0, "duration": 2 })])),
        ("captions", film(&[&back, &json!({ "op": "add_cue", "id": "c", "start": 0, "end": 2, "text": "Said just now" }), &json!({ "op": "set_caption_style", "size": 60 })])),
        (
            "a group in a group, both moved",
            film(&[&vector, &text, &json!({ "op": "set_layer", "layer": "s", "group": "a/b" }), &json!({ "op": "set_layer", "layer": "t", "group": "a" }), &zooms("a", 0.6), &zooms("a/b", 1.4), &json!({ "op": "add_effect", "group": "a", "effect": "blur", "id": "e", "radius": 9 })]),
        ),
        ("an enlarged layer with more blur than there is", film(&[&vector, &json!({ "op": "set_keyframes", "layer": "s", "property": "scale", "keys": [{ "at": 0, "value": 2.5 }] }), &json!({ "op": "add_effect", "layer": "s", "effect": "blur", "id": "e", "radius": 100 })])),
    ];
    let mut wrong = Vec::new();
    for (name, ops) in looks {
        s.edit(ops);
        // In the middle of the transitions too.
        let k = if name.starts_with("a dissolve") || name.starts_with("a wipe") { 26 } else { 10 };
        let still = s.still(k);
        assert!(still.iter().any(|v| *v != still[0]), "{name}: there is something to see");
        // A viewer that divides evenly, and one of an odd size.
        for (view, part) in [((W, H), 0.5), ((W, H), 0.25), ((674, 380), 0.5), ((674, 380), 0.25)] {
            let (size, seen) = s.plays_in(view, k, part);
            assert!((f64::from(size.0) / f64::from(view.0) - part).abs() < 0.03, "{name}: {size:?}");
            let (here, worst, beside) = off(&seen, &still, (W, H), size);
            eprintln!("{name}, {size:?}: off by {here:.2}, at worst {worst:.1}, a pixel to the side by {beside:.2}");
            if here >= 2.5 || worst >= WORST || here >= beside {
                wrong.push(format!("{name}, {size:?}: off by {here:.2}, at worst {worst:.1}, a pixel to the side by {beside:.2}"));
            }
        }
        s.call("edit_undo", json!({ "expected_revision": s.head }));
        s.head += 1;
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Whatever was played before: the picture of a place that is rested at is the film's own.
#[test]
fn a_rested_picture_is_whole_and_a_large_file_is_read_smaller() {
    let mut s = Studio::new("rested");
    let (clip, large) = (s.media("clip.mp4"), s.media("large.mp4"));
    s.edit(json!([
        { "op": "add_clip", "id": "v", "media": large, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 2 },
        { "op": "add_clip", "id": "w", "media": clip, "stream": "video", "track": 1, "start": 0, "source_in": 0, "duration": 2 },
        { "op": "set_transform", "clip": "w", "x": 200, "y": 100, "scale": 0.2 },
    ]));
    let rgb = |px: &[u8]| px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect::<Vec<u8>>();
    for (part, read) in [(1.0, [1, 0]), (0.5, [2, 3]), (0.25, [3, 3])] {
        for k in [5, 6, 7] {
            s.plays(k, part);
        }
        assert_eq!([&large, &clip].map(|hash| s.ws.live_halved()[hash]), read, "at {part}");
        // Stopped there, and at a place that was not played.
        for k in [7, 30] {
            let still = s.still(k);
            let (film, small) = s.asked((W, H), part);
            s.ws.live_arrive(&film, k).unwrap();
            // No small copies are made here: below full there is a first look all the same.
            let first = s.ws.live_soft(&film, k, small).unwrap();
            assert!(first.map_or(part == 1.0, |px| px.len() == (small.0 * small.1 * 4) as usize), "a first look at {k} at {part}");
            assert!(rgb(&s.ws.live_frame(&film, k, (W, H)).unwrap()) == still, "frame {k} after playing at {part}");
        }
    }
    // A video on a 3D scene alike: whole at rest and in the full size, and in a small picture as small as fills that.
    s.edit(json!([
        { "op": "remove_clip", "id": "w" },
        { "op": "set_scene", "layer": "d", "scene": { "camera": { "eye": [0, 0, 3], "at": [0, 0, 0], "fov": 30 }, "parts": {
            "box": { "shape": "box", "size": [1.6, 0.9, 0.1], "glow": 1, "video": { "media": clip } },
            "again": { "shape": "box", "size": [0.8, 0.45, 0.1], "at": [0, 0.7, 0], "video": { "media": clip } },
        } } },
        { "op": "set_layer", "layer": "d", "start": 0, "duration": 2 },
    ]));
    // Each at frames that were not shown before: those are still in memory.
    for (part, read, k) in [(1.0, 0, 12), (0.5, 1, 20), (0.25, 2, 40)] {
        s.plays(k, part);
        s.plays(k + 1, part);
        let started = s.ws.frame_decoders_started();
        s.plays(k + 2, part);
        s.plays(k + 3, part);
        assert_eq!(s.ws.frame_decoders_started(), started, "the same video on two surfaces takes no decoder for each frame, at {part}");
        assert_eq!(s.ws.live_halved()[&clip], read, "at {part}");
        let still = s.still(k + 4);
        let (film, _) = s.asked((W, H), part);
        s.ws.live_arrive(&film, k + 4).unwrap();
        assert!(rgb(&s.ws.live_frame(&film, k + 4, (W, H)).unwrap()) == still, "a video on a 3D scene after playing at {part}");
    }
    s.call("edit_undo", json!({ "expected_revision": s.head }));
    s.head += 1;
    // Asked for at another size as it plays: the decoders of before go on until the others are there.
    s.ws.live_limit(4 << 30);
    s.plays(10, 0.5);
    let (film, size) = s.asked((W, H), 1.0);
    s.ws.live_playing(true);
    let started = s.ws.frame_decoders_started();
    s.ws.live_arrive(&film, 11).unwrap();
    s.ws.live_frame(&film, 11, size).unwrap();
    assert_eq!(s.ws.frame_decoders_started(), started, "no decoder is waited for");
    assert!(s.ws.live_resize(&film, 11, 40).unwrap() && s.ws.frame_decoders_started() > started);
    s.ws.live_frame(&film, 12, size).unwrap();
    s.ws.live_frame(&film, 40, size).unwrap();
    assert!(!s.ws.live_resize(&film, 41, 55).unwrap(), "they are the right ones now");
    // Without room for both, those of before make place.
    s.ws.live_playing(false);
    s.ws.live_limit(400 << 20);
    s.plays(20, 0.5);
    let (film, size) = s.asked((W, H), 1.0);
    s.ws.live_playing(true);
    s.ws.live_frame(&film, 21, size).unwrap();
    let started = s.ws.frame_decoders_started();
    assert!(!s.ws.live_resize(&film, 21, 50).unwrap());
    s.ws.live_frame(&film, 22, size).unwrap();
    assert!(s.ws.frame_decoders_started() > started, "opened anew");
    assert!(!s.ws.live_resize(&film, 23, 52).unwrap(), "and they are the right ones");
}

/// A step to the next picture goes on with the decoders that are open, also where playing would read smaller.
#[test]
fn stepping_does_not_open_a_file_again_for_each_picture() {
    let mut s = Studio::new("steps");
    let clip = s.media("clip.mp4");
    s.edit(json!([{ "op": "add_clip", "id": "v", "media": clip, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 2 }]));
    s.ws.live_limit(4 << 30);
    let (film, small) = s.asked((W, H), 0.5);
    let mut started = Vec::new();
    for k in 10..16 {
        s.ws.live_arrive(&film, k).unwrap();
        assert!(s.ws.live_soft(&film, k, small).unwrap().is_some());
        s.ws.live_frame(&film, k, (W, H)).unwrap();
        s.ws.live_ahead(&film, k, || false).unwrap();
        started.push(s.ws.frame_decoders_started());
    }
    assert_eq!(started[1], started[5], "{started:?}");
}

/// The same where memory has no room for the decoder of the sharp picture beside the one of a playing film, as with 4K:
/// never both at once, and they change places only once nobody steps any more.
#[test]
fn a_large_file_has_one_decoder_at_a_time() {
    let mut s = Studio::new("one");
    let large = s.media("large.mp4");
    s.edit(json!([{ "op": "add_clip", "id": "v", "media": large, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 2 }]));
    // Enough for one decoder of this file with the most threads, not for two.
    s.ws.live_limit(400 << 20);
    let (film, small) = s.asked((W, H), 1.0);
    let step = |s: &mut Studio, k: i64| {
        s.ws.live_arrive(&film, k).unwrap();
        s.ws.live_soft(&film, k, small).unwrap();
        s.ws.live_make_room(&film, k);
        s.ws.live_frame(&film, k, (W, H)).unwrap();
        assert_eq!(s.ws.live_held().0, 1, "at {k}");
        s.ws.live_ahead(&film, k, || false).unwrap();
        assert_eq!(s.ws.live_held().0, 1, "at {k}, looking ahead");
        s.ws.frame_decoders_started()
    };
    let started: Vec<u64> = (10..15).map(|k| step(&mut s, k)).collect();
    assert_eq!(started[1], started[4], "{started:?}");
    assert!(s.ws.live_swap(&film, 14), "at rest the one to play from comes");
    s.ws.live_ahead(&film, 14, || false).unwrap();
    assert!(s.ws.frame_decoders_started() > started[4] && s.ws.live_held().0 == 1);
    assert!(!s.ws.live_swap(&film, 14));
}

/// Another size while it plays goes on at once only where there is something to show of every clip, and a clip that
/// comes in soon keeps the decoder that was opened for it.
#[test]
fn a_change_while_it_plays_never_leaves_a_clip_out() {
    let mut s = Studio::new("change");
    let (clip, other) = (s.media("clip.mp4"), s.media("other.mp4"));
    s.edit(json!([
        { "op": "add_clip", "id": "v", "media": clip, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 1 },
        { "op": "add_clip", "id": "n", "media": other, "stream": "video", "track": 0, "start": 1, "source_in": 0, "duration": 1 },
    ]));
    s.ws.live_limit(4 << 30);
    s.plays(20, 1.0);
    let (film, _) = s.asked((W, H), 1.0);
    s.ws.live_playing(true);
    s.ws.live_ahead(&film, 20, || false).unwrap();
    let started = s.ws.frame_decoders_started();
    let (film, size) = s.asked((W, H), 0.5);
    s.ws.live_playing(true);
    s.ws.live_arrive(&film, 21).unwrap();
    assert!(s.ws.live_goes_on(&film, 21), "both have a decoder");
    for k in [21, 29, 30, 31] {
        s.ws.live_frame(&film, k, size).unwrap();
    }
    assert_eq!(s.ws.frame_decoders_started(), started, "over the cut with those that were open");
    s.ws.live_playing(false);

    // More clips than there are decoders for play from copies, and no copy is made yet.
    let many: Vec<Value> = (1..=12).flat_map(|i| [json!({ "op": "add_clip", "id": format!("c{i}"), "media": other, "stream": "video", "track": i, "start": 0, "source_in": json!(format!("{i}/30")), "duration": 1 }), json!({ "op": "set_transform", "clip": format!("c{i}"), "x": i * 60 - 400, "y": 200, "scale": 0.1 })]).collect();
    s.edit(json!(many));
    s.ws.live_limit(400 << 20);
    let (film, size) = s.asked((W, H), 0.5);
    s.ws.live_playing(true);
    s.ws.live_arrive(&film, 12).unwrap();
    assert!(!s.ws.live_goes_on(&film, 12), "there is nothing to show of some");
    let seen = s.ws.live_frame(&film, 12, size).unwrap().to_vec();
    s.ws.live_playing(false);
    let (here, worst, beside) = off(&seen, &s.still(12), (W, H), size);
    assert!(here < 2.5 && worst < WORST && here < beside, "off by {here:.2}, at worst {worst:.1}, a pixel to the side by {beside:.2}");
}

/// A canvas larger than a viewer ever is: drawn as large as the viewer while it plays at full, and whole at rest.
#[test]
fn a_large_canvas_plays_at_the_viewers_size() {
    let mut s = Studio::new("canvas");
    let large = s.media("large.mp4");
    let canvas = (2560, 1440);
    s.ws.project_create_timeline("large.toma", canvas.0, canvas.1, tomada::Time::int(30), None).unwrap();
    let hash = s.ws.media_import("large.toma", "large.mp4").unwrap().hash;
    assert_eq!(hash, large);
    let ops: Vec<tomada::Op> = serde_json::from_value(json!([
        { "op": "add_clip", "id": "v", "media": hash, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 2 },
        { "op": "set_transform", "clip": "v", "x": 100, "y": -60, "scale": 0.8 },
        { "op": "add_effect", "clip": "v", "effect": "soft_shadow", "id": "e" },
        { "op": "add_text", "id": "t", "text": "In its place", "font": "DM Sans 700", "size_px": 180, "color": "#ffe040", "x": 1280, "y": 800, "align": "center", "start": 0, "duration": 2 },
    ]))
    .unwrap();
    let head = s.ws.edit_apply("large.toma", 0, &ops, None, None).unwrap().revision;
    let still = s.ws.render_frame_pixels_clean("large.toma", Some(head), 10).unwrap().1;
    for view in [(1280, 720), (674, 380)] {
        s.ws.live_view(view, 1.0);
        let film = s.ws.live_film("large.toma", None).unwrap();
        let size = s.ws.live_size().unwrap();
        s.ws.live_playing(true);
        s.ws.live_arrive(&film, 10).unwrap();
        let seen = s.ws.live_frame(&film, 10, size).unwrap();
        s.ws.live_playing(false);
        let (here, worst, beside) = off(&seen, &still, canvas, size);
        assert!(here < 1.5 && worst < WORST && here < beside, "{size:?}: off by {here:.2}, at worst {worst:.1}, a pixel to the side by {beside:.2}");
    }
}
