//! A group drawn as one picture: its opacity and its effects are of all of it
//! together, footage included. The tests work out what a frame must be from
//! frames drawn without a fade. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{CacheConfig, Code, Request, Workspace};

const P: &str = "film.toma";
const W: usize = 96;
const H: usize = 54;

struct Studio {
    ws: Workspace,
    root: PathBuf,
    head: i64,
    film: String,
    logo: String,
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
    /// A project of ten frames a second, a film with picture and sound, and a logo that is clear on its right half.
    fn new(name: &str) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-group-picture-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        ffmpeg(&root, &["-f", "lavfi", "-i", "testsrc2=size=96x54:rate=10:duration=20", "-f", "lavfi", "-i", "sine=sample_rate=48000:duration=20", "-c:v", "ffv1", "-pix_fmt", "bgr0", "-c:a", "pcm_s16le", "film.mkv"]);
        ffmpeg(&root, &["-f", "lavfi", "-i", "color=c=0xff0000:s=60x40:d=1,format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255*lt(X,30)'", "-frames:v", "1", "logo.png"]);
        let ws = Workspace::with_cache(&root, CacheConfig { dir: Some(root.join("cache")), ..Default::default() }).unwrap();
        let mut s = Studio { ws, root, head: 0, film: String::new(), logo: String::new() };
        s.call("project_create", json!({ "width": W, "height": H, "frame_rate": 10 })).unwrap();
        s.film = s.import("film.mkv");
        s.logo = s.import("logo.png");
        s
    }

    fn import(&mut self, file: &str) -> String {
        self.call("media_import", json!({ "path": file })).unwrap()["hash"].as_str().unwrap().to_string()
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

    fn step(&mut self, tool: &str) {
        self.head = self.call(tool, json!({ "expected_revision": self.head })).unwrap()["revision"].as_i64().unwrap();
    }

    fn hash(&mut self) -> Value {
        self.call("project_status", json!({})).unwrap()["state_hash"].clone()
    }

    /// The pixels of a frame, the same with the cache as without it.
    fn frame(&mut self, k: i64) -> Vec<u8> {
        let clean = self.ws.render_frame_pixels_clean(P, None, k).unwrap().1;
        for _ in 0..2 {
            assert!(self.ws.render_frame_pixels(P, None, k).unwrap().1 == clean, "frame {k} from the cache");
        }
        clean
    }

    /// Give a group an opacity that holds, or none.
    fn fade(&mut self, group: &str, opacity: Option<f64>) {
        let keys: Vec<Value> = opacity.iter().map(|o| json!({ "at": 0, "value": o })).collect();
        self.edit(json!([{ "op": "set_group", "group": group, "keyframes": [{ "property": "opacity", "keys": keys }] }]));
    }

    /// Frame `k` with a group at half: half of it as it is and half of what it covers.
    fn fades_as_one(&mut self, group: &str, k: i64) {
        let full = self.frame(k);
        self.edit(json!([{ "op": "set_group", "group": group, "hidden": true }]));
        let without = self.frame(k);
        self.edit(json!([{ "op": "set_group", "group": group, "hidden": false }]));
        assert!(full != without, "frame {k}: {group} is there");
        for part in [0.5, 0.2] {
            self.fade(group, Some(part));
            let faded = self.frame(k);
            for (i, now) in faded.iter().enumerate() {
                let want = full[i] as f64 * part + without[i] as f64 * (1.0 - part);
                assert!((*now as f64 - want).abs() <= 2.0, "{group} at {part}, frame {k}, pixel {:?}: {now}, not {want:.1}", ((i / 3) % W, i / 3 / W));
            }
        }
        self.fade(group, Some(0.0));
        assert!(self.frame(k) == without, "{group} at 0, frame {k}");
        self.fade(group, Some(1.0));
        assert!(near(&self.frame(k), &full, 1), "{group} at 1, frame {k}");
        self.fade(group, None);
        assert!(self.frame(k) == full);
    }
}

fn near(a: &[u8], b: &[u8], by: u8) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= by)
}

fn block(id: &str, x: i64, y: i64, fill: &str, group: Option<&str>) -> Value {
    json!({ "op": "add_vector", "id": id, "path": "M0 0H40V24H0Z", "fill": fill, "x": x, "y": y, "start": 0, "duration": 8, "group": group })
}

fn clip(id: &str, media: &str, track: u32, start: Value, duration: Value) -> Value {
    json!({ "op": "add_clip", "id": id, "media": media, "stream": "video", "track": track, "start": start, "source_in": track * 2, "duration": duration })
}

#[test]
fn layers_that_overlap_do_not_show_through_and_others_are_as_before() {
    let mut s = Studio::new("layers");
    let film = s.film.clone();
    s.edit(json!([clip("v", &film, 0, json!(0), json!(8)), block("a", 10, 10, "#ff0000", Some("card")), block("b", 30, 20, "#00ff00", Some("card"))]));
    s.fades_as_one("card", 5);
    // Apart from each other, each is drawn with the group's opacity as it always was, to the bit.
    s.edit(json!([{ "op": "update_vector", "id": "b", "x": 52, "y": 28 }]));
    s.fade("card", Some(0.4));
    let group = s.frame(5);
    s.fade("card", None);
    s.edit(json!([{ "op": "update_vector", "id": "a", "opacity": 0.4 }, { "op": "update_vector", "id": "b", "opacity": 0.4 }]));
    assert!(s.frame(5) == group);
}

#[test]
fn a_part_with_footage_fades_as_one_picture() {
    let mut s = Studio::new("footage");
    let (film, logo) = (s.film.clone(), s.logo.clone());
    // Of everything something: a picture in the picture with a mask, one that is blurred, a photo that is clear in
    // part, two with a dissolve, words with a blur of their own, and a group inside it.
    s.edit(json!([
        clip("under", &film, 0, json!(0), json!(8)),
        clip("full", &film, 1, json!(0), json!(3)),
        clip("next", &film, 1, json!(3), json!(5)),
        { "op": "add_transition", "id": "mix", "transition": "dissolve", "from": "full", "to": "next", "before": "1/2", "after": "1/2" },
        clip("small", &film, 2, json!(0), json!(8)),
        { "op": "set_transform", "clip": "small", "scale": 0.5, "x": 12, "y": -6, "rotation": 10, "opacity": 0.8 },
        { "op": "set_mask", "clip": "small", "mask": { "path": "M10 5H80V45H10Z", "feather": 6 } },
        clip("soft", &film, 3, json!(0), json!(8)),
        { "op": "set_transform", "clip": "soft", "scale": 0.3, "x": -30, "y": 14 },
        { "op": "add_effect", "clip": "soft", "effect": "blur", "radius": 6 },
        clip("photo", &logo, 4, json!(0), json!(8)),
        { "op": "set_transform", "clip": "photo", "scale": 0.5, "x": 20, "y": 10 },
        { "op": "add_text", "id": "word", "text": "ONE", "font": "DM Sans 700", "size_px": 26, "x": 20, "y": 40, "start": 0, "duration": 8, "group": "part/title" },
        { "op": "add_effect", "layer": "word", "effect": "glow" },
        block("bar", 15, 30, "#2040ff", Some("part/title")),
        { "op": "group_range", "group": "part", "clips": ["full", "next", "small", "soft", "photo"] },
        block("over", 50, 2, "#ffffff", None)
    ]));
    for k in [5, 30, 60] {
        s.fades_as_one("part", k);
    }
    // One in the other, both faded: what the inner leaves is faded once more.
    s.fade("part/title", Some(0.5));
    s.fades_as_one("part", 5);
    s.fade("part/title", None);
    s.call("project_replay", json!({})).unwrap();
}

/// What is drawn by passes of its own: two pictures that a transition makes into one, a photo mixed with a video, and a
/// mask that keeps its own background, soft.
#[test]
fn transitions_and_soft_backgrounds_are_part_of_the_picture() {
    let mut s = Studio::new("passes");
    let (film, logo) = (s.film.clone(), s.logo.clone());
    s.edit(json!([
        clip("under", &film, 0, json!(0), json!(8)),
        clip("one", &film, 1, json!(0), json!(2)),
        clip("two", &film, 1, json!(2), json!(2)),
        clip("photo", &logo, 1, json!(4), json!(2)),
        { "op": "add_transition", "id": "wipe", "transition": "block_wipe", "from": "one", "to": "two", "before": "1/2", "after": "1/2" },
        { "op": "add_transition", "id": "mix", "transition": "dissolve", "from": "two", "to": "photo", "before": "1/2", "after": "1/2" },
        clip("masked", &film, 2, json!(0), json!(6)),
        { "op": "set_transform", "clip": "masked", "scale": 0.4, "x": 20, "y": 8 },
        { "op": "set_mask", "clip": "masked", "mask": { "path": "M20 10H60V40H20Z", "background_blur": 8 } },
        { "op": "group_range", "group": "part", "clips": ["one", "two", "photo", "masked"] }
    ]));
    for k in [10, 20, 22, 38, 41, 50] {
        s.fades_as_one("part", k);
    }
}

#[test]
fn the_keys_of_a_group_move_its_clips_as_their_own_would() {
    let mut s = Studio::new("move");
    let film = s.film.clone();
    s.edit(json!([
        clip("under", &film, 0, json!(0), json!(8)),
        clip("a", &film, 1, json!(0), json!(8)),
        { "op": "set_transform", "clip": "a", "scale": 0.5, "x": 10, "y": 6 },
        { "op": "group_range", "group": "part", "clips": ["a"] }
    ]));
    let plain = s.frame(20);
    let set = |keys: Value| json!([{ "op": "set_group", "group": "part", "keyframes": keys, "anchor": { "x": -10, "y": 4 } }]);
    let one = |property: &str, value: Value| json!({ "property": property, "keys": [{ "at": 0, "value": value }] });
    s.edit(set(json!([one("position", json!({ "x": 7, "y": -3 })), one("scale", json!(1.5)), one("rotation", json!(90))])));
    let grouped = s.frame(20);
    // A file for another editor has the clip and says what it leaves out.
    let left = s.ws.timeline_export(P, "cut.otio", None, false, false).unwrap().report.dropped;
    assert!(left.iter().any(|n| n.item == "group part" && n.note.starts_with("its keyframes are not part of a cuts-only export")), "{left:?}");
    s.edit(json!([{ "op": "set_group", "group": "part", "anchor": null, "keyframes": [{ "property": "position", "keys": [] }, { "property": "scale", "keys": [] }, { "property": "rotation", "keys": [] }] }]));
    assert!(s.frame(20) == plain);
    // About -10, 4: 20, 2 from there, half as large again and a quarter turned, is -3, 30 from there; and moved.
    s.edit(json!([{ "op": "set_transform", "clip": "a", "scale": 0.75, "rotation": 90, "x": -10 - 3 + 7, "y": 4 + 30 - 3 }]));
    assert!(near(&s.frame(20), &grouped, 1));
    // Clips are not stretched.
    let said = s.refused(set(json!([one("scale", json!({ "x": 1, "y": 2 }))])));
    assert!(said.contains("scaled the same across and down"), "{said}");
}

#[test]
fn an_effect_on_a_group_sees_the_whole_of_it() {
    let mut s = Studio::new("effect");
    let film = s.film.clone();
    s.edit(json!([
        clip("under", &film, 0, json!(0), json!(8)),
        clip("a", &film, 1, json!(0), json!(8)),
        clip("b", &film, 2, json!(0), json!(8)),
        { "op": "set_transform", "clip": "b", "scale": 0.5, "x": 12 },
        block("bar", 15, 30, "#2040ff", Some("part")),
        { "op": "group_range", "group": "part", "clips": ["a", "b"] }
    ]));
    // The picture of it, as a photo with the same effect.
    let flat = s.frame(20);
    std::fs::write(s.root.join("flat.png"), tomada::image::encode_png(W as u32, H as u32, &flat, false).unwrap()).unwrap();
    let photo = s.import("flat.png");
    let mut both = |effect: Value| -> (Vec<u8>, Vec<u8>) {
        let of = |on: &str, name: &str| {
            let mut op = effect.clone();
            (op["op"], op[on]) = (json!("add_effect"), json!(name));
            op
        };
        s.edit(json!([of("group", "part")]));
        let group = s.frame(20);
        s.step("edit_undo");
        s.edit(json!([clip("photo", &photo, 5, json!(0), json!(8)), { "op": "remove_layer", "id": "bar" }, of("clip", "photo")]));
        let clip = s.frame(20);
        s.step("edit_undo");
        (group, clip)
    };
    for effect in [json!({ "effect": "blur", "radius": 12 }), json!({ "effect": "colour_adjust", "params": { "saturation": 0.2, "exposure": 0.5 } }), json!({ "effect": "glow" })] {
        let (group, clip) = both(effect.clone());
        assert!(group != flat, "{effect}");
        assert!(near(&group, &clip, 3), "{effect}: as on a photo of the group");
    }
    // Keys on what it takes, in seconds of the timeline, and the opacity after it.
    let done = s.edit(json!([{ "op": "add_effect", "group": "part", "effect": "blur", "radius": 3, "id": "soft" }]));
    assert_eq!(done["ops"][0], json!({ "op": "add_effect", "group": "part", "effect": "blur", "radius": 3.0, "id": "soft", "index": 0 }));
    let (still, before) = (s.frame(20), s.hash());
    s.edit(json!([{ "op": "set_group", "group": "part", "keyframes": [{ "property": "effect", "effect": "soft", "param": "radius", "keys": [{ "at": 1, "value": 0 }, { "at": 3, "value": 6 }] }] }]));
    assert!(near(&s.frame(20), &still, 1), "halfway from 0 to 6");
    assert!(near(&s.frame(5), &{ s.edit(json!([{ "op": "update_effect", "group": "part", "id": "soft", "bypass": true }])); s.frame(5) }, 1));
    s.edit(json!([{ "op": "update_effect", "group": "part", "id": "soft", "bypass": false }]));
    // Moved in time, group, keys and effect together.
    s.edit(json!([{ "op": "remove_clip", "id": "under" }]));
    let alone = s.frame(25);
    s.edit(json!([{ "op": "move_group", "group": "part", "by": 1 }]));
    assert!(s.frame(35) == alone);
    for _ in 0..5 {
        s.step("edit_undo");
    }
    assert_eq!(s.hash(), before);
    s.edit(json!([{ "op": "remove_effect", "group": "part", "id": "soft" }]));
    assert!(s.frame(20) == flat);
    s.call("project_replay", json!({})).unwrap();
}

#[test]
fn preview_picture_and_export_show_the_same() {
    let mut s = Studio::new("same");
    let film = s.film.clone();
    s.edit(json!([
        clip("under", &film, 0, json!(0), json!(3)),
        clip("a", &film, 1, json!(0), json!(3)),
        block("bar", 15, 30, "#2040ff", Some("part")),
        { "op": "add_cue", "id": "c", "start": 0, "end": 3, "text": "Hi" },
        { "op": "set_caption_style", "size": 16, "outline_width": 2 },
        { "op": "group_range", "group": "part", "clips": ["a"], "cues": ["c"] },
        { "op": "add_effect", "group": "part", "effect": "glow" },
        { "op": "set_group", "group": "part", "keyframes": [{ "property": "opacity", "keys": [{ "at": 1, "value": 1 }, { "at": 2, "value": 0 }] }, { "property": "scale", "keys": [{ "at": 0, "value": 1 }, { "at": 3, "value": 1.4 }] }] },
        { "op": "trim_group", "group": "part", "edge": "end", "to": 3 }
    ]));
    let stills: Vec<Vec<u8>> = (0..30).map(|k| s.frame(k)).collect();
    s.call("render_range", json!({ "output": "all.mkv", "clean": true })).unwrap();
    let all = ffmpeg(&s.root, &["-i", "all.mkv", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
    // As the live engine opens it, without a cache.
    let mut ws = Workspace::without_cache(&s.root).unwrap();
    let film = ws.live_film(P, None).unwrap();
    for (k, still) in stills.iter().enumerate() {
        assert!(all[k * still.len()..][..still.len()] == still[..], "frame {k} of the export");
        let live = ws.live_frame(&film, k as i64, (W as u32, H as u32)).unwrap();
        assert!(live.chunks(4).flat_map(|p| &p[..3]).eq(still), "frame {k} of the live preview");
    }
    assert!(s.call("render_verify", json!({})).unwrap()["identical"] == true);
}

#[test]
fn captions_fade_with_their_group_and_stay_where_they_are() {
    let mut s = Studio::new("captions");
    let film = s.film.clone();
    s.edit(json!([
        clip("under", &film, 0, json!(0), json!(8)),
        clip("a", &film, 1, json!(0), json!(8)),
        { "op": "set_transform", "clip": "a", "scale": 0.5 },
        { "op": "add_cue", "id": "c", "start": 0, "end": 8, "text": "Hello" },
        { "op": "set_caption_style", "size": 20, "outline_width": 3, "outline_color": "#ff00ff" },
        { "op": "group_range", "group": "part", "clips": ["a"], "cues": ["c"] }
    ]));
    s.fades_as_one("part", 5);
    // With a layer of nobody between the clip and the caption, the caption fades by itself: seen where only it is.
    s.edit(json!([block("over", 0, 0, "#ffffff", None)]));
    let full = s.frame(5);
    s.edit(json!([{ "op": "set_group", "group": "part", "hidden": true }]));
    let without = s.frame(5);
    s.edit(json!([{ "op": "set_group", "group": "part", "hidden": false }]));
    s.fade("part", Some(0.5));
    let low = 43 * W * 3..;
    let half: Vec<u8> = full.iter().zip(&without).map(|(a, b)| ((*a as u16 + *b as u16) / 2) as u8).collect();
    assert!(near(&s.frame(5)[low.clone()], &half[low.clone()], 2) && full[low.clone()] != without[low]);
    s.fade("part", None);
    // Moved, the clip goes and the caption stays.
    let row = |f: &[u8]| (0..W * H).filter(|i| f[i * 3] == 255 && f[i * 3 + 1] == 0 && f[i * 3 + 2] == 255).collect::<Vec<_>>();
    let here = row(&s.frame(5));
    s.edit(json!([{ "op": "set_group", "group": "part", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": 0, "y": -20 } }] }] }]));
    assert!(!here.is_empty() && row(&s.frame(5)) == here);
}

#[test]
fn what_lies_in_between_is_refused_and_named() {
    let mut s = Studio::new("between");
    let (film, logo) = (s.film.clone(), s.logo.clone());
    s.edit(json!([
        clip("low", &film, 0, json!(0), json!(4)),
        clip("other", &film, 1, json!(2), json!(4)),
        clip("high", &film, 2, json!(0), json!(4)),
        { "op": "set_transform", "clip": "high", "scale": 0.5 },
        { "op": "group_range", "group": "part", "clips": ["low", "high"] }
    ]));
    let keys = |value: f64| json!([{ "property": "opacity", "keys": [{ "at": 0, "value": value }] }]);
    let fade = json!([{ "op": "set_group", "group": "part", "keyframes": keys(0.5) }]);
    let said = s.refused(fade.clone());
    assert!(said.contains("group \"part\" has opacity keys, so it is drawn as one picture") && said.contains("clip \"other\" is drawn between its clip \"low\" and its clip \"high\", from 2 s on"), "{said}");
    let said = s.refused(json!([{ "op": "add_effect", "group": "part", "effect": "blur", "radius": 4 }]));
    assert!(said.contains("has effects, so"), "{said}");
    // Only moved, a group may have others between its things.
    s.edit(json!([{ "op": "set_group", "group": "part", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": 1, "y": 0 } }] }] }]));
    // Not at the same time, it lies between nothing.
    s.edit(json!([{ "op": "move_clip", "id": "other", "start": 4 }, { "op": "set_group", "group": "part", "keyframes": keys(0.5) }]));
    // Then nothing may come in between, by whatever way: a clip, a layer under a track, a hidden one.
    assert!(s.refused(json!([{ "op": "move_clip", "id": "other", "start": 3 }])).contains("clip \"other\""));
    let mut under = block("under", 0, 0, "#ffffff", None);
    under["below_track"] = json!(2);
    let said = s.refused(json!([under.clone()]));
    assert!(said.contains("layer \"under\" is drawn between") && said.contains("below_track"), "{said}");
    assert!(s.refused(json!([under.clone(), { "op": "set_layer", "layer": "under", "hidden": true }])).contains("layer \"under\""));
    // Into the group it can go.
    under["group"] = json!("part");
    s.edit(json!([under]));
    s.fade("part", None);
    s.fades_as_one("part", 10);
    s.edit(json!([{ "op": "set_group", "group": "part", "keyframes": keys(0.5) }]));

    // A photo that is mixed with a clip outside is one picture with it already; one video over another is not.
    s.edit(json!([clip("photo", &logo, 0, json!(8), json!(2)), { "op": "move_clip", "id": "other", "start": 10, "track": 0 }]));
    let mix = |from: &str, to: &str| json!({ "op": "add_transition", "id": "mix", "transition": "dissolve", "from": from, "to": to, "before": "1/2", "after": "1/2" });
    s.edit(json!([mix("photo", "other"), { "op": "group_range", "group": "pictures", "clips": ["photo"] }]));
    let said = s.refused(json!([{ "op": "add_effect", "group": "pictures", "effect": "blur", "radius": 4 }]));
    assert!(said.contains("transition \"mix\" makes one picture of clip \"photo\" and clip \"other\""), "{said}");
    s.edit(json!([{ "op": "remove_clip", "id": "photo" }, { "op": "move_clip", "id": "other", "start": 4 }, mix("low", "other")]));
    let (a, b) = (s.frame(39), s.frame(41));
    assert!(a != b);

    // While it is mixed a clip is there longer than its own stretch: what lies over the cut lies between.
    s.edit(json!([{ "op": "set_group", "group": "part", "keyframes": [{ "property": "opacity", "keys": [] }] }, { "op": "remove_clip", "id": "high" }, { "op": "remove_layer", "id": "under" }, { "op": "remove_transition", "id": "mix" }, { "op": "remove_clip", "id": "other" },
        clip("next", &film, 0, json!(4), json!(2)), clip("top", &film, 3, json!("7/2"), json!(1)), clip("mid", &film, 1, json!(4), json!(1)),
        { "op": "set_transform", "clip": "top", "scale": 0.5 }, { "op": "group_range", "group": "ends", "clips": ["low", "top"] },
        { "op": "set_group", "group": "ends", "keyframes": keys(0.5) }]));
    let said = s.refused(json!([mix("low", "next")]));
    assert!(said.contains("clip \"mid\" is drawn between its clip \"low\" and its clip \"top\", from 4 s on"), "{said}");
}

#[test]
fn a_group_that_is_one_picture_keeps_the_rules_of_groups() {
    let mut s = Studio::new("rules");
    let film = s.film.clone();
    s.edit(json!([clip("a", &film, 0, json!(0), json!(4)), { "op": "group_range", "group": "part", "clips": ["a"] }, { "op": "add_effect", "group": "part", "effect": "blur", "radius": 4, "id": "fx" }]));
    let first = s.hash();
    for (ops, says) in [
        (json!([{ "op": "add_effect", "group": "none", "effect": "blur", "radius": 4 }]), "nothing is in a group \"none\""),
        (json!([{ "op": "add_effect", "group": "part", "clip": "a", "effect": "blur", "radius": 4 }]), "one of them"),
        (json!([{ "op": "add_effect", "effect": "blur", "radius": 4 }]), "or group (all of it as one picture)"),
        (json!([{ "op": "add_effect", "group": "part", "effect": "blur", "radius": 4, "id": "fx" }]), "already has an effect"),
        (json!([{ "op": "remove_effect", "group": "part", "id": "other" }]), "group \"part\" has no effect \"other\""),
        (json!([{ "op": "rename_group", "group": "part", "to": null }]), "drawn with effects"),
        (json!([{ "op": "set_group", "group": "part", "keyframes": [{ "property": "effect", "effect": "other", "param": "radius", "keys": [{ "at": 0, "value": 1 }] }] }]), "has no effect \"other\""),
        (json!([{ "op": "set_group", "group": "part", "keyframes": [{ "property": "effect", "keys": [{ "at": 0, "value": 1 }] }] }]), "property effect with effect"),
        (json!([{ "op": "set_group", "group": "part", "keyframes": [{ "property": "effect", "effect": "fx", "param": "radius", "keys": [{ "at": 0, "value": 500 }] }] }]), ""),
    ] {
        let said = s.refused(ops);
        assert!(said.contains(says), "{said}");
    }
    s.edit(json!([{ "op": "set_group", "group": "part", "locked": true }]));
    for op in [json!({ "op": "add_effect", "group": "part", "effect": "blur", "radius": 4 }), json!({ "op": "update_effect", "group": "part", "id": "fx", "radius": 5 }), json!({ "op": "remove_effect", "group": "part", "id": "fx" })] {
        assert!(s.refused(json!([op])).contains("group \"part\" is locked"));
    }
    s.step("edit_undo");
    s.edit(json!([{ "op": "rename_group", "group": "part", "to": "film/part" }]));
    let groups = s.call("timeline_inspect", json!({})).unwrap()["groups"].clone();
    assert_eq!(groups[1]["effects"][0]["id"], json!("fx"), "{groups}");
    s.edit(json!([{ "op": "rename_group", "group": "film/part", "to": "part" }]));
    assert_eq!(s.hash(), first);
    // Removed with the group, the effect comes back with it.
    s.edit(json!([{ "op": "remove_group", "group": "part" }]));
    s.step("edit_undo");
    assert_eq!(s.hash(), first);
    // A comparison expects what it finds.
    let a = s.head;
    s.edit(json!([{ "op": "update_effect", "group": "part", "id": "fx", "radius": 9 }]));
    let compared = s.call("render_compare", json!({ "a": a, "b": s.head })).unwrap();
    assert_eq!((&compared["affected_frames"], &compared["unexpected_frames"]), (&json!([[0, 40]]), &json!([])), "{compared}");
}

/// A part with an effect and in it a title that fades with the caption: the caption lies over all of the part, which its effect leaves it out of.
#[test]
fn a_caption_joins_a_group_only_with_all_that_are_one_picture_round_it() {
    let mut s = Studio::new("crossing");
    let film = s.film.clone();
    s.edit(json!([
        clip("under", &film, 0, json!(0), json!(8)),
        clip("a", &film, 1, json!(0), json!(8)),
        { "op": "set_transform", "clip": "a", "scale": 0.8 },
        block("bar", 15, 5, "#2040ff", Some("act/title")),
        block("bar2", 35, 12, "#20ff40", Some("act/title")),
        { "op": "add_cue", "id": "c", "start": 0, "end": 8, "text": "Hello" },
        { "op": "set_caption_style", "size": 20 },
        { "op": "group_range", "group": "act", "clips": ["a"] },
        { "op": "group_range", "group": "act/title", "cues": ["c"] },
        { "op": "add_effect", "group": "act", "effect": "colour_adjust", "params": { "saturation": 0 } }
    ]));
    let low = 43 * W * 3..H * W * 3;
    let full = s.frame(5);
    s.edit(json!([{ "op": "set_group", "group": "act/title", "hidden": true }]));
    let without = s.frame(5);
    s.edit(json!([{ "op": "set_group", "group": "act/title", "hidden": false }]));
    s.fade("act/title", Some(0.5));
    let half: Vec<u8> = full.iter().zip(&without).map(|(a, b)| ((*a as u16 + *b as u16) / 2) as u8).collect();
    // Seen below the bars, where only the caption and the clip are.
    assert!(near(&s.frame(5)[low.clone()], &half[low.clone()], 2) && full[low.clone()] != without[low.clone()]);
    // The outer one fades it once more, by itself: a quarter of it over what is then there.
    s.fade("act", Some(0.5));
    let quarter = s.frame(5);
    s.edit(json!([{ "op": "set_group", "group": "act", "hidden": true }]));
    let bare = s.frame(5);
    for i in low {
        let (h, w, b) = (half[i] as f64, without[i] as f64, bare[i] as f64);
        // Where the caption is not, and where it is; its edges lie between.
        let (none, all) = (0.5 * h + 0.5 * b, 0.5 * h + 0.125 * w + 0.375 * b);
        let now = quarter[i] as f64;
        assert!(now >= none.min(all) - 3.0 && now <= none.max(all) + 3.0, "{i}: {now}, not {none:.1} to {all:.1}");
    }
}

#[test]
fn a_photo_is_as_sharp_in_a_group_that_grows_as_grown_itself() {
    let mut s = Studio::new("sharp");
    ffmpeg(&s.root, &["-f", "lavfi", "-i", "testsrc2=size=768x432", "-frames:v", "1", "photo.png"]);
    let photo = s.import("photo.png");
    let keys = json!([{ "at": 0, "value": 1 }, { "at": 4, "value": 4 }]);
    s.edit(json!([clip("p", &photo, 0, json!(0), json!(8)), { "op": "set_transform", "clip": "p", "scale": 0.5 }, { "op": "group_range", "group": "part", "clips": ["p"] }, { "op": "set_group", "group": "part", "keyframes": [{ "property": "scale", "keys": keys }] }]));
    let grouped = [s.frame(0), s.frame(60)];
    s.edit(json!([{ "op": "set_group", "group": "part", "keyframes": [{ "property": "scale", "keys": [] }] }, { "op": "set_keyframes", "clip": "p", "property": "scale", "keys": [{ "at": 0, "value": 0.5 }, { "at": 4, "value": 2 }] }]));
    assert!(s.frame(0) == grouped[0] && s.frame(60) == grouped[1]);
}

#[test]
fn hiding_the_first_thing_of_a_group_leaves_its_effects_in_time() {
    let mut s = Studio::new("clock");
    let film = s.film.clone();
    s.call("effect_create", json!({ "source": "/* tomada effect\n{ \"name\": \"beat\", \"version\": \"1.0.0\", \"description\": \"Beats.\", \"use_when\": \"In a test.\", \"fails_when\": \"Never.\", \"kind\": \"filter\", \"inputs\": [\"picture\", \"time\"], \"params\": [] }\n*/\nfn effect(uv: vec2f) -> vec4f {\n    let c = sample(uv);\n    return vec4f(c.rgb * fract(time * 0.37), c.a);\n}\n" })).unwrap();
    let mut late = block("late", 10, 10, "#ffffff", Some("part"));
    late["start"] = json!(2);
    s.edit(json!([clip("under", &film, 0, json!(0), json!(8)), block("first", 0, 0, "#ffffff", Some("part/in")), late, { "op": "add_cue", "id": "c", "start": 0, "end": 1, "text": "Hi" }, { "op": "group_range", "group": "part/in", "cues": ["c"] }, { "op": "add_effect", "group": "part", "effect": "beat" }]));
    let at = |f: &[u8]| f[(30 * W + 45) * 3];
    let shown = at(&s.frame(40));
    for (group, layer) in [(Some("part/in"), None), (None, Some("first"))] {
        s.edit(match (group, layer) {
            (Some(g), _) => json!([{ "op": "set_group", "group": g, "hidden": true }]),
            (_, l) => json!([{ "op": "set_layer", "layer": l, "hidden": true }]),
        });
        assert_eq!(at(&s.frame(40)), shown, "{group:?} {layer:?}");
        s.step("edit_undo");
    }
}

/// What a dissolve between two parts looks like: the second lies over the end of the first and comes up as one picture.
#[test]
fn one_part_dissolves_into_the_next() {
    let mut s = Studio::new("parts");
    let film = s.film.clone();
    let title = |id: &str, start: i64, group: &str, under: Option<u32>| json!({ "op": "add_text", "id": id, "text": id, "font": "DM Sans 700", "size_px": 20, "x": 10, "y": 30, "start": start, "duration": 4, "group": group, "below_track": under });
    s.edit(json!([
        clip("one", &film, 0, json!(0), json!(4)),
        clip("two", &film, 1, json!(3), json!(4)),
        title("A", 0, "first", Some(1)),
        title("B", 3, "second", None),
        { "op": "group_range", "group": "first", "clips": ["one"] },
        { "op": "group_range", "group": "second", "clips": ["two"] }
    ]));
    let second = s.frame(35);
    s.edit(json!([{ "op": "set_group", "group": "second", "hidden": true }]));
    let first = s.frame(35);
    s.edit(json!([{ "op": "set_group", "group": "second", "hidden": false, "keyframes": [{ "property": "opacity", "keys": [{ "at": 3, "value": 0 }, { "at": 4, "value": 1 }] }] }]));
    for (i, now) in s.frame(35).iter().enumerate() {
        assert!((*now as f64 - (first[i] as f64 + second[i] as f64) / 2.0).abs() <= 2.0);
    }
}

/// A film of contract 0.52.0, where a group's opacity was that of each layer, with pictures of it from then.
#[test]
fn a_film_from_before_looks_the_same_but_where_layers_showed_through() {
    let mut s = Studio::new("before");
    let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/faded-groups");
    std::fs::copy(from.join("made-by-0.52.0.toma"), s.root.join("old.toma")).unwrap();
    // Every revision comes to the hash stored with it.
    s.ws.project_replay("old.toma").unwrap();
    let mut both = |revision: i64, picture: &str| {
        let was = tomada::image::decode_png(&std::fs::read(from.join(picture)).unwrap()).unwrap();
        let was: Vec<u8> = was.data.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        (s.ws.render_frame_pixels("old.toma", Some(revision), 5).unwrap().1, was)
    };
    // Apart from each other, and with something drawn in between. Another graphics driver may round otherwise.
    for (revision, picture) in [(1, "faded-1-apart.png"), (2, "faded-2-between.png")] {
        let (now, was) = both(revision, picture);
        println!("{picture}: {} values differ", now.iter().zip(&was).filter(|(a, b)| a != b).count());
        assert!(near(&now, &was, 1), "{picture}");
    }
    let (now, was) = both(3, "faded-3-overlap.png");
    let at = |f: &[u8], x: usize, y: usize| -> [u8; 3] { f[(y * W + x) * 3..][..3].try_into().unwrap() };
    let green = at(&now, 55, 35);
    assert!(at(&was, 35, 25) != at(&was, 55, 35), "the red one showed through the green one");
    assert!(near(&at(&now, 35, 25), &green, 1) && near(&green, &at(&was, 55, 35), 1));
    assert!((0..W * H).filter(|i| !(30..40).contains(&(i % W)) || !(20..30).contains(&(i / W))).all(|i| near(&now[i * 3..][..3], &was[i * 3..][..3], 1)));

    // With something in between it can be edited on. Whole again, it is held to the rule.
    let head = s.ws.edit_undo("old.toma", 3).unwrap().revision;
    let mut edit = |head: i64, op: Value| s.ws.edit_apply("old.toma", head, &[serde_json::from_value(op).unwrap()], None, None);
    let head = edit(head, json!({ "op": "update_vector", "id": "mid", "x": 22 })).unwrap().revision;
    let head = edit(head, json!({ "op": "set_group", "group": "card", "keyframes": [{ "property": "opacity", "keys": [{ "at": 0, "value": 0.6 }] }] })).unwrap().revision;
    // Under another name, and as part of a part.
    let head = edit(head, json!({ "op": "rename_group", "group": "card", "to": "page" })).unwrap().revision;
    let head = edit(head, json!({ "op": "rename_group", "group": "page", "to": "whole/card" })).unwrap().revision;
    let head = edit(head, json!({ "op": "rename_group", "group": "whole/card", "to": "card" })).unwrap().revision;
    let head = edit(head, json!({ "op": "set_layer", "layer": "mid", "group": "card" })).unwrap().revision;
    let said = edit(head, json!({ "op": "set_layer", "layer": "mid", "group": null })).unwrap_err().message;
    assert!(said.contains("layer \"mid\" is drawn between its layer \"a\" and its layer \"b\""), "{said}");
}
