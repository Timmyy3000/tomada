//! `set_shutter`: what its keys move is blurred along its way, and nothing
//! else is touched. Needs ffmpeg and a graphics adapter.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};
use tomada::{AssetKind, CacheConfig, Request, Time, Workspace};

const P: &str = "film.toma";
const W: usize = 320;
const H: usize = 180;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg(root: &Path, args: &[&str]) -> Vec<u8> {
    let done = Command::new("ffmpeg").current_dir(root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).output().expect("run ffmpeg");
    assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
    done.stdout
}

struct Studio {
    ws: Workspace,
    root: Root,
    head: i64,
}

impl Studio {
    /// Two seconds of blue, over it `car`, a white picture 40 wide and 20 high that crosses 240 pixels in
    /// the first second and then stands, and `box`, a red drawing that does the same lower down.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-shutter-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        ffmpeg(&root.0, &["-f", "lavfi", "-i", "color=0x000040:s=320x180:r=30:d=2,format=gbrp", "-c:v", "ffv1", "-pix_fmt", "bgr0", "blue.mkv"]);
        ffmpeg(&root.0, &["-f", "lavfi", "-i", "color=white:s=320x160", "-frames:v", "1", "white.png"]);
        std::fs::write(root.0.join("box.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 20"><path d="M0 0H40V20H0Z" fill="#ff0000"/></svg>"##).unwrap();
        let mut ws = Workspace::with_cache(&root.0, CacheConfig { dir: Some(root.0.join("cache")), ..Default::default() }).unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
        let (blue, white) = (ws.media_import(P, "blue.mkv").unwrap().hash, ws.media_import(P, "white.png").unwrap().hash);
        let svg = ws.asset_import(P, "box.svg", AssetKind::Svg).unwrap().hash;
        let mut s = Studio { ws, root, head: 0 };
        let across = |y: i32| json!([{ "at": 0, "value": { "x": -120, "y": y } }, { "at": 1, "value": { "x": 120, "y": y }, "ease": "linear" }]);
        s.edit(json!([
            { "op": "add_clip", "id": "blue", "media": blue, "stream": "video", "track": 0, "start": 0, "duration": 2 },
            { "op": "add_clip", "id": "car", "media": white, "stream": "video", "track": 1, "start": 0, "duration": 2 },
            { "op": "set_transform", "clip": "car", "scale": 0.125 },
            { "op": "set_keyframes", "clip": "car", "property": "position", "keys": across(-40) },
            { "op": "add_vector", "id": "box", "svg": svg, "x": 20, "y": 120 },
            { "op": "set_keyframes", "layer": "box", "property": "position", "keys": [{ "at": 0, "value": { "x": 20, "y": 120 } }, { "at": 1, "value": { "x": 260, "y": 120 }, "ease": "linear" }] }
        ]));
        s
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
        let done = self.try_edit(ops.clone()).unwrap_or_else(|e| panic!("{ops}: {e}"));
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn refused(&mut self, op: Value, needle: &str) {
        let e = self.try_edit(json!([op])).expect_err("refused");
        assert!(e.message.contains(needle), "{op}: {}", e.message);
    }

    fn undo(&mut self) {
        self.head = self.call("edit_undo", json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    /// A frame drawn anew, which is also the one the cache gives.
    fn frame(&mut self, k: i64) -> Vec<u8> {
        let clean = self.ws.render_frame_pixels_clean(P, None, k).unwrap().1;
        assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        clean
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, None).unwrap().state_hash
    }
}

/// Of a row the green (the white picture) or the red (either), pixel by pixel.
fn row(rgb: &[u8], y: usize, channel: usize) -> Vec<u8> {
    (0..W).map(|x| rgb[(y * W + x) * 3 + channel]).collect()
}

/// How many pixels are partly there, how much is there altogether, and where its middle is.
fn spread(row: &[u8]) -> (usize, f64, f64) {
    let part = row.iter().filter(|v| (6..250).contains(*v)).count();
    let all: f64 = row.iter().map(|v| f64::from(*v) / 255.0).sum();
    let middle = row.iter().enumerate().map(|(x, v)| (x as f64 + 0.5) * f64::from(*v) / 255.0).sum::<f64>() / all;
    (part, all, middle)
}

#[test]
fn what_moves_is_blurred_along_its_way_and_stays_in_its_place() {
    let mut s = Studio::new("way");
    let (sharp, still) = (s.frame(15), s.frame(45));
    // 8 pixels a frame: at 180 degrees 4 of them, half of it on each side.
    for (shutter, long) in [(180, 4), (360, 8)] {
        s.edit(json!([{ "op": "set_shutter", "clip": "car", "shutter": shutter }, { "op": "set_shutter", "id": "box", "shutter": shutter }]));
        let blurred = s.frame(15);
        for (y, channel, what) in [(50, 1, "a picture"), (130, 0, "a drawing")] {
            let (was, now) = (spread(&row(&sharp, y, channel)), spread(&row(&blurred, y, channel)));
            assert!(was.0 <= 2 && now.0.abs_diff(2 * long) <= 3, "{what} at {shutter}: {was:?} and {now:?}");
            assert!((was.1 - now.1).abs() < 0.3 && (was.2 - now.2).abs() < 0.1, "{what} at {shutter}: {was:?} and {now:?}");
        }
        // Nothing up or down, and where it stands it is as it was, to the bit.
        assert_eq!(row(&blurred, 39, 1), row(&sharp, 39, 1));
        assert!(s.frame(45) == still);
    }
    // Where the shutter is open over the end of the way it is the mean of both.
    assert!(s.frame(30) != s.frame(45) || s.frame(29) != still);
    // Off again it is the film it was.
    s.edit(json!([{ "op": "set_shutter", "clip": "car", "shutter": 0 }, { "op": "set_shutter", "layer": "box", "shutter": 0 }]));
    assert!(s.frame(15) == sharp);
}

/// A cut made with keys: it stands, or drifts, and in the next frame it is somewhere else.
#[test]
fn a_thing_that_jumps_leaves_no_streak() {
    let mut s = Studio::new("jump");
    let keys = |y: i32, middle: i32| json!([{ "at": 0, "value": { "x": middle - 100, "y": y } }, { "at": "10/30", "value": { "x": middle - 100, "y": y } }, { "at": "11/30", "value": { "x": middle + 90, "y": y } }, { "at": 1, "value": { "x": middle + 90, "y": y } }]);
    s.edit(json!([{ "op": "set_keyframes", "clip": "car", "property": "position", "keys": keys(-40, 0) }, { "op": "set_keyframes", "layer": "box", "property": "position", "keys": keys(120, 140) }]));
    let sharp: Vec<Vec<u8>> = (9..13).map(|k| s.frame(k)).collect();
    assert!(sharp[1] != sharp[2]);
    s.edit(json!([{ "op": "set_shutter", "clip": "car", "shutter": 360 }, { "op": "set_shutter", "layer": "box", "shutter": 360 }]));
    for (k, sharp) in (9..13).zip(&sharp) {
        assert!(s.frame(k) == *sharp, "frame {k}");
    }
    // What else moves it still blurs it on either side.
    s.edit(json!([{ "op": "set_keyframes", "clip": "car", "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 720 }] }]));
    let turning = s.frame(11);
    let (there, left) = (row(&turning, 50, 1), row(&sharp[0], 50, 1));
    assert!(turning != sharp[2] && left[60] > 250 && there[..150].iter().all(|v| *v == 0), "{there:?}");
}

#[test]
fn turning_growing_and_fast_things_blur_with_masks_effects_and_fades() {
    let mut s = Studio::new("ways");
    s.edit(json!([{ "op": "set_keyframes", "clip": "car", "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 720 }] },
        { "op": "set_keyframes", "clip": "car", "property": "scale", "keys": [{ "at": 0, "value": 0.125 }, { "at": 1, "value": 0.5 }] },
        { "op": "set_keyframes", "layer": "box", "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 360 }] }]));
    let sharp = s.frame(15);
    s.edit(json!([{ "op": "set_shutter", "clip": "car", "shutter": 180 }, { "op": "set_shutter", "layer": "box", "shutter": 180 }]));
    let mut last = s.frame(15);
    assert!(last != sharp);
    // Each of these is another way the picture and the layer are drawn, and each still blurs.
    for op in [
        json!({ "op": "add_effect", "clip": "car", "effect": "blur", "radius": 4 }),
        json!({ "op": "set_mask", "clip": "car", "mask": { "path": "M100 40H220V130H100Z", "feather": 3 } }),
        json!({ "op": "add_effect", "layer": "box", "effect": "blur", "radius": 4 }),
        json!({ "op": "set_keyframes", "layer": "box", "property": "opacity", "keys": [{ "at": 0, "value": 0.2 }, { "at": 1, "value": 1 }] }),
    ] {
        s.edit(json!([op]));
        let now = s.frame(15);
        assert!(now != last, "{op}");
        last = now;
    }
    assert!(s.ws.render_verify(P, Some(s.head), None, None).unwrap().identical);
}

#[test]
fn a_clip_that_fills_the_picture_shows_what_is_behind_it_while_it_moves() {
    let mut s = Studio::new("fills");
    // Large enough to fill the canvas, it is at its place, unmoved, only at frame 15.
    s.edit(json!([{ "op": "set_transform", "clip": "car", "scale": 1, "framing": "stretch" }]));
    let edge = |rgb: &[u8]| rgb[(90 * W + 1) * 3 + 1];
    let filled = s.frame(15);
    s.edit(json!([{ "op": "set_keyframes", "clip": "car", "property": "position", "keys": [{ "at": 0, "value": { "x": -120, "y": 0 } }, { "at": 1, "value": { "x": 120, "y": 0 } }] }]));
    assert_eq!(edge(&s.frame(15)), 255);
    s.edit(json!([{ "op": "set_shutter", "clip": "car", "shutter": 360 }]));
    let green = edge(&s.frame(15));
    assert!((100..200).contains(&green), "{green}");
    assert!(filled.len() == W * H * 3);
}

#[test]
fn live_and_export_are_the_same_frames() {
    let mut s = Studio::new("live");
    s.edit(json!([{ "op": "set_shutter", "clip": "car", "shutter": 180 }, { "op": "set_shutter", "layer": "box", "shutter": 180 }]));
    s.ws.render_range_clean(P, "c.mkv", None, None, None, false, true).unwrap();
    let film = ffmpeg(&s.root.0, &["-i", "c.mkv", "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    // A live preview keeps no frames.
    let mut ws = Workspace::without_cache(&s.root.0).unwrap();
    ws.watch_live();
    let live = ws.live_film(P, None).unwrap();
    for k in [0, 7, 15, 29, 30, 31] {
        let exported = &film[k as usize * W * H * 3..][..W * H * 3];
        assert!(s.frame(k) == exported, "frame {k}");
        let shown = ws.live_frame(&live, k, (W as u32, H as u32)).unwrap();
        assert!(shown.chunks_exact(4).zip(exported.chunks_exact(3)).all(|(a, b)| a[..3] == *b), "frame {k} live");
    }
    ws.live_rest();
}

#[test]
fn a_group_blurs_the_layers_in_it() {
    let mut s = Studio::new("group");
    s.edit(json!([{ "op": "set_keyframes", "layer": "box", "property": "position", "keys": [] }, { "op": "set_layer", "layer": "box", "group": "logo" },
        { "op": "set_group", "group": "logo", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 1, "value": { "x": 240, "y": 0 } }] }] }]));
    let sharp = s.frame(15);
    s.edit(json!([{ "op": "set_shutter", "group": "logo", "shutter": 180 }]));
    let blurred = s.frame(15);
    let (was, now) = (spread(&row(&sharp, 130, 0)), spread(&row(&blurred, 130, 0)));
    assert!(was.0 <= 2 && now.0.abs_diff(8) <= 3 && (was.2 - now.2).abs() < 0.1, "{was:?} and {now:?}");
    // A setting of its own is for keys of its own: the group blurs as it did.
    s.edit(json!([{ "op": "set_shutter", "layer": "box", "shutter": 1 }]));
    assert!(near(&s.frame(15), &blurred, 1));
    s.undo();
    s.undo();
    assert!(s.frame(15) == sharp);
    s.edit(json!([{ "op": "set_shutter", "group": "logo", "shutter": 180 }, { "op": "set_group", "group": "logo", "locked": true }]));
    s.refused(json!({ "op": "set_shutter", "group": "logo", "shutter": 90 }), "locked");
    s.undo();
    // Taken apart, the layers would lose the blur without a word: it has to be cleared first.
    s.edit(json!([{ "op": "set_group", "group": "logo", "keyframes": [{ "property": "position", "keys": [] }] }, { "op": "set_shutter", "group": "logo", "shutter": 180 }]));
    s.refused(json!({ "op": "rename_group", "group": "logo", "to": null }), "a shutter of its own");
    s.edit(json!([{ "op": "set_shutter", "group": "logo", "shutter": 0 }, { "op": "rename_group", "group": "logo", "to": null }]));
}

fn near(a: &[u8], b: &[u8], by: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= by)
}

/// A group of clips, one larger than the canvas and one half outside it, and drawings over them, moved by its keys.
fn part(s: &mut Studio) {
    let white = s.ws.media_import(P, "white.png").unwrap().hash;
    s.edit(json!([
        { "op": "set_keyframes", "clip": "car", "property": "position", "keys": [] },
        { "op": "set_transform", "clip": "car", "scale": 0.4, "x": -20 },
        { "op": "add_clip", "id": "wide", "media": white, "stream": "video", "track": 2, "start": 0, "duration": 2 },
        { "op": "set_transform", "clip": "wide", "scale": 0.3, "x": 150, "y": 60, "rotation": 20, "opacity": 0.7 },
        { "op": "set_keyframes", "layer": "box", "property": "position", "keys": [] },
        { "op": "set_layer", "layer": "box", "group": "part" },
        { "op": "add_vector", "id": "over", "path": "M0 0H60V40H0Z", "fill": "#00ff00", "x": 30, "y": 100, "group": "part/in" },
        { "op": "add_vector", "id": "out", "path": "M0 0H90V30H0Z", "fill": "#ff00ff", "x": -70, "y": 20, "group": "part" },
        { "op": "group_range", "group": "part", "clips": ["car", "wide"] }
    ]));
}

/// The keys of a group at `at` frames, held there.
fn held(at: f64) -> Value {
    json!([
        { "property": "position", "keys": [{ "at": 0, "value": { "x": at * 6.0 - 90.0, "y": 0 } }] },
        { "property": "scale", "keys": [{ "at": 0, "value": 1.0 + at / 60.0 }] },
        { "property": "rotation", "keys": [{ "at": 0, "value": at * 2.0 }] }
    ])
}

/// What it must be is the mean of the sharp frames at the moments between.
#[test]
fn a_group_blurs_as_one_picture_with_its_clips() {
    let mut s = Studio::new("one");
    part(&mut s);
    let keys = |fade: Option<f64>, moves: Value| {
        let mut keys = moves.as_array().unwrap().clone();
        keys.extend(fade.map(|f| json!({ "property": "opacity", "keys": [{ "at": 0, "value": f }] })));
        json!([{ "op": "set_group", "group": "part", "keyframes": keys }])
    };
    let line = |property: &str, from: Value, to: Value| json!({ "property": property, "keys": [{ "at": 0, "value": from }, { "at": 1, "value": to, "ease": "linear" }] });
    let moving = json!([line("position", json!({ "x": -90, "y": 0 }), json!({ "x": 90, "y": 0 })), line("scale", json!(1), json!(1.5)), line("rotation", json!(0), json!(60))]);
    for fade in [None, Some(0.5)] {
        let mut mean = vec![0.0f64; W * H * 3];
        // Open for all of the frame: from half a frame before it to half a frame after.
        const N: i32 = 24;
        for i in 0..N {
            s.edit(keys(fade, held(15.0 + (f64::from(2 * i + 1 - N)) / f64::from(2 * N))));
            s.frame(15).iter().zip(&mut mean).for_each(|(v, m)| *m += f64::from(*v) / f64::from(N));
        }
        s.edit(keys(fade, moving.clone()));
        let sharp = s.frame(15);
        s.edit(json!([{ "op": "set_shutter", "group": "part", "shutter": 360 }]));
        let blurred = s.frame(15);
        let off = |f: &[u8]| f.iter().zip(&mean).map(|(a, b)| (f64::from(*a) - b).abs()).fold((0.0f64, 0.0f64), |(most, all), v| (most.max(v), all + v / mean.len() as f64));
        // The picture of the group is read between its pixels once more, which softens an edge by less than one.
        assert!(off(&blurred).0 <= 30.0 && off(&blurred).1 < 0.25 && off(&sharp).0 > 60.0 && off(&sharp).1 > 8.0 * off(&blurred).1, "{fade:?}: {:?} and {:?}", off(&blurred), off(&sharp));
        // It stands from 1 s on, and is drawn there as without.
        let still = s.frame(45);
        s.edit(json!([{ "op": "set_shutter", "group": "part", "shutter": 0 }]));
        assert!(s.frame(45) == still && s.frame(15) == sharp);
    }
}

#[test]
fn what_lies_in_a_group_that_blurs_is_drawn_the_same_everywhere() {
    let mut s = Studio::new("nested");
    part(&mut s);
    let slide = |to: i64| json!([{ "property": "position", "keys": [{ "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 1, "value": { "x": to, "y": 20 } }] }]);
    // A group in it that moves and has an effect, a clip with a way of its own and a photo that comes in over another, a
    // caption that fades with it, and a drawing of nobody between its things.
    s.edit(json!([
        { "op": "add_effect", "group": "part/in", "effect": "glow" },
        { "op": "set_group", "group": "part/in", "keyframes": slide(-90) },
        { "op": "set_keyframes", "clip": "car", "property": "position", "keys": [{ "at": 0, "value": { "x": -120, "y": 0 } }, { "at": 1, "value": { "x": 60, "y": 0 } }] },
        { "op": "set_shutter", "clip": "car", "shutter": 90 },
        { "op": "set_mask", "clip": "wide", "mask": { "path": "M60 20H280V160H60Z", "feather": 4 } },
        { "op": "add_vector", "id": "nobody", "path": "M0 0H30V180H0Z", "fill": "#ffff00", "x": 200, "y": 0, "below_track": 2 },
        { "op": "add_cue", "id": "c", "start": 0, "end": 1, "text": "Hello" },
        { "op": "group_range", "group": "part", "cues": ["c"] },
        { "op": "set_group", "group": "part", "keyframes": slide(150) }
    ]));
    let sharp = s.frame(15);
    s.edit(json!([{ "op": "set_shutter", "group": "part", "shutter": 180 }]));
    assert!(s.frame(15) != sharp);
    let one = s.head;
    let white = s.ws.media_import(P, "white.png").unwrap().hash;
    // Without what lies in between it can fade and have effects as well.
    s.edit(json!([{ "op": "remove_layer", "id": "nobody" }, { "op": "add_effect", "group": "part", "effect": "blur", "radius": 3 },
        { "op": "set_group", "group": "part", "keyframes": [{ "property": "opacity", "keys": [{ "at": 0, "value": 0.2 }, { "at": 1, "value": 1 }] }] },
        { "op": "add_clip", "id": "late", "media": white, "stream": "video", "track": 1, "start": 2, "duration": 1 },
        { "op": "add_transition", "id": "mix", "transition": "dissolve", "from": "car", "to": "late", "before": "1/2", "after": "1/2" }, { "op": "group_range", "group": "part", "clips": ["late"] }]));
    for (n, revision) in [one, s.head].into_iter().enumerate() {
        let out = format!("{n}.mkv");
        s.ws.render_range_clean(P, &out, Some(revision), None, None, false, true).unwrap();
        let film = ffmpeg(&s.root.0, &["-i", &out, "-map", "0:v:0", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
        let mut ws = Workspace::without_cache(&s.root.0).unwrap();
        ws.watch_live();
        let live = ws.live_film(P, Some(revision)).unwrap();
        for k in [0, 7, 15, 29, 31, 52] {
            let exported = &film[k as usize * W * H * 3..][..W * H * 3];
            assert!(s.ws.render_frame_pixels(P, Some(revision), k).unwrap().1 == exported, "{n}: frame {k}");
            let shown = ws.live_frame(&live, k, (W as u32, H as u32)).unwrap();
            assert!(shown.chunks_exact(4).zip(exported.chunks_exact(3)).all(|(a, b)| a[..3] == *b), "{n}: frame {k} live");
        }
        ws.live_rest();
    }
    assert!(s.ws.render_verify(P, None, None, None).unwrap().identical);
}

#[test]
fn a_clip_with_a_shutter_blurs_along_the_way_of_its_group() {
    let mut s = Studio::new("carried");
    s.edit(json!([{ "op": "set_shutter", "clip": "car", "shutter": 180 }]));
    let own = s.frame(15);
    s.edit(json!([{ "op": "set_keyframes", "clip": "car", "property": "position", "keys": [] }, { "op": "set_transform", "clip": "car", "scale": 0.125, "x": 0, "y": -40 }, { "op": "group_range", "group": "part", "clips": ["car"] },
        { "op": "set_group", "group": "part", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": -120, "y": 0 } }, { "at": 1, "value": { "x": 120, "y": 0 }, "ease": "linear" }] }] }]));
    assert!(near(&s.frame(15), &own, 1));
    // And a jump of the group stays one, whoever has the shutter.
    let jump = json!([{ "property": "position", "keys": [{ "at": 0, "value": { "x": -100, "y": 0 } }, { "at": "10/30", "value": { "x": -100, "y": 0 } }, { "at": "11/30", "value": { "x": 90, "y": 0 } }] }]);
    s.edit(json!([{ "op": "set_group", "group": "part", "keyframes": jump }, { "op": "set_shutter", "clip": "car", "shutter": 0 }, { "op": "set_layer", "layer": "box", "group": "part" }]));
    let sharp = [s.frame(10), s.frame(11)];
    s.edit(json!([{ "op": "set_shutter", "group": "part", "shutter": 360 }, { "op": "set_keyframes", "layer": "box", "property": "position", "keys": [] }]));
    s.edit(json!([{ "op": "set_shutter", "group": "part", "shutter": 0 }]));
    let without = [s.frame(10), s.frame(11)];
    s.undo();
    assert!([s.frame(10), s.frame(11)] == without && sharp[0] != sharp[1]);
}

/// A key of a group that is held, or jumped to, moves nothing on the way: whoever has the shutter, no frame beside it blurs.
#[test]
fn a_held_key_of_a_group_is_a_cut() {
    let mut s = Studio::new("held");
    part(&mut s);
    let line = |property: &str, from: Value, to: Value, ease: &str| json!({ "property": property, "keys": [{ "at": 0, "value": from }, { "at": "1/3", "value": from }, { "at": "2/3", "value": to, "ease": ease }] });
    // It gives way at frame 20 when it is held, and at frame 10 when it is jumped to.
    for (ease, cut) in [("hold", 20), ("jump", 10)] {
        let keys = [line("position", json!({ "x": -90, "y": 0 }), json!({ "x": 90, "y": 10 }), ease), line("scale", json!(1), json!(1.5), ease), line("rotation", json!(0), json!(60), ease)];
        s.edit(json!([{ "op": "set_group", "group": "part", "keyframes": keys }]));
        let beside = [cut - 1, cut, cut + 1];
        let sharp = beside.map(|k| s.frame(k));
        assert!(sharp[0] != sharp[1] && sharp[1] == sharp[2], "{ease}: the group is somewhere else from frame {cut} on");
        for of in [json!({ "group": "part" }), json!({ "clip": "car" }), json!({ "layer": "out" })] {
            let mut op = of.clone();
            (op["op"], op["shutter"]) = (json!("set_shutter"), json!(360));
            s.edit(json!([op]));
            for (k, sharp) in beside.into_iter().zip(&sharp) {
                assert!(s.frame(k) == *sharp, "{ease}, {of}: frame {k}");
            }
            s.undo();
        }
        // The same keys without it do blur.
        s.edit(json!([{ "op": "set_group", "group": "part", "keyframes": [line("position", json!({ "x": -90, "y": 0 }), json!({ "x": 90, "y": 10 }), "linear")] }]));
        let sharp = s.frame(15);
        s.edit(json!([{ "op": "set_shutter", "group": "part", "shutter": 360 }]));
        assert!(s.frame(15) != sharp);
        s.edit(json!([{ "op": "set_shutter", "group": "part", "shutter": 0 }]));
    }
}

#[test]
fn it_is_kept_undone_split_joined_and_refused_like_any_setting() {
    let mut s = Studio::new("kept");
    let before = s.hash();
    s.edit(json!([{ "op": "set_shutter", "id": "car", "shutter": 180 }]));
    let (set, shown) = (s.hash(), s.frame(20));
    s.edit(json!([{ "op": "split_clip", "id": "car", "at": "1/2", "new_id": "car2" }]));
    assert!(s.frame(20) == shown, "a cut changes nothing");
    s.edit(json!([{ "op": "set_shutter", "clip": "car2", "shutter": 90 }]));
    s.refused(json!({ "op": "join_clips", "id": "car", "next": "car2" }), "motion blur differs");
    s.undo();
    s.edit(json!([{ "op": "join_clips", "id": "car", "next": "car2" }]));
    assert_eq!(s.hash(), set);
    s.edit(json!([{ "op": "remove_clip", "id": "car" }]));
    s.undo();
    assert_eq!(s.hash(), set);
    for _ in 0..3 {
        s.undo();
    }
    assert_eq!(s.hash(), before);
    s.ws.project_replay(P).unwrap();
    s.refused(json!({ "op": "set_shutter", "clip": "car", "shutter": 361 }), "from 0 to 360");
    s.refused(json!({ "op": "set_shutter", "clip": "car", "shutter": 0 }), "changes nothing");
    s.refused(json!({ "op": "set_shutter", "shutter": 180 }), "give clip, layer or group");
    s.refused(json!({ "op": "set_shutter", "clip": "gone", "shutter": 180 }), "no clip");
    s.refused(json!({ "op": "set_shutter", "group": "gone", "shutter": 180 }), "nothing is in a group");
    // One that nothing moves is told so.
    let told = s.edit(json!([{ "op": "set_shutter", "clip": "blue", "shutter": 180 }]));
    assert!(told["notes"].to_string().contains("no keys of position, scale or rotation"), "{told}");
    // And a comparison knows what it changed.
    let compared = s.edit(json!([{ "op": "set_shutter", "clip": "car", "shutter": 180 }]))["revision"].as_i64().unwrap();
    let compared = s.ws.render_compare(P, compared - 1, compared, None, None).unwrap();
    assert!(compared.unexpected_frames.is_empty() && !compared.differing_frames.is_empty(), "{compared:?}");
}

/// Before, a group's shutter went with its name. A film with such an edit opens, and is undone and redone, as it was.
#[test]
fn a_film_whose_group_was_taken_apart_with_its_shutter_still_opens() {
    let mut s = Studio::new("apart");
    s.edit(json!([{ "op": "set_layer", "layer": "box", "group": "logo" }]));
    let grouped = s.ws.project_status(P, None).unwrap().state_hash;
    s.edit(json!([{ "op": "rename_group", "group": "logo", "to": null }]));
    let apart = s.ws.project_status(P, None).unwrap().state_hash;
    // The same edit as it was stored where the group blurred: it ends the same, as the shutter is gone.
    let db = rusqlite::Connection::open(s.root.0.join(P)).unwrap();
    let ops: String = db.query_row("SELECT ops FROM revisions WHERE id = ?1", [s.head], |r| r.get(0)).unwrap();
    let mut ops: Vec<Value> = serde_json::from_str(&ops).unwrap();
    ops.insert(0, json!({ "op": "set_shutter", "group": "logo", "shutter": 180 }));
    assert_eq!(db.execute("UPDATE revisions SET ops = ?1 WHERE id = ?2", rusqlite::params![json!(ops).to_string(), s.head]).unwrap(), 1);
    let _ = db.execute("DELETE FROM snapshots", []);
    drop(db);
    s.ws = Workspace::without_cache(&s.root.0).unwrap();
    let replayed = s.ws.project_replay(P).unwrap();
    assert_eq!((replayed.head_revision, s.ws.project_status(P, None).unwrap().state_hash), (s.head, apart.clone()));
    s.undo();
    assert_eq!(s.ws.project_status(P, None).unwrap().state_hash, grouped);
    s.head = s.call("edit_redo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!(s.ws.project_status(P, None).unwrap().state_hash, apart);
    s.ws.project_replay(P).unwrap();
}
