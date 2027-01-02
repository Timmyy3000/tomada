//! The colour of captions and the outline round their letters: what is drawn
//! for every script and width, in a picture, a preview and an export, and how
//! the fields are set, inherited and cleared. Needs ffmpeg and a graphics adapter.

mod alike;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};
use tomada::{CacheConfig, Request, Workspace};

const P: &str = "colour.toma";
const W: usize = 320;
const H: usize = 180;
const YELLOW: [u8; 3] = [0xff, 0xd4, 0x00];
const BLUE: [u8; 3] = [0x10, 0x20, 0xff];

struct Studio {
    ws: Workspace,
    dir: PathBuf,
    head: i64,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Studio {
    /// Three seconds of a picture, with no caption yet.
    fn new(name: &str) -> Studio {
        Studio::high(name, H)
    }

    /// On a canvas of another height, with the picture in its middle.
    fn high(name: &str, height: usize) -> Studio {
        let dir = std::env::temp_dir().join(format!("tomada-caption-colour-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        for file in ["captions/backdrop.png", "fonts/NotoSansArabic-Bold.ttf", "fonts/NotoEmoji-few-Bold.ttf"] {
            std::fs::copy(fixtures.join(file), dir.join(Path::new(file).file_name().unwrap())).unwrap();
        }
        let ws = Workspace::with_cache(&dir, CacheConfig { dir: Some(dir.join("cache")), ..Default::default() }).unwrap();
        let mut s = Studio { ws, dir, head: 0 };
        s.call("project_create", json!({ "width": W, "height": height, "frame_rate": 30 })).unwrap();
        let media = s.call("media_import", json!({ "path": "backdrop.png" })).unwrap()["hash"].clone();
        s.edit(json!([{ "op": "add_clip", "id": "v", "media": media, "stream": "video", "track": 0, "start": 0, "duration": 3 }]));
        s
    }

    fn call(&mut self, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(P);
        let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).expect("a call a client may send");
        self.ws.execute(request)
    }

    fn font(&mut self, file: &str) -> Value {
        let made = self.call("asset_import", json!({ "path": file, "kind": "font" })).unwrap();
        self.head = self.call("project_status", json!({})).unwrap()["revision"].as_i64().unwrap();
        made["hash"].clone()
    }

    fn edit(&mut self, ops: Value) -> Value {
        let done = self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap();
        self.head = done["revision"].as_i64().unwrap();
        done
    }

    fn refused(&mut self, ops: Value) -> String {
        self.call("edit_apply", json!({ "expected_revision": self.head, "ops": ops })).unwrap_err().message
    }

    fn captions(&mut self) -> Value {
        self.call("project_status", json!({ "detail": "full" })).unwrap()["state"]["timeline"]["captions"].clone()
    }

    fn hash(&mut self) -> Value {
        self.call("project_status", json!({})).unwrap()["state_hash"].clone()
    }

    /// The pixels of a frame, the same with the cache as without it.
    fn frame(&mut self, k: i64) -> Vec<[u8; 3]> {
        let clean = self.ws.render_frame_pixels_clean(P, None, k).unwrap().1;
        for _ in 0..2 {
            assert!(alike::alike(&self.ws.render_frame_pixels(P, None, k).unwrap().1, &clean), "frame {k} from the cache");
        }
        clean.chunks(3).map(|p| [p[0], p[1], p[2]]).collect()
    }
}

fn is(px: [u8; 3], c: [u8; 3]) -> bool {
    (0..3).all(|i| px[i].abs_diff(c[i]) <= 1)
}

/// A mix of two colours and nothing of a third, give or take rounding.
fn between(px: [u8; 3], a: [u8; 3], b: [u8; 3]) -> bool {
    // By the channel they differ in the most.
    let i = (0..3).max_by_key(|i| a[*i].abs_diff(b[*i])).unwrap();
    let part = (px[i] as f64 - a[i] as f64) / (b[i] as f64 - a[i] as f64);
    (0..3).all(|j| (a[j] as f64 + part * (b[j] as f64 - a[j] as f64) - px[j] as f64).abs() <= 3.0)
}

/// How far each pixel is from the nearest of those that `solid` names.
fn distances(solid: &[bool]) -> Vec<f64> {
    // First how far up or down in its own column, then the nearest of those across the row.
    let rows = |i: usize| (0..H).filter(|y| solid[y * W + i % W]).map(|y| y.abs_diff(i / W)).min().map_or(f64::INFINITY, |d| d as f64);
    let down: Vec<f64> = (0..W * H).map(rows).collect();
    (0..W * H).map(|i| (0..W).map(|x| down[i / W * W + x].hypot(x.abs_diff(i % W) as f64)).fold(f64::INFINITY, f64::min)).collect()
}

#[test]
fn the_outline_lies_behind_letters_of_every_script_at_every_width() {
    let mut s = Studio::new("scripts");
    let (arabic, emoji) = (s.font("NotoSansArabic-Bold.ttf"), s.font("NotoEmoji-few-Bold.ttf"));
    let bare = s.frame(10);
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let texts = [("Latin", "eg@ Ag8\nVÅ&w", None), ("Greek and Vietnamese", "Ωξθ ếệ", None), ("Arabic", "مرحباً بكم", Some(arabic)), ("emoji", &format!("GG \u{1F600}\u{1F3AE} {family}") as &str, Some(emoji))];
    for (script, text, font) in texts {
        // The letters alone, white on a picture that has no white: where they are whole.
        let mut cue = json!({ "id": "c", "start": 0, "end": 1, "text": text });
        if let Some(font) = font {
            cue["style"] = json!({ "font": font });
        }
        s.edit(json!([{ "op": "set_captions", "captions": { "style": { "size": 48, "position": "middle" }, "cues": [cue] } }]));
        let white = s.frame(10);
        let whole: Vec<bool> = white.iter().map(|p| *p == [255; 3]).collect();
        assert!(whole.iter().filter(|w| **w).count() > 300, "{script}");
        s.edit(json!([{ "op": "set_caption_style", "color": "#ffd400" }]));
        let coloured = s.frame(10);
        assert!((0..W * H).all(|i| is(coloured[i], YELLOW) || !whole[i]), "{script}: the letters are the same ones");
        assert!((0..W * H).all(|i| !is(coloured[i], YELLOW) || white[i].iter().all(|v| *v > 245)), "{script}: and no others");

        for width in [1.5, 6.0, 14.0, 40.0] {
            s.edit(json!([{ "op": "set_caption_style", "outline_color": "#1020ff", "outline_width": width }]));
            let lined = s.frame(10);
            // From where a letter is whole to its edge is up to a pixel and a half.
            for (i, far) in distances(&whole).into_iter().enumerate() {
                let (px, at) = (lined[i], (i % W, i / W));
                if whole[i] {
                    assert!(is(px, YELLOW), "{script}, {width} wide: a letter is thinner at {at:?}");
                } else if far <= width - 1.0 {
                    assert!(between(px, YELLOW, BLUE), "{script}, {width} wide: {px:?} at {at:?}, {far:.1} from a letter, is neither letter nor outline");
                } else {
                    assert!(!is(px, YELLOW) || white[i].iter().all(|v| *v > 245), "{script}, {width} wide: a letter is thicker at {at:?}");
                }
            }
            // The outline goes no further than it is wide past anything of a letter or its shadow.
            let any: Vec<bool> = white.iter().zip(&bare).map(|(a, b)| (0..3).any(|j| a[j] > b[j].saturating_add(8))).collect();
            for (i, far) in distances(&any).into_iter().enumerate().filter(|(_, far)| *far > width + 1.5) {
                assert!(!is(lined[i], BLUE), "{script}, {width} wide: outline {far:.1} from any letter at {:?}", (i % W, i / W));
            }
        }
    }
}

#[test]
fn a_picture_a_preview_and_an_export_show_the_same_outline_and_subtitles_none() {
    let mut s = Studio::new("same");
    s.edit(json!([{ "op": "add_cue", "id": "a", "start": 0, "end": 1, "text": "Same" }, { "op": "set_caption_style", "size": 60 }]));
    let plain = |s: &mut Studio, name: &str| {
        s.call("captions_export", json!({ "output": name })).unwrap();
        std::fs::read_to_string(s.dir.join(name)).unwrap()
    };
    let (srt, vtt) = (plain(&mut s, "a.srt"), plain(&mut s, "a.vtt"));
    let before = s.head;
    s.edit(json!([{ "op": "set_caption_style", "color": "#ffd400", "outline_color": "#1020ff", "outline_width": 7 }]));
    assert_eq!((plain(&mut s, "b.srt"), plain(&mut s, "b.vtt")), (srt, vtt));
    let export = s.call("captions_export", json!({ "output": "c.srt" })).unwrap();
    assert!(export["report"]["dropped"][0]["note"].as_str().unwrap().contains("color"), "{export}");

    // Only the cue's frames are expected to change, and they do.
    let compared = s.call("render_compare", json!({ "a": before, "b": s.head })).unwrap();
    assert_eq!((&compared["affected_frames"], &compared["differing_frames"], &compared["unexpected_frames"]), (&json!([[0, 30]]), &json!([[0, 30]]), &json!([])), "{compared}");

    let shown = s.frame(10);
    assert!(shown.iter().filter(|p| is(**p, BLUE)).count() > 300);
    let bytes: Vec<u8> = shown.iter().flatten().copied().collect();
    s.call("render_png", json!({ "frame": 10, "output": "still.png" })).unwrap();
    let still = tomada::image::decode_png(&std::fs::read(s.dir.join("still.png")).unwrap()).unwrap();
    assert!(still.data.chunks(4).flat_map(|p| &p[..3]).eq(&bytes), "the picture");
    s.call("render_range", json!({ "output": "out.mkv" })).unwrap();
    let decoded = Command::new("ffmpeg").current_dir(&s.dir).args(["-hide_banner", "-nostdin", "-v", "error", "-i", "out.mkv", "-vf", "select=eq(n\\,10)", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]).output().unwrap();
    assert!(decoded.stdout == bytes, "the export");
}

#[test]
fn each_field_is_set_inherited_and_cleared_by_itself() {
    let mut s = Studio::new("fields");
    s.edit(json!([{ "op": "add_cue", "id": "a", "start": 0, "end": 1, "text": "One" }, { "op": "add_cue", "id": "b", "start": 1, "end": 2, "text": "One" }, { "op": "set_caption_style", "size": 60 }]));
    let (white, was) = (s.frame(10), s.hash());
    let blue = |f: &[[u8; 3]]| f.iter().filter(|p| is(**p, BLUE)).count();

    // The track's reach both; the second goes without an outline by a width of 0 and has a colour of its own.
    let done = s.edit(json!([
        { "op": "set_caption_style", "color": "#FFD400", "outline_color": "#1020ff", "outline_width": 5 },
        { "op": "set_caption_style", "cue": "b", "outline_width": 0, "color": "#ffffff" }
    ]));
    assert_eq!(done["ops"][0], json!({ "op": "set_caption_style", "color": "#FFD400", "outline_color": "#1020ff", "outline_width": 5.0 }));
    assert!(blue(&s.frame(10)) > 200);
    assert_eq!(s.frame(40), white, "no outline and white is the default look");
    assert_eq!(s.captions()["cues"][1]["style"], json!({ "color": "#ffffff", "outline_width": 0.0 }));

    // One field of the cue at a time goes back to the track's.
    s.edit(json!([{ "op": "set_caption_style", "cue": "b", "outline_width": null }]));
    assert_eq!(s.captions()["cues"][1]["style"], json!({ "color": "#ffffff" }));
    let mixed = s.frame(40);
    assert!(blue(&mixed) > 200 && mixed.contains(&[255; 3]) && !mixed.iter().any(|p| is(*p, YELLOW)));
    // Reset takes the cue's own values away.
    s.edit(json!([{ "op": "set_caption_style", "cue": "b", "reset": true }]));
    assert_eq!(s.frame(40), s.frame(10));
    assert_eq!(s.captions()["cues"][1].get("style"), None);

    // The track's go back to white, black and none, and the project to the very state it was in.
    let cleared = s.edit(json!([{ "op": "set_caption_style", "outline_color": null }]));
    assert_eq!(cleared["ops"][0], json!({ "op": "set_caption_style", "clear": ["outline_color"] }));
    let black = s.frame(10);
    assert!(blue(&black) == 0 && black.iter().filter(|p| **p == [0; 3]).count() > 200);
    s.edit(json!([{ "op": "set_caption_style", "color": null, "outline_width": null }]));
    assert_eq!((s.frame(10), s.hash()), (white, was.clone()));

    // An outline's colour without a width draws nothing, and undo walks back through all of it.
    let mut steps = vec![s.hash()];
    s.edit(json!([{ "op": "set_caption_style", "outline_color": "#1020ff" }]));
    assert_eq!(blue(&s.frame(10)), 0);
    steps.push(s.hash());
    s.edit(json!([{ "op": "set_caption_style", "cue": "a", "outline_width": 9 }]));
    for want in steps.iter().rev() {
        s.head = s.call("edit_undo", json!({ "expected_revision": s.head })).unwrap()["revision"].as_i64().unwrap();
        assert_eq!(s.hash(), *want);
    }
    s.call("project_replay", json!({})).unwrap();

    // set_captions takes them too.
    s.edit(json!([{ "op": "set_captions", "captions": { "style": { "size": 60, "color": "#ffd400" }, "cues": [{ "id": "a", "start": 0, "end": 1, "text": "One", "style": { "outline_width": 5, "outline_color": "#1020ff" } }] } }]));
    let whole = s.frame(10);
    assert!(blue(&whole) > 200 && whole.iter().any(|p| is(*p, YELLOW)));

    for (op, says) in [
        (json!({ "color": "yellow" }), "color is #rrggbb"),
        (json!({ "cue": "a", "outline_color": "#12345" }), "outline_color is #rrggbb"),
        (json!({ "outline_width": -1 }), "outline_width is 0 to 200"),
        (json!({ "outline_width": 200.5 }), "outline_width is 0 to 200"),
        (json!({ "color": "#ffffff", "clear": ["color"] }), "both sets and clears color"),
    ] {
        let mut op = op;
        op["op"] = json!("set_caption_style");
        let said = s.refused(json!([op]));
        assert!(said.contains(says), "{said}");
    }
}

#[test]
fn the_box_goes_round_the_outline() {
    let mut s = Studio::new("box");
    let bare = s.frame(10);
    s.edit(json!([{ "op": "add_cue", "start": 0, "end": 1, "text": "Box" }, { "op": "set_caption_style", "size": 40, "position": "middle", "background": "box", "outline_width": 12, "outline_color": "#1020ff" }]));
    let shown = s.frame(10);
    // One line of 50 pixels, with a padding of 10 and the outline's 12 above and below it.
    let changed: Vec<usize> = (0..H).filter(|y| (0..W).any(|x| shown[y * W + x] != bare[y * W + x])).collect();
    let rows = changed.last().unwrap() + 1 - changed[0];
    assert!(rows.abs_diff(94) <= 2, "{rows} rows");
    let blue: Vec<usize> = (0..H).filter(|y| (0..W).any(|x| is(shown[y * W + x], BLUE))).collect();
    assert!(blue[0] > changed[0] + 9 && blue.last().unwrap() + 9 < *changed.last().unwrap(), "the outline is inside the box");
}

#[test]
fn a_shadow_is_no_darker_where_two_outlines_meet() {
    // Large, so that much of the shadow shows past the outline. The picture lies between the two lines.
    let mut s = Studio::high("shadow", 600);
    let bare = s.frame(10);
    // White on white, so that all that is darker than the picture is shadow. Under two bars side by side the outlines share a long, flat edge.
    s.edit(json!([{ "op": "add_cue", "start": 0, "end": 1, "text": "__\n__" }, { "op": "set_caption_style", "size": 200, "position": "middle", "outline_color": "#ffffff" }]));
    for width in [40, 60, 90] {
        s.edit(json!([{ "op": "set_caption_style", "outline_width": width }]));
        let shown = s.frame(10);
        let part = |i: usize| (0..3).map(|c| shown[i][c] as f64 / bare[i][c] as f64).fold(f64::INFINITY, f64::min);
        let least = (0..bare.len()).filter(|i| bare[*i].iter().all(|v| *v > 60)).map(part).fold(f64::INFINITY, f64::min);
        println!("{width} wide: {least:.3} of the picture is left at the least");
        // Black at half, softened at that edge: about 0.61. Two shadows laid over each other leave 0.48.
        assert!((0.55..0.8).contains(&least), "{width} wide: {least}");
    }
}

#[test]
fn what_lies_past_the_edge_still_reaches_in() {
    // On a higher canvas the same caption is in the same place round the middle, and more of it shows. What
    // both show is the same: no letter, outline or shadow is missing for being off the picture.
    let (mut low, mut high) = (Studio::new("low"), Studio::high("high", H + 200));
    for s in [&mut low, &mut high] {
        s.edit(json!([{ "op": "add_cue", "id": "a", "start": 0, "end": 1, "text": "HH\ngj\nHH\ngj\nHH" }, { "op": "set_caption_style", "position": "middle" }]));
    }
    let mut far = 0;
    // The lines past the edge go from just inside to well outside, and with the widest outline all of the picture is covered.
    for (size, width) in [(36, 1), (40, 1), (44, 2), (46, 1), (48, 3), (50, 1), (52, 2), (56, 1), (60, 1), (90, 20), (110, 200)] {
        let look = json!([{ "op": "set_caption_style", "size": size, "outline_color": "#ffffff", "outline_width": width }]);
        low.edit(look.clone());
        high.edit(look);
        let (a, b) = (low.frame(10), high.frame(10));
        let off = (0..W * H).map(|i| (0..3).map(|c| a[i][c].abs_diff(b[i + 100 * W][c])).max().unwrap()).max().unwrap();
        assert!(off <= 1, "size {size}, {width} wide: {off} off");
        far += b[..100 * W].iter().filter(|p| **p == [255; 3]).count();
    }
    assert!(far > 0, "some of it is past the edge");
}

#[test]
fn the_widest_outline_at_the_edge_covers_what_it_reaches() {
    for position in ["bottom", "top"] {
        let mut s = Studio::new(position);
        s.edit(json!([{ "op": "add_cue", "start": 0, "end": 1, "text": "i" }, { "op": "set_caption_style", "size": 30, "position": position }]));
        let whole: Vec<bool> = s.frame(10).iter().map(|p| *p == [255; 3]).collect();
        s.edit(json!([{ "op": "set_caption_style", "outline_color": "#1020ff", "outline_width": 200 }]));
        let shown = s.frame(10);
        for (i, far) in distances(&whole).into_iter().enumerate().filter(|(i, far)| !whole[*i] && *far > 3.0) {
            // The dot of an i lies a little nearer than its whole pixels say.
            let at = (i % W, i / W);
            assert!(far > 199.0 || is(shown[i], BLUE), "{position}: {:?} at {at:?}, {far:.1} away", shown[i]);
            assert!(far < 203.0 || !is(shown[i], BLUE), "{position}: outline at {at:?}, {far:.1} away");
        }
    }
}

#[test]
fn a_null_for_the_whole_track_is_the_default() {
    let mut s = Studio::new("null");
    let cues = json!([{ "id": "a", "start": 0, "end": 1, "text": "One" }]);
    s.edit(json!([{ "op": "set_captions", "captions": { "cues": cues } }]));
    let plain = s.hash();
    let nulls = json!({ "font": null, "weight": null, "size": null, "position": null, "background": null, "color": null, "outline_color": null, "outline_width": null });
    s.edit(json!([{ "op": "set_caption_style", "size": 30 }, { "op": "set_captions", "captions": { "cues": cues, "style": nulls } }]));
    assert_eq!(s.hash(), plain);
    // One it does not know is refused still.
    let unknown = json!({ "tool": "edit_apply", "args": { "project": P, "expected_revision": s.head, "ops": [{ "op": "set_captions", "captions": { "cues": cues, "style": { "colour": "#ffffff" } } }] } });
    assert!(serde_json::from_value::<Request>(unknown).unwrap_err().to_string().contains("colour"));
}
