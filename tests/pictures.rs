//! Pictures as clips: a photo or a logo is imported like a video and placed
//! on a video track for as long as it is wanted. Needs ffmpeg and a graphics adapter.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};
use tomada::{CacheConfig, Code, Request, Time, Workspace};

const P: &str = "film.toma";
const W: usize = 320;
const H: usize = 180;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg(root: &Path, args: &[&str]) {
    let done = Command::new("ffmpeg").current_dir(root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).status().expect("run ffmpeg");
    assert!(done.success(), "{args:?}");
}

struct Studio {
    ws: Workspace,
    root: Root,
    head: i64,
}

impl Studio {
    /// A blue video of four seconds, and pictures: a logo whose right half is clear, a photo, and more.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-pictures-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = Root(dir.canonicalize().unwrap());
        ffmpeg(&root.0, &["-f", "lavfi", "-i", "color=c=0x0000ff:s=320x180:r=30:d=4", "-c:v", "ffv1", "-pix_fmt", "bgr0", "blue.mkv"]);
        let half = |w: u32, h: u32| format!("color=c=0xff0000:s={w}x{h}:d=1,format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255*lt(X,{})'", w / 2);
        ffmpeg(&root.0, &["-f", "lavfi", "-i", &half(40, 20), "-frames:v", "1", "logo.png"]);
        ffmpeg(&root.0, &["-f", "lavfi", "-i", &half(320, 180), "-frames:v", "1", "wide.png"]);
        ffmpeg(&root.0, &["-f", "lavfi", "-i", "color=c=0x00ff00:s=320x180:d=1,format=rgba", "-frames:v", "1", "green.png"]);
        let cache = CacheConfig { dir: Some(root.0.join("cache")), ..Default::default() };
        let mut ws = Workspace::with_cache(&root.0, cache).unwrap();
        ws.project_create_timeline(P, W as u32, H as u32, Time::int(30), None).unwrap();
        Studio { ws, root, head: 0 }
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).expect("a call a client may send");
        self.ws.execute(request)
    }

    fn import(&mut self, file: &str) -> String {
        self.call("media_import", json!({ "path": file })).unwrap()["hash"].as_str().unwrap().to_string()
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap();
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn refused(&mut self, ops: Value) -> String {
        self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_err().message
    }

    /// The pixels of a frame, the same with the cache as without it.
    fn frame(&mut self, k: i64) -> Vec<u8> {
        let (_, clean) = self.ws.render_frame_pixels_clean(P, None, k).unwrap();
        for _ in 0..2 {
            assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        }
        clean
    }

    fn clips(&mut self) -> Vec<Value> {
        let state = self.call("project_status", json!({ "detail": "full" })).unwrap()["state"].clone();
        state["timeline"]["clips"].as_array().unwrap().clone()
    }
}

/// A pixel, with what FFmpeg makes of pure blue called pure blue.
fn at(rgb: &[u8], x: usize, y: usize) -> [u8; 3] {
    let px: [u8; 3] = rgb[(y * W + x) * 3..][..3].try_into().unwrap();
    px.map(|v| if v == 254 { 255 } else { v })
}

fn near(a: [u8; 3], b: [u8; 3], by: i32) -> bool {
    a.iter().zip(b).all(|(a, b)| (*a as i32 - b as i32).abs() <= by)
}

const BLUE: [u8; 3] = [0, 0, 255];
const RED: [u8; 3] = [255, 0, 0];

fn clip(id: &str, media: &str, track: u32, start: i64, duration: i64) -> Value {
    json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": start, "duration": duration })
}

#[test]
fn a_logo_lies_over_video_and_lets_it_through() {
    let mut s = Studio::new("logo");
    let (blue, logo) = (s.import("blue.mkv"), s.import("logo.png"));
    // Longer than any source: a picture is as long as it is wanted. It keeps its shape.
    let done = s.edit(json!([clip("v", &blue, 0, 0, 4), clip("logo", &logo, 1, 0, 60), { "op": "set_transform", "clip": "logo", "scale": 0.5, "x": 60, "y": -40 }]));
    assert_eq!((&done["ops"][1]["still"], &done["ops"][1]["framing"]), (&json!(true), &json!("fit")));
    // 40 x 20 fits the canvas at 320 x 160; half of that about (220, 50).
    let rgb = s.frame(30);
    assert_eq!((at(&rgb, 150, 50), at(&rgb, 215, 50)), (RED, RED), "its solid half");
    assert_eq!((at(&rgb, 226, 50), at(&rgb, 290, 50)), (BLUE, BLUE), "its clear half");
    assert_eq!((at(&rgb, 135, 50), at(&rgb, 180, 95)), (BLUE, BLUE), "beside it");
    // Where the video has ended it is over black.
    let rgb = s.frame(1000);
    assert_eq!((at(&rgb, 180, 50), at(&rgb, 260, 50)), (RED, [0; 3]));

    // Filling the canvas it still covers nothing where it is clear, and words can go under and over it.
    let wide = s.import("wide.png");
    s.edit(json!([{ "op": "remove_clip", "id": "logo" }, clip("wide", &wide, 1, 0, 4),
        { "op": "add_vector", "id": "under", "path": "M0 60H320V80H0Z", "fill": "#00ff00", "start": 0, "duration": 4, "below_track": 1 },
        { "op": "add_vector", "id": "over", "path": "M0 120H320V140H0Z", "fill": "#ffff00", "start": 0, "duration": 4 }]));
    let rgb = s.frame(10);
    assert_eq!([(80, 20), (240, 20), (80, 70), (240, 70), (80, 130), (240, 130)].map(|(x, y)| at(&rgb, x, y)), [RED, BLUE, RED, [0, 255, 0], [255, 255, 0], [255, 255, 0]]);
    // Faded, blurred, masked and with an effect, it is still clear where it was.
    for (ops, solid) in [
        (json!([{ "op": "set_transform", "clip": "wide", "opacity": 0.5 }]), [128, 0, 127]),
        (json!([{ "op": "add_effect", "clip": "wide", "effect": "blur", "radius": 6 }]), RED),
        (json!([{ "op": "add_effect", "clip": "wide", "effect": "colour_adjust", "params": { "saturation": 1 } }]), RED),
        (json!([{ "op": "set_mask", "clip": "wide", "mask": { "path": "M0 0H320V40H0Z" } }]), RED),
    ] {
        s.edit(ops);
        let rgb = s.frame(10);
        assert!(near(at(&rgb, 80, 20), solid, 1) && near(at(&rgb, 300, 20), BLUE, 1), "{solid:?}: {:?} {:?}", at(&rgb, 80, 20), at(&rgb, 300, 20));
        s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    }
    // A live preview shows the same, and keeps no decoder for the picture.
    let film = s.ws.live_film(P, None).unwrap();
    let live = s.ws.live_frame(&film, 10, (W as u32, H as u32)).unwrap();
    assert!(live.chunks_exact(live.len() / (W * H)).zip(s.frame(10).chunks_exact(3)).all(|(a, b)| near(a[..3].try_into().unwrap(), b.try_into().unwrap(), 2)));
    s.ws.live_ahead(&film, 10, || false).unwrap();
    assert!(s.ws.live_held().0 <= 1, "{:?}", s.ws.live_held());
    s.ws.live_rest();
    // A film with it renders like its frames.
    let range = s.ws.render_range(P, "r.mkv", None, Some(Time::ZERO), Some(Time::int(1)), false, true).unwrap();
    let clean = s.ws.render_range_clean(P, "c.mkv", None, Some(Time::ZERO), Some(Time::int(1)), false, true).unwrap();
    assert_eq!(range.frame_hashes, clean.frame_hashes);
}

#[test]
fn a_picture_is_cut_and_trimmed_like_a_clip_without_an_end() {
    let mut s = Studio::new("cut");
    let green = s.import("green.png");
    // A place in its source means nothing.
    let mut op = clip("p", &green, 0, 2, 2);
    op["source_in"] = json!(7);
    s.edit(json!([op, { "op": "set_keyframes", "clip": "p", "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": 2, "value": 2 }] }]));
    // Outward at both ends, far past what a source would have.
    s.edit(json!([{ "op": "trim_clip", "id": "p", "edge": "start", "to": 0 }, { "op": "trim_clip", "id": "p", "edge": "end", "to": 90 }]));
    let c = &s.clips()[0];
    assert_eq!((&c["start"], &c["duration"], &c["source_in"], &c["still"]), (&json!("0"), &json!("90"), &json!("-2"), &json!(true)));
    assert_eq!(c["keyframes"][0]["keys"][0]["at"], json!("2"), "keys stay where they were in time");
    // In two and whole again, and undone to the start.
    let whole = s.clips();
    s.edit(json!([{ "op": "split_clip", "id": "p", "at": 30, "new_id": "q" }]));
    assert_eq!((&s.clips()[0]["source_in"], &s.clips()[1]["source_in"]), (&json!("-2"), &json!("28")), "its own clock goes on");
    s.edit(json!([{ "op": "trim_clip", "id": "q", "edge": "start", "to": 31 }, { "op": "trim_clip", "id": "q", "edge": "start", "to": 30 }]));
    s.edit(json!([{ "op": "join_clips", "id": "p", "next": "q" }]));
    assert_eq!(s.clips(), whole);
    while let Ok(done) = s.call("edit_undo", json!({ "expected_revision": s.head })) {
        s.head = done["revision"].as_i64().unwrap();
    }
    assert!(s.clips().is_empty());
    s.call("edit_redo", json!({ "expected_revision": s.head })).unwrap();
    s.call("project_replay", json!({})).unwrap();
    // Taken away and put back by undo it is a picture still.
    s.head += 1;
    s.edit(json!([{ "op": "clear_keyframes", "clip": "p", "property": "scale" }, { "op": "set_transform", "clip": "p", "framing": "stretch" }]));
    s.edit(json!([{ "op": "remove_clip", "id": "p" }]));
    s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    assert_eq!(s.clips()[0]["still"], json!(true));
    s.edit(json!([{ "op": "trim_clip", "id": "p", "edge": "end", "to": 500 }]));

    let blue = s.import("blue.mkv");
    let mut wrong = clip("x", &blue, 1, 0, 1);
    wrong["still"] = json!(true);
    for (op, why) in [
        (wrong, "still is set by the engine"),
        (clip("x", &blue, 1, 0, 9), "shorten the clip"),
        (json!({ "op": "add_clip", "media": green, "stream": "audio", "start": 0, "duration": 1 }), "no audio"),
        (json!({ "op": "set_mask", "clip": "p", "mask": { "matte": green } }), "a matte is a video"),
    ] {
        let said = s.refused(json!([op]));
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn an_effect_goes_on_through_a_split_or_a_trim() {
    let mut s = Studio::new("clock");
    let green = s.import("green.png");
    let clock = "/* tomada effect\n{ \"name\": \"clock\", \"version\": \"1\", \"description\": \"d\", \"use_when\": \"u\", \"fails_when\": \"f\",\n\"kind\": \"filter\", \"inputs\": [\"picture\", \"time\"], \"params\": [] }\n*/\nfn effect(uv: vec2f) -> vec4f { return vec4f(vec3f((time + 2.0) / 8.0), sample(uv).a); }\n";
    s.call("effect_create", json!({ "source": clock })).unwrap();
    s.edit(json!([clip("p", &green, 0, 2, 4), { "op": "add_effect", "clip": "p", "effect": "clock" }]));
    let shown = |s: &mut Studio| -> Vec<Vec<u8>> { [60, 86, 90, 120, 124, 179].map(|k| s.frame(k)).to_vec() };
    let whole = shown(&mut s);
    assert!(whole.windows(2).all(|w| w[0] != w[1]), "it changes");
    let first = s.clips();
    s.edit(json!([{ "op": "split_clip", "id": "p", "at": 3, "new_id": "q" }, { "op": "split_clip", "id": "q", "at": 4, "new_id": "r" }]));
    assert!(shown(&mut s) == whole, "in three");
    // Outward, where there was nothing, the clock runs back; what was there stays.
    s.edit(json!([{ "op": "trim_clip", "id": "p", "edge": "start", "to": 1 }, { "op": "trim_clip", "id": "r", "edge": "start", "to": 5 }, { "op": "trim_clip", "id": "r", "edge": "start", "to": 4 }]));
    assert!(shown(&mut s) == whole, "trimmed");
    assert!(s.frame(30) != s.frame(59));
    // One that does not go on from the other is not made one with it unseen.
    let apart = s.refused(json!([{ "op": "remove_clip", "id": "q" }, { "op": "move_clip", "id": "r", "start": 3 }, { "op": "join_clips", "id": "p", "next": "r" }]));
    assert!(apart.contains("does not go on in time"), "{apart}");
    for op in [json!({ "op": "split_clip", "id": "p", "at": 2, "source_in": 9 }), json!({ "op": "trim_clip", "id": "p", "edge": "start", "to": 2, "source_in": 9 })] {
        assert!(s.refused(json!([op])).contains("set by the engine"));
    }
    // An exported cut has a picture from its one place on; the clock is told beside it.
    s.ws.timeline_export(P, "cut.otio", None, false, false).unwrap();
    let cut: Value = serde_json::from_slice(&std::fs::read(s.root.0.join("cut.otio")).unwrap()).unwrap();
    let items: Vec<&Value> = cut["tracks"]["children"][0]["children"].as_array().unwrap().iter().filter(|c| c["OTIO_SCHEMA"] == json!("Clip.1")).collect();
    let told: Vec<(&Value, &Value)> = items.iter().map(|c| (&c["source_range"]["start_time"]["value"], &c["metadata"]["tomada"]["source_in"])).collect();
    assert_eq!(told, [(&json!(0.0), &json!("-1")), (&json!(0.0), &json!("1")), (&json!(0.0), &json!("2"))]);
    // An effect that does not read the time holds nothing apart.
    let mut still = Studio::new("untimed");
    let green = still.import("green.png");
    still.edit(json!([clip("p", &green, 0, 0, 6), { "op": "add_effect", "clip": "p", "effect": "colour_adjust", "params": { "exposure": 1 } }, { "op": "split_clip", "id": "p", "at": 2, "new_id": "q" }, { "op": "split_clip", "id": "q", "at": 4, "new_id": "r" }]));
    still.edit(json!([{ "op": "remove_clip", "id": "q" }, { "op": "move_clip", "id": "r", "start": 2 }, { "op": "join_clips", "id": "p", "next": "r" }]));
    assert_eq!(still.clips().len(), 1);
    // Every step back and forth, and from the log alone.
    let last = s.clips();
    for _ in 0..2 {
        s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    }
    assert_eq!(s.clips(), first);
    for _ in 0..2 {
        s.head = s.call("edit_redo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
    }
    assert_eq!(s.clips(), last);
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn a_matte_plays_on_a_picture() {
    let mut s = Studio::new("matte");
    // White up to x = 4n + 4 in its frame n, for two seconds.
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=black:s=320x180:r=30:d=2,format=gray,geq=lum='255*lt(X,4*N+4)'", "-c:v", "ffv1", "wipe.mkv"]);
    let (blue, green, wipe) = (s.import("blue.mkv"), s.import("green.png"), s.import("wipe.mkv"));
    s.edit(json!([clip("v", &blue, 0, 0, 4), clip("p", &green, 1, 1, 3), { "op": "set_mask", "clip": "p", "mask": { "matte": wipe } }]));
    let edge = |rgb: &[u8]| (0..W).filter(|x| near(at(rgb, *x, 90), [0, 255, 0], 2)).count();
    let right = |s: &mut Studio, what: &str| {
        for k in [31i64, 45, 30, 59, 60, 89, 90, 119] {
            // Past its end the matte holds its last frame.
            assert_eq!(edge(&s.frame(k)), 4 * (k as usize - 30).min(59) + 4, "{what}, frame {k}");
        }
    };
    right(&mut s, "whole");
    assert_eq!(s.clips()[1]["mask"]["on_picture"], json!(true), "an older engine calls the project newer");
    let said = s.ws.timeline_inspect(P, None, None, None).unwrap().warnings;
    assert!(said.iter().all(|w| !w.contains("matte")), "{said:?}");
    // A film of it, on one decoder, and frames apart from each other.
    let clean = s.ws.render_range_clean(P, "c.mkv", None, None, None, false, true).unwrap().frame_hashes.unwrap();
    let warm = s.ws.render_range(P, "r.mkv", None, None, None, false, true).unwrap().frame_hashes.unwrap();
    assert_eq!(clean, warm);
    for k in [30i64, 47, 90] {
        assert_eq!(tomada::state::sha256_hex(&s.frame(k)), clean[k as usize], "frame {k} of the film");
    }
    s.call("render_sheet", json!({ "output": "s.png", "frames": [31, 50, 80, 110] })).unwrap();
    // Cut, trimmed and put together again, each part goes on where it was.
    let before = s.head;
    s.edit(json!([{ "op": "split_clip", "id": "p", "at": 2, "new_id": "q" }, { "op": "trim_clip", "id": "q", "edge": "start", "to": "5/2" }, { "op": "trim_clip", "id": "q", "edge": "start", "to": 2 }]));
    right(&mut s, "cut");
    let done = s.call("render_compare", json!({ "a": before, "b": s.head })).unwrap();
    assert_eq!((&done["differing_frames"], &done["affected_frames"]), (&json!([]), &json!([])), "{done}");
    s.edit(json!([{ "op": "join_clips", "id": "p", "next": "q" }]));
    right(&mut s, "joined");
    let apart = s.refused(json!([{ "op": "split_clip", "id": "p", "at": 2, "new_id": "q" }, { "op": "trim_clip", "id": "q", "edge": "start", "to": 3 }, { "op": "move_clip", "id": "q", "start": 2 }, { "op": "join_clips", "id": "p", "next": "q" }]));
    assert!(apart.contains("does not go on in time"), "{apart}");
    // From another place in it, and off again with a shape.
    s.edit(json!([{ "op": "set_mask", "clip": "p", "mask": { "matte": wipe, "matte_start": "-1/3" } }]));
    assert_eq!(edge(&s.frame(35)), 4 * 15 + 4);
    // The live preview has a decoder for the matte alone.
    let film = s.ws.live_film(P, None).unwrap();
    for k in [35i64, 36, 50] {
        let live = s.ws.live_frame(&film, k, (W as u32, H as u32)).unwrap();
        // Three bytes a pixel from the cache, four from the card.
        let rgb: Vec<u8> = live.chunks_exact(live.len() / (W * H)).flat_map(|p| p[..3].to_vec()).collect();
        assert_eq!(edge(&rgb), 4 * (k as usize - 20) + 4, "live frame {k}");
    }
    s.ws.live_rest();
    s.edit(json!([{ "op": "set_mask", "clip": "p", "mask": { "path": "M0 0H100V180H0Z" } }]));
    assert_eq!((edge(&s.frame(35)), s.clips()[1]["mask"].get("on_picture")), (100, None));
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn a_dissolve_with_a_clear_picture_mixes_both() {
    let mut s = Studio::new("dissolve");
    let (blue, wide, green) = (s.import("blue.mkv"), s.import("wide.png"), s.import("green.png"));
    // Track 0: green throughout. Track 1: the half red picture to blue video, and back to the picture.
    s.edit(json!([clip("bed", &green, 0, 0, 6), clip("a", &wide, 1, 0, 2), clip("b", &blue, 1, 2, 2), clip("c", &wide, 1, 4, 2),
        { "op": "add_transition", "id": "in", "transition": "dissolve", "from": "a", "to": "b", "before": "1/2", "after": "1/2" },
        { "op": "add_transition", "id": "out", "transition": "dissolve", "from": "b", "to": "c", "before": "1/2", "after": "1/2" }]));
    let green = [0, 255, 0];
    for (k, solid, clear) in [
        (44, RED, green),
        (60, [128, 0, 128], [0, 128, 128]),
        (80, BLUE, BLUE),
        (120, [128, 0, 128], [0, 128, 128]),
        // Nearly over, the video is nearly gone from under the clear half: it does not vanish at the end.
        (134, [247, 0, 8], [0, 247, 8]),
        (136, RED, green),
    ] {
        let rgb = s.frame(k);
        assert!(near(at(&rgb, 80, 90), solid, 2) && near(at(&rgb, 240, 90), clear, 2), "frame {k}: {:?} and {:?}", at(&rgb, 80, 90), at(&rgb, 240, 90));
    }
    // The same with an effect on one side, and a blur and a mask on the other.
    s.edit(json!([{ "op": "add_effect", "clip": "a", "effect": "colour_adjust", "params": { "saturation": 1 } },
        { "op": "set_mask", "clip": "b", "mask": { "path": "M0 0H320V180H0Z" } }, { "op": "add_effect", "clip": "c", "effect": "blur", "radius": 3 }]));
    for k in [60, 120] {
        let rgb = s.frame(k);
        assert!(near(at(&rgb, 80, 90), [128, 0, 128], 2) && near(at(&rgb, 240, 90), [0, 128, 128], 2), "frame {k}: {:?} and {:?}", at(&rgb, 80, 90), at(&rgb, 240, 90));
    }
    let boxes = s.call("layer_inspect", json!({ "frame": 60 })).unwrap();
    assert_eq!(boxes["items"].as_array().unwrap().len(), 3);
}

/// A JPEG as a phone writes one held upright: lying, with a note of how it is to be turned.
fn turned(root: &Path, from: &str, to: &str, orientation: u8) {
    let jpeg = std::fs::read(root.join(from)).unwrap();
    let mut out = jpeg[..2].to_vec();
    out.extend([0xff, 0xe1, 0, 34]);
    out.extend(b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0");
    out.extend([orientation, 0, 0, 0, 0, 0, 0]);
    out.extend(&jpeg[2..]);
    std::fs::write(root.join(to), out).unwrap();
}

#[test]
fn a_photo_stands_upright_whatever_its_format() {
    let mut s = Studio::new("photo");
    // Four colours, one to a corner: red, green, blue, white from the top left.
    let corners = "color=c=red:s=1600x1200:d=1,format=rgb24,geq=r='255*(lt(X,800)*lt(Y,600)+gte(X,800)*gte(Y,600))':g='255*(gte(X,800))':b='255*gte(Y,600)'";
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", corners, "-frames:v", "1", "-q:v", "2", "-pix_fmt", "yuvj420p", "photo.jpg"]);
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", corners, "-frames:v", "1", "-c:v", "libwebp", "-quality", "95", "photo.webp"]);
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", corners, "-frames:v", "1", "-pix_fmt", "rgb48be", "deep.png"]);
    let (red, green, blue, white) = (RED, [0, 255, 0], BLUE, [255, 255, 255]);
    // Top left, top right, bottom left, bottom right as they are to be seen.
    let mut files = vec![("photo.jpg".to_string(), [red, green, blue, white]), ("photo.webp".into(), [red, green, blue, white]), ("deep.png".into(), [red, green, blue, white])];
    for (o, seen) in [
        (1, [red, green, blue, white]),
        (2, [green, red, white, blue]),
        (3, [white, blue, green, red]),
        (4, [blue, white, red, green]),
        (5, [red, blue, green, white]),
        (6, [blue, red, white, green]),
        (7, [white, green, blue, red]),
        (8, [green, white, red, blue]),
    ] {
        let name = format!("turned{o}.jpg");
        turned(&s.root.0, "photo.jpg", &name, o);
        files.push((name, seen));
    }
    for (name, seen) in files {
        let info = s.call("media_import", json!({ "path": name })).unwrap();
        let upright = !name.starts_with("turned") || name.as_bytes()[6] < b'5';
        let size = [&info["video"]["width"], &info["video"]["height"]].map(|v| v.as_u64().unwrap());
        assert_eq!(size, if upright { [1600, 1200] } else { [1200, 1600] }, "{name}");
        assert_eq!(info["video"]["still"]["clear"], json!(false));
        let mut op = clip("p", info["hash"].as_str().unwrap(), 0, 0, 1);
        op["framing"] = json!("stretch");
        s.edit(json!([op]));
        let rgb = s.frame(0);
        let got = [(40, 40), (280, 40), (40, 140), (280, 140)].map(|(x, y)| at(&rgb, x, y));
        assert!(got.iter().zip(seen).all(|(a, b)| near(*a, b, 6)), "{name}: {got:?} for {seen:?}");
        s.edit(json!([{ "op": "remove_clip", "id": "p" }]));
    }
}

#[test]
fn a_large_photo_is_drawn_smoothly_and_kept_small() {
    let mut s = Studio::new("large");
    // Lines one pixel wide: drawn small, they are an even grey.
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=c=black:s=6400x3600:d=1,format=gray,geq=lum='255*mod(X,2)'", "-frames:v", "1", "lines.png"]);
    let lines = s.import("lines.png");
    s.edit(json!([clip("p", &lines, 0, 0, 2), { "op": "set_keyframes", "clip": "p", "property": "scale", "keys": [{ "at": 0, "value": 0.3 }, { "at": 1, "value": 1 }] }]));
    for k in [0, 7, 15, 40] {
        let rgb = s.frame(k);
        let row: Vec<u8> = (120..200).map(|x| at(&rgb, x, 90)[0]).collect();
        assert!(row.iter().all(|v| (126..=130).contains(v)), "frame {k}: {row:?}");
    }
    assert!(s.ws.source_frames_held().0 < 1 << 20, "{:?}", s.ws.source_frames_held());

    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=c=black:s=9000x8000:d=1,format=gray", "-frames:v", "1", "huge.png"]);
    let e = s.call("media_import", json!({ "path": "huge.png" })).unwrap_err();
    assert!(e.code == Code::Media && e.message.contains("smaller copy"), "{}", e.message);
}

#[test]
fn the_way_to_a_picture_is_told_where_agents_looked() {
    let mut s = Studio::new("told");
    std::fs::write(s.root.0.join("broken.png"), &std::fs::read(s.root.0.join("wide.png")).unwrap()[..200]).unwrap();
    std::fs::write(s.root.0.join("words.jpg"), "no picture").unwrap();
    std::fs::copy(s.root.0.join("logo.png"), s.root.0.join("really a png.jpg")).unwrap();
    for (file, why) in [("broken.png", "damaged"), ("words.jpg", "PNG, JPEG and WebP")] {
        let e = s.call("media_import", json!({ "path": file })).unwrap_err();
        assert!(e.message.contains(why), "{file}: {}", e.message);
    }
    assert_eq!(s.call("media_import", json!({ "path": "really a png.jpg" })).unwrap()["video"]["codec"], json!("png"));
    let asset = s.call("asset_import", json!({ "path": "logo.png", "kind": "image" })).unwrap()["hash"].clone();
    let e = s.call("asset_import", json!({ "path": "logo.png", "kind": "svg" })).unwrap_err().message;
    let vector = s.refused(json!([{ "op": "add_vector", "svg": asset, "x": 0, "y": 0 }]));
    for said in [&e, &vector] {
        assert!(said.contains("media_import") && said.contains("add_clip"), "{said}");
    }
    // The same file as an asset and as media.
    let hash = s.import("logo.png");
    assert_eq!(json!(hash), asset);
    s.edit(json!([clip("p", &hash, 0, 0, 1)]));
    let start = s.call("project_status", json!({ "detail": "start" })).unwrap();
    assert!(start["media"].as_array().unwrap().iter().any(|m| m["name"] == "logo.png" && m["picture"] == json!(true)));
    let cut = s.call("timeline_export", json!({ "output": "cut.otio" })).unwrap();
    assert!(cut["report"]["approximated"].to_string().contains("holds still"), "{cut}");
    let e = s.call("matte_make", json!({ "clip": "p" })).unwrap_err().message;
    assert!(e.contains("is a picture"), "{e}");
}

/// A card of a photo and a panel, moved as docs/pictures.md says: the photo stays in its place on the panel.
#[test]
fn a_photo_moves_with_the_words_of_its_card() {
    let mut s = Studio::new("card");
    let green = s.import("green.png");
    s.edit(json!([
        clip("photo", &green, 0, 0, 3),
        // Rests 80 x 45 about (130, 100): the panel frames it, 10 pixels on every side, and is drawn below it.
        { "op": "add_vector", "id": "panel", "path": "M80 67.5H180V132.5H80Z", "fill": "#ff0000", "start": 0, "duration": 3, "group": "card", "below_track": 0 },
        { "op": "set_group", "group": "card", "keyframes": [
            { "property": "position", "keys": [{ "at": 1, "value": { "x": 0, "y": 0 } }, { "at": 2, "value": { "x": 60, "y": -40 }, "ease": "smooth" }] },
            { "property": "scale", "keys": [{ "at": 1, "value": 1 }, { "at": 2, "value": 2, "ease": "smooth" }] }] },
        { "op": "set_keyframes", "clip": "photo", "property": "position", "keys": [{ "at": 1, "value": { "x": -30, "y": 10 } }, { "at": 2, "value": { "x": 0, "y": -20 }, "ease": "smooth" }] },
        { "op": "set_keyframes", "clip": "photo", "property": "scale", "keys": [{ "at": 1, "value": 0.25 }, { "at": 2, "value": 0.5, "ease": "smooth" }] },
    ]));
    for (k, scale) in [(0, 1.0), (30, 1.0), (45, 1.5), (52, 0.0), (60, 2.0), (80, 2.0)] {
        let rgb = s.frame(k);
        // Along the middle row of the photo: red, green, red, with as much red on either side.
        let middle = (0..H).filter(|y| (0..W).any(|x| at(&rgb, x, *y) == [0, 255, 0])).collect::<Vec<_>>();
        let y = middle[middle.len() / 2];
        let run = |color: [u8; 3]| (0..W).filter(|x| at(&rgb, *x, y) == color).collect::<Vec<_>>();
        let (red, green) = (run(RED), run([0, 255, 0]));
        let (left, right) = (green[0] as i32 - red[0] as i32, *red.last().unwrap() as i32 - *green.last().unwrap() as i32);
        assert!((left - right).abs() <= 1, "frame {k}: {left} and {right}");
        assert!(scale == 0.0 || (left as f64 - 10.0 * scale).abs() <= 1.0, "frame {k}: {left} at {scale}");
    }
}

/// Rings finer than a pixel of the canvas: passed over they flicker, taken together they are grey.
#[test]
fn a_small_logo_with_an_effect_is_as_smooth_as_without() {
    let mut s = Studio::new("small");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=c=white:s=1440x1440:d=1,format=rgba,geq=r=255:g=255:b=255:a='255*lt(mod(hypot(X-720,Y-720),24),12)*lt(hypot(X-720,Y-720),700)'", "-frames:v", "1", "rings.png"]);
    let (blue, rings) = (s.import("blue.mkv"), s.import("rings.png"));
    let film = |s: &mut Studio, scale: f64, rotation: f64, effect: Value| {
        let mut ops = vec![json!({ "op": "remove_clip", "id": "l" }), clip("l", &rings, 1, 0, 1), json!({ "op": "set_transform", "clip": "l", "scale": scale, "x": 60.3, "y": -20.6, "rotation": rotation })];
        ops.extend(Some(effect).filter(|e| !e.is_null()));
        s.edit(json!(ops));
        s.frame(3)
    };
    s.edit(json!([clip("v", &blue, 0, 0, 1), clip("l", &rings, 1, 0, 1)]));
    let looks = [json!({ "op": "add_effect", "clip": "l", "effect": "colour_adjust", "params": { "saturation": 0 } }), json!({ "op": "add_effect", "clip": "l", "effect": "blur", "radius": 0.5 })];
    // On average half of what it was, and less, when every second pixel or more was passed over.
    for (scale, rotation, most) in [(0.12, 0.0, 0.05), (0.25, 30.0, 0.05), (0.3, 0.0, 0.8), (0.45, 45.0, 2.0)] {
        let bare = film(&mut s, scale, rotation, Value::Null);
        for look in &looks {
            let with = film(&mut s, scale, rotation, look.clone());
            let off = bare.iter().zip(&with).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / bare.len() as f64;
            assert!(off <= most, "{scale} {rotation} {}: {off:.3} on average", look["effect"]);
        }
    }
}

/// A transition by an effect file between a clear picture and another shows what is below where both are clear.
#[test]
fn a_clear_picture_stays_clear_in_a_block_wipe() {
    let mut s = Studio::new("wipe");
    let (green, wide) = (s.import("green.png"), s.import("wide.png"));
    s.edit(json!([clip("bed", &green, 0, 0, 4), clip("a", &wide, 1, 0, 2), clip("b", &wide, 1, 2, 2),
        { "op": "set_transform", "clip": "b", "rotation": 180 },
        { "op": "add_transition", "id": "t", "transition": "block_wipe", "from": "a", "to": "b", "before": "1/2", "after": "1/2" }]));
    // On the left a is red and b clear, on the right the other way round: every pixel is one or the other.
    for k in [46, 60, 73] {
        let rgb = s.frame(k);
        let pure = |px: [u8; 3]| near(px, RED, 3) || near(px, [0, 255, 0], 3);
        let odd = (0..W * H).filter(|i| !pure(at(&rgb, i % W, i / W))).count();
        assert!(odd < W * H / 20, "frame {k}: {odd} pixels are neither");
    }
    let rgb = s.frame(60);
    let left = (0..W / 2).flat_map(|x| (0..H).map(move |y| (x, y))).filter(|(x, y)| near(at(&rgb, *x, *y), [0, 255, 0], 3)).count();
    assert!(left > W * H / 50, "b has opened, and is clear there: {left}");
}

/// Photos of different shapes: what lies beside the one coming in goes little by little, not at the end.
#[test]
fn a_dissolve_between_photos_of_other_shapes_leaves_nothing_behind() {
    let mut s = Studio::new("shapes");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=c=0xff0000:s=90x180:d=1,format=rgb24", "-frames:v", "1", "-pix_fmt", "rgb24", "tall.png"]);
    let (blue, green, tall) = (s.import("blue.mkv"), s.import("green.png"), s.import("tall.png"));
    s.edit(json!([clip("a", &green, 0, 0, 2), clip("b", &tall, 0, 2, 2), clip("v", &blue, 0, 4, 2), clip("c", &tall, 0, 6, 2),
        { "op": "add_transition", "id": "photos", "transition": "dissolve", "from": "a", "to": "b", "before": "1/2", "after": "1/2" },
        { "op": "add_transition", "id": "film", "transition": "dissolve", "from": "v", "to": "c", "before": "1/2", "after": "1/2" }]));
    for (first, gone) in [(45, [0, 255, 0]), (165, BLUE)] {
        for (k, left) in [(first, 1.0), (first + 15, 0.5), (first + 29, 1.0 / 30.0), (first + 30, 0.0)] {
            let rgb = s.frame(k);
            let side = gone.map(|v: u8| (v as f64 * left).round() as u8);
            let middle = [(255.0 * (1.0 - left)).round() as u8, side[1], side[2]];
            assert!(near(at(&rgb, 20, 90), side, 2) && near(at(&rgb, 160, 90), middle, 2), "frame {k}: {:?} and {:?} for {side:?} and {middle:?}", at(&rgb, 20, 90), at(&rgb, 160, 90));
        }
    }
}

#[test]
fn each_pixel_counts_for_what_of_it_shows() {
    let s = Studio::new("shares");
    // Lines a pixel wide, two thirds as large: each covers one and a half of them.
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=c=black:s=60x60:d=1,format=gray,geq=lum='255*mod(X,2)'", "-frames:v", "1", "across.png"]);
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "color=c=black:s=60x60:d=1,format=gray,geq=lum='255*mod(Y,2)'", "-frames:v", "1", "down.png"]);
    for (file, across) in [("across.png", true), ("down.png", false)] {
        let path = s.root.0.join(file);
        let (info, _) = tomada::media::probe(&path, "", file, file, 0).unwrap();
        let small = tomada::still::read(&path, info.video.as_ref().unwrap(), (40, 40)).unwrap();
        let along: Vec<u8> = (0..40).map(|i| small.data[if across { 7 * 40 + i } else { i * 40 + 7 } * 4]).collect();
        // Black and half of a white one, the other half and black; then white and half a black one, and so on.
        assert!(along.iter().enumerate().all(|(i, v)| *v == if i % 4 < 2 { 85 } else { 170 }), "{file}: {along:?}");
        let same = tomada::still::read(&path, info.video.as_ref().unwrap(), (60, 60)).unwrap();
        assert!((0..60).all(|i| same.data[if across { i } else { i * 60 } * 4] == if i % 2 == 0 { 0 } else { 255 }), "{file} at its own size");
    }
}

#[test]
fn half_a_picture_is_refused_and_more_than_one_is_not() {
    let mut s = Studio::new("half");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "testsrc2=s=800x600:d=1", "-frames:v", "1", "-pix_fmt", "yuvj420p", "-q:v", "3", "whole.jpg"]);
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "testsrc2=s=800x600:d=1", "-frames:v", "1", "-c:v", "libwebp", "whole.webp"]);
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "testsrc2=s=800x600:d=1", "-frames:v", "1", "whole.png"]);
    for kind in ["jpg", "png", "webp"] {
        let bytes = std::fs::read(s.root.0.join(format!("whole.{kind}"))).unwrap();
        s.import(&format!("whole.{kind}"));
        std::fs::write(s.root.0.join(format!("half.{kind}")), &bytes[..bytes.len() / 2]).unwrap();
        let e = s.call("media_import", json!({ "path": format!("half.{kind}") })).unwrap_err();
        assert!(e.code == Code::Media, "{kind}: {}", e.message);
    }
    // Phones write a second, smaller picture after the first, and some write a few bytes of their own.
    let whole = std::fs::read(s.root.0.join("whole.jpg")).unwrap();
    for (name, more) in [("two.jpg", &whole[..]), ("tail.jpg", b"SEFH\x01\x02\x03\x04")] {
        std::fs::write(s.root.0.join(name), [&whole[..], more].concat()).unwrap();
        s.import(name);
    }
}

/// A live preview of a film with photos: they take no decoder, are read once and beside it, and a soft frame does not wait.
#[test]
fn a_live_preview_reads_a_picture_once() {
    let mut s = Studio::new("live");
    ffmpeg(&s.root.0, &["-f", "lavfi", "-i", "testsrc2=s=3000x2000:d=1", "-frames:v", "1", "-pix_fmt", "yuvj420p", "photo.jpg"]);
    let (blue, photo, logo) = (s.import("blue.mkv"), s.import("photo.jpg"), s.import("logo.png"));
    s.edit(json!([clip("v", &blue, 0, 0, 4), clip("photo", &photo, 1, 1, 3), clip("logo", &logo, 2, 0, 4),
        { "op": "set_transform", "clip": "logo", "scale": 0.2, "x": 100, "y": -60 },
        { "op": "set_transform", "clip": "photo", "scale": 0.6 }]));
    s.ws.watch_live();
    let film = s.ws.live_film(P, None).unwrap();
    s.ws.live_copies(&film, 0, true).unwrap();
    let begun = std::time::Instant::now();
    let wait = |s: &Studio, what: &str| {
        assert!(begun.elapsed() < std::time::Duration::from_secs(60), "{what}: {:?} {:?}", s.ws.pictures_held(), s.ws.live_copied());
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    while s.ws.pictures_held().1 < 2 {
        wait(&s, "the pictures");
    }
    // Scrubbing: a soft frame, over a photo as elsewhere, as soon as there is a copy of it. How many
    // copies there are doesn't say of which frames.
    for frame in [100, 40, 80, 10, 60] {
        while s.ws.live_soft(&film, frame, (W as u32, H as u32)).unwrap().is_none() {
            wait(&s, &format!("frame {frame}"));
        }
    }
    for frame in 35..60 {
        s.ws.live_frame(&film, frame, (W as u32, H as u32)).unwrap();
    }
    s.ws.live_ahead(&film, 60, || false).unwrap();
    let (bytes, count, read) = s.ws.pictures_held();
    assert_eq!((count, read), (2, 2), "each read once, {bytes} bytes");
    assert!(s.ws.live_held().0 <= 1, "only the video has a decoder: {:?}", s.ws.live_held());
    s.ws.live_rest();
    assert_eq!(s.ws.pictures_held().1, 0);
}
