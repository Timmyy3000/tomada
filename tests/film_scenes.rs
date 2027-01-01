//! Scenes of a film: drawn and heard in it exactly as they are alone, and as the same clips and layers are that lie in
//! the film itself. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{audio, MixOptions, Op, Time, Workspace};

const P: &str = "film.toma";
const FPS: i64 = 5;

struct Studio {
    root: PathBuf,
    head: i64,
    ws: Workspace,
    video: String,
    tone: String,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Studio {
    fn new(name: &str) -> Studio {
        let root = std::env::temp_dir().join(format!("tomada-film-scenes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        for (file, source, codec) in [("v.mp4", "testsrc2=s=160x90:r=5:d=8", &["-c:v", "libx264", "-pix_fmt", "yuv420p"][..]), ("t.wav", "aevalsrc='0.4*sin(2*PI*t*(200+40*t))':s=48000:d=8", &["-c:a", "pcm_s16le"])] {
            let done = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source]).args(codec).arg(root.join(file)).status().expect("run ffmpeg");
            assert!(done.success());
        }
        let mut ws = Workspace::without_cache(&root).unwrap();
        let mut s = Studio { root, head: 0, video: String::new(), tone: String::new(), ws: Workspace::without_cache(std::env::temp_dir()).unwrap() };
        ws.project_create_timeline(P, 160, 90, Time::int(FPS), None).unwrap();
        (s.video, s.tone) = (ws.media_import(P, "v.mp4").unwrap().hash, ws.media_import(P, "t.wav").unwrap().hash);
        s.ws = ws;
        s
    }

    fn edit(&mut self, sequence: Option<&str>, ops: Vec<Value>) -> tomada::Commit {
        let ops: Vec<Op> = serde_json::from_value(json!(ops)).unwrap();
        self.ws.set_sequence(sequence);
        let made = self.ws.edit_apply(P, self.head, &ops, None, None);
        self.ws.set_sequence(None);
        let made = made.unwrap();
        self.head = made.revision;
        made
    }

    fn refused(&mut self, sequence: Option<&str>, ops: Value) -> String {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        self.ws.set_sequence(sequence);
        let made = self.ws.edit_apply(P, self.head, &ops, None, None);
        self.ws.set_sequence(None);
        made.unwrap_err().message
    }

    fn look(&mut self, sequence: Option<&str>, frame: i64) -> Vec<u8> {
        self.ws.set_sequence(sequence);
        let made = self.ws.render_frame_pixels_clean(P, None, frame);
        self.ws.set_sequence(None);
        made.unwrap_or_else(|e| panic!("{sequence:?} at {frame}: {e:?}")).1
    }

    fn hear(&mut self, sequence: Option<&str>) -> Vec<f32> {
        self.ws.set_sequence(sequence);
        let made = self.ws.render_audio(P, "heard.wav", &MixOptions { overwrite: true, clean: true, ..Default::default() });
        self.ws.set_sequence(None);
        made.unwrap();
        let bytes = std::fs::read(self.root.join("heard.wav")).unwrap();
        bytes[audio::WAV_HEADER..].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
    }
}

/// What a scene holds, `by` seconds later and on tracks `up` higher: two clips with a cross fade, one with keys and an
/// effect in a group, words before and behind, a count, a 3D scene, and captions. The keys of a group go by the clock
/// it is in, those of a clip or layer by its own.
fn content(s: &Studio, by: i64, up: i64) -> Vec<Value> {
    let clip = |id: &str, track: i64, start: i64, from: i64, long: i64| json!({ "op": "add_clip", "id": id, "media": s.video, "stream": "video", "track": track + up, "start": start + by, "source_in": from, "duration": long });
    vec![
        clip("one", 0, 0, 1, 2),
        clip("two", 0, 2, 4, 4),
        json!({ "op": "add_transition", "id": "fade", "transition": "dissolve", "from": "one", "to": "two", "before": "1/2", "after": "1/2" }),
        clip("small", 1, 1, 0, 3),
        json!({ "op": "set_transform", "clip": "small", "scale": 0.4, "x": 30, "y": 10 }),
        json!({ "op": "set_keyframes", "clip": "small", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }] }),
        json!({ "op": "add_text", "id": "title", "text": "Scene", "font": "DM Sans 700", "size_px": 24, "x": 8, "y": 20, "color": "#ffffff", "start": by, "duration": 4 }),
        json!({ "op": "set_keyframes", "layer": "title", "property": "position", "keys": [{ "at": 0, "value": { "x": 8, "y": 20 } }, { "at": 2, "value": { "x": 60, "y": 50 } }] }),
        json!({ "op": "add_vector", "id": "block", "path": "M0 0H50V40H0Z", "fill": "#3366aa", "x": 90, "y": 40, "start": 1 + by, "duration": 3 }),
        json!({ "op": "set_layer", "layer": "block", "below_track": 1 + up }),
        json!({ "op": "add_text", "id": "n", "text": "{number}", "number": {}, "font": "DM Sans 700", "size_px": 18, "x": 90, "y": 60, "color": "#ffd400", "start": 2 + by, "duration": 4 }),
        json!({ "op": "set_keyframes", "layer": "n", "property": "number", "keys": [{ "at": 0, "value": 0 }, { "at": 4, "value": 400 }] }),
        json!({ "op": "group_range", "group": "both", "clips": ["small"], "layers": ["title", "n"] }),
        json!({ "op": "set_group", "group": "both", "keyframes": [{ "property": "opacity", "keys": [{ "at": by, "value": 1 }, { "at": 4 + by, "value": 0.3 }] }] }),
        json!({ "op": "set_scene", "layer": "ball", "scene": { "parts": { "ball": { "shape": "ball", "color": "#e02020" } } } }),
        json!({ "op": "set_layer", "layer": "ball", "start": 3 + by, "duration": 3 }),
        json!({ "op": "add_cue", "id": "said", "text": "What is said", "start": 1 + by, "end": 5 + by }),
    ]
}

fn sound(s: &Studio, by: i64) -> Vec<Value> {
    vec![
        json!({ "op": "add_clip", "id": "low", "media": s.tone, "stream": "audio", "track": 0, "start": by, "source_in": 1, "duration": 4 }),
        json!({ "op": "add_clip", "id": "high", "media": s.tone, "stream": "audio", "track": 1, "start": 2 + by, "source_in": 3, "duration": 4 }),
        json!({ "op": "set_clip_gain", "clip": "high", "gain_db": -9 }),
        json!({ "op": "set_fade", "clip": "low", "fade_in": 1, "fade_out": "1/2" }),
    ]
}

fn place(id: &str, of: &str, stream: &str, track: i64, start: i64, from: i64, long: i64) -> Value {
    json!({ "op": "add_clip", "id": id, "media": format!("sequence:{of}"), "stream": stream, "track": track, "start": start, "source_in": from, "duration": long })
}

#[track_caller]
fn same(a: &[u8], b: &[u8], what: &str) {
    let off = a.iter().zip(b).filter(|(a, b)| a != b).count();
    let most = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
    assert!(a == b, "{what}: {off} of {} values differ, by {most} at most", a.len());
}

#[test]
fn a_scene_looks_in_the_film_as_it_does_alone() {
    let mut s = Studio::new("alone");
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a", "name": "The start" })]);
    let ops = content(&s, 0, 0);
    s.edit(Some("a"), ops);
    // From its second second on, three seconds from the start of the film.
    s.edit(None, vec![place("shown", "a", "video", 0, 3, 1, 4)]);
    let empty = s.look(None, 0);
    for k in 0..7 * FPS {
        let film = s.look(None, k);
        if (3 * FPS..7 * FPS).contains(&k) {
            let alone = s.look(Some("a"), k - 2 * FPS);
            same(&film, &alone, &format!("frame {k}"));
            assert!(film != empty, "nothing shows in frame {k}");
        } else {
            same(&film, &empty, &format!("frame {k}"));
        }
    }
}

/// A text and a group that lie in a 3D scene go by the camera there, which is on the clock of the scene of the film.
#[test]
fn what_lies_in_a_3d_scene_does_so_in_the_film_as_it_does_alone() {
    let mut s = Studio::new("lying");
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a" })]);
    let text = |id: &str, y: i64| json!({ "op": "add_text", "id": id, "text": "Lies", "font": "DM Sans 700", "size_px": 30, "x": 50, "y": y, "color": "#ffffff", "start": 0, "duration": 6 });
    let lies = |x: f64| json!({ "scene": "room", "at": [x, 0, 0], "unit": 40, "turn": [-90, 0, 0] });
    s.edit(Some("a"), vec![
        json!({ "op": "set_scene", "layer": "room", "scene": { "camera": { "eye": [0, 2, 4], "at": [0, 0, 0], "fov": 40 }, "ground": { "kind": "none" }, "parts": { "ball": { "shape": "ball", "size": [0.3, 0.3, 0.3], "at": [0, 0.5, -1], "color": "#e02020" } } } }),
        json!({ "op": "set_layer", "layer": "room", "start": 0, "duration": 6 }),
        json!({ "op": "set_keyframes", "layer": "room", "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [0, 2, 4] }, { "at": 6, "value": [3, 1, 3] }] }),
        text("alone", 30),
        text("one", 30),
        text("two", 60),
        json!({ "op": "group_range", "group": "page", "layers": ["one", "two"] }),
        json!({ "op": "set_layer", "layer": "alone", "follow": lies(-0.8) }),
        json!({ "op": "set_shutter", "layer": "alone", "shutter": 180 }),
        json!({ "op": "set_group", "group": "page", "follow": lies(0.8), "keyframes": [{ "property": "rotation", "keys": [{ "at": 0, "value": 0 }, { "at": 6, "value": 60 }] }] }),
        json!({ "op": "add_effect", "group": "page", "effect": "soft_shadow" }),
    ]);
    // From its second second on, three seconds from the start of the film.
    s.edit(None, vec![place("shown", "a", "video", 0, 3, 1, 4)]);
    let mut seen = Vec::new();
    for k in [3 * FPS, 4 * FPS + 2, 7 * FPS - 1] {
        let (film, alone) = (s.look(None, k), s.look(Some("a"), k - 2 * FPS));
        same(&film, &alone, &format!("frame {k}"));
        seen.push(alone);
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2], "the camera goes round it");
    // And both are there.
    for hidden in [json!({ "op": "set_layer", "layer": "alone", "hidden": true }), json!({ "op": "set_group", "group": "page", "hidden": true })] {
        s.edit(Some("a"), vec![hidden]);
        let without = s.look(None, 3 * FPS);
        assert!(without != seen[0], "something that lies there does not show");
        seen[0] = without;
    }
}

#[test]
fn a_scene_looks_as_what_is_in_it_does_in_the_film_itself() {
    let around = |s: &Studio| {
        vec![
            json!({ "op": "add_clip", "id": "under", "media": s.video, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 8 }),
            json!({ "op": "add_text", "id": "over", "text": "Film", "font": "DM Sans 700", "size_px": 30, "x": 40, "y": 30, "color": "#22cc66" }),
        ]
    };
    let mut flat = Studio::new("flat");
    // Captions of the film lie over all of it, those of a scene under what the film has over that.
    let quiet = |ops: Vec<Value>| ops.into_iter().filter(|op| op["op"] != "add_cue").collect::<Vec<_>>();
    let ops = [quiet(content(&flat, 1, 1)), around(&flat)].concat();
    flat.edit(None, ops);
    let mut film = Studio::new("film");
    film.edit(None, vec![json!({ "op": "set_sequence", "id": "a" })]);
    let ops = quiet(content(&film, 0, 0));
    film.edit(Some("a"), ops);
    let ops = [around(&film), vec![place("shown", "a", "video", 1, 1, 0, 6)]].concat();
    film.edit(None, ops);
    for k in 0..8 * FPS {
        let (a, b) = (flat.look(None, k), film.look(None, k));
        same(&a, &b, &format!("frame {k}"));
    }
}

/// Glass and clear pictures of a 3D scene that is in a scene of the film show what lies behind them, as those of one in
/// the film itself do, and what an edit there has to say of them is said.
#[test]
fn what_is_clear_in_a_3d_scene_is_so_in_a_scene_of_the_film() {
    let panes = |s: &mut Studio| {
        let done = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=white@0.3:s=8x8,format=rgba", "-frames:v", "1"]).arg(s.root.join("faint.png")).status().expect("run ffmpeg");
        assert!(done.success());
        let faint = s.ws.asset_import(P, "faint.png", tomada::AssetKind::Image).unwrap().hash;
        let pane = |x: f64, more: Value| { let mut p = json!({ "shape": "box", "round": 0, "size": [0.7, 0.7, 0.01], "at": [x, 0, 0.6], "glow": 1 }); p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); p };
        json!({ "op": "set_scene", "layer": "glass", "scene": { "camera": { "eye": [0, 0, 5], "at": [0, 0, 0], "fov": 30 }, "parts": {
            "ball": { "shape": "ball", "color": "#e02020" }, "half": pane(-0.5, json!({ "opacity": 0.5, "color": "#ffffff" })), "faint": pane(0.5, json!({ "picture": faint, "clear": true })) } } })
    };
    let ground = |s: &Studio| json!({ "op": "add_clip", "id": "ground", "media": s.video, "stream": "video", "track": 0, "start": 0, "duration": 4 });
    let mut flat = Studio::new("clear-flat");
    let ops = vec![ground(&flat), panes(&mut flat)];
    flat.edit(None, ops);
    let mut film = Studio::new("clear-film");
    film.edit(None, vec![json!({ "op": "set_sequence", "id": "a" })]);
    let ops = vec![ground(&film), panes(&mut film)];
    film.edit(Some("a"), ops);
    film.edit(None, vec![place("shown", "a", "video", 0, 0, 0, 4)]);
    for k in [0, 7] {
        let seen = flat.look(None, k);
        same(&seen, &film.look(None, k), &format!("frame {k}"));
        same(&seen, &film.look(Some("a"), k), &format!("frame {k} of the scene alone"));
    }
    let clear = film.look(None, 0);
    let faint = film.ws.asset_import(P, "faint.png", tomada::AssetKind::Image).unwrap().hash;
    let solid = json!({ "op": "set_scene", "layer": "glass", "scene": { "parts": { "half": { "opacity": 1 }, "faint": { "clear": null } } } });
    film.edit(Some("a"), vec![solid]);
    assert!(film.look(None, 0) != clear, "it was seen through");
    let said = film.edit(Some("a"), vec![json!({ "op": "set_scene", "layer": "glass", "scene": { "parts": { "jar": { "shape": "box", "size": [0.5, 0.5, 0.5], "at": [0, 1, 0], "picture": faint, "side": "front", "clear": true } } } })]).notes;
    assert!(said.iter().any(|n| n.contains("drawn only where its picture")), "{said:?}");
}

/// Of two revisions, the frames that a change inside a scene reaches are told, where the film shows them.
#[test]
fn what_a_change_in_a_scene_reaches_is_told() {
    let mut s = Studio::new("reach");
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a" }), place("shown", "a", "video", 0, 3, 1, 4)]);
    let clip = json!({ "op": "add_clip", "id": "one", "media": s.video, "stream": "video", "track": 0, "start": 0, "duration": 6 });
    let before = s.edit(Some("a"), vec![clip, json!({ "op": "add_cue", "id": "said", "text": "One", "start": 2, "end": 3 })]).revision;
    let after = s.edit(Some("a"), vec![json!({ "op": "update_cue", "id": "said", "text": "Two" })]).revision;
    let told = serde_json::to_value(s.ws.render_compare(P, before, after, None, None).unwrap()).unwrap();
    assert_eq!((&told["differing_frames"], &told["affected_frames"]), (&json!([[20, 25]]), &json!([[20, 25]])), "{told}");
}

#[test]
fn a_scene_sounds_in_the_film_as_it_does_alone() {
    let mut s = Studio::new("sound");
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a" })]);
    let ops = sound(&s, 0);
    s.edit(Some("a"), ops);
    s.edit(None, vec![place("shown", "a", "video", 0, 3, 1, 4), place("heard", "a", "audio", 0, 3, 1, 4), json!({ "op": "link_clips", "clips": ["shown", "heard"] })]);
    let (film, alone) = (s.hear(None), s.hear(Some("a")));
    let at = |seconds: i64| (seconds * 48000 * 2) as usize;
    assert_eq!((film.len(), alone.len()), (at(7), at(6)));
    assert!(film[..at(3)].iter().all(|v| *v == 0.0));
    assert!(alone[at(1)..at(5)].iter().any(|v| v.abs() > 0.1));
    let off = film[at(3)..].iter().zip(&alone[at(1)..at(5)]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
    assert!(off < 1e-6, "off by {off}");
}

/// Louder than a file can hold it, and turned down by its clip: nothing is cut off on the way.
#[test]
fn a_loud_scene_turned_down_in_the_film_is_whole() {
    let mut s = Studio::new("loud");
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a" })]);
    let mut ops = sound(&s, 0);
    ops[2] = json!({ "op": "set_clip_gain", "clip": "high", "gain_db": 12 });
    ops.push(json!({ "op": "set_clip_gain", "clip": "low", "gain_db": 12 }));
    s.edit(Some("a"), ops);
    s.edit(None, vec![place("heard", "a", "audio", 0, 0, 0, 6), json!({ "op": "set_clip_gain", "clip": "heard", "gain_db": -20 })]);
    let (film, alone) = (s.hear(None), s.hear(Some("a")));
    let peak = |pcm: &[f32]| pcm.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak(&alone) > 2.0, "{}", peak(&alone));
    assert!((0.2..0.9).contains(&peak(&film)), "{}", peak(&film));
    let off = film.iter().zip(&alone).map(|(a, b)| (a - b * 0.1).abs()).fold(0.0, f32::max);
    assert!(film.len() == alone.len() && off < 1e-6, "off by {off}");
}

/// The windows of a player, alone and in the film.
#[test]
fn a_player_hears_a_scene_alone() {
    let mut s = Studio::new("player");
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a" })]);
    let ops = sound(&s, 0);
    s.edit(Some("a"), ops);
    s.edit(None, vec![place("heard", "a", "audio", 0, 3, 1, 4)]);
    let (film, alone) = (s.hear(None), s.hear(Some("a")));
    let head = s.head;
    let mut ask = |tool: &str, sequence: Option<&str>| {
        let args = json!({ "project": P, "revision": head, "start_sample": 24000, "n_samples": 48000, "sequence": sequence });
        s.ws.execute(serde_json::from_value(json!({ "tool": tool, "args": args })).unwrap()).unwrap()
    };
    for (sequence, all) in [(None, &film), (Some("a"), &alone)] {
        ask("audio_prewarm", sequence);
        let bytes: Vec<u8> = all[48000..144000].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(ask("render_pcm_window", sequence)["audio_sha256"], json!(tomada::state::sha256_hex(&bytes)), "{sequence:?}");
    }
}

#[test]
fn what_a_scene_does_not_take_is_said() {
    let mut s = Studio::new("said");
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a" }), json!({ "op": "set_sequence", "id": "b" }), place("shown", "a", "video", 0, 0, 0, 5)]);
    let said = s.refused(Some("a"), json!([place("in", "b", "video", 0, 0, 0, 5)]));
    assert!(said.contains("can't hold another scene"), "{said}");
    let said = s.refused(Some("a"), json!([{ "op": "set_canvas", "width": 320, "height": 180 }]));
    assert!(said.contains("Leave out sequence"), "{said}");
    let said = s.refused(Some("c"), json!([{ "op": "add_text", "id": "t", "text": "x", "font": "DM Sans 700", "size_px": 24, "x": 8, "y": 20 }]));
    assert!(said.contains("there are a, b"), "{said}");
    let said = s.refused(None, json!([{ "op": "remove_sequence", "id": "a" }]));
    assert!(said.contains("remove_clip"), "{said}");
    let said = s.refused(None, json!([{ "op": "set_transform", "clip": "shown", "scale": 0.5 }]));
    assert!(said.contains("not there yet"), "{said}");
    // Shown without its sound, once it has some.
    let tone = s.tone.clone();
    let made = s.edit(Some("a"), vec![json!({ "op": "add_clip", "id": "low", "media": tone, "stream": "audio", "track": 0, "start": 0, "duration": 5 })]);
    assert!(made.notes.iter().any(|n| n.contains("no clip of the film plays it")), "{:?}", made.notes);
    // In one edit both go.
    s.edit(None, vec![json!({ "op": "remove_clip", "id": "shown" }), json!({ "op": "remove_sequence", "id": "a" })]);
}
