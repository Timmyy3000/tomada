//! Text and vector layers with a time of their own and keyframes: they slide,
//! scale, turn and fade as a whole, about their anchor, together with what
//! their motion does. Every edit goes in as the JSON an agent sends. Where a
//! layer should be is worked out here, not asked of the engine. Needs ffmpeg
//! and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{AssetKind, CacheConfig, Code, Layer, Op, PixelRect, Time, Workspace};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures");
const P: &str = "layers.toma";
const W: usize = 320;
const H: usize = 180;
const FPS: i64 = 30;

/// A 40 x 20 white card, a 10 thick white line 100 long, and a card with a
/// green stroked line under it, in units of one pixel.
const CARD: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path id="card" d="M0 0H40V20H0Z" fill="#ffffff"/></svg>"##;
const LINE: &str =
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 20"><path id="line" d="M0 10H100" fill="none" stroke="#ffffff" stroke-width="10"/></svg>"##;
const BADGE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 40"><path id="card" d="M4 2C30 -6 40 8 56 4L52 24H8Z" fill="#d08020"/><path id="rule" d="M6 34C20 28 40 38 54 32" fill="none" stroke="#20c060" stroke-width="3"/></svg>"##;

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Root {
        let dir = std::env::temp_dir().join(format!("tomada-layers-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, source) in [("black.mkv", "color=black"), ("test.mkv", "testsrc2")] {
            let of = format!("{source}{}size={W}x{H}:rate={FPS}:duration=3", if source == "testsrc2" { "=" } else { ":" });
            let status = Command::new("ffmpeg")
                .args([
                    "-hide_banner",
                    "-nostdin",
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    &of,
                    "-vf",
                    "format=rgb24",
                    "-c:v",
                    "ffv1",
                ])
                .arg(dir.join(file))
                .status()
                .expect("run ffmpeg");
            assert!(status.success());
        }
        for (file, svg) in [("card.svg", CARD), ("line.svg", LINE), ("badge.svg", BADGE)] {
            std::fs::write(dir.join(file), svg).unwrap();
        }
        std::fs::copy(format!("{FIXTURES}/fonts/Inter-Bold.otf"), dir.join("font.otf")).unwrap();
        Root(dir.canonicalize().unwrap())
    }

    fn workspace(&self) -> Workspace {
        Workspace::with_cache(
            &self.0,
            CacheConfig {
                dir: Some(self.0.join("cache")),
                ..Default::default()
            },
        )
        .unwrap()
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A project of three seconds of `media`, and its assets by file name.
struct Studio {
    ws: Workspace,
    head: i64,
}

impl Studio {
    fn new(root: &Root, media: &str) -> Studio {
        let mut ws = root.workspace();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(FPS), None).unwrap();
        let hash = ws.media_import(P, media).unwrap().hash;
        let mut s = Studio { ws, head: 0 };
        s.edit(json!([{ "op": "add_clip", "id": "under", "media": hash, "stream": "video", "start": 0, "duration": 3 }]));
        s
    }

    fn asset(&mut self, file: &str) -> String {
        let kind = if file.ends_with("svg") { AssetKind::Svg } else { AssetKind::Font };
        self.ws.asset_import(P, file, kind).unwrap().hash
    }

    fn try_edit(&mut self, ops: Value) -> tomada::Result<tomada::Commit> {
        let ops: Vec<Op> = serde_json::from_value(ops).expect("ops an agent may send");
        self.ws.edit_apply(P, self.head, &ops, None, None)
    }

    fn edit(&mut self, ops: Value) -> tomada::Commit {
        let commit = self.try_edit(ops).unwrap();
        self.head = commit.revision;
        commit
    }

    fn refused(&mut self, op: Value, needle: &str) {
        let e = self.try_edit(json!([op])).expect_err(&format!("{op} should be refused"));
        assert_eq!(e.code, Code::InvalidOp, "{op}: {e}");
        assert!(e.message.contains(needle), "{op}: {}", e.message);
    }

    fn add(&mut self, file: &str, x: f64, y: f64) {
        let svg = self.asset(file);
        self.edit(json!([{ "op": "add_vector", "id": "v", "svg": svg, "x": x, "y": y }]));
    }

    /// The frame as cached and as drawn from the project alone, which are one.
    fn frame(&mut self, k: i64) -> Vec<u8> {
        let (_, rgb) = self.ws.render_frame_pixels(P, Some(self.head), k).unwrap();
        let (_, clean) = self.ws.render_frame_pixels_clean(P, Some(self.head), k).unwrap();
        assert!(rgb == clean, "frame {k}: the cached frame is the frame drawn from the project alone");
        rgb
    }

    fn layer(&mut self, id: &str) -> Layer {
        self.ws
            .project_status(P, Some(self.head))
            .unwrap()
            .state
            .layers
            .into_iter()
            .find(|l| l.id() == id)
            .unwrap()
    }

    fn state_hash(&mut self) -> String {
        self.ws.project_status(P, Some(self.head)).unwrap().state_hash
    }
}

/// How much of each row and column is lit, and from there the box of the ink
/// to a fraction of a pixel, for a white upright box on black.
fn lit_box(rgb: &[u8]) -> [f64; 4] {
    let at = |x: usize, y: usize| rgb[(y * W + x) * 3] as f64 / 255.0;
    let columns: Vec<f64> = (0..W).map(|x| (0..H).map(|y| at(x, y)).sum()).collect();
    let rows: Vec<f64> = (0..H).map(|y| (0..W).map(|x| at(x, y)).sum()).collect();
    let edges = |v: &[f64]| {
        let full = v.iter().cloned().fold(0.0, f64::max);
        let first = v.iter().position(|a| *a > 0.0).unwrap();
        let last = v.iter().rposition(|a| *a > 0.0).unwrap();
        (first as f64 + 1.0 - v[first] / full, last as f64 + v[last] / full)
    };
    let ((x0, x1), (y0, y1)) = (edges(&columns), edges(&rows));
    [x0, y0, x1, y1]
}

fn near(got: [f64; 4], want: [f64; 4], what: &str) {
    assert!(got.iter().zip(&want).all(|(g, w)| (g - w).abs() < 0.03), "{what}: {got:?}, not {want:?}");
}

fn at(rgb: &[u8], x: usize, y: usize) -> [u8; 3] {
    rgb[(y * W + x) * 3..][..3].try_into().unwrap()
}

fn t(n: i64) -> String {
    Time::new(n, FPS).unwrap().to_string()
}

#[test]
fn a_card_slides_in_overshoots_and_settles_where_it_is_placed() {
    let root = Root::new("slide");
    let mut s = Studio::new(&root, "black.mkv");
    s.add("card.svg", 140.0, 80.0);
    let placed = s.frame(0);
    near(lit_box(&placed), [140.0, 80.0, 180.0, 100.0], "at rest");

    // On screen from frame 10, in from the left over frames 10 to 30.
    for ease in ["back", "spring"] {
        s.edit(json!([
            { "op": "set_layer", "layer": "v", "start": t(10), "duration": t(60) },
            { "op": "set_keyframes", "layer": "v", "property": "position", "keys": [
                { "at": 0, "value": { "x": 40, "y": 80 }, "ease": "linear" }, { "at": t(20), "value": { "x": 140, "y": 80 }, "ease": ease } ] } ]));
        let mut farthest = 0.0f64;
        for k in [10, 12, 15, 19, 22, 26, 29, 30, 45, 69] {
            let p = ((k - 10) as f64 / 20.0).min(1.0);
            let weight = match ease {
                "back" => 1.0 + 2.70158 * (p - 1.0).powi(3) + 1.70158 * (p - 1.0).powi(2),
                _ => {
                    let rest = (-7.0f64).exp();
                    let a = std::f64::consts::TAU * 2.0;
                    1.0 - ((-7.0 * p).exp() - rest) / (1.0 - rest) * ((a * p).cos() + 7.0 / a * (a * p).sin())
                }
            };
            let x = 40.0 + 100.0 * weight;
            farthest = farthest.max(x);
            near(lit_box(&s.frame(k)), [x, 80.0, x + 40.0, 100.0], &format!("{ease} at frame {k}"));
        }
        assert!(farthest > 145.0, "{ease} ran past its place: {farthest}");
        assert!(s.frame(30) == placed && s.frame(69) == placed, "settled, it is the layer as placed, to the bit");
        for gone in [0, 9, 70, 89] {
            assert!(s.frame(gone).iter().all(|v| *v == 0), "{ease}: not on screen at frame {gone}");
        }
        s.edit(json!([{ "op": "set_layer", "layer": "v", "start": 0, "duration": null }, { "op": "clear_keyframes", "layer": "v", "property": "position" }]));
        assert!(s.frame(0) == placed);
    }
}

#[test]
fn a_layer_scales_and_turns_about_its_anchor() {
    let root = Root::new("anchor");
    let mut s = Studio::new(&root, "black.mkv");
    s.add("card.svg", 140.0, 80.0); // its middle is 160, 90
    let hold = |property: &str, value: Value| json!({ "op": "set_keyframe", "layer": "v", "property": property, "at": 0, "value": value });
    let middle = |w: f64, h: f64| [160.0 - w / 2.0, 90.0 - h / 2.0, 160.0 + w / 2.0, 90.0 + h / 2.0];

    s.edit(json!([hold("scale", json!(2.5))]));
    near(lit_box(&s.frame(3)), middle(100.0, 50.0), "larger both ways");
    s.edit(json!([hold("scale", json!({ "x": 0.5, "y": 3 }))]));
    near(lit_box(&s.frame(3)), middle(20.0, 60.0), "narrower and taller");
    // Scaled first, then turned: the tall card lies down.
    s.edit(json!([hold("rotation", json!(90))]));
    near(lit_box(&s.frame(3)), middle(60.0, 20.0), "turned a quarter");
    s.edit(json!([hold("scale", json!(1)), hold("rotation", json!(-90))]));
    near(lit_box(&s.frame(3)), middle(20.0, 40.0), "a quarter back");

    // About the top left corner, a quarter turn clockwise swings the card down to its left.
    s.edit(json!([{ "op": "set_layer", "layer": "v", "anchor": { "x": 0, "y": 0 } }, hold("rotation", json!(90))]));
    near(lit_box(&s.frame(3)), [120.0, 80.0, 140.0, 120.0], "about the corner");
    // Then moved, the corner is at the position.
    s.edit(json!([hold("position", json!({ "x": 60, "y": 20 }))]));
    near(lit_box(&s.frame(3)), [40.0, 20.0, 60.0, 60.0], "turned about the corner, then moved");
    let pose = s.ws.layer_inspect_at(P, "v", Some(s.head), 3).unwrap().pose.unwrap();
    assert_eq!((pose.position, pose.rotation, pose.anchor), ([60.0, 20.0], 90.0, [60.0, 20.0]));

    // A corner that is not upright: 45 degrees about the middle, checked by its area and extent.
    s.edit(json!([{ "op": "set_layer", "layer": "v", "anchor": null }, { "op": "clear_keyframes", "layer": "v", "property": "position" }, hold("rotation", json!(45))]));
    let rgb = s.frame(3);
    let area: f64 = rgb.chunks_exact(3).map(|p| p[0] as f64 / 255.0).sum();
    assert!((area - 800.0).abs() < 2.0, "{area}");
    let seen = s.ws.layer_inspect_at(P, "v", Some(s.head), 3).unwrap();
    let half = (40.0 + 20.0) / 2.0 / 2f64.sqrt();
    let b = seen.outline_bounds.unwrap();
    near([b.x0, b.y0, b.x1, b.y1], middle(half * 2.0, half * 2.0), "its outline");
    assert_eq!(
        seen.ink_bounds.unwrap(),
        PixelRect {
            x0: b.x0 as u32,
            y0: b.y0 as u32,
            x1: b.x1.ceil() as u32,
            y1: b.y1.ceil() as u32
        }
    );

    // Nothing, and back from it.
    s.edit(json!([hold("rotation", json!(0)), hold("scale", json!(0)), { "op": "set_keyframe", "layer": "v", "property": "scale", "at": 1, "value": 1 }]));
    assert!(s.frame(0).iter().all(|v| *v == 0), "scaled to nothing");
    near(lit_box(&s.frame(15)), middle(20.0, 10.0), "half way");
}

/// Text scales about its line box, stays sharp when large, and fades in the
/// place of its own opacity.
#[test]
fn text_moves_as_a_whole() {
    let root = Root::new("text");
    let mut s = Studio::new(&root, "black.mkv");
    let font = s.asset("font.otf");
    let add = |id: &str, size: f64, x: f64, y: f64, opacity: f64| json!({ "op": "add_text", "id": id, "text": "Hold", "font": font, "size_px": size, "x": x, "y": y, "opacity": opacity });
    // The same word set three times larger, with its line box about the same corner.
    let line = |s: &mut Studio, id: &str| s.ws.layer_inspect(P, id, Some(s.head)).unwrap().line_box;
    s.edit(json!([add("a", 24.0, 20.0, 60.0, 0.5)]));
    let small = line(&mut s, "a");
    s.edit(json!([add("b", 72.0, 20.0, 60.0, 1.0)]));
    let large = line(&mut s, "b");
    let drop = (60.0 - large.y0) - (60.0 - small.y0);
    s.edit(json!([{ "op": "remove_layer", "id": "a" }, { "op": "update_text", "id": "b", "y": 60.0 + drop }]));
    let set_large = s.frame(0);
    s.edit(
        json!([{ "op": "remove_layer", "id": "b" }, add("a", 24.0, 20.0, 60.0, 0.5), { "op": "set_layer", "layer": "a", "anchor": { "x": 0, "y": 0 } },
        { "op": "set_keyframe", "layer": "a", "property": "scale", "at": 0, "value": 3 },
        { "op": "set_keyframe", "layer": "a", "property": "opacity", "at": 0, "value": 1 }]),
    );
    let scaled = s.frame(0);
    let worst = scaled.iter().zip(&set_large).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(
        worst <= 2,
        "a line scaled three times is the line set three times larger, outlines and all: {worst}"
    );

    // Opacity from keys takes the place of the layer's 0.5.
    s.edit(json!([{ "op": "set_keyframes", "layer": "a", "property": "opacity", "keys": [{ "at": 0, "value": 0, "ease": "linear" }, { "at": 1, "value": 1, "ease": "linear" }] }]));
    let brightest = |rgb: &[u8]| rgb.iter().copied().max().unwrap() as f64 / 255.0;
    for (k, want) in [(0, 0.0), (6, 0.2), (15, 0.5), (30, 1.0), (60, 1.0)] {
        let got = brightest(&s.frame(k));
        assert!((got - want).abs() < 0.01, "frame {k}: {got}, not {want}");
    }
    // An easing that runs past the end stays an opacity.
    s.edit(json!([{ "op": "set_keyframe", "layer": "a", "property": "opacity", "at": 1, "ease": "back" }]));
    assert_eq!(s.ws.layer_inspect_at(P, "a", Some(s.head), 20).unwrap().pose.unwrap().opacity, 1.0);
}

/// Trim and per-letter motion come first and the keys carry the result; blur
/// is last, in canvas pixels.
#[test]
fn keys_carry_what_the_motion_makes() {
    let root = Root::new("order");
    let mut s = Studio::new(&root, "black.mkv");
    s.add("line.svg", 110.0, 80.0); // 100 long, 10 thick, about y 90; its middle is 160, 90
    let trim = |amount: f64| json!({ "op": "set_motion", "layer": "v", "motion": { "trim": { "base": amount } } });
    let hold = |property: &str, value: Value| json!({ "op": "set_keyframe", "layer": "v", "property": property, "at": 0, "value": value });
    s.edit(json!([trim(0.25)]));
    near(lit_box(&s.frame(0)), [110.0, 85.0, 135.0, 95.0], "a quarter drawn");
    s.edit(json!([hold("rotation", json!(90))]));
    near(lit_box(&s.frame(0)), [155.0, 40.0, 165.0, 65.0], "a quarter drawn, then turned");
    // An uneven scale stretches the stroke with the line: half as long, three times as thick.
    s.edit(json!([hold("rotation", json!(0)), hold("scale", json!({ "x": 0.5, "y": 3 }))]));
    near(lit_box(&s.frame(0)), [135.0, 75.0, 147.5, 105.0], "a quarter drawn, then stretched");
    s.edit(json!([trim(1.0)]));
    near(lit_box(&s.frame(0)), [135.0, 75.0, 185.0, 105.0], "all of it, stretched");

    // Blur is measured on the canvas, whatever the scale: a layer at half size
    // by its keys and one placed at half size blur alike.
    let blur = json!({ "op": "set_motion", "layer": "v", "motion": { "blur": { "base": 4 } } });
    s.edit(json!([hold("scale", json!(0.5)), blur]));
    let keyed = s.frame(0);
    s.edit(json!([{ "op": "clear_keyframes", "layer": "v", "property": "scale" }, { "op": "clear_keyframes", "layer": "v", "property": "rotation" }, { "op": "update_vector", "id": "v", "scale": 0.5, "x": 135, "y": 85 }]));
    let placed = s.frame(0);
    assert!(keyed.iter().zip(&placed).all(|(a, b)| a.abs_diff(*b) <= 1) && placed.iter().any(|v| *v > 60));

    // Letters that rise one after another, in a line that is itself turned a half: the first letter is last on screen.
    let font = s.asset("font.otf");
    s.edit(json!([{ "op": "remove_layer", "id": "v" }, { "op": "add_text", "id": "a", "text": "III", "font": font, "size_px": 60, "x": 160, "y": 110, "align": "center", "tracking_px": 30, "start": "1/2",
          "motion": { "opacity": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": 0, "stagger": "1/3", "ease": "linear" }] } } },
        { "op": "set_keyframe", "layer": "a", "property": "rotation", "at": 0, "value": 180 }]));
    let middle = |b: PixelRect| (b.x0 + b.x1) as f64 / 2.0;
    let lit = |rgb: &[u8], x: usize| (0..H).any(|y| at(rgb, x, y)[0] > 200);
    let seen = s.ws.layer_inspect_at(P, "a", Some(s.head), 20).unwrap();
    let letters: Vec<usize> = seen
        .motion
        .unwrap()
        .clusters
        .iter()
        .map(|c| c.outline_bounds.unwrap().centre().0 as usize)
        .collect();
    assert!(letters[0] > letters[1] && letters[1] > letters[2], "{letters:?}");
    assert!((middle(seen.ink_bounds.unwrap()) - 160.0).abs() < 1.0);
    let rgb = s.frame(20);
    assert_eq!(
        [0, 1, 2].map(|i| lit(&rgb, letters[i])),
        [true, false, false],
        "a third of a second is the second letter's"
    );
    let rgb = s.frame(26);
    assert_eq!([0, 1, 2].map(|i| lit(&rgb, letters[i])), [true, true, false]);
}

/// A layer's own time and a motion's are one: set on the layer, the motion's clock and the keys count from there.
#[test]
fn a_layer_has_one_time_on_screen() {
    let root = Root::new("time");
    let mut s = Studio::new(&root, "black.mkv");
    s.add("line.svg", 110.0, 80.0);
    let grow = json!({ "trim": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": 1, "ease": "linear" }] } });
    let mut timed = grow.clone();
    (timed["start"], timed["duration"]) = (json!("1/2"), json!("3/2"));
    s.edit(json!([{ "op": "set_motion", "layer": "v", "motion": timed }]));
    let before = [14, 15, 24, 30, 45, 59, 60].map(|k| s.frame(k));
    let head = s.head;

    // Only the anchor: the time stays the motion's. Then the layer takes the time over, and nothing changes on screen.
    s.edit(json!([{ "op": "set_layer", "layer": "v", "start": "1/2" }]));
    let layer = s.layer("v");
    assert_eq!(
        (layer.staging().unwrap().start, layer.staging().unwrap().duration),
        (Time::new(1, 2).unwrap(), Time::new(3, 2))
    );
    assert_eq!((layer.motion().unwrap().start, layer.motion().unwrap().duration), (Time::ZERO, None));
    assert!([14, 15, 24, 30, 45, 59, 60].map(|k| s.frame(k)) == before);

    // Two frames later, everything is two frames later.
    s.edit(json!([{ "op": "set_layer", "layer": "v", "start": t(17) }]));
    assert!([16, 17, 26, 32, 47, 61, 62].map(|k| s.frame(k)) == before);
    // What cannot be a delay is still refused.
    s.refused(
        json!({ "op": "set_motion", "layer": "v", "motion": { "start": -1, "blur": { "base": 1 } } }),
        "must be between 0",
    );
    s.refused(json!({ "op": "set_layer", "layer": "v", "start": t(17) }), "changes nothing");

    // One undo each, back to the motion's own time.
    for _ in 0..2 {
        s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    }
    let there = s.ws.project_status(P, Some(head)).unwrap().state_hash;
    assert_eq!(s.state_hash(), there);

    // Added with its time, a layer without motion or keys is just there for a while, and is one cached frame.
    let svg = s.asset("card.svg");
    s.edit(json!([{ "op": "remove_layer", "id": "v" }, { "op": "add_vector", "id": "w", "svg": svg, "x": 10, "y": 10, "start": t(5), "duration": t(20) }]));
    let shown: Vec<bool> = (0..30).map(|k| s.frame(k).iter().any(|v| *v > 0)).collect();
    assert_eq!(shown, (0..30).map(|k| (5..25).contains(&k)).collect::<Vec<_>>());
    let pose = s.ws.layer_inspect_at(P, "w", Some(s.head), 11).unwrap().pose.unwrap();
    assert_eq!(
        (pose.first_frame, pose.end_frame, pose.visible, pose.seconds),
        (5, Some(25), true, Time::new(1, 5).unwrap())
    );

    // A layer that starts after the last clip is never seen, and an inspection says so.
    assert!(s.ws.timeline_inspect(P, Some(s.head), None, None).unwrap().warnings.is_empty());
    s.edit(json!([{ "op": "set_layer", "layer": "w", "start": 3, "duration": null }]));
    let warnings = s.ws.timeline_inspect(P, Some(s.head), None, None).unwrap().warnings;
    assert!(warnings.len() == 1 && warnings[0].contains("layer w appears at frame 90"), "{warnings:?}");
}

/// Everything at once over a moving picture: any frame, in any order, before
/// and after a restart, is the frame that played.
#[test]
fn seeks_in_any_order_are_the_frames_that_played() {
    let root = Root::new("seek");
    let mut s = Studio::new(&root, "test.mkv");
    let (badge, font) = (s.asset("badge.svg"), s.asset("font.otf"));
    s.edit(json!([
        { "op": "add_vector", "id": "v", "svg": badge, "x": 100, "y": 50, "scale": 2, "start": "1/5", "duration": "11/5",
          "motion": { "trim": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": 1, "ease": { "out": 3 } }] }, "blur": { "base": 6, "tracks": [{ "amount": -6, "start": 0, "duration": "1/2", "ease": "linear" }] } } },
        { "op": "set_keyframes", "layer": "v", "property": "position", "keys": [{ "at": 0, "value": { "x": -80, "y": 20 }, "ease": "linear" }, { "at": "4/5", "value": { "x": 100, "y": 50 }, "ease": { "cubic_bezier": [0.34, 1.56, 0.64, 1] } }] },
        { "op": "set_keyframes", "layer": "v", "property": "scale", "keys": [{ "at": 0, "value": 0.2, "ease": "linear" }, { "at": 1, "value": { "x": 1.2, "y": 0.9 }, "ease": "spring" }] },
        { "op": "set_keyframes", "layer": "v", "property": "rotation", "keys": [{ "at": 0, "value": -40, "ease": "linear" }, { "at": 2, "value": 370, "ease": "smooth" }] },
        { "op": "add_text", "id": "a", "text": "Works", "font": font, "size_px": 40, "x": 160, "y": 160, "align": "center", "start": "1/3",
          "motion": { "depth": { "base": 300, "tracks": [{ "amount": -300, "start": 0, "duration": "1/2", "stagger": "1/10", "ease": { "out": 2 } }] } } },
        { "op": "set_keyframes", "layer": "a", "property": "opacity", "keys": [{ "at": 0, "value": 0, "ease": "linear" }, { "at": "1/2", "value": 1, "ease": "ease_out" }] },
        { "op": "set_keyframes", "layer": "a", "property": "rotation", "keys": [{ "at": 0, "value": 12, "ease": "linear" }, { "at": 1, "value": 0, "ease": "back" }] } ]));
    let played =
        s.ws.render_range_clean(P, "all.mkv", Some(s.head), None, None, false, true)
            .unwrap()
            .frame_hashes
            .unwrap();
    assert_eq!(played.len(), 90);
    let hash = |rgb: &[u8]| tomada::state::sha256_hex(rgb);
    let distinct: std::collections::HashSet<&String> = played.iter().collect();
    // Matroska keeps whole milliseconds, so the picture under the layers repeats now and then.
    assert!(distinct.len() > 75, "it moves: {} frames differ", distinct.len());
    for restart in 0..2 {
        if restart == 1 {
            s.ws = root.workspace();
        }
        for i in 0..90i64 {
            let k = (i * 37 + 11) % 90;
            let (_, rgb) = if restart == 0 {
                s.ws.render_frame_pixels_clean(P, Some(s.head), k)
            } else {
                s.ws.render_frame_pixels(P, Some(s.head), k)
            }
            .unwrap();
            assert_eq!(hash(&rgb), played[k as usize], "frame {k}, restart {restart}");
        }
    }
    let verified = s.ws.render_verify(P, Some(s.head), None, None).unwrap();
    assert!(verified.identical);
}

/// Once its keys have settled, a layer over a still picture is one frame, drawn once.
#[test]
fn a_layer_that_holds_still_is_drawn_once() {
    let root = Root::new("reuse");
    let mut s = Studio::new(&root, "black.mkv");
    s.add("card.svg", 140.0, 80.0);
    s.edit(json!([{ "op": "remove_clip", "id": "under" }]));
    let hash = s.ws.media_import(P, "black.mkv").unwrap().hash;
    // Sound would do as well: the timeline is as long as its last clip. A clip scaled to a dot in the corner of the last second leaves two of black.
    s.edit(json!([{ "op": "add_clip", "id": "end", "media": hash, "stream": "video", "start": 2, "duration": 1 },
        { "op": "set_keyframes", "layer": "v", "property": "opacity", "keys": [{ "at": 0, "value": 0, "ease": "linear" }, { "at": t(12), "value": 1, "ease": "linear" }] }]));
    let range = s.ws.render_range(P, "a.mkv", Some(s.head), None, Some(Time::int(2)), false, false).unwrap();
    assert_eq!(range.reuse.rendered, 13, "twelve on the way and one that holds: {:?}", range.reuse);
    assert_eq!(range.reuse.reused, 47);
}

/// Every operation undone, redone, replayed and branched, to the same states.
#[test]
fn every_edit_can_be_undone_redone_and_replayed() {
    let root = Root::new("undo");
    let mut s = Studio::new(&root, "black.mkv");
    s.add("badge.svg", 100.0, 50.0);
    let font = s.asset("font.otf");
    s.edit(json!([{ "op": "add_text", "id": "a", "text": "Hold", "font": font, "size_px": 40, "x": 33.3, "y": 160, "start": "1/3", "duration": 2 }]));
    let start = s.head;
    let steps = [
        json!({ "op": "set_layer", "layer": "v", "start": "1/7", "duration": 2, "anchor": { "x": 0, "y": 1 } }),
        json!({ "op": "set_layer", "layer": "v", "duration": null, "anchor": null }),
        json!({ "op": "set_keyframe", "layer": "v", "property": "scale", "at": 1, "value": 2 }),
        json!({ "op": "set_keyframe", "layer": "v", "property": "scale", "at": 1, "ease": { "cubic_bezier": [0.1, -0.5, 0.2, 1.5] } }),
        json!({ "op": "set_keyframe", "layer": "v", "property": "scale", "at": 0, "value": { "x": 0, "y": 1 } }),
        json!({ "op": "move_keyframe", "layer": "v", "property": "scale", "from": 1, "to": "3/2" }),
        json!({ "op": "set_keyframes", "layer": "a", "property": "position", "keys": [{ "at": "1/3", "value": { "x": 0.1, "y": 0.7 }, "ease": "spring" }, { "at": 0, "value": { "x": 33.3, "y": 160 }, "ease": "back" }] }),
        json!({ "op": "set_canvas", "width": 333, "height": 217 }),
        json!({ "op": "remove_keyframe", "layer": "v", "property": "scale", "at": 0 }),
        json!({ "op": "clear_keyframes", "layer": "v", "property": "scale" }),
        json!({ "op": "remove_layer", "id": "a" }),
        json!({ "op": "remove_layer", "id": "v" }),
    ];
    let mut hashes = vec![s.state_hash()];
    for step in &steps {
        s.edit(json!([step]));
        hashes.push(s.state_hash());
        assert_ne!(hashes[hashes.len() - 2], hashes[hashes.len() - 1], "{step}");
    }
    let tip = s.head;
    for want in hashes.iter().rev().skip(1) {
        s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
        assert_eq!(&s.state_hash(), want);
    }
    for want in &hashes[1..] {
        s.head = s.ws.edit_redo(P, s.head).unwrap().revision;
        assert_eq!(&s.state_hash(), want);
    }
    assert_eq!(s.ws.project_replay(P).unwrap().state_hash, *hashes.last().unwrap());

    // Position keys went with the layer when the canvas grew: 13/2 and 37/2.
    let grown = s.ws.project_status(P, Some(start + 8)).unwrap().state;
    let lane = &grown.layers.iter().find(|l| l.id() == "a").unwrap().staging().unwrap().keyframes[0];
    assert_eq!(
        lane.keys[0].value,
        tomada::KeyValue::Point {
            x: 33.3 + 6.5,
            y: 160.0 + 18.5
        }
    );

    // A branch from before the keys is untouched by them, and a comparison sees the change.
    s.ws.branch_create(P, "plain", start).unwrap();
    let ops: Vec<Op> = serde_json::from_value(json!([{ "op": "set_keyframe", "layer": "v", "property": "opacity", "at": 0, "value": 0.5 }])).unwrap();
    let on_branch = s.ws.edit_apply_on(P, "plain", start, &ops, None, None).unwrap();
    let compared = s.ws.render_compare(P, start, on_branch.revision, None, Some(Time::new(1, 5).unwrap())).unwrap();
    assert_eq!((compared.differing_frames, compared.unexpected_frames.len()), (vec![[0, 6]], 0));
    assert_eq!(s.ws.project_status(P, Some(tip)).unwrap().state_hash, *hashes.last().unwrap());
}

#[test]
fn what_makes_no_sense_is_refused_and_says_why() {
    let root = Root::new("refuse");
    let mut s = Studio::new(&root, "black.mkv");
    s.add("card.svg", 0.0, 0.0);
    let font = s.asset("font.otf");
    s.edit(json!([{ "op": "add_title", "id": "old", "text": "T", "font": font, "size_px": 20, "x": 1, "y": 30 }, { "op": "set_layer", "layer": "v", "start": 1, "duration": 1 }]));
    let key = |property: &str, at: Value, value: Value| json!({ "op": "set_keyframe", "layer": "v", "property": property, "at": at, "value": value });
    s.refused(key("scale", json!("3/2"), json!(1)), "from 0 to 1 s");
    s.refused(key("scale", json!(0), json!(-1)), "from 0 to 100");
    s.refused(key("opacity", json!(0), json!(1.5)), "from 0 to 1");
    s.refused(key("position", json!(0), json!(3)), "a position key is a point");
    s.refused(key("rotation", json!(0), json!({ "x": 1, "y": 1 })), "a rotation key is a number");
    s.refused(
        json!({ "op": "set_keyframe", "layer": "v", "property": "effect", "effect": "b", "param": "radius", "at": 0, "value": 3 }),
        "has no effect \"b\"",
    );
    s.refused(
        json!({ "op": "set_keyframe", "layer": "old", "property": "opacity", "at": 0, "value": 0 }),
        "add_text",
    );
    s.refused(
        json!({ "op": "set_keyframe", "layer": "none", "property": "opacity", "at": 0, "value": 0 }),
        "no layer with id",
    );
    s.refused(json!({ "op": "set_keyframe", "property": "opacity", "at": 0, "value": 0 }), "needs clip");
    s.refused(
        json!({ "op": "set_keyframe", "clip": "under", "layer": "v", "property": "opacity", "at": 0, "value": 0 }),
        "not both",
    );
    s.refused(
        json!({ "op": "set_keyframe", "layer": "v", "property": "opacity", "at": 0, "value": 0, "ease": { "cubic_bezier": [1.2, 0, 0, 1] } }),
        "cubic_bezier",
    );
    s.refused(
        json!({ "op": "set_keyframe", "clip": "under", "property": "opacity", "at": 0, "value": 0, "ease": { "cubic_bezier": [0, 11, 0, 1] } }),
        "cubic_bezier",
    );
    s.refused(
        json!({ "op": "set_keyframe", "clip": "under", "property": "scale", "at": 0, "value": { "x": 1, "y": 2 } }),
        "a scale key is a number",
    );
    s.refused(json!({ "op": "clear_keyframes", "layer": "v", "property": "scale" }), "has no keys");
    s.refused(
        json!({ "op": "set_layer", "layer": "v" }),
        "needs start, duration, anchor, below_track, group, hidden, locked, index, blend or follow",
    );
    s.refused(json!({ "op": "set_layer", "layer": "v", "duration": 0 }), "greater than 0");
    s.refused(json!({ "op": "set_layer", "layer": "v", "start": -1 }), "between 0 and");
    let layer = serde_json::to_value(s.layer("v")).unwrap();
    s.refused(json!({ "op": "restore_layer", "index": 0, "layer": layer }), "what the engine stores");

    // A still has no time for any of it.
    s.ws.project_create("still.toma", 64, 64).unwrap();
    let svg = s.ws.asset_import("still.toma", "card.svg", AssetKind::Svg).unwrap().hash;
    let add = |extra: Value| {
        let mut op = json!({ "op": "add_vector", "id": "v", "svg": svg, "x": 0, "y": 0 });
        op.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value::<Vec<Op>>(json!([op])).unwrap()
    };
    assert!(s
        .ws
        .edit_apply("still.toma", 0, &add(json!({ "start": 1 })), None, None)
        .unwrap_err()
        .message
        .contains("frame_rate"));
    s.ws.edit_apply("still.toma", 0, &add(json!({})), None, None).unwrap();
    let ops: Vec<Op> = serde_json::from_value(json!([{ "op": "set_keyframe", "layer": "v", "property": "opacity", "at": 0, "value": 0 }])).unwrap();
    assert!(s.ws.edit_apply("still.toma", 1, &ops, None, None).unwrap_err().message.contains("frame_rate"));
}

/// A clip takes the new easings too, kept inside what its properties can be.
#[test]
fn clips_ease_with_the_new_curves() {
    let root = Root::new("clip");
    let mut s = Studio::new(&root, "black.mkv");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("color=white:size={W}x{H}:rate=30:duration=2"),
            "-vf",
            "format=rgb24",
            "-c:v",
            "ffv1",
        ])
        .arg(root.0.join("white.mkv"))
        .status()
        .unwrap();
    assert!(status.success());
    let white = s.ws.media_import(P, "white.mkv").unwrap().hash;
    let keys = |ease: Value| json!({ "op": "set_keyframes", "clip": "w", "property": "scale", "keys": [{ "at": 0, "value": 0.2, "ease": "linear" }, { "at": 1, "value": 0.6, "ease": ease }] });
    s.edit(json!([{ "op": "add_clip", "id": "w", "media": white, "stream": "video", "track": 1, "start": 0, "duration": 2 }, keys(json!("back"))]));
    let width = |rgb: &[u8]| (0..W).map(|x| at(rgb, x, H / 2)[0] as f64 / 255.0).sum::<f64>();
    let back = |p: f64| 1.0 + 2.70158 * (p - 1.0).powi(3) + 1.70158 * (p - 1.0).powi(2);
    for k in [0, 5, 12, 20, 30, 40] {
        let want = W as f64 * (0.2 + 0.4 * back((k as f64 / 30.0).min(1.0)));
        assert!((width(&s.frame(k)) - want).abs() < 0.1, "frame {k}");
    }
    // CSS ease-in-out is half way at half way, and steepest there.
    s.edit(json!([keys(json!({ "cubic_bezier": [0.42, 0, 0.58, 1] }))]));
    assert!((width(&s.frame(15)) - W as f64 * 0.4).abs() < 0.1);
    assert!(width(&s.frame(5)) < W as f64 * (0.2 + 0.4 / 6.0));
    // Past the end of the range the value stops there.
    s.edit(json!([{ "op": "set_keyframes", "clip": "w", "property": "opacity", "keys": [{ "at": 0, "value": 0, "ease": "linear" }, { "at": 1, "value": 1, "ease": "spring" }] }]));
    assert_eq!(at(&s.frame(8), W / 2, H / 2), [255, 255, 255], "a spring runs past 1 a quarter of the way in");
}

/// A layer below a track is over the clips under it and under the clips on it.
#[test]
fn a_layer_sits_between_two_video_tracks() {
    let root = Root::new("between");
    for color in ["red", "blue"] {
        let status = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &format!("color={color}:size={W}x{H}:rate=30:duration=3"),
                "-vf",
                "format=rgb24",
                "-c:v",
                "ffv1",
            ])
            .arg(root.0.join(format!("{color}.mkv")))
            .status()
            .unwrap();
        assert!(status.success());
    }
    let mut s = Studio::new(&root, "red.mkv");
    let blue = s.ws.media_import(P, "blue.mkv").unwrap().hash;
    let svg = s.asset("card.svg");
    // Red fills the canvas on track 0. Blue is its right half on track 1. The card, 160 x 80, straddles the edge.
    s.edit(json!([
        { "op": "add_clip", "id": "blue", "media": blue, "stream": "video", "track": 1, "start": 0, "duration": 2 },
        { "op": "set_transform", "clip": "blue", "x": 160 },
        { "op": "add_vector", "id": "v", "svg": svg, "x": 80, "y": 50, "scale": 4, "below_track": 1 } ]));
    const RED: [u8; 3] = [254, 0, 0];
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 2);
    let look = |rgb: &[u8]| {
        [(20, 90), (120, 90), (200, 90), (300, 90)].map(|(x, y)| match at(rgb, x, y) {
            c if near(c, RED) => 'r',
            c if near(c, [0, 0, 254]) => 'b',
            c if near(c, [255; 3]) => 'w',
            c => panic!("{c:?}"),
        })
    };
    assert_eq!(look(&s.frame(10)), ['r', 'w', 'b', 'b'], "over red, under blue");
    let order = |s: &mut Studio, k: i64| serde_json::to_value(s.ws.layer_inspect_at(P, "v", Some(s.head), k).unwrap().order).unwrap();
    assert_eq!(order(&mut s, 10), json!([{ "clip": "under" }, { "layer": "v" }, { "clip": "blue" }]));
    // Blue ends at frame 60, and the inspection says what changes.
    let spans = serde_json::to_value(s.ws.timeline_inspect(P, Some(s.head), None, None).unwrap().order).unwrap();
    assert_eq!(
        spans,
        json!([{ "first_frame": 0, "end_frame": 60, "order": [{ "clip": "under" }, { "layer": "v" }, { "clip": "blue" }] },
        { "first_frame": 60, "end_frame": 90, "order": [{ "clip": "under" }, { "layer": "v" }] }])
    );

    // Over everything, as without the field; and back, from the cache or not.
    let between = s.head;
    s.edit(json!([{ "op": "set_layer", "layer": "v", "below_track": null }]));
    assert_eq!(look(&s.frame(10)), ['r', 'w', 'w', 'b']);
    let compared = s.ws.render_compare(P, between, s.head, None, Some(Time::int(1))).unwrap();
    assert_eq!((compared.differing_frames, compared.unexpected_frames.len()), (vec![[0, 30]], 0));

    // Below track 0 it is behind a clip that fills the canvas, and shows once that clip lets it.
    s.edit(json!([{ "op": "set_layer", "layer": "v", "below_track": 0 }]));
    assert_eq!(look(&s.frame(10)), ['r', 'r', 'b', 'b']);
    assert_eq!(order(&mut s, 10), json!([{ "clip": "under" }, { "clip": "blue" }]));
    s.edit(json!([{ "op": "set_transform", "clip": "under", "x": -220 }]));
    assert_eq!(look(&s.frame(10)), ['r', 'w', 'b', 'b']);
    s.edit(json!([{ "op": "set_transform", "clip": "under", "x": 0 }]));

    // A clip that fills the canvas above it hides it too.
    s.edit(json!([{ "op": "set_layer", "layer": "v", "below_track": 1 }, { "op": "set_transform", "clip": "blue", "x": 0 }]));
    assert_eq!(look(&s.frame(10)), ['b', 'b', 'b', 'b']);
    s.edit(json!([{ "op": "set_transform", "clip": "blue", "x": 160 }]));

    // The clip moves to a track under the layer: the pictures are the same, their order is not.
    let before = s.head;
    s.edit(json!([{ "op": "set_layer", "layer": "v", "below_track": 5 }, { "op": "move_clip", "id": "blue", "track": 5 }]));
    let below = s.head;
    assert_eq!(look(&s.frame(10)), ['r', 'w', 'b', 'b']);
    s.edit(json!([{ "op": "move_clip", "id": "blue", "track": 4 }]));
    assert_eq!(look(&s.frame(10)), ['r', 'w', 'w', 'b']);
    let compared = s.ws.render_compare(P, below, s.head, None, Some(Time::int(1))).unwrap();
    assert_eq!((compared.differing_frames, compared.unexpected_frames.len()), (vec![[0, 30]], 0));

    // Undone all the way, and replayed.
    let want = s.ws.project_status(P, Some(before)).unwrap().state_hash;
    for _ in 0..2 {
        s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    }
    assert_eq!(s.state_hash(), want);
    // A layer stays with its track when tracks change places, and undo puts both back.
    s.edit(json!([{ "op": "move_track", "stream": "video", "from": 1, "to": 3 }]));
    assert_eq!(s.layer("v").staging().unwrap().below_track, Some(3));
    assert_eq!(look(&s.frame(10)), ['r', 'w', 'b', 'b']);
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    assert_eq!(s.state_hash(), want);
    s.ws.project_replay(P).unwrap();
    s.refused(json!({ "op": "set_layer", "layer": "v", "below_track": 64 }), "0 to 63");
}

/// Blurred layers, keyed layers and pictures with a blur, one between the other, drawn in any order of frames.
#[test]
fn a_mixed_stack_seeks_as_it_plays() {
    let root = Root::new("mixed");
    let mut s = Studio::new(&root, "test.mkv");
    let (media, badge, font) = (s.ws.media_import(P, "test.mkv").unwrap().hash, s.asset("badge.svg"), s.asset("font.otf"));
    let inset = |id: &str, track: u32, x: i64| json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": 0, "source_in": format!("{x}/60"), "duration": 1 });
    s.edit(json!([inset("a", 1, 10), inset("b", 2, 50),
        { "op": "set_transform", "clip": "a", "scale": 0.5, "x": -40, "rotation": 10 }, { "op": "add_effect", "clip": "a", "effect": "blur", "radius": 6 },
        { "op": "set_transform", "clip": "b", "scale": 0.4, "x": 60, "opacity": 0.8 },
        { "op": "add_text", "id": "t", "text": "Behind", "font": font, "size_px": 70, "x": 160, "y": 110, "align": "center", "below_track": 1 },
        { "op": "add_vector", "id": "v", "svg": badge, "x": 100, "y": 60, "scale": 2, "below_track": 2, "motion": { "blur": { "base": 3 } } },
        { "op": "set_keyframes", "layer": "v", "property": "rotation", "keys": [{ "at": 0, "value": 0, "ease": "linear" }, { "at": 1, "value": 90, "ease": "back" }] },
        { "op": "add_vector", "id": "top", "svg": badge, "x": 10, "y": 10 } ]));
    let played =
        s.ws.render_range_clean(P, "all.mkv", Some(s.head), None, None, false, true)
            .unwrap()
            .frame_hashes
            .unwrap();
    for i in 0..45i64 {
        let k = (i * 17 + 5) % 45;
        assert_eq!(tomada::state::sha256_hex(&s.frame(k)), played[k as usize], "frame {k}");
    }
    let order = serde_json::to_value(s.ws.timeline_inspect(P, Some(s.head), None, None).unwrap().order).unwrap();
    assert_eq!(
        order[0]["order"],
        json!([{ "clip": "under" }, { "layer": "t" }, { "clip": "a" }, { "layer": "v" }, { "clip": "b" }, { "layer": "top" }])
    );
}

/// A film of graphics alone is as long as its last layer with a duration, with silence under it.
#[test]
fn graphics_alone_make_a_film() {
    let root = Root::new("alone");
    let mut s = Studio::new(&root, "black.mkv");
    s.add("card.svg", 140.0, 80.0);
    let length = |s: &mut Studio| s.ws.timeline_inspect(P, Some(s.head), None, None).unwrap().frames;
    // Longer than the clip only with a duration of its own, not one in a motion, which never counted.
    s.edit(json!([{ "op": "set_motion", "layer": "v", "motion": { "start": 1, "duration": 9 } }]));
    assert_eq!(length(&mut s), 90);
    s.edit(json!([{ "op": "set_motion", "layer": "v", "motion": null }, { "op": "set_layer", "layer": "v", "start": 1, "duration": "5/2" }]));
    assert_eq!(length(&mut s), 105);
    s.edit(json!([{ "op": "remove_clip", "id": "under" }]));
    assert_eq!(length(&mut s), 105);
    let film = s.ws.render_range(P, "film.mkv", Some(s.head), None, None, false, false).unwrap();
    assert_eq!((film.first_frame, film.end_frame, film.end_sample), (0, 105, 105 * 1600));
    assert!(s.frame(20).iter().all(|v| *v == 0));
    near(lit_box(&s.frame(104)), [140.0, 80.0, 180.0, 100.0], "to the last frame");
}

/// The top and bottom of a scaled circle have edges as good as level, which once left lines to the right of it.
#[test]
fn hundreds_of_scaled_circles_leave_nothing_between_them() {
    let dir = std::env::temp_dir().join(format!("tomada-circles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let circles: String = (0..200)
        .map(|i| {
            let (x, y, r) = (10 + i % 20 * 15, 10 + i / 20 * 15, 2 + i % 4);
            // Every other one by relative arcs, whose ends do not come out quite level.
            match i % 2 {
                0 => format!("M{} {y}A{r} {r} 0 1 0 {} {y}A{r} {r} 0 1 0 {} {y}Z", x - r, x + r, x - r),
                _ => format!("M{} {y}a{r} {r} 0 1 1 {} 0a{r} {r} 0 1 1 {} 0", x - r, 2 * r, -2 * r),
            }
        })
        .collect();
    std::fs::write(
        dir.join("dots.svg"),
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 310 160"><path d="{circles}" fill="#ffffff"/></svg>"##),
    )
    .unwrap();
    let mut ws = Workspace::without_cache(&dir).unwrap();
    ws.project_create_timeline("d.toma", 420, 220, Time::int(30), None).unwrap();
    let svg = ws.asset_import("d.toma", "dots.svg", AssetKind::Svg).unwrap().hash;
    let ops = json!([{ "op": "add_vector", "id": "v", "svg": svg, "x": 55, "y": 30, "duration": 1 },
        { "op": "set_keyframes", "layer": "v", "property": "scale", "keys": [{ "at": 0, "value": 0.8 }, { "at": 1, "value": 1.3 }] }]);
    ws.edit_apply("d.toma", 0, &serde_json::from_value::<Vec<Op>>(ops).unwrap(), None, None)
        .unwrap();
    let mut stray = Vec::new();
    for k in 0..30 {
        let scale = 0.8 + 0.5 * k as f64 / 30.0;
        let rgb = ws.render_frame_pixels("d.toma", None, k).unwrap().1;
        for (i, px) in rgb.chunks_exact(3).enumerate().filter(|(_, px)| px[0] > 0) {
            // Back to the drawing, scaled about its middle at (210, 110).
            let (x, y) = (
                ((i % 420) as f64 + 0.5 - 210.0) / scale + 155.0,
                ((i / 420) as f64 + 0.5 - 110.0) / scale + 80.0,
            );
            let (cx, cy) = (((x - 10.0) / 15.0).round().clamp(0.0, 19.0), ((y - 10.0) / 15.0).round().clamp(0.0, 9.0));
            let r = 2.0 + ((cy * 20.0 + cx) as usize % 4) as f64;
            let away = (x - 10.0 - cx * 15.0).hypot(y - 10.0 - cy * 15.0) - r;
            if away >= 1.0 / scale {
                stray.push((px[0], k, i % 420, i / 420));
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        stray.is_empty(),
        "{} stray pixels, such as (level, frame, x, y) {:?}",
        stray.len(),
        stray.iter().max()
    );
}

/// A motion given with times of its own to a layer that has one, as agents write it: understood, and said.
#[test]
fn a_motion_with_a_start_is_taken_on_the_layers_own_clock() {
    let root = Root::new("own-start");
    let mut s = Studio::new(&root, "black.mkv");
    let svg = s.asset("line.svg");
    s.edit(json!([{ "op": "add_vector", "id": "v", "svg": svg, "x": 110, "y": 80, "start": "1/2", "duration": "3/2" }]));
    let grow = |from: &str, more: Value| {
        let mut m = json!({ "trim": { "base": 0, "tracks": [{ "amount": 1, "start": from, "duration": "1/2", "ease": "linear" }] } });
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!([{ "op": "set_motion", "layer": "v", "motion": m }])
    };
    let looks = [15, 20, 25, 30, 40, 59];
    let told = |s: &mut Studio, ops: Value| {
        let commit = s.edit(ops);
        let motion = s.layer("v").motion().unwrap().clone();
        assert_eq!((motion.start, motion.duration), (Time::ZERO, None));
        (commit.notes.join(" "), looks.map(|k| s.frame(k)))
    };
    let (quiet, plain) = told(&mut s, grow("0", json!({})));
    let (silent, late) = told(&mut s, grow("1/3", json!({})));
    assert_eq!((quiet.as_str(), silent.as_str()), ("", ""));
    // The layer's own start, and its own duration, are nothing new.
    let (note, seen) = told(&mut s, grow("0", json!({ "start": "1/2", "duration": "3/2" })));
    assert!(seen == plain && note.contains("the layer's own"), "{note}");
    // Another start is a delay.
    let (note, seen) = told(&mut s, grow("0", json!({ "start": "1/3" })));
    assert!(seen == late && note.starts_with("ops[0]: the motion of layer \"v\"") && note.contains("1/3 s, was taken as a delay"), "{note}");
    s.edit(grow("0", json!({})));
    // Another duration cannot be: the layer stays as long as it did.
    let (note, seen) = told(&mut s, grow("1/3", json!({ "duration": 1 })));
    assert!(seen == late && note.contains("1 s, was left out") && note.contains("its own 3/2 s") && note.contains("set_layer"), "{note}");

    // The same when the layer comes with it, and a retry says it again.
    let mut op = json!({ "op": "add_vector", "id": "w", "svg": svg, "x": 110, "y": 20, "start": 1, "duration": 1 });
    op["motion"] = grow("0", json!({ "start": "1/4" }))[0]["motion"].clone();
    let ops: Vec<Op> = serde_json::from_value(json!([op])).unwrap();
    let first = s.ws.edit_apply(P, s.head, &ops, Some("k"), None).unwrap();
    let again = s.ws.edit_apply(P, s.head, &ops, Some("k"), None).unwrap();
    assert!(first.notes.len() == 1 && first.notes[0].contains("delay"), "{:?}", first.notes);
    assert!(again.retried && again.notes == first.notes);
    s.ws.project_replay(P).unwrap();
    // A layer without a time of its own takes the motion's, as before.
    s.head = first.revision;
    s.edit(json!([{ "op": "add_vector", "id": "x", "svg": svg, "x": 1, "y": 1 }, { "op": "set_motion", "layer": "x", "motion": { "start": 1, "duration": 1, "blur": { "base": 1 } } }]));
    assert_eq!(s.layer("x").motion().unwrap().start, Time::int(1));
}

/// `hold` is what took two keys a frame apart: the value of the key before until this one, then this
/// one's. The same picture either way, for everything that takes keys.
#[test]
fn a_held_key_jumps_when_its_time_comes() {
    let root = Root::new("hold");
    let mut s = Studio::new(&root, "test.mkv");
    s.add("card.svg", 100.0, 80.0);
    s.edit(json!([
        { "op": "set_layer", "layer": "v", "group": "g" },
        { "op": "add_text", "id": "n", "text": "{number}", "number": {}, "font": "DM Sans 700", "size_px": 40, "x": 20, "y": 60, "color": "#ffffff" },
        { "op": "add_effect", "clip": "under", "id": "soft", "effect": "blur", "radius": 0 },
        { "op": "set_mask", "clip": "under", "mask": { "path": "M0 0H320V180H0Z" } }
    ]));
    let own = |more: Value, property: &str| {
        let mut op = json!({ "op": "set_keyframes", "property": property });
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        op
    };
    let (clip, layer) = (json!({ "clip": "under" }), json!({ "layer": "v" }));
    let place = |x: f64, y: f64| json!({ "x": x, "y": y });
    let cases = [
        (own(clip.clone(), "position"), [place(0.0, 0.0), place(30.5, 0.0), place(-20.0, 11.0)]),
        (own(clip.clone(), "scale"), [json!(1), json!(0.4), json!(0.7)]),
        (own(clip.clone(), "rotation"), [json!(0), json!(30), json!(-45)]),
        (own(clip, "opacity"), [json!(1), json!(0.1), json!(0.7)]),
        (own(json!({ "clip": "under", "effect": "soft", "param": "radius" }), "effect"), [json!(0), json!(9), json!(3)]),
        (own(json!({ "clip": "under", "param": "grow" }), "mask"), [json!(0), json!(-20), json!(-5)]),
        (own(layer.clone(), "position"), [place(100.0, 80.0), place(10.1, 10.0), place(200.0, 90.0)]),
        // One number, then both ways apart.
        (own(layer.clone(), "scale"), [json!(1), place(2.0, 0.5), json!(0.5)]),
        (own(layer.clone(), "rotation"), [json!(0), json!(45), json!(10)]),
        (own(layer, "opacity"), [json!(1), json!(0), json!(0.3)]),
        (own(json!({ "layer": "n" }), "number"), [json!(1), json!(20), json!(7)]),
        (json!({ "op": "set_group", "group": "g" }), [place(0.0, 0.0), place(40.0, 0.0), place(0.0, 30.0)]),
    ];
    for (op, [a, b, c]) in cases {
        let with = |keys: Value| {
            let mut op = op.clone();
            if op["op"] == "set_group" {
                op["keyframes"] = json!([{ "property": "position", "keys": keys }]);
            } else {
                op["keys"] = keys;
            }
            json!([op])
        };
        let looks = |s: &mut Studio| [0, 28, 29, 30, 31, 58, 59, 60, 80].map(|k| s.frame(k));
        s.edit(with(json!([{ "at": 0, "value": a }, { "at": 1, "value": b, "ease": "hold" }, { "at": 2, "value": c, "ease": "hold" }])));
        let held = looks(&mut s);
        s.edit(with(json!([{ "at": 0, "value": a }, { "at": t(29), "value": a }, { "at": 1, "value": b }, { "at": t(59), "value": b }, { "at": 2, "value": c }])));
        assert!(looks(&mut s) == held, "{op}");
        s.edit(with(json!([{ "at": 0, "value": a }, { "at": 1, "value": b }, { "at": 2, "value": c }])));
        let moved = looks(&mut s);
        assert!([0, 3, 7, 8].iter().all(|i| moved[*i] == held[*i]) && [2, 6].iter().all(|i| moved[*i] != held[*i]), "{op}");
        s.edit(with(json!([])));
    }
    // Over the wire it is a word like the others, one key at a time too, and undo takes it back.
    let before = s.state_hash();
    s.edit(json!([{ "op": "set_keyframe", "layer": "v", "property": "opacity", "at": 0, "value": 1 }, { "op": "set_keyframe", "layer": "v", "property": "opacity", "at": 1, "value": 0, "ease": "hold" }]));
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    assert_eq!(s.state_hash(), before);
}

/// Round caps, dashes and a trim together, at rest, drawn over time and as large again by a key.
#[test]
fn a_dashed_line_draws_itself_and_grows() {
    let root = Root::new("dashes");
    std::fs::write(root.0.join("dash.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 20"><path d="M0 10H100" fill="none" stroke="#ffffff" stroke-width="6" stroke-dasharray="20 20" stroke-linecap="round"/></svg>"##).unwrap();
    let mut s = Studio::new(&root, "black.mkv");
    s.add("dash.svg", 50.0, 40.0);
    // The rows and columns the dashes cover: on from 0 to 20, 40 to 60 and 80 to 100, and 3 more at each end.
    let lit = |rgb: &[u8]| (0..W).filter(|x| at(rgb, *x, 50)[0] > 127).collect::<Vec<_>>();
    let runs = |of: &[(usize, usize)]| of.iter().flat_map(|(a, b)| *a..*b).collect::<Vec<_>>();
    let rest = s.frame(0);
    assert_eq!(lit(&rest), runs(&[(47, 73), (87, 113), (127, 153)]));
    // The end is round: less of it at the edge of the line than in its middle.
    let high = |x: usize| (0..H).map(|y| f64::from(at(&rest, x, y)[0]) / 255.0).sum::<f64>();
    assert!((high(60) - 6.0).abs() < 0.05 && high(72) < 4.0 && high(72) > 2.0, "{} {}", high(60), high(72));
    s.edit(json!([{ "op": "set_motion", "layer": "v", "motion": { "start": 0, "duration": 2, "trim": { "base": 0, "tracks": [{ "amount": 1, "start": 0, "duration": 1, "ease": "linear" }] } } }]));
    assert!(lit(&s.frame(0)).is_empty());
    // Half of the line, the gaps counted: the second dash is half there, with its round end.
    assert_eq!(lit(&s.frame(15)), runs(&[(47, 73), (87, 103)]));
    assert_eq!(lit(&s.frame(9)), runs(&[(47, 73)]));
    assert!(s.frame(30) == rest);
    s.edit(json!([{ "op": "set_motion", "layer": "v", "motion": null }, { "op": "set_layer", "layer": "v", "anchor": { "x": 0, "y": 0.5 } }, { "op": "set_keyframe", "layer": "v", "property": "scale", "at": 0, "value": 2 }]));
    assert_eq!(lit(&s.frame(0)), runs(&[(44, 96), (124, 176), (204, 256)]));
}
