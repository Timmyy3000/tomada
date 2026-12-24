//! What logos are made of: gradients, shapes, faded groups, `<use>` and clip
//! paths, drawn, edited, moved and used as a mask. Needs ffmpeg and a graphics
//! adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{CacheConfig, Request, Workspace};

const P: &str = "film.toma";
const W: usize = 100;
const H: usize = 60;

struct Studio {
    ws: Workspace,
    root: PathBuf,
    head: i64,
    files: usize,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn ffmpeg(root: &std::path::Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("ffmpeg").current_dir(root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).output().expect("run ffmpeg");
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    out.stdout
}

impl Studio {
    /// Ten frames a second on white.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-svg-logos-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let ws = Workspace::with_cache(&root, CacheConfig { dir: Some(root.join("cache")), ..Default::default() }).unwrap();
        let mut s = Studio { ws, root, head: 0, files: 0 };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 10 })).unwrap();
        s.edit(json!([{ "op": "add_vector", "id": "paper", "path": format!("M0 0H{W}V{H}H0Z"), "fill": "#ffffff", "x": 0, "y": 0, "start": 0, "duration": 3 }]));
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{e}: {args}")))
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_or_else(|e| panic!("{e}: {ops}"));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn undo(&mut self) {
        self.head = self.call("edit_undo", json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    fn import(&mut self, inner: &str) -> String {
        self.files += 1;
        let name = format!("{}.svg", self.files);
        std::fs::write(self.root.join(&name), format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}">{inner}</svg>"##)).unwrap();
        self.call("asset_import", json!({ "path": name, "kind": "svg" })).unwrap_or_else(|e| panic!("{e}: {inner}"))["hash"].as_str().unwrap().to_string()
    }

    /// Put a drawing where it is in its file, over the paper.
    fn add(&mut self, inner: &str) {
        let svg = self.import(inner);
        self.edit(json!([{ "op": "add_vector", "id": "logo", "svg": svg, "x": 0, "y": 0, "start": 0, "duration": 3 }]));
    }

    /// The pixels of a frame, the same with the cache as without it.
    fn frame(&mut self, k: i64) -> Vec<u8> {
        let clean = self.ws.render_frame_pixels_clean(P, None, k).unwrap().1;
        assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        clean
    }

    /// The first frame of a drawing alone.
    fn drawn(&mut self, inner: &str) -> Vec<u8> {
        self.add(inner);
        let out = self.frame(0);
        self.undo();
        out
    }
}

fn at(f: &[u8], x: usize, y: usize) -> [u8; 3] {
    f[(y * W + x) * 3..][..3].try_into().unwrap()
}

fn near(a: &[u8], b: &[u8], by: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= by)
}

const STOPS: &str = r##"<stop stop-color="#f00"/><stop offset=".5" stop-color="#0f0"/><stop offset="1" stop-color="#00f" stop-opacity=".5"/>"##;

/// The colour of [`STOPS`] at `t`, over white.
fn wanted(t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let (rgb, a) = if t < 0.5 { ([1.0 - 2.0 * t, 2.0 * t, 0.0], 1.0) } else { ([0.0, 2.0 - 2.0 * t, 2.0 * t - 1.0], 1.5 - t) };
    rgb.map(|c| ((c * a + 1.0 - a) * 255.0f64).round() as u8)
}

fn is(f: &[u8], what: &str, t: impl Fn(f64, f64) -> Option<f64>) {
    for y in 0..H {
        for x in 0..W {
            let want = t(x as f64 + 0.5, y as f64 + 0.5).map_or([255; 3], &wanted);
            assert!(near(&at(f, x, y), &want, 1), "{what} at {x}, {y}: {:?}, not {want:?}", at(f, x, y));
        }
    }
}

#[test]
fn gradients_are_what_their_numbers_say() {
    let mut s = Studio::new("gradients");
    let inside = |x: f64, y: f64| (10.0..90.0).contains(&x) && (10.0..50.0).contains(&y);
    let mut on = |gradient: &str, what: &str, t: &dyn Fn(f64, f64) -> f64| {
        let f = s.drawn(&format!(r##"<rect x="10" y="10" width="80" height="40" fill="url(#g)"/><defs>{gradient}</defs>"##));
        is(&f, what, |x, y| inside(x, y).then(|| t(x, y)));
    };
    on(&format!(r##"<linearGradient id="g">{STOPS}</linearGradient>"##), "across the box", &|x, _| (x - 10.0) / 80.0);
    on(&format!(r##"<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="20" x2="60" y1="20" y2="20" gradientTransform="translate(5)">{STOPS}</linearGradient>"##), "in user units, moved", &|x, _| (x - 25.0) / 40.0);
    // In a box twice as wide as high, at right angles there is not at right angles here.
    on(&format!(r##"<linearGradient id="g" x2="1" y2="1">{STOPS}</linearGradient>"##), "from corner to corner", &|x, y| ((x - 10.0) / 80.0 + (y - 10.0) / 40.0) / 2.0);
    on(&format!(r##"<radialGradient id="g">{STOPS}</radialGradient>"##), "an ellipse", &|x, y| ((x - 50.0) / 40.0).hypot((y - 30.0) / 20.0));
    on(&format!(r##"<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="10" x2="30" spreadMethod="repeat">{STOPS}</linearGradient>"##), "again and again", &|x, _| ((x - 10.0) / 20.0).fract());
    on(&format!(r##"<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="10" x2="30" spreadMethod="reflect">{STOPS}</linearGradient>"##), "there and back", &|x, _| 1.0 - (((x - 10.0) / 20.0) % 2.0 - 1.0).abs());
    // Lit from the side: on the way from the focus to the edge.
    on(&format!(r##"<radialGradient id="g" gradientUnits="userSpaceOnUse" cx="50" cy="30" r="30" fx="35" fy="30">{STOPS}</radialGradient>"##), "with a focus", &|x, y| {
        let (dx, dy) = (x - 35.0, y - 30.0);
        // Where the ray from the focus meets the circle.
        let (a, b, c) = (dx * dx + dy * dy, -2.0 * dx * 15.0, 225.0 - 900.0);
        2.0 * a / (-b + (b * b - 4.0 * a * c).sqrt())
    });
}

#[test]
fn a_stroke_takes_a_gradient_and_a_shape_is_its_path() {
    let mut s = Studio::new("strokes");
    let g = format!(r##"<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="0" x2="100">{STOPS}</linearGradient>"##);
    let f = s.drawn(&format!(r##"{g}<line x1="10" x2="90" y1="30" y2="30" stroke="url(#g)" stroke-width="10"/>"##));
    is(&f, "a line", |x, y| ((10.0..90.0).contains(&x) && (25.0..35.0).contains(&y)).then_some(x / 100.0));
    // Of a level line there is no box to count in.
    let bare = s.drawn(r##"<path d="M0 0"/>"##);
    assert!(s.drawn(&format!(r##"<linearGradient id="g">{STOPS}</linearGradient><line x1="10" x2="90" y1="30" y2="30" stroke="url(#g)" stroke-width="10"/>"##)) == bare);
    let shape = s.drawn(r##"<rect x="10" y="10" width="60" height="30" rx="8" fill="#123456"/><circle cx="80" cy="30" r="12.5" stroke="#f00"/>"##);
    let path = s.drawn(r##"<path fill="#123456" d="M18 10H62A8 8 0 0 1 70 18V32A8 8 0 0 1 62 40H18A8 8 0 0 1 10 32V18A8 8 0 0 1 18 10Z"/><path stroke="#f00" d="M92.5 30A12.5 12.5 0 0 1 80 42.5A12.5 12.5 0 0 1 67.5 30A12.5 12.5 0 0 1 80 17.5A12.5 12.5 0 0 1 92.5 30Z"/>"##);
    assert!(shape == path && shape != bare);
}

/// Half a group is half of it as it is and half of what it covers, whatever overlaps in it.
#[test]
fn a_faded_group_of_a_drawing_is_one_picture() {
    let mut s = Studio::new("faded");
    let inner = format!(r##"<rect x="10" y="10" width="50" height="30" fill="#c00"/><circle cx="60" cy="30" r="20" fill="url(#g)" stroke="#00c" stroke-width="4"/><linearGradient id="g">{STOPS}</linearGradient>"##);
    let under = r##"<path d="M0 25H100V35H0Z" fill="#083"/>"##;
    let (full, without) = (s.drawn(&format!("{under}<g>{inner}</g>")), s.drawn(under));
    let half: Vec<u8> = full.iter().zip(&without).map(|(a, b)| ((*a as f64 + *b as f64) / 2.0).round() as u8).collect();
    let f = s.drawn(&format!(r##"{under}<g opacity=".5">{inner}</g>"##));
    assert!(near(&f, &half, 1));
    // One in the other, with something after both.
    let last = r##"<rect x="0" y="50" width="100" height="5" fill="#abcdef"/>"##;
    let twice = s.drawn(&format!(r##"{under}<g opacity=".5"><g opacity=".5">{inner}</g>{last}</g>"##));
    let quarter: Vec<u8> = full.iter().zip(&without).map(|(a, b)| (*a as f64 * 0.25 + *b as f64 * 0.75).round() as u8).collect();
    assert!(near(&twice[..50 * W * 3], &quarter[..50 * W * 3], 2));
    assert!(near(&at(&twice, 5, 52), &[0xd5, 0xe6, 0xf7], 1));
    // With a blur of the layer, which draws it on a canvas of its own first, nothing of this is lost.
    s.add(&format!(r##"{under}<g opacity=".5">{inner}</g>"##));
    s.edit(json!([{ "op": "add_effect", "layer": "logo", "effect": "blur", "radius": 0.01 }]));
    assert!(near(&s.frame(0), &f, 2));
}

#[test]
fn a_clip_path_leaves_what_is_inside() {
    let mut s = Studio::new("clips");
    let whole = s.drawn(r##"<rect width="100" height="60" fill="#c00"/>"##);
    let bare = s.drawn(r##"<path d="M0 0"/>"##);
    let mut cut = |clip: &str, inner: &str, inside: &dyn Fn(usize, usize) -> bool| {
        let f = s.drawn(&format!(r##"<clipPath id="c">{clip}</clipPath>{inner}"##));
        for y in 0..H {
            for x in 0..W {
                let want = if inside(x, y) { &whole } else { &bare };
                assert!(near(&at(&f, x, y), &at(want, x, y), 1), "{clip} at {x}, {y}: {:?}", at(&f, x, y));
            }
        }
    };
    let red = r##"<g clip-path="url(#c)"><path d="M0 0H50V60H0Z" fill="#c00"/><path d="M50 0H100V60H50Z" fill="#c00"/></g>"##;
    cut(r##"<rect x="20" y="10" width="50" height="30"/>"##, red, &|x, y| (20..70).contains(&x) && (10..40).contains(&y));
    cut(r##"<path clip-rule="evenodd" d="M20 10H70V40H20ZM30 20H60V30H30Z"/><rect x="80" width="10" height="60"/>"##, red, &|x, y| {
        ((20..70).contains(&x) && (10..40).contains(&y) && !((30..60).contains(&x) && (20..30).contains(&y))) || (80..90).contains(&x)
    });
    cut("", red, &|_, _| false);
    // A stroke is cut too.
    cut(r##"<rect x="20" width="30" height="60"/>"##, r##"<path d="M0 30H100" stroke="#c00" stroke-width="20" clip-path="url(#c)"/>"##, &|x, y| (20..50).contains(&x) && (20..40).contains(&y));
    // Round, it is as smooth as a circle that is drawn.
    let circle = s.drawn(r##"<circle cx="50" cy="30" r="22.3" fill="#c00"/>"##);
    assert!(near(&s.drawn(r##"<clipPath id="c"><circle cx="50" cy="30" r="22.3"/></clipPath><rect width="100" height="60" fill="#c00" clip-path="url(#c)"/>"##), &circle, 1));
}

/// Each path is one of its own still, whatever it is painted with.
#[test]
fn a_path_with_a_gradient_is_edited_drawn_by_length_and_moved() {
    let mut s = Studio::new("edits");
    let g = format!(r##"<linearGradient id="g">{STOPS}</linearGradient>"##);
    s.add(&format!(r##"{g}<rect id="bar" x="10" y="10" width="40" height="10" fill="url(#g)"/><path id="line" d="M10 40H90V41" fill="none" stroke="url(#g)" stroke-width="6"/>"##));
    let first = s.frame(0);
    let listed = s.call("layer_inspect", json!({ "layer": "logo" })).unwrap()["paths"].clone();
    assert_eq!((&listed[0]["fill"], &listed[1]["fill"], &listed[1]["stroke"]), (&json!("url(#g)"), &json!("none"), &json!("url(#g)")));
    // A new outline has the gradient in its own box; a colour takes its place, and null brings it back.
    s.edit(json!([{ "op": "update_path", "layer": "logo", "path": "bar", "d": "M10 10H90V20H10Z" }]));
    let wide = s.frame(0);
    assert!((10..90).all(|x| near(&at(&wide, x, 15), &wanted((x as f64 - 9.5) / 80.0), 1)));
    s.edit(json!([{ "op": "update_path", "layer": "logo", "path": "bar", "fill": "#102030", "d": null }]));
    assert_eq!(at(&s.frame(0), 30, 15), [0x10, 0x20, 0x30]);
    s.edit(json!([{ "op": "update_path", "layer": "logo", "path": "bar", "fill": null }]));
    assert!(s.frame(0) == first);
    s.edit(json!([{ "op": "update_path", "layer": "logo", "path": "bar", "opacity": 0.5 }]));
    assert!(near(&at(&s.frame(0), 10, 15), &[255, 129, 128], 4));
    s.undo();
    // Drawn by length, the colours stay where they are on the whole line.
    s.edit(json!([{ "op": "set_motion", "layer": "logo", "motion": { "trim": { "base": 0.5 } } }]));
    let half = s.frame(5);
    assert!((10..50).all(|x| near(&at(&half, x, 40), &at(&first, x, 40), 1)) && at(&half, 60, 40) == [255; 3]);
    s.undo();
    // Moved by whole pixels it is the same picture elsewhere, and turned it turns.
    s.edit(json!([{ "op": "set_keyframes", "layer": "logo", "property": "position", "keys": [{ "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 1, "value": { "x": 10, "y": 7 } }] }]));
    let moved = s.frame(10);
    assert!((0..H - 7).all(|y| (0..W - 10).all(|x| near(&at(&moved, x + 10, y + 7), &at(&first, x, y), 1))));
    s.edit(json!([{ "op": "set_keyframes", "layer": "logo", "property": "position", "keys": [] }, { "op": "set_keyframes", "layer": "logo", "property": "rotation", "keys": [{ "at": 0, "value": 180 }] }]));
    let turned = s.frame(0);
    assert!((0..H).all(|y| (0..W).all(|x| near(&at(&turned, W - 1 - x, H - 1 - y), &at(&first, x, y), 2))));
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn preview_picture_and_export_show_the_same_logo() {
    let mut s = Studio::new("same");
    let svg = s.import(&format!(
        r##"<style>.a{{fill:url(#g)}}</style><defs><linearGradient id="g">{STOPS}</linearGradient><radialGradient id="r" href="#g"/><clipPath id="c"><path d="M50 2L98 58H2Z"/></clipPath><rect id="b" width="30" height="20" rx="5"/></defs>
        <g clip-path="url(#c)" opacity=".8"><rect class="a" width="100" height="60"/><circle cx="50" cy="40" r="18" fill="url(#r)"/><use href="#b" x="35" y="5" transform="rotate(10)" fill="navy"/></g>"##
    ));
    s.edit(json!([
        { "op": "add_vector", "id": "logo", "svg": svg, "x": 10, "y": 5, "scale": 0.7, "start": 0, "duration": 3 },
        { "op": "set_keyframes", "layer": "logo", "property": "scale", "keys": [{ "at": 0, "value": 0.5 }, { "at": 1, "value": { "x": 1.5, "y": 1 } }] },
        { "op": "set_keyframes", "layer": "logo", "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 40 }] },
        { "op": "set_shutter", "layer": "logo", "shutter": 180 },
        { "op": "add_effect", "layer": "logo", "effect": "glow" },
        { "op": "add_vector", "id": "plain", "svg": svg, "x": 40, "y": 10, "scale": 0.5, "start": 0, "duration": 3, "group": "two" },
        { "op": "set_group", "group": "two", "keyframes": [{ "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }] }] }
    ]));
    let stills: Vec<Vec<u8>> = (0..12).map(|k| s.frame(k)).collect();
    s.call("render_range", json!({ "output": "all.mkv", "clean": true })).unwrap();
    let all = ffmpeg(&s.root, &["-i", "all.mkv", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    let mut ws = Workspace::without_cache(&s.root).unwrap();
    let film = ws.live_film(P, None).unwrap();
    for (k, still) in stills.iter().enumerate() {
        assert!(all[k * still.len()..][..still.len()] == still[..], "frame {k} of the export");
        let live = ws.live_frame(&film, k as i64, (W as u32, H as u32)).unwrap();
        assert!(live.chunks(4).flat_map(|p| &p[..3]).eq(still), "frame {k} of the live preview");
    }
    assert!(s.call("render_verify", json!({})).unwrap()["identical"] == true);
}

/// As a mask a drawing hides by how see-through it is, a gradient and a faded group too.
#[test]
fn a_logo_masks_by_how_opaque_it_is() {
    let mut s = Studio::new("mask");
    ffmpeg(&s.root, &["-f", "lavfi", "-i", "color=white:s=100x60:r=10:d=3,format=gbrp", "-c:v", "ffv1", "-pix_fmt", "bgr0", "white.mkv"]);
    let film = s.call("media_import", json!({ "path": "white.mkv" })).unwrap()["hash"].clone();
    let svg = s.import(r##"<linearGradient id="g"><stop stop-opacity="0"/><stop offset="1"/></linearGradient><rect width="100" height="30" fill="url(#g)"/><g opacity=".5"><rect y="40" width="60" height="20"/><rect x="40" y="40" width="60" height="20"/></g>"##);
    s.edit(json!([
        { "op": "remove_layer", "id": "paper" },
        { "op": "add_clip", "id": "v", "media": film, "stream": "video", "track": 0, "start": 0, "duration": 3 },
        { "op": "set_mask", "clip": "v", "mask": { "svg": svg } }
    ]));
    let f = s.frame(5);
    for x in 0..W {
        let want = ((x as f64 + 0.5) / 100.0 * 255.0).round() as u8;
        assert!(near(&at(&f, x, 10), &[want; 3], 2), "{x}: {:?}, not {want}", at(&f, x, 10));
        assert!(near(&at(&f, x, 50), &[128; 3], 1) && at(&f, x, 35) == [0; 3]);
    }
}

/// A film of contract 0.52.0 with a drawing that says things the engine then passed over: a colour nothing uses, a
/// namespace with https, `!important`. With pictures of it from then.
#[test]
fn a_drawing_from_before_looks_the_same() {
    let mut s = Studio::new("before");
    let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/old-svg");
    std::fs::copy(from.join("made-by-0.52.0.toma"), s.root.join("old.toma")).unwrap();
    s.ws.project_replay("old.toma").unwrap();
    for k in [5, 10, 15] {
        let was = tomada::image::decode_png(&std::fs::read(from.join(format!("frame-{k}.png"))).unwrap()).unwrap();
        let was: Vec<u8> = was.data.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let now = s.ws.render_frame_pixels_clean("old.toma", None, k).unwrap().1;
        println!("frame {k}: {} values differ", now.iter().zip(&was).filter(|(a, b)| a != b).count());
        // Another graphics driver may round otherwise.
        assert!(near(&now, &was, 1), "frame {k}");
    }
}

/// A drawing cut by a clip path is cut once and carried along: turned, grown and drawn by length it is what the
/// clip path itself leaves of it there.
#[test]
fn a_cut_drawing_moves_whole() {
    let mut s = Studio::new("carried");
    let ring = "M50 5A25 25 0 0 1 50 55A25 25 0 0 1 50 5ZM50 20A10 10 0 0 0 50 40A10 10 0 0 0 50 20Z";
    // The same picture without a clip path: the ring itself, and the inside of a level stroke.
    let cut = format!(r##"<clipPath id="c"><path d="{ring}"/></clipPath><g clip-path="url(#c)"><rect width="100" height="60" fill="#c00"/></g><clipPath id="d"><rect x="20" y="28" width="60" height="4"/></clipPath><path id="l" d="M10 30H90" stroke="#00c" stroke-width="12" clip-path="url(#d)"/>"##);
    let plain = format!(r##"<path d="{ring}" fill="#c00"/><path id="l" d="M20 28H80V32H20Z" fill="#00c"/>"##);
    let mut of = |inner: &str| {
        s.add(inner);
        s.edit(json!([{ "op": "set_keyframes", "layer": "logo", "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 90 }] },
            { "op": "set_keyframes", "layer": "logo", "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": 1, "value": { "x": 2.7, "y": 1.3 } }] }]));
        let out: Vec<Vec<u8>> = [0, 3, 6, 9, 10, 4].iter().map(|k| s.frame(*k)).collect();
        s.undo();
        s.undo();
        out
    };
    let (a, b) = (of(&cut), of(&plain));
    for (i, (a, b)) in a.iter().zip(&b).enumerate() {
        let off = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(off <= 6, "{i}: {off}");
    }
    // Half of the stroke, by its own length and not by what is left of it.
    let svg = s.import(&cut);
    s.edit(json!([{ "op": "add_vector", "id": "half", "svg": svg, "x": 0, "y": 0, "start": 0, "duration": 3 }, { "op": "set_motion", "layer": "half", "motion": { "trim": { "base": 0.5 } } }]));
    let f = s.frame(5);
    assert!(at(&f, 30, 30) == [0, 0, 204] && at(&f, 49, 30) == [0, 0, 204] && at(&f, 51, 30) != [0, 0, 204]);
}

/// Where a review found other pictures than a browser's. Each box is that of the colour in Chromium's picture of the same file.
#[test]
fn boxes_are_where_a_browser_has_them() {
    let mut s = Studio::new("boxes");
    for (inner, [x0, y0, x1, y1]) in [
        // A symbol is cut to the room its <use> has, or it has itself, from where both say.
        (r##"<symbol id="s"><rect x="-20" y="-20" width="80" height="80" fill="#c00"/></symbol><use href="#s" x="20" y="10" width="50" height="30"/>"##, [20, 10, 70, 40]),
        (r##"<symbol id="s" x="20" y="10" width="30" height="30"><rect x="-10" y="-10" width="80" height="80" fill="#c00"/></symbol><use href="#s" x="10" y="10"/>"##, [30, 20, 60, 50]),
        (r##"<symbol id="s" style="width:30px;overflow:auto"><rect width="80" height="80" fill="#c00"/></symbol><use href="#s" height="20"/>"##, [0, 0, 80, 20]),
        (r##"<symbol id="s" overflow="visible"><rect width="30" height="20" fill="#c00"/></symbol><use href="#s" x="40" y="30" width="5" height="5"/>"##, [40, 30, 70, 50]),
        // The clip path of a <use> goes with it.
        (r##"<clipPath id="c"><rect width="30" height="20"/></clipPath><defs><rect id="r" width="60" height="60" fill="#c00"/></defs><use href="#r" x="25" y="35" clip-path="url(#c)"/>"##, [25, 35, 55, 55]),
        // One counted in the box is moved in the units of what it cuts: 10 and 5, then half of 80 by 40.
        (r##"<clipPath id="c" clipPathUnits="objectBoundingBox" transform="translate(10 5)"><rect width=".5" height=".5"/></clipPath><rect x="10" y="10" width="80" height="40" fill="#c00" clip-path="url(#c)"/>"##, [20, 15, 60, 35]),
        (r##"<g fill="#c00"><rect x="10" y="10" width="20" height="20" fill="blue" style="fill:inherit"/></g>"##, [10, 10, 30, 30]),
        (r##"<g color="#c00"><linearGradient id="g"><stop stop-color="currentColor"/><stop offset="1" stop-color="currentColor"/></linearGradient></g><rect color="blue" x="10" y="10" width="20" height="20" fill="url(#g)"/>"##, [10, 10, 30, 30]),
        // A mask of one white shape, as Sketch writes it, and by alpha with an area of its own, as Figma does.
        (r##"<defs><rect id="p" x="20" y="10" width="50" height="30"/></defs><mask id="m" fill="white"><use href="#p"/></mask><g mask="url(#m)"><rect width="100" height="60" fill="#c00"/></g>"##, [20, 10, 70, 40]),
        (r##"<mask id="m" style="mask-type:alpha" maskUnits="userSpaceOnUse" x="30" y="0" width="30" height="35"><rect x="20" y="10" width="50" height="30" fill="#D9D9D9"/></mask><g mask="url(#m)"><rect width="100" height="60" fill="#c00"/></g>"##, [30, 10, 60, 35]),
        // It shows a tenth more than the box of what it is on, which strokes are not in: here 20 to 60 across and 20 to 30 down.
        (r##"<mask id="m" fill="white"><rect width="100" height="60"/></mask><g mask="url(#m)" stroke="#c00" stroke-width="20" fill="#c00"><rect x="20" y="20" width="10" height="10"/><rect x="25" y="20" width="35" height="10"/></g>"##, [16, 19, 64, 31]),
        (r##"<mask id="m" fill="white" x="0" y="0" width=".5" height="1"><rect width="100" height="60"/></mask><rect x="20" y="20" width="40" height="10" stroke="#c00" stroke-width="20" fill="#c00" mask="url(#m)"/>"##, [20, 20, 40, 30]),
        (r##"<mask id="m" fill="white" maskContentUnits="objectBoundingBox"><rect x=".25" width=".5" height="1"/></mask><rect x="20" y="20" width="40" height="10" fill="#c00" mask="url(#m)"/>"##, [30, 20, 50, 30]),
    ] {
        let f = s.drawn(inner);
        for y in 0..H {
            for x in 0..W {
                let want = if (x0..x1).contains(&x) && (y0..y1).contains(&y) { [0xcc, 0, 0] } else { [255; 3] };
                assert!(near(&at(&f, x, y), &want, 1), "{inner} at {x}, {y}: {:?}", at(&f, x, y));
            }
        }
    }
    // Affinity says the rule of its clip paths once, on the whole file.
    let ring = r##"<g style="fill-rule:evenodd;clip-rule:evenodd"><clipPath id="c"><path d="M10 10H90V50H10ZM30 20H70V40H30Z"/></clipPath><rect width="100" height="60" fill="#c00" clip-path="url(#c)"/></g>"##;
    let f = s.drawn(ring);
    assert_eq!((at(&f, 20, 30), at(&f, 50, 30), at(&f, 5, 30)), ([0xcc, 0, 0], [255; 3], [255; 3]));
    // A new outline has a new box, and the clip path counts in that.
    s.add(r##"<clipPath id="c" clipPathUnits="objectBoundingBox"><rect width=".5" height="1"/></clipPath><path id="p" d="M0 0H40V20H0Z" fill="#c00" clip-path="url(#c)"/>"##);
    s.edit(json!([{ "op": "update_path", "layer": "logo", "path": "p", "d": "M20 0H100V20H20Z" }]));
    let f = s.frame(0);
    assert_eq!((at(&f, 19, 10), at(&f, 20, 10), at(&f, 59, 10), at(&f, 60, 10)), ([255; 3], [0xcc, 0, 0], [0xcc, 0, 0], [255; 3]));
    // Hundreds of small paths in one round clip path, larger than in the file.
    let many: String = (0..900).map(|i| format!("<path d=\"M{} {}c2 -3 5 -3 6 0c3 2 3 5 0 6c-2 3 -5 3 -6 0c-3 -2 -3 -5 0 -6z\"/>", i % 45 * 2, i / 45 * 3)).collect();
    let svg = s.import(&format!(r##"<clipPath id="c"><circle cx="50" cy="30" r="28"/></clipPath><g clip-path="url(#c)">{many}</g>"##));
    s.edit(json!([{ "op": "add_vector", "id": "many", "svg": svg, "x": 0, "y": 0, "scale": 2.1, "start": 0, "duration": 3 }]));
}
