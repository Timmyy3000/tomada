//! A live preview asked for at half or a quarter of its size while it plays and while somebody scrubs: the same picture,
//! softer, with everything in its place. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Request, Workspace};

const P: &str = "film.toma";
const W: u32 = 1280;
const H: u32 = 720;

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
        for (file, source) in [("clip.mp4", "testsrc2=size=1280x720:rate=30:duration=2"), ("large.mp4", "testsrc2=size=2560x1440:rate=30:duration=2")] {
            let made = Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source, "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", file]).status().expect("run ffmpeg");
            assert!(made.success());
        }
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

    /// Frame `k` as it plays at `part` of the size, with that size.
    fn plays(&mut self, k: i64, part: f64) -> ((u32, u32), Vec<u8>) {
        let size = self.ws.live_view((W, H), part);
        let film = self.ws.live_film(P, None).unwrap();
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

/// The still made so small: each pixel the mean of all it covers. For whole numbers of pixels.
fn made_small(still: &[u8], (w, h): (u32, u32)) -> Vec<f64> {
    let n = (W / w) as usize;
    assert_eq!((w as usize * n, h as usize * n), (W as usize, H as usize));
    let at = |x: usize, y: usize, c: usize| f64::from(still[(y * W as usize + x) * 3 + c]);
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h as usize {
        for x in 0..w as usize {
            out.extend((0..3).map(|c| (0..n * n).map(|i| at(x * n + i % n, y * n + i / n, c)).sum::<f64>() / (n * n) as f64));
        }
    }
    out
}

/// The mean difference to a still as small, and that to the same one a pixel to a side, whichever is least.
fn off(seen: &[u8], still: &[u8], size: (u32, u32)) -> (f64, f64) {
    let right = made_small(still, size);
    let (w, h) = (size.0 as usize, size.1 as usize);
    let moved = |dx: isize, dy: isize| {
        let (mut sum, mut n) = (0.0, 0);
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let from = ((y as isize + dy) as usize * w + (x as isize + dx) as usize) * 3;
                sum += (0..3).map(|c| (f64::from(seen[(y * w + x) * 4 + c]) - right[from + c]).abs()).sum::<f64>();
                n += 3;
            }
        }
        sum / f64::from(n)
    };
    (moved(0, 0), [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().map(|(x, y)| moved(x, y)).fold(f64::INFINITY, f64::min))
}

/// Each part of a film by itself, so that a fault in one is not lost among the others.
#[test]
fn a_smaller_picture_has_everything_in_its_place() {
    let mut s = Studio::new("place");
    let clip = s.media("clip.mp4");
    let time = |id: &str| json!({ "op": "set_layer", "layer": id, "start": 0, "duration": 2 });
    let back = json!({ "op": "add_clip", "id": "v", "media": clip, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 2 });
    let text = json!({ "op": "add_text", "id": "t", "text": "In its place", "font": "DM Sans 700", "size_px": 90, "color": "#ffe040", "x": 480, "y": 300, "align": "center", "start": 0, "duration": 2 });
    let vector = json!({ "op": "add_vector", "id": "s", "path": "M0 0H300V200H0Z", "fill": "#30c0ff", "x": 80, "y": 60, "start": 0, "duration": 2 });
    let small = json!({ "op": "set_transform", "clip": "v", "x": 150, "y": -80, "scale": 0.5, "rotation": 20 });
    let film = |more: &[&Value]| Value::Array(more.iter().map(|v| (*v).clone()).collect());
    let scene = json!({ "op": "set_scene", "layer": "d", "scene": { "camera": { "eye": [0.8, 1.6, 5], "at": [0, 0.5, 0], "fov": 30 }, "parts": { "box": { "shape": "box", "size": [1.4, 1, 1], "color": "#e04040" } } } });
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
    ];
    for (name, ops) in looks {
        s.edit(ops);
        let still = s.still(10);
        assert!(still.iter().any(|v| *v != still[0]), "{name}: there is something to see");
        for part in [0.5, 0.25] {
            let (size, seen) = s.plays(10, part);
            assert_eq!(size, ((f64::from(W) * part) as u32, (f64::from(H) * part) as u32), "{name}");
            let (here, beside) = off(&seen, &still, size);
            eprintln!("{name} at {part}: off by {here:.2}, a pixel to the side by {beside:.2}");
            assert!(here < 4.0 && here < beside, "{name} at {part} is off by {here:.2}, and a pixel to the side by {beside:.2}");
        }
        s.call("edit_undo", json!({ "expected_revision": s.head }));
        s.head += 1;
    }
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
            let small = s.ws.live_view((W, H), part);
            let film = s.ws.live_film(P, None).unwrap();
            s.ws.live_arrive(&film, k).unwrap();
            let first = s.ws.live_soft(&film, k, small).unwrap();
            assert!(first.is_none_or(|px| px.len() == (small.0 * small.1 * 4) as usize));
            assert!(rgb(&s.ws.live_frame(&film, k, (W, H)).unwrap()) == still, "frame {k} after playing at {part}");
        }
    }
    // Asked for at another size as it plays: the decoders of before go on until the others are there.
    s.ws.live_limit(4 << 30);
    s.plays(10, 0.5);
    let size = s.ws.live_view((W, H), 1.0);
    let film = s.ws.live_film(P, None).unwrap();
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
    let size = s.ws.live_view((W, H), 1.0);
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.live_playing(true);
    s.ws.live_frame(&film, 21, size).unwrap();
    let started = s.ws.frame_decoders_started();
    assert!(!s.ws.live_resize(&film, 21, 50).unwrap());
    s.ws.live_frame(&film, 22, size).unwrap();
    assert!(s.ws.frame_decoders_started() > started, "opened anew");
    assert!(!s.ws.live_resize(&film, 23, 52).unwrap(), "and they are the right ones");
}
