//! A zoom to a point of the picture, and the note on a picture that no longer
//! fills the frame. Both are checked against what is drawn: a white dot on
//! blue is looked for in the frames, and black is what is bare. Needs ffmpeg
//! and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Code, Request, Workspace};

const P: &str = "film.toma";
const W: usize = 320;
const H: usize = 180;

struct Studio {
    ws: Workspace,
    root: PathBuf,
    head: i64,
    film: String,
    wide: String,
    logo: String,
    photo: String,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Where the white dot is in a frame, how large it is, and which part of the frame is black.
struct Seen {
    at: (f64, f64),
    dot: f64,
    black: f64,
}

impl Studio {
    /// Ten frames a second. The film is blue with a white dot of 12 pixels round (240, 60); the wide one twice as wide.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-zoom-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let ffmpeg = |args: &[&str]| {
            let out = Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i"]).args(args).output().expect("run ffmpeg");
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        ffmpeg(&["color=0x0000ff:s=320x180:r=10:d=20,format=rgb24,drawbox=x=234:y=54:w=12:h=12:color=white:t=fill", "-c:v", "ffv1", "-pix_fmt", "bgr0", "film.mkv"]);
        ffmpeg(&["color=0x0000ff:s=640x180:r=10:d=20,format=rgb24,drawbox=x=434:y=54:w=12:h=12:color=white:t=fill", "-c:v", "ffv1", "-pix_fmt", "bgr0", "wide.mkv"]);
        ffmpeg(&["color=0x0000ff:s=320x180:d=1,format=rgba,geq=r=0:g=0:b=255:a='255*lt(X,160)'", "-frames:v", "1", "logo.png"]);
        ffmpeg(&["color=0x0000ff:s=320x180:d=1", "-frames:v", "1", "photo.png"]);
        let ws = Workspace::without_cache(&root).unwrap();
        let mut s = Studio { ws, root, head: 0, film: String::new(), wide: String::new(), logo: String::new(), photo: String::new() };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 10 })).unwrap();
        let mut import = |file: &str| s.call("media_import", json!({ "path": file })).unwrap()["hash"].as_str().unwrap().to_string();
        let [film, wide, logo, photo] = ["film.mkv", "wide.mkv", "logo.png", "photo.png"].map(&mut import);
        (s.film, s.wide, s.logo, s.photo) = (film, wide, logo, photo);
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

    fn refused(&mut self, ops: Value) -> String {
        let e = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_err();
        assert!(e.code == Code::InvalidOp, "{e}");
        e.message
    }

    fn undo(&mut self) {
        self.head = self.call("edit_undo", json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    fn hash(&mut self) -> Value {
        self.call("project_status", json!({})).unwrap()["state_hash"].clone()
    }

    fn seen(&mut self, k: i64) -> Seen {
        let rgb = self.ws.render_frame_pixels(P, None, k).unwrap().1;
        let (mut x, mut y, mut dot, mut black) = (0.0, 0.0, 0.0, 0.0);
        for (i, p) in rgb.chunks(3).enumerate() {
            // The dot is white on blue, and only it has red.
            let white = p[0] as f64 / 255.0;
            x += white * ((i % W) as f64 + 0.5);
            y += white * ((i / W) as f64 + 0.5);
            dot += white;
            black += 1.0 - p[2] as f64 / 255.0;
        }
        Seen { at: (x / dot, y / dot), dot, black: black / (W * H) as f64 }
    }

    /// Clip `a`, as `first` leaves it, zoomed from 2 to 3 s on its dot. Says where the dot is then, and checks what
    /// holds for every zoom: how much larger it is, that all of it is keys, and that one undo takes it back.
    fn zoomed(&mut self, what: &str, first: Value, by: f64) -> (Seen, Value) {
        self.edit(first);
        let (was, before) = (self.hash(), self.seen(20));
        let done = self.edit(json!([{ "op": "set_transform", "clip": "a", "zoom": { "x": before.at.0, "y": before.at.1, "by": by, "start": 2, "end": 3 } }]));
        for op in done["ops"].as_array().unwrap() {
            assert!(op["op"] == "set_keyframes" && op["clip"] == "a", "{what}: {op}");
        }
        let (start, end) = (self.seen(20), self.seen(30));
        assert!((start.at.0 - before.at.0).hypot(start.at.1 - before.at.1) < 0.1, "{what}: it starts where it was, {:?}, not {:?}", before.at, start.at);
        let grown = (end.dot / before.dot).sqrt();
        assert!((grown / by - 1.0).abs() < 0.03, "{what}: {grown} times larger, not {by}");
        let now = self.hash();
        self.undo();
        assert_eq!(self.hash(), was, "{what}: undone");
        self.head = self.call("edit_redo", json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
        assert_eq!(self.hash(), now, "{what}: made again");
        (end, done)
    }
}

fn clip(id: &str, media: &str, track: u32, start: Value, duration: Value) -> Value {
    json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": start, "duration": duration })
}

fn keys(clip: &str, property: &str, keys: Value) -> Value {
    json!({ "op": "set_keyframes", "clip": clip, "property": property, "keys": keys })
}

fn zoom(zoom: Value) -> Value {
    json!([{ "op": "set_transform", "clip": "a", "zoom": zoom }])
}

fn middle(what: &str, seen: &Seen) {
    let off = (seen.at.0 - W as f64 / 2.0).hypot(seen.at.1 - H as f64 / 2.0);
    assert!(off < 0.6, "{what}: the point is at {:?}, {off} px from the middle", seen.at);
}

fn notes(done: &Value) -> Vec<String> {
    done["notes"].as_array().map(|n| n.iter().map(|n| n.as_str().unwrap().to_string()).collect()).unwrap_or_default()
}

fn bare(done: &Value) -> Vec<String> {
    notes(done).into_iter().filter(|n| n.contains("does not fill the frame")).collect()
}

#[test]
fn a_point_comes_to_the_middle_however_the_clip_lies() {
    let mut s = Studio::new("point");
    let film = s.film.clone();
    let wide = s.wide.clone();
    let a = || clip("a", &film, 0, json!(0), json!(8));
    let again = |more: Value| -> Value {
        let mut ops = vec![json!({ "op": "remove_clip", "id": "a" }), a()];
        ops.extend(more.as_array().unwrap().clone());
        json!(ops)
    };
    // By 4 the picture is large enough for this point to reach the middle with no edge in sight.
    let (end, done) = s.zoomed("as it is", json!([a()]), 4.0);
    middle("as it is", &end);
    assert!(end.black < 0.001, "{}", end.black);
    assert_eq!(done["ops"][1]["keys"], json!([{ "at": "2", "value": 1.0, "ease": "linear" }, { "at": "3", "value": 4.0, "ease": "smooth" }]));
    assert!(notes(&done).is_empty(), "{done}");
    for (what, more) in [
        ("scaled and moved", json!([{ "op": "set_transform", "clip": "a", "scale": 1.5, "x": -30, "y": 20 }])),
        ("turned", json!([{ "op": "set_transform", "clip": "a", "scale": 1.3, "rotation": 25, "x": 10 }])),
        ("in other keys", json!([keys("a", "scale", json!([{ "at": 0, "value": 1 }, { "at": 4, "value": 1.4 }])), keys("a", "position", json!([{ "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 6, "value": { "x": 24, "y": -12 } }]))])),
        ("turning", json!([keys("a", "rotation", json!([{ "at": 0, "value": 0 }, { "at": 5, "value": 60 }]))])),
        ("slower", json!([{ "op": "set_speed", "clip": "a", "speed": "1/2" }])),
        ("backwards", json!([{ "op": "set_speed", "clip": "a", "speed": -1 }])),
        ("trimmed", json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": 1 }])),
        ("in groups that move, scale and turn", json!([
            { "op": "group_range", "group": "all/shot", "clips": ["a"] },
            { "op": "set_group", "group": "all/shot", "anchor": { "x": 40, "y": 10 }, "keyframes": [
                { "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": 4, "value": 1.5 }] },
                { "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 4, "value": 20 }] }] },
            { "op": "set_group", "group": "all", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 4, "value": { "x": 20, "y": -10 } }] }] }])),
    ] {
        let (end, _) = s.zoomed(what, again(more), 4.0);
        middle(what, &end);
        assert!(end.black < 0.001, "{what}: {} is bare", end.black);
    }
    // A source of another shape, cut off at the sides to fill the frame. Its dot is on x 274 there.
    let mut other = clip("a", &wide, 0, json!(0), json!(8));
    other["framing"] = json!("fill");
    let (end, _) = s.zoomed("cropped by its framing", json!([{ "op": "remove_clip", "id": "a" }, other]), 3.0);
    middle("cropped by its framing", &end);
}

#[test]
fn no_edge_comes_into_the_picture() {
    let mut s = Studio::new("edge");
    let film = s.film.clone();
    // The dot is 80 px right of the middle and 30 above it. By 1.5 there are 80 px of picture to spare at each
    // side and 45 above and below: 120 is too far, 45 just goes.
    let (end, done) = s.zoomed("near the edge", json!([clip("a", &film, 0, json!(0), json!(8))]), 1.5);
    assert!((end.at.0 - 200.0).abs() < 0.3 && (end.at.1 - 90.0).abs() < 0.3, "{:?}", end.at);
    assert!(end.black < 0.001, "{} is bare", end.black);
    assert_eq!(done["ops"][0]["keys"][1]["value"], json!({ "x": -80.0, "y": 45.0 }));
    assert_eq!(notes(&done), ["the zoom of clip \"a\" ends with the point at x 200, y 90: nearer the middle, the picture's edge would show"]);
    for k in 20..=30 {
        assert!(s.seen(k).black < 0.001, "frame {k}");
    }
    // And out again, to the very place it came from.
    let back = s.edit(zoom(json!({ "x": 160, "y": 90, "by": 2.0 / 3.0, "start": 5, "end": 6 })));
    assert_eq!(back["ops"][0]["keys"][3]["value"], json!({ "x": 0.0, "y": 0.0 }));
    assert_eq!(back["ops"][1]["keys"][3]["value"], json!(1.0));
    // Turned, more of the picture is needed to fill the frame, and it does.
    let turned = json!([{ "op": "remove_clip", "id": "a" }, clip("a", &film, 0, json!(0), json!(8)), { "op": "set_transform", "clip": "a", "scale": 1.6, "rotation": 30 }]);
    let (end, _) = s.zoomed("turned", turned, 1.25);
    assert!(end.black < 0.002, "{} is bare", end.black);
    // Cropped by a mask, what is left of it is the picture: 40 px are gone at each side.
    let cropped = json!([{ "op": "remove_clip", "id": "a" }, clip("a", &film, 0, json!(0), json!(8)), { "op": "set_mask", "clip": "a", "mask": { "path": "M40 0H280V180H40Z" } }]);
    let (end, _) = s.zoomed("cropped", cropped, 1.5);
    assert!((end.at.0 - 260.0).abs() < 0.3, "{:?}", end.at);
    assert!(end.black < 0.002, "{} is bare", end.black);
    // One too small to fill the frame stays whole in it.
    let small = json!([{ "op": "remove_clip", "id": "a" }, clip("a", &film, 0, json!(0), json!(8)), { "op": "set_transform", "clip": "a", "scale": 0.25, "x": 100, "y": 50 }]);
    let (end, _) = s.zoomed("small", small, 2.0);
    assert!((end.black - 0.75).abs() < 0.01, "{}", end.black);
    middle("small", &end);
}

#[test]
fn a_box_fills_the_frame() {
    let mut s = Studio::new("box");
    let film = s.film.clone();
    s.edit(json!([clip("a", &film, 0, json!(1), json!(8))]));
    let done = s.edit(zoom(json!({ "box": { "x0": 200, "y0": 40, "x1": 280, "y1": 80 }, "start": 2, "end": "5/2", "ease": "ease_out" })));
    // 80 px across become 320, and its middle (240, 60) the middle. Times are the clip's own.
    assert_eq!(done["ops"][1]["keys"], json!([{ "at": "1", "value": 1.0, "ease": "linear" }, { "at": "3/2", "value": 4.0, "ease": "ease_out" }]));
    middle("box", &s.seen(25));
    let done = s.edit(zoom(json!({ "box": { "x0": 0, "y0": 0, "x1": 320, "y1": 180 }, "by": 0.5, "start": 4, "end": 5 })));
    assert_eq!(done["ops"][1]["keys"][3]["value"], json!(2.0));
}

#[test]
fn keys_that_are_there_keep_their_shape() {
    let mut s = Studio::new("keys");
    let film = s.film.clone();
    let lane = |ease: Value| keys("a", "scale", json!([{ "at": 0, "value": 1 }, { "at": 4, "value": 2, "ease": ease }, { "at": 6, "value": 2 }]));
    let it = json!({ "x": 160, "y": 90, "by": 2, "start": 2, "end": 3 });
    s.edit(json!([clip("a", &film, 0, json!(0), json!(8)), lane(json!("smooth"))]));
    let was = s.hash();
    let said = s.refused(zoom(it.clone()));
    assert!(said.contains("on a curved move from 0 to 4 s"), "{said}");
    assert_eq!(s.hash(), was);
    // On a straight one what comes before stays to the pixel, and the next key is told of.
    s.edit(json!([lane(json!("linear"))]));
    let before: Vec<_> = (0..=20).map(|k| s.ws.render_frame_pixels(P, None, k).unwrap().1).collect();
    let done = s.edit(zoom(it.clone()));
    for (k, was) in before.iter().enumerate() {
        assert!(s.ws.render_frame_pixels(P, None, k as i64).unwrap().1 == *was, "frame {k}");
    }
    let scale = done["ops"].as_array().unwrap().iter().find(|o| o["property"] == "scale").unwrap();
    assert_eq!(scale["keys"].as_array().unwrap().iter().map(|k| k["value"].as_f64().unwrap()).collect::<Vec<_>>(), [1.0, 1.5, 3.0, 2.0, 2.0]);
    assert!(notes(&done).iter().any(|n| n.contains("has a later key of scale, at 4 s")), "{done}");
    // One of the two lanes can be as it has to be already: that is no part of the edit, and nothing to tell of.
    let still = keys("a", "position", json!([{ "at": 2, "value": { "x": 0, "y": 0 } }, { "at": 3, "value": { "x": 0, "y": 0 }, "ease": "smooth" }]));
    s.edit(json!([keys("a", "scale", json!([{ "at": 2, "value": 1 }, { "at": 3, "value": 2 }])), still]));
    let done = s.edit(zoom(json!({ "x": 160, "y": 90, "by": 3, "start": 2, "end": 3 })));
    assert_eq!(done["ops"].as_array().unwrap().len(), 1, "{done}");
    assert!(notes(&done).is_empty(), "{done}");
    // Before a jump the value stands, and the jump comes at its time.
    s.edit(json!([lane(json!("hold"))]));
    let done = s.edit(zoom(json!({ "x": 160, "y": 90, "by": 3, "start": 2, "end": 3 })));
    let scale = done["ops"].as_array().unwrap().iter().find(|o| o["property"] == "scale").unwrap();
    assert_eq!(scale["keys"][1], json!({ "at": "2", "value": 1.0, "ease": "hold" }));
    assert_eq!(scale["keys"][3], json!({ "at": "4", "value": 2.0, "ease": "hold" }));
    assert!(notes(&done).iter().any(|n| n.ends_with("a later key of scale, at 4 s: the zoom stands until then")), "{done}");
}

#[test]
fn what_cannot_be_zoomed_is_refused_with_the_reason() {
    let mut s = Studio::new("refused");
    let film = s.film.clone();
    s.edit(json!([clip("a", &film, 0, json!(1), json!(6)), { "op": "set_transform", "clip": "a", "scale": 0.5 }]));
    let was = s.hash();
    let good = json!({ "x": 160, "y": 90, "by": 2, "start": 2, "end": 3 });
    let with = |change: &[(&str, Value)]| {
        let mut z = good.clone();
        for (k, v) in change {
            if v.is_null() { drop(z.as_object_mut().unwrap().remove(*k)) } else { z[*k] = v.clone() }
        }
        zoom(z)
    };
    for (ops, says) in [
        (with(&[("start", json!("1/2"))]), "is there from 1 to 7 s"),
        (with(&[("end", json!(8))]), "is there from 1 to 7 s"),
        (with(&[("end", json!(2))]), "a later end"),
        (with(&[("by", Value::Null)]), "needs by"),
        (with(&[("by", json!(0))]), "above 0"),
        (with(&[("by", json!(1000))]), "Zoom by less"),
        (with(&[("by", json!(1e300))]), "larger than it can: its scale is from 0.01 to 100. Zoom by less"),
        (with(&[("by", json!(0.001))]), "smaller than it can: its scale is from 0.01 to 100. Zoom by more"),
        (json!([{ "op": "set_transform", "clip": "a", "scale": 1.75, "rotation": 45 }, { "op": "set_transform", "clip": "a", "zoom": { "x": 5, "y": 175, "by": 2, "start": 2, "end": 3 } }]), "it lies turned by 45 degrees, with its corners at (73, -219), "),
        (json!([{ "op": "set_transform", "clip": "a", "scale": 1.95, "rotation": 45 }, { "op": "set_transform", "clip": "a", "zoom": { "x": 5, "y": 175, "by": 1.1, "start": 2, "end": 3 } }]), "out of the frame, to x 40, y 210"),
        (json!([{ "op": "set_transform", "clip": "a", "scale": 1.95, "rotation": 45 }, { "op": "set_transform", "clip": "a", "zoom": { "x": 5, "y": 175, "by": 8, "start": 2, "end": 3 } }]), "Zoom by 8.8 or more, or to a point farther"),
        (json!([keys("a", "scale", json!([{ "at": 1, "value": 0.01 }, { "at": 4, "value": 1 }])), { "op": "set_transform", "clip": "a", "zoom": good }]), "clip \"a\" is at its smallest at 2 s"),
        (with(&[("y", Value::Null)]), "a point, x and y, or to a box"),
        (with(&[("box", json!({ "x0": 0, "y0": 0, "x1": 9, "y1": 9 }))]), "a point, x and y, or to a box"),
        (with(&[("x", json!(900))]), "is not on the canvas, which is 320 x 180"),
        (with(&[("x", json!(20))]), "is not at x 20, y 90 in the frame at 2 s: it lies from x 80 to 240 and y 45 to 135"),
        (json!([{ "op": "set_transform", "clip": "a", "x": 3, "zoom": good }]), "in an op of their own"),
        (json!([{ "op": "set_transform", "clip": "b", "zoom": good }]), "no clip with id"),
        (with(&[("by", json!(1))]), "changes nothing"),
        (json!([{ "op": "set_track", "stream": "video", "track": 0, "locked": true }, { "op": "set_transform", "clip": "a", "zoom": good }]), "locked"),
    ] {
        let said = s.refused(ops.clone());
        assert!(said.contains(says), "{ops}: {said}");
        assert_eq!(s.hash(), was);
    }
}

/// The percentage a note gives, its first frame and its worst.
fn told(note: &str) -> (f64, i64, i64) {
    let number = |after: &str| note.split(after).nth(1).unwrap().split(|c: char| !(c.is_ascii_digit() || c == '.')).next().unwrap().parse::<f64>().unwrap();
    let mut frames = note.split("(frame ").skip(1).map(|r| r.split(')').next().unwrap().parse::<i64>().unwrap());
    (number("at most "), frames.next().unwrap(), frames.next().unwrap())
}

#[test]
fn a_picture_that_no_longer_fills_the_frame_is_told() {
    let mut s = Studio::new("bare");
    let film = s.film.clone();
    s.edit(json!([clip("a", &film, 0, json!(1), json!(6))]));
    for (what, moves) in [
        ("pushed aside", json!([keys("a", "position", json!([{ "at": 1, "value": { "x": 0, "y": 0 } }, { "at": 2, "value": { "x": 80, "y": -45 } }, { "at": 3, "value": { "x": 0, "y": 0 } }]))])),
        ("too small in the end", json!([keys("a", "scale", json!([{ "at": 1, "value": 1.2 }, { "at": 3, "value": 0.8, "ease": "smooth" }]))])),
        ("turned", json!([keys("a", "rotation", json!([{ "at": 1, "value": 0 }, { "at": 3, "value": 20 }]))])),
        ("small, then full, then small", json!([keys("a", "scale", json!([{ "at": 0, "value": 0.9 }, { "at": 2, "value": 1.1 }, { "at": 4, "value": 0.7 }]))])),
        ("in a group", json!([{ "op": "group_range", "group": "g", "clips": ["a"] }, { "op": "set_group", "group": "g", "keyframes": [{ "property": "position", "keys": [{ "at": 2, "value": { "x": 0, "y": 0 } }, { "at": 3, "value": { "x": 40, "y": 0 } }] }] }])),
    ] {
        let done = s.edit(moves);
        let said = bare(&done);
        assert_eq!(said.len(), 1, "{what}: {done}");
        assert!(said[0].starts_with("clip \"a\""), "{what}: {}", said[0]);
        let (most, first, worst) = told(&said[0]);
        // What is said is what is drawn: whole until then, bare from there, and never more than that.
        let drawn: Vec<f64> = (10..70).map(|k| s.seen(k).black).collect();
        let full = drawn.iter().position(|b| *b < 0.004).unwrap();
        assert!(full == 0 || what.starts_with("small"), "{what}: {drawn:?}");
        assert!(drawn[full..first as usize - 10].iter().all(|b| *b < 0.004), "{what}: {drawn:?}");
        assert!(drawn[first as usize - 10] > 0.002, "{what}: {drawn:?}");
        let peak = drawn.iter().copied().fold(0.0, f64::max);
        assert!((peak * 100.0 - most).abs() <= 1.0, "{what}: {most}%, and {peak} is drawn");
        assert!((drawn[worst as usize - 10] - peak).abs() < 0.003, "{what}: {drawn:?}");
        // An edit of something else does not say it again, nor does moving the clip.
        assert!(bare(&s.edit(json!([{ "op": "add_cue", "start": 0, "end": 1, "text": "x" }]))).is_empty(), "{what}");
        assert!(bare(&s.edit(json!([{ "op": "move_clip", "id": "a", "start": 2 }]))).is_empty() || what == "in a group", "{what}");
        for _ in 0..3 {
            s.undo();
        }
    }
}

#[test]
fn a_picture_that_is_meant_so_is_not_told_of() {
    let mut s = Studio::new("quiet");
    let (film, logo, photo) = (s.film.clone(), s.logo.clone(), s.photo.clone());
    let a = || clip("a", &film, 1, json!(0), json!(6));
    let shrinks = || keys("a", "scale", json!([{ "at": 1, "value": 1 }, { "at": 3, "value": 0.5 }]));
    let slides = |from: i64, to: i64, id: &str| keys(id, "position", json!([{ "at": 1, "value": { "x": from, "y": 0 } }, { "at": 3, "value": { "x": to, "y": 0 } }]));
    for (what, ops) in [
        ("always full", json!([a(), keys("a", "scale", json!([{ "at": 0, "value": 1 }, { "at": 6, "value": 1.3 }]))])),
        ("picture in picture", json!([a(), { "op": "set_transform", "clip": "a", "scale": 0.4, "x": 80 }, keys("a", "position", json!([{ "at": 1, "value": { "x": 80, "y": 0 } }, { "at": 3, "value": { "x": -80, "y": 0 } }]))])),
        ("never full", json!([a(), keys("a", "scale", json!([{ "at": 1, "value": 0.95 }, { "at": 3, "value": 0.9 }]))])),
        ("a full clip under it", json!([clip("under", &film, 0, json!(0), json!(6)), a(), shrinks()])),
        ("it grows to full", json!([a(), keys("a", "scale", json!([{ "at": 1, "value": 0.75 }, { "at": 3, "value": 1 }]))])),
        ("a drawing over it", json!([a(), shrinks(), { "op": "add_vector", "id": "wall", "path": "M0 0H320V180H0Z", "fill": "#0000ff", "x": 0, "y": 0 }])),
        ("a photo under it", json!([clip("under", &photo, 0, json!(0), json!(6)), a(), shrinks()])),
        ("a drawing under it", json!([a(), shrinks(), { "op": "add_vector", "id": "wall", "path": "M0 0H320V180H0Z", "fill": "#0000ff", "x": 0, "y": 0, "below_track": 1 }])),
        ("transparent", json!([clip("a", &logo, 1, json!(0), json!(6)), shrinks()])),
        ("half see-through", json!([a(), { "op": "set_transform", "clip": "a", "opacity": 0.5 }, shrinks()])),
        ("only a part of it shows", json!([a(), { "op": "set_mask", "clip": "a", "mask": { "path": "M40 0H280V180H40Z" } }, shrinks()])),
        ("one pushes the other out", json!([a(), clip("b", &film, 0, json!(0), json!(6)), slides(0, -320, "a"), slides(320, 0, "b")])),
        ("it comes in from outside", json!([a(), slides(320, 0, "a")])),
        ("it grows from nothing", json!([a(), keys("a", "scale", json!([{ "at": 0, "value": 0.01 }, { "at": 1, "value": 1 }]))])),
        ("not moving", json!([a(), { "op": "set_transform", "clip": "a", "scale": 0.5 }])),
        ("hidden", json!([a(), shrinks(), { "op": "set_track", "stream": "video", "track": 1, "hidden": true }])),
    ] {
        let done = s.edit(ops);
        assert!(bare(&done).is_empty(), "{what}: {done}");
        s.undo();
    }
    // What was under it goes: from now on it is bare, and that edit says so.
    s.edit(json!([clip("under", &film, 0, json!(0), json!(6)), a(), shrinks()]));
    let done = s.edit(json!([{ "op": "trim_clip", "id": "under", "edge": "end", "to": 4 }]));
    assert_eq!(told(&bare(&done)[0]).1, 40, "{done}");
    // A smaller hole is another one, and told; none is not.
    let done = s.edit(json!([keys("a", "scale", json!([{ "at": 1, "value": 1 }, { "at": 3, "value": 0.9 }]))]));
    assert_eq!(told(&bare(&done)[0]).0, 19.0, "{done}");
    assert!(bare(&s.edit(json!([keys("a", "scale", json!([{ "at": 1, "value": 1 }, { "at": 3, "value": 1.1 }]))]))).is_empty());
}

/// What lies beside a clip counts for as much of the frame as it hides, and as long as it does.
#[test]
fn what_does_not_hide_the_black_is_told() {
    let mut s = Studio::new("cover");
    let film = s.film.clone();
    let a = |long: i64| clip("a", &film, 1, json!(0), json!(long));
    let shrinks = || keys("a", "scale", json!([{ "at": 1, "value": 1 }, { "at": 3, "value": 0.5 }]));
    let drawing = |d: &str| json!({ "op": "add_vector", "id": "wall", "path": d, "fill": "#0000ff", "x": 0, "y": 0, "below_track": 1 });
    let under = || clip("under", &film, 0, json!(0), json!(6));
    for (what, ops, most) in [
        ("a small drawing", json!([a(6), shrinks(), drawing("M0 0H4V4H0Z")]), 75.0),
        ("a drawing of half the frame", json!([a(6), shrinks(), drawing("M0 0H160V180H0Z")]), 37.0),
        ("a drawing with a hole", json!([a(6), shrinks(), drawing("M0 0H320V180H0ZM1 1V179H319V1Z")]), 75.0),
        ("a clip that is hardly there", json!([under(), { "op": "set_transform", "clip": "under", "opacity": 0.01 }, a(6), shrinks()]), 75.0),
        ("a clip that goes for a while", json!([under(), keys("under", "opacity", json!([{ "at": 3, "value": 1 }, { "at": 4, "value": 0 }, { "at": 5, "value": 1 }])), a(6), shrinks()]), 75.0),
    ] {
        let done = s.edit(ops);
        let said = bare(&done);
        assert_eq!(said.len(), 1, "{what}: {done}");
        let (told, _, worst) = told(&said[0]);
        assert!((told - most).abs() <= 1.0, "{what}: {}", said[0]);
        // One that fades hides nothing from half on, and is gone a little later.
        let drawn = (worst..worst + 6).map(|k| s.seen(k).black).fold(0.0, f64::max);
        assert!(drawn * 100.0 > most - 3.0, "{what}: {drawn} is black from frame {worst} on");
        s.undo();
    }
    // A drawing that moves over the hole hides it from then on only.
    let done = s.edit(json!([a(6), shrinks(), drawing("M0 0H320V180H0Z"), { "op": "set_keyframes", "layer": "wall", "property": "position", "keys": [{ "at": 3, "value": { "x": 0, "y": 0 } }, { "at": 5, "value": { "x": 320, "y": 0 } }] }]));
    let (_, first, worst) = told(&bare(&done)[0]);
    assert!((31..=32).contains(&first) && worst == 50, "{done}");
    s.undo();
    // A short dip in a move that takes an hour is at its own keys.
    let photo = s.photo.clone();
    let dip = json!([{ "at": 0, "value": 1 }, { "at": "18012/10", "value": 1 }, { "at": "18014/10", "value": 0.5 }, { "at": "18018/10", "value": 1 }, { "at": 3600, "value": 1 }]);
    let done = s.edit(json!([clip("a", &photo, 1, json!(0), json!(3600)), keys("a", "scale", dip)]));
    assert_eq!(told(&bare(&done)[0]), (75.0, 18013, 18014), "{done}");
}

/// What was told stays told: cutting the clip makes no news of it.
#[test]
fn a_cut_does_not_tell_it_again() {
    let mut s = Studio::new("again");
    let film = s.film.clone();
    let shrinks = keys("a", "scale", json!([{ "at": 1, "value": 1 }, { "at": 3, "value": 0.5 }, { "at": 5, "value": 1 }, { "at": 7, "value": 0.8 }]));
    assert_eq!(bare(&s.edit(json!([clip("a", &film, 1, json!(0), json!(8)), shrinks]))).len(), 1);
    for (what, op) in [
        ("cut in the hole", json!({ "op": "split_clip", "id": "a", "at": 3, "new_id": "b" })),
        ("trimmed at the start", json!({ "op": "trim_clip", "id": "a", "edge": "start", "to": "1/2" })),
        ("trimmed at the end", json!({ "op": "trim_clip", "id": "a", "edge": "end", "to": 4 })),
        ("moved", json!({ "op": "move_clip", "id": "a", "start": 1 })),
        ("a clip far from it", clip("far", &film, 0, json!(12), json!(2))),
    ] {
        let done = s.edit(json!([op]));
        assert!(bare(&done).is_empty(), "{what}: {done}");
        s.undo();
    }
}

/// A hole that was not there is news, however large the one is that was told.
#[test]
fn a_second_hole_is_told_by_itself() {
    let mut s = Studio::new("second");
    let film = s.film.clone();
    let dip = |at: i64, to: f64| vec![json!({ "at": at, "value": 1 }), json!({ "at": at + 1, "value": to }), json!({ "at": at + 2, "value": 1 })];
    let scale = |all: Vec<Value>| json!([keys("a", "scale", json!(all))]);
    s.edit(json!([clip("a", &film, 1, json!(0), json!(8))]));
    assert_eq!(told(&bare(&s.edit(scale(dip(0, 0.4))))[0]), (84.0, 1, 10));
    let both = [dip(0, 0.4), dip(4, 0.5)].concat();
    let done = s.edit(scale(both));
    assert_eq!(told(&bare(&done)[0]), (75.0, 41, 50), "{done}");
    assert!((s.seen(50).black - 0.75).abs() < 0.01);
    // The same when what hid it goes, which by itself is no hole that was told.
    let mut cover = clip("cover", &film, 0, json!(4), json!(3));
    cover["source_in"] = json!(0);
    assert!(bare(&s.edit(json!([cover]))).is_empty());
    let done = s.edit(json!([{ "op": "remove_clip", "id": "cover" }]));
    assert_eq!(told(&bare(&done)[0]), (75.0, 41, 50), "{done}");
    // Another size of the canvas leaves the same bare.
    assert!(bare(&s.edit(json!([{ "op": "set_canvas", "width": 640, "height": 360 }]))).is_empty());
}

/// Round shapes have many corners: an edit may not take long for them.
#[test]
fn round_drawings_are_taken_off_quickly() {
    let mut s = Studio::new("round");
    let photo = s.photo.clone();
    s.edit(json!([{ "op": "set_canvas", "width": 1920, "height": 1080 }]));
    let circle = |i: usize| {
        let (x, y, r) = (300 + 190 * i, 400 + 60 * (i % 4), 250);
        json!({ "op": "add_vector", "id": format!("c{i}"), "path": format!("M{} {y}A{r} {r} 0 0 1 {} {y}A{r} {r} 0 0 1 {} {y}Z", x - r, x + r, x - r), "fill": "#0000ff", "x": x - r, "y": y - r, "below_track": 1 })
    };
    s.edit(json!((0..8).map(circle).collect::<Vec<_>>()));
    let began = std::time::Instant::now();
    let done = s.edit(json!([clip("a", &photo, 1, json!(0), json!(20)), keys("a", "scale", json!([{ "at": 0, "value": 1 }, { "at": 20, "value": 0.5 }]))]));
    let took = began.elapsed().as_secs_f64();
    let (most, first, worst) = told(&bare(&done)[0]);
    assert!(first == 1 && worst == 199, "{done}");
    let rgb = s.ws.render_frame_pixels(P, None, worst).unwrap().1;
    let drawn = rgb.chunks(3).map(|p| 1.0 - p[2] as f64 / 255.0).sum::<f64>() / (1920.0 * 1080.0) * 100.0;
    assert!((drawn - most).abs() < 1.5, "{most}%, and {drawn} is drawn");
    // It took minutes when a piece was cut by shapes that do not reach it.
    assert!(took < 10.0, "{took} s");
}

/// A mask crops to what it paints, whatever else is in its file.
#[test]
fn a_mask_is_as_large_as_what_it_paints() {
    let mut s = Studio::new("paints");
    let film = s.film.clone();
    let mut mask = |name: &str, shapes: &str| {
        std::fs::write(s.root.join(name), format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 320 180\">{shapes}</svg>")).unwrap();
        s.call("asset_import", json!({ "path": name, "kind": "svg" })).unwrap()["hash"].as_str().unwrap().to_string()
    };
    let unpainted = mask("unpainted.svg", "<rect width=\"320\" height=\"180\" fill=\"none\"/><rect x=\"40\" width=\"240\" height=\"180\"/>");
    let stroked = mask("stroked.svg", "<path d=\"M40 90H280\" fill=\"none\" stroke=\"#000\" stroke-width=\"180\"/>");
    for (what, svg) in [("unpainted", unpainted), ("stroked", stroked)] {
        // The same crop as a path has 40 px gone at each side.
        let (end, _) = s.zoomed(what, json!([clip("a", &film, 0, json!(0), json!(8)), { "op": "set_mask", "clip": "a", "mask": { "svg": svg } }]), 1.5);
        assert!((end.at.0 - 260.0).abs() < 0.3, "{what}: {:?}", end.at);
        assert!(end.black < 0.002, "{what}: {} is bare", end.black);
        s.undo();
        s.undo();
    }
}

/// How an `.mp4` is encoded: left out it is `standard`, to the byte.
#[test]
fn an_export_has_a_quality() {
    let mut s = Studio::new("quality");
    let out = Command::new("ffmpeg").current_dir(&s.root).args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=10:duration=2,noise=alls=12:allf=t", "-c:v", "ffv1", "-pix_fmt", "bgr0", "busy.mkv"]).output().unwrap();
    assert!(out.status.success());
    let busy = s.call("media_import", json!({ "path": "busy.mkv" })).unwrap()["hash"].as_str().unwrap().to_string();
    s.edit(json!([clip("a", &busy, 0, json!(0), json!(2))]));
    let mut made = |name: &str, quality: Option<&str>| {
        let mut args = json!({ "output": name });
        if let Some(q) = quality {
            args["quality"] = json!(q);
        }
        let done = s.call("render_range", args);
        done.map(|d| (d["file_sha256"].clone(), std::fs::metadata(s.root.join(name)).unwrap().len(), d["frames_sha256"].clone()))
    };
    let plain = made("plain.mp4", None).unwrap();
    let standard = made("standard.mp4", Some("standard")).unwrap();
    let (draft, high) = (made("draft.mp4", Some("draft")).unwrap(), made("high.mp4", Some("high")).unwrap());
    assert_eq!(plain, standard);
    assert!(draft.1 * 2 < standard.1 && standard.1 * 5 < high.1 * 4, "{} {} {}", draft.1, standard.1, high.1);
    assert!([&draft, &high].iter().all(|f| f.2 == plain.2), "the frames are the same");
    let e = made("film.mkv", Some("high")).unwrap_err();
    assert!(e.code == Code::InvalidRequest && e.message.contains("quality is for an .mp4"), "{e}");
    // The settings every .mp4 had before there was a choice are written into the file by the encoder.
    let bytes = std::fs::read(s.root.join("plain.mp4")).unwrap();
    let has = |words: &str| bytes.windows(words.len()).any(|w| w == words.as_bytes());
    assert!(has("crf=18.0") && has("subme=2") && has("rc_lookahead=10"), "x264 veryfast at 18");
}
