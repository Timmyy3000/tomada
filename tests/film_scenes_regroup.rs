//! A part of a film made into a scene, and a scene taken apart: every picture and every sound stays as it was, or the
//! edit is refused with the name of what is in the way. Needs ffmpeg and a graphics adapter.
//!
//! `REGROUP_SEEDS=200 cargo test --release --test film_scenes_regroup` tries more films, `REGROUP_FROM` begins at another.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{audio, store, Code, MixOptions, Op, Time, Workspace};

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

impl Studio {
    fn state(&mut self) -> Value {
        json!(self.ws.project_status(P, None).unwrap().state)
    }

    /// Every picture there is, to the end of the film.
    fn pictures(&mut self) -> Vec<Vec<u8>> {
        let mut all = Vec::new();
        loop {
            match self.ws.render_frame_pixels_clean(P, None, all.len() as i64) {
                Ok(made) => all.push(made.1),
                Err(e) if e.message.contains("outside the timeline") => return all,
                Err(e) => panic!("frame {}: {e:?}", all.len()),
            }
        }
    }

    /// All there is to see and hear.
    fn all(&mut self, seconds: i64) -> (Vec<Vec<u8>>, Vec<f32>) {
        ((0..seconds * FPS).map(|k| self.look(None, k)).collect(), self.hear(None))
    }

    /// Make `ops` one edit. Nothing looks or sounds another way, back and forward again lead to the same, and so does
    /// the history as it is stored.
    #[track_caller]
    fn keeps(&mut self, what: &str, was: &(Vec<Vec<u8>>, Vec<f32>), ops: Vec<Value>) -> Value {
        let before = self.state();
        let made = self.edit(None, ops);
        let now = self.all(was.0.len() as i64 / FPS);
        for (k, (a, b)) in was.0.iter().zip(&now.0).enumerate() {
            assert!(a == b, "{what}: frame {k} is another");
        }
        assert_eq!(was.1.len(), now.1.len(), "{what}: the length of the sound");
        let most = was.1.iter().zip(&now.1).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(most < 1e-6, "{what}: the sound is off by {most}");
        let after = self.state();
        self.head = self.ws.edit_undo(P, self.head).unwrap().revision;
        assert_eq!(self.state(), before, "{what}: undone");
        self.head = self.ws.edit_redo(P, self.head).unwrap().revision;
        assert_eq!(self.state(), after, "{what}: made again");
        store::forget();
        let full = store::replay_full(&rusqlite::Connection::open(self.root.join(P)).unwrap(), Some(made.revision)).unwrap();
        assert_eq!((json!(full.1), full.2), (after.clone(), made.state_hash), "{what}: as it is stored");
        after
    }
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array().map(|l| l.iter().map(|v| v["id"].as_str().unwrap()).collect()).unwrap_or_default()
}

/// A film with something under, over, before and after what [`content`] puts at two seconds.
fn film(name: &str) -> Studio {
    let mut s = Studio::new(name);
    let text = |id: &str, y: i64, start: i64, long: i64| json!({ "op": "add_text", "id": id, "text": id, "font": "DM Sans 700", "size_px": 16, "x": 5, "y": y, "color": "#ff40a0", "start": start, "duration": long });
    let mut ops = vec![json!({ "op": "add_clip", "id": "under", "media": s.video, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 8 }), text("early", 80, 0, 2)];
    ops.extend(content(&s, 2, 1));
    ops.extend(sound(&s, 2));
    ops.push(text("late", 30, 8, 2));
    ops.push(json!({ "op": "add_clip", "id": "bed", "media": s.tone, "stream": "audio", "track": 2, "start": 0, "source_in": 0, "duration": 8 }));
    s.edit(None, ops);
    s
}

const CLIPS: [&str; 5] = ["one", "two", "small", "low", "high"];
const LAYERS: [&str; 4] = ["title", "block", "n", "ball"];

#[test]
fn a_part_becomes_a_scene_and_comes_back() {
    let mut s = film("there-and-back");
    let was = s.all(10);
    let in_scene = s.keeps("into a scene", &was, vec![json!({ "op": "set_sequence", "id": "part", "name": "The part", "clips": CLIPS, "layers": LAYERS, "cues": ["said"], "clip": "shown" })]);
    let scene = &in_scene["sequences"][0];
    assert_eq!((scene["name"].as_str(), ids(&scene["clips"]).len(), ids(&scene["layers"])), (Some("The part"), 5, LAYERS.to_vec()));
    assert_eq!((ids(&in_scene["layers"]), in_scene["timeline"]["clips"].as_array().unwrap().len()), (vec!["early", "late"], 4));
    assert!(in_scene["layer_groups"].is_null() && in_scene["timeline"]["transitions"].is_null());
    let shown = in_scene["timeline"]["clips"].as_array().unwrap().iter().find(|c| c["id"] == "shown").unwrap();
    assert_eq!((&shown["track"], &shown["start"], &shown["duration"]), (&json!(1), &json!("2"), &json!("6")));
    // Alone it begins where it began in the film, and an edit in it is one like any other.
    assert!(s.look(Some("part"), 0) != s.look(Some("part"), 12));
    s.edit(Some("part"), vec![json!({ "op": "update_text", "id": "title", "text": "Other" })]);
    assert!(s.look(None, 12) != was.0[12]);
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;

    let apart = s.keeps("apart again", &was, vec![json!({ "op": "remove_sequence", "id": "part", "apart": true })]);
    assert!(apart["sequences"].is_null());
    assert_eq!(apart["timeline"]["clips"].as_array().unwrap().len(), 7);
    let title = apart["layers"].as_array().unwrap().iter().find(|l| l["id"] == "title").unwrap();
    assert_eq!(title["group"], json!("The part/both"), "{title}");
    assert_eq!(apart["layer_groups"][0]["group"], json!("The part/both"));
}

#[test]
fn a_group_becomes_a_scene() {
    let mut s = film("group");
    let was = s.all(10);
    let now = s.keeps("a group", &was, vec![json!({ "op": "set_sequence", "id": "both", "group": "both" })]);
    let scene = &now["sequences"][0];
    assert_eq!((ids(&scene["clips"]), ids(&scene["layers"]), scene["layer_groups"][0]["group"].as_str()), (vec!["small"], vec!["title", "n"], Some("both")));
    assert_eq!(ids(&now["timeline"]["clips"]).iter().filter(|c| **c == "both").count(), 1);
}

#[test]
fn what_would_look_or_sound_different_is_refused_by_name() {
    let mut s = film("refused");
    s.edit(None, vec![
        json!({ "op": "add_text", "id": "always", "text": "x", "font": "DM Sans 700", "size_px": 12, "x": 150, "y": 85 }),
        json!({ "op": "set_track", "track": 1, "role": "effects" }),
        json!({ "op": "set_duck", "track": 0, "by": ["effects"], "depth_db": -12 }),
        json!({ "op": "set_moment", "id": "beat", "clip": "high", "edge": "start" }),
        json!({ "op": "set_layer", "layer": "late", "start_on": { "moment": "beat", "offset": 4 } }),
    ]);
    let before = s.state();
    let ask = |fields: Value| {
        let mut op = json!({ "op": "set_sequence", "id": "part" });
        op.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        json!([op])
    };
    for (what, fields, says) in [
        ("half a transition", json!({ "clips": ["one"] }), &["transition \"fade\"", "\"two\""][..]),
        ("half a group", json!({ "layers": ["title"] }), &["group \"both\"", "layer \"title\""]),
        ("something between", json!({ "clips": ["one", "two"], "layers": ["ball"] }), &["is drawn", "the whole scene"]),
        ("a layer without an end", json!({ "layers": ["always"], "clips": ["bed"] }), &["layer \"always\" has no end"]),
        ("a moment and not what hangs on it", json!({ "clips": ["high"] }), &["\"late\"", "moment \"beat\""]),
        ("what hangs on a moment that stays", json!({ "layers": ["late"] }), &["\"late\"", "moment \"beat\""]),
        ("a sound without what it goes down under", json!({ "clips": ["low"] }), &["\"low\" is turned down under clip \"high\""]),
        ("nothing there", json!({ "clips": ["none"] }), &["no clip \"none\""]),
        ("an empty group", json!({ "group": "none" }), &["nothing is in a group \"none\""]),
        ("a file as well", json!({ "clips": ["bed"], "file": "x.toma" }), &["takes a file, or clips"]),
        ("a taken id for the clip", json!({ "clips": ["bed"], "clip": "under" }), &["\"under\""]),
        ("a patch of one's own", json!({ "made": true, "patch": { "to": 1 } }), &["set by the engine"]),
    ] {
        let said = s.refused(None, ask(fields));
        assert!(says.iter().all(|says| said.contains(says)) && said.contains("Nothing was committed"), "{what}: {said}");
    }
    s.edit(None, vec![json!({ "op": "set_track", "track": 2, "locked": true })]);
    let said = s.refused(None, ask(json!({ "clips": ["bed"] })));
    assert!(said.contains("audio track 2 is locked"), "{said}");
    s.edit(None, vec![json!({ "op": "set_track", "track": 2, "locked": false })]);
    assert_eq!(s.state(), before);
}

#[test]
fn a_scene_that_is_cut_off_comes_apart_where_it_can() {
    let mut s = Studio::new("cut");
    let (video, tone) = (s.video.clone(), s.tone.clone());
    let clip = |id: &str, media: &str, stream: &str, start: i64, from: i64, long: i64| json!({ "op": "add_clip", "id": id, "media": media, "stream": stream, "track": 0, "start": start, "source_in": from, "duration": long });
    let text = |id: &str, y: i64| json!({ "op": "add_text", "id": id, "text": id, "font": "DM Sans 700", "size_px": 16, "x": 5, "y": y, "color": "#ff40a0" });
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a", "name": "Part" }), clip("main", &video, "video", 0, 0, 2), clip("voice", &tone, "audio", 0, 0, 1), text("words", 80), json!({ "op": "set_layer", "layer": "words", "duration": 2 })]);
    s.edit(None, vec![json!({ "op": "group_range", "group": "Part", "layers": ["words"], "clips": [] }), json!({ "op": "add_clip", "id": "over", "media": video, "stream": "video", "track": 1, "start": 3, "source_in": 1, "duration": 4 }), json!({ "op": "set_transform", "clip": "over", "scale": 0.3, "x": 40, "y": 20 })]);
    s.edit(Some("a"), vec![clip("main", &video, "video", 0, 1, 6), clip("voice", &tone, "audio", 0, 1, 6), json!({ "op": "set_clip_gain", "clip": "voice", "gain_db": -3 }), text("words", 40), json!({ "op": "add_cue", "id": "said", "text": "What is said", "start": 0, "end": 3 })]);
    // From its second second on, until a second before its end; the film's own clip lies over it on the next track.
    s.edit(None, vec![place("shown", "a", "video", 0, 2, 1, 4), place("heard", "a", "audio", 0, 2, 1, 4), json!({ "op": "set_clip_gain", "clip": "heard", "gain_db": -6 }), json!({ "op": "set_fade", "clip": "heard", "fade_in": 1 })]);
    let was = s.all(7);
    let apart = json!({ "op": "remove_sequence", "id": "a", "apart": true });
    let said = s.refused(None, json!([apart]));
    assert!(said.contains("clip \"over\" is drawn over the scene and its caption \"said\""), "{said}");
    s.edit(Some("a"), vec![json!({ "op": "update_cue", "id": "said", "end": 2 })]);
    let was = (s.all(7).0, was.1);
    let now = s.keeps("cut off", &was, vec![apart.clone()]);
    let clips = ids(&now["timeline"]["clips"]).into_iter().map(String::from).collect::<Vec<_>>();
    assert!(clips.iter().any(|c| c == "main") && clips.iter().any(|c| c == "main-2") && clips.iter().any(|c| c == "voice-2"), "{clips:?}");
    let words = now["layers"].as_array().unwrap().iter().find(|l| l["id"] == "words-2").unwrap();
    assert_eq!((&words["group"], &words["start"], &words["duration"]), (&json!("Part 2"), &json!("2"), &json!("4")), "{words}");

    // What can't be cut, shared or placed says so.
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    for (inside, outside, says) in [
        (json!([{ "op": "set_keyframes", "layer": "words", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 2, "value": 1 }] }]), json!([]), "layer \"words\" begins before that and moves"),
        (json!([{ "op": "split_clip", "id": "voice", "at": 3 }]), json!([]), "have to be shared by clips \"voice\""),
        (json!([]), json!([place("again", "a", "video", 3, 0, 0, 2)]), "shown more than once"),
        (json!([]), json!([{ "op": "remove_clip", "id": "shown" }, { "op": "remove_clip", "id": "heard" }]), "is not in the film"),
        (json!([]), json!([{ "op": "remove_clip", "id": "shown", "alone": true }]), "only the sound"),
        (json!([]), json!([{ "op": "set_track", "track": 0, "stream": "video", "hidden": true }]), "is hidden"),
    ] {
        let mut back = 0;
        for (sequence, ops) in [(Some("a"), inside), (None, outside)] {
            let ops = ops.as_array().unwrap().clone();
            if !ops.is_empty() {
                s.edit(sequence, ops);
                back += 1;
            }
        }
        let said = s.refused(None, json!([apart]));
        assert!(said.contains(says), "{says}: {said}");
        for _ in 0..back {
            s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
        }
    }
    // Only its picture in the film: its sound comes along and is not heard, as before.
    s.edit(None, vec![json!({ "op": "remove_clip", "id": "heard", "alone": true })]);
    let was = s.all(7);
    let now = s.keeps("without its sound", &was, vec![apart]);
    assert!(now["timeline"]["audio_tracks"].as_array().unwrap().iter().any(|t| t["muted"] == true), "{now}");
}

#[test]
fn a_sound_that_is_left_behind_is_told() {
    let mut s = Studio::new("linked");
    let (video, tone) = (s.video.clone(), s.tone.clone());
    s.edit(None, vec![
        json!({ "op": "add_clip", "id": "face", "media": video, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 4 }),
        json!({ "op": "add_clip", "id": "voice", "media": tone, "stream": "audio", "track": 0, "start": 0, "source_in": 0, "duration": 4 }),
        json!({ "op": "link_clips", "clips": ["face", "voice"] }),
    ]);
    let made = s.edit(None, vec![json!({ "op": "set_sequence", "id": "a", "clips": ["face"] })]);
    assert!(made.notes.iter().any(|n| n.contains("\"face\"") && n.contains("\"voice\"") && n.contains("stays in the film")), "{:?}", made.notes);
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    let made = s.edit(None, vec![json!({ "op": "set_sequence", "id": "a", "clips": ["face", "voice"] })]);
    assert!(made.notes.is_empty(), "{:?}", made.notes);
}

/// What holds on to a 3D scene and the scene go together, there and back, also under another name.
#[test]
fn what_holds_on_to_a_scene_goes_with_it() {
    let mut s = Studio::new("holds");
    let text = |id: &str, x: i64| json!({ "op": "add_text", "id": id, "text": id, "font": "DM Sans 700", "size_px": 16, "x": x, "y": 40, "start": 1, "duration": 3 });
    let room = |color: &str| json!({ "op": "set_scene", "layer": "room", "scene": { "parts": { "box": { "shape": "box", "color": color } } } });
    s.edit(None, vec![
        room("#c08020"),
        json!({ "op": "set_layer", "layer": "room", "start": 1, "duration": 3 }),
        json!({ "op": "set_keyframes", "layer": "room", "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [0, 0, 9] }, { "at": 3, "value": [3, 1, 5] }] }),
        text("label", 5), text("sign", 60), text("free", 100),
        json!({ "op": "set_layer", "layer": "label", "follow": { "scene": "room", "at": [1, 0, 0] } }),
        json!({ "op": "group_range", "group": "board", "layers": ["sign"], "clips": [] }),
        json!({ "op": "set_group", "group": "board", "follow": { "scene": "room", "at": [-1, 0, 0] } }),
    ]);
    let into = |layers: &[&str]| json!({ "op": "set_sequence", "id": "a", "name": "Part", "layers": layers });
    for (layers, says) in [
        (&["label"][..], &["layer \"label\" goes into the scene and follows layer \"room\""][..]),
        (&["sign"], &["group \"board\" goes into the scene and follows layer \"room\""]),
        (&["room"], &["stays in the film and follows layer \"room\""]),
        (&["room", "label"], &["group \"board\" stays in the film and follows layer \"room\""]),
        (&["room", "sign"], &["layer \"label\" stays in the film and follows layer \"room\""]),
    ] {
        let said = s.refused(None, json!([into(layers)]));
        assert!(says.iter().all(|says| said.contains(says)), "{layers:?}: {said}");
    }
    let was = s.all(4);
    s.keeps("into a scene", &was, vec![into(&["room", "label", "sign"])]);
    // Another `room` and `label` in the film by then: those that come out get other names, and hold on to their own.
    s.edit(None, vec![room("#20c080"), json!({ "op": "set_layer", "layer": "room", "start": 0, "duration": 1 }), json!({ "op": "add_text", "id": "label", "text": "other", "font": "DM Sans 700", "size_px": 16, "x": 5, "y": 80, "start": 0, "duration": 1 })]);
    let was = s.all(4);
    let now = s.keeps("and out again", &was, vec![json!({ "op": "remove_sequence", "id": "a", "apart": true })]);
    let layers = now["layers"].as_array().unwrap();
    let label = layers.iter().find(|l| l["id"] == "label-2").unwrap();
    assert!(label["follow"]["scene"] == "room-2" && layers.iter().any(|l| l["id"] == "room-2"), "{label}");
    let board = now["layer_groups"].as_array().unwrap().iter().find(|g| g["group"] == "Part/board").unwrap();
    assert_eq!(board["follow"]["scene"], "room-2", "{board}");
}

/// A graph that is without its point and its value stays so when its scene comes apart, and stays a graph, though the
/// film has one of the same name by then. A layer of one's own that is called like the point is left as it is.
#[test]
fn a_graph_comes_out_of_a_scene_as_it_was() {
    let mut s = Studio::new("graph");
    let plot = |group: &str, more: Value| {
        let mut op = json!({ "op": "set_plot", "group": group });
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        op
    };
    let graph = |y: &str| json!({ "y": y, "frame": { "x": 20, "y": 10, "width": 120, "height": 60 }, "draw": 1, "duration": 3, "point": false, "value": false });
    let mine = |text: &str| json!({ "op": "add_text", "id": "g-point", "text": text, "font": "DM Sans 700", "size_px": 16, "x": 5, "y": 80, "group": "g", "start": 0, "duration": 3 });
    s.edit(None, vec![plot("g", graph("sin(x)")), mine("Mine")]);
    let was = s.all(3);
    let names = ids(&s.state()["layers"]).into_iter().map(str::to_string).collect::<Vec<_>>();
    s.keeps("into a scene", &was, vec![json!({ "op": "set_sequence", "id": "a", "name": "Part", "layers": names })]);
    s.edit(Some("a"), vec![plot("g", json!({ "color": "#ff0000" }))]);
    // Another graph `g` in the film, later on, that is without its formula.
    let mut other = graph("cos(x)");
    other.as_object_mut().unwrap().extend(json!({ "start": 3, "formula": false, "point": true }).as_object().unwrap().clone());
    s.edit(None, vec![plot("g", other)]);
    let was = s.all(6);
    s.keeps("and out again", &was, vec![json!({ "op": "remove_sequence", "id": "a", "apart": true })]);

    let told = |s: &mut Studio| {
        let all = s.ws.execute(serde_json::from_value(json!({ "tool": "project_status", "args": { "project": P, "detail": "full" } })).unwrap()).unwrap();
        let graphs: Vec<Value> = all["graphs"].as_array().unwrap().clone();
        let of = |group: &str| graphs.iter().find(|g| g["group"] == group).unwrap_or_else(|| panic!("no graph {group}: {graphs:?}")).clone();
        (of("g"), of("Part/g"), all["state"]["layers"].as_array().unwrap().clone())
    };
    for color in ["#ff0000", "#00ff00"] {
        let (films, came, layers) = told(&mut s);
        assert_eq!((&came["y"], &came["curves"], &came["points"], &came["values"], &came["formulas"]), (&json!("sin(x)"), &json!(["g-2-curve"]), &json!([]), &json!([]), &json!(["g-2-formula"])), "{color}");
        assert_eq!((&films["y"], &films["curves"], &films["points"], &films["values"], &films["formulas"]), (&json!("cos(x)"), &json!(["g-curve"]), &json!(["g-point"]), &json!([]), &json!([])), "{color}");
        let own = layers.iter().find(|l| l["id"] == "g-2-point").unwrap();
        assert_eq!((&own["text"], &own["group"]), (&json!("Mine"), &json!("Part/g")), "{color}");
        assert!(!layers.iter().any(|l| l["id"] == "g-2-value"), "{color}");
        s.edit(None, vec![plot("Part/g", json!({ "color": "#00ff00" }))]);
    }
}

/// A locked caption track is held, whichever way its captions would go.
#[test]
fn locked_captions_stay_where_they_are() {
    let mut s = Studio::new("locked");
    let cue = |id: &str, start: i64| json!({ "op": "add_cue", "id": id, "text": id, "start": start, "end": start + 1 });
    let lock = |locked: bool| vec![json!({ "op": "set_caption_track", "locked": locked })];
    let video = s.video.clone();
    s.edit(None, vec![json!({ "op": "add_clip", "id": "main", "media": video, "stream": "video", "track": 0, "start": 0, "source_in": 0, "duration": 4 }), cue("one", 0), cue("two", 2)]);
    let into = json!({ "op": "set_sequence", "id": "a", "clips": ["main"], "cues": ["one"] });
    let apart = json!({ "op": "remove_sequence", "id": "a", "apart": true });

    s.edit(None, lock(true));
    let said = s.refused(None, json!([into]));
    assert!(said.contains("caption \"one\"") && said.contains("track is locked"), "{said}");
    // What names none of them is not held by it.
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "b", "clips": ["main"] })]);
    s.edit(None, vec![json!({ "op": "remove_sequence", "id": "b", "apart": true })]);
    s.edit(None, lock(false));
    let was = s.all(4);
    let id = s.state()["timeline"]["clips"][0]["id"].clone();
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a", "clips": [id], "cues": ["one"] })]);

    s.edit(None, lock(true));
    let said = s.refused(None, json!([apart]));
    assert!(said.contains("into the film, whose caption track is locked"), "{said}");
    s.edit(None, lock(false));
    s.edit(Some("a"), lock(true));
    let said = s.refused(None, json!([apart]));
    assert!(said.contains("caption track of sequence \"a\" is locked"), "{said}");
    s.edit(Some("a"), lock(false));
    s.keeps("unlocked", &was, vec![apart]);
}

/// Making a scene of a part moves captions, moments and transitions of the film, as their own ops do: an edit in another
/// scene that was planned before it is told, and the other way round. A new empty scene is in nobody's way.
#[test]
fn a_scene_made_of_a_part_meets_other_edits() {
    let mut s = Studio::new("meets");
    let text = |id: &str| json!({ "op": "add_text", "id": id, "text": id, "font": "DM Sans 700", "size_px": 16, "x": 5, "y": 40, "start": 0, "duration": 2 });
    s.edit(None, vec![text("mine"), text("other"), json!({ "op": "set_sequence", "id": "b" })]);
    let late = |s: &mut Studio, on: i64, sequence: Option<&str>, op: Value| {
        let ops: Vec<Op> = serde_json::from_value(json!([op])).unwrap();
        s.ws.set_sequence(sequence);
        let made = s.ws.edit_apply(P, on, &ops, None, None);
        s.ws.set_sequence(None);
        made.map(|made| s.head = made.revision).map_err(|e| e.code)
    };
    let planned = s.head;
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "c" })]);
    assert_eq!(late(&mut s, planned, Some("b"), text("in-b")), Ok(()), "a new scene that is empty");
    let planned = s.head;
    s.edit(None, vec![json!({ "op": "set_sequence", "id": "a", "layers": ["mine"] })]);
    assert_eq!(late(&mut s, planned, Some("b"), text("later")), Err(Code::StaleRevision), "in a scene, after one was made of a part");
    let planned = s.head;
    s.edit(Some("b"), vec![text("again")]);
    assert_eq!(late(&mut s, planned, None, json!({ "op": "set_sequence", "id": "d", "layers": ["other"] })), Err(Code::StaleRevision), "a part, after an edit in a scene");
    s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
    let planned = s.head;
    s.edit(None, vec![json!({ "op": "remove_sequence", "id": "a", "apart": true })]);
    assert_eq!(late(&mut s, planned, Some("b"), text("last")), Err(Code::StaleRevision), "in a scene, after another was taken apart");
}

/// Under a track with nothing on it, a text is over what comes before it in the list. A scene there would change that.
#[test]
fn texts_with_no_clip_between_them_keep_their_order() {
    let mut s = Studio::new("order");
    let text = |id: &str, color: &str, below: Value| json!({ "op": "add_text", "id": id, "text": "Same", "font": "DM Sans 700", "size_px": 40, "x": 10, "y": 50, "color": color, "start": 0, "duration": 2, "below_track": below });
    s.edit(None, vec![text("red", "#ff0000", Value::Null), text("blue", "#0000ff", json!(3))]);
    let was = s.all(2);
    let into = json!({ "op": "set_sequence", "id": "a", "layers": ["red"] });
    let now = s.keeps("the lower one goes", &was, vec![into.clone()]);
    assert!(now["timeline"]["clips"][0]["track"].as_i64().unwrap() < 3, "{now}");
    s.keeps("and comes back", &was, vec![json!({ "op": "remove_sequence", "id": "a", "apart": true })]);

    s.edit(None, vec![json!({ "op": "set_layer", "layer": "blue", "below_track": 0 })]);
    assert!(s.all(2).0 == was.0, "blue is still over red");
    let said = s.refused(None, json!([into]));
    assert!(said.contains("layer \"blue\" is drawn over layer \"red\" at 0 s"), "{said}");

    // Only the scene keeps them apart.
    s.edit(None, vec![json!({ "op": "set_layer", "layer": "red", "below_track": null }), json!({ "op": "set_sequence", "id": "a" }), json!({ "op": "add_clip", "id": "shown", "media": "sequence:a", "stream": "video", "track": 1, "start": 0, "source_in": 0, "duration": 2 })]);
    s.edit(Some("a"), vec![json!({ "op": "add_text", "id": "small", "text": "x", "font": "DM Sans 700", "size_px": 12, "x": 5, "y": 85, "color": "#ffffff", "duration": 2 })]);
    let apart = json!({ "op": "remove_sequence", "id": "a", "apart": true });
    let said = s.refused(None, json!([apart]));
    assert!(said.contains("layer \"blue\" is drawn under layer \"red\" at 0 s") && said.contains("with index in set_layer"), "{said}");
    let was = s.all(2);
    s.edit(None, vec![json!({ "op": "set_layer", "layer": "red", "index": 1 })]);
    s.keeps("in another order", &was, vec![apart]);
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 >> 11
    }
    /// `0 .. n`
    fn below(&mut self, n: i64) -> i64 {
        (self.next() % n as u64) as i64
    }
}

/// A film put together at random and a part of it chosen at random: it goes into a scene with every picture as it was, or
/// it is refused. And out again. How many went.
#[test]
fn any_part_of_any_film_stays_as_it_was_or_is_refused() {
    let env = |name: &str, or: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let from = env("REGROUP_FROM", 1);
    let (mut into, mut apart, mut why) = (0, 0, Vec::new());
    for seed in from..from + env("REGROUP_SEEDS", 8) {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut s = Studio::new(&format!("random-{seed}"));
        let mut ops = Vec::new();
        for i in 0..6 {
            let (track, slot, long) = (dice.below(3), dice.below(2), 1 + dice.below(4));
            let id = format!("c{i}");
            if ops.iter().any(|o: &Value| o["op"] == "add_clip" && o["track"] == track && o["start"] == slot * 4) {
                continue;
            }
            ops.push(json!({ "op": "add_clip", "id": id, "media": s.video, "stream": "video", "track": track, "start": slot * 4, "source_in": dice.below(4), "duration": long }));
            ops.push(json!({ "op": "set_transform", "clip": id, "scale": 0.5, "x": dice.below(60) - 30, "y": dice.below(40) - 20 }));
        }
        for i in 0..6 {
            let id = format!("t{i}");
            let mut text = json!({ "op": "add_text", "id": id, "text": format!("Text {i}"), "font": "DM Sans 700", "size_px": 30, "x": dice.below(60), "y": 30 + dice.below(50), "color": (["#ff4040", "#40ff40", "#4040ff"][dice.below(3) as usize]), "start": dice.below(7) });
            if dice.below(6) > 0 {
                text["duration"] = json!(1 + dice.below(4));
            }
            if dice.below(3) == 0 {
                text["below_track"] = json!(dice.below(4));
            }
            ops.push(text);
            if dice.below(3) == 0 {
                ops.push(json!({ "op": "set_keyframes", "layer": id, "property": "opacity", "keys": [{ "at": 0, "value": 0.2 }, { "at": 1, "value": 1 }] }));
            }
        }
        if dice.below(2) == 0 {
            ops.push(json!({ "op": "group_range", "group": "g", "layers": ["t1", "t2"], "clips": [] }));
            ops.push(json!({ "op": "set_group", "group": "g", "keyframes": [{ "property": "position", "keys": [{ "at": 1, "value": { "x": 0, "y": 0 } }, { "at": 6, "value": { "x": 30, "y": -10 } }] }] }));
        }
        ops.push(json!({ "op": "add_cue", "id": "q", "text": "Said", "start": dice.below(4), "end": 5 }));
        // In half of them a 3D scene whose camera goes, with texts and a group that hold on to it. Dice of its own: the
        // rest of each film is as it was before there were such.
        let mut also = Dice(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        if also.below(2) == 0 {
            let start = also.below(4);
            ops.push(json!({ "op": "set_scene", "layer": "room", "scene": { "parts": { "box": { "shape": "box", "color": "#c08020" } } } }));
            ops.push(json!({ "op": "set_layer", "layer": "room", "start": start, "duration": 3 + also.below(3), "index": also.below(6), "below_track": (if also.below(2) == 0 { json!(also.below(4)) } else { Value::Null }) }));
            ops.push(json!({ "op": "set_keyframes", "layer": "room", "property": "scene", "param": "camera.eye", "keys": [{ "at": 0, "value": [0, 0, 9] }, { "at": 3, "value": [3, 1, 5] }] }));
            let mut point = |unit: i64| json!({ "scene": "room", "at": [also.below(3) - 1, also.below(3) - 1, 0], "unit": unit });
            ops.push(json!({ "op": "set_layer", "layer": "t0", "follow": point(20) }));
            ops.push(json!({ "op": "group_range", "group": "sign", "layers": ["t4", "t5"], "clips": [] }));
            ops.push(json!({ "op": "set_group", "group": "sign", "follow": point(25) }));
        }
        s.edit(None, ops);
        let state = s.state();
        let was = s.pictures();
        for turn in 0..12 {
            let most = 2 + dice.below(5);
            // Here and there, or nearly all that begins in some seconds.
            let (stretch, first, long) = (dice.below(2) == 0, dice.below(6), 2 + dice.below(5));
            let mut some = |list: &Value| {
                let begins = |v: &Value| v["start"].as_str().map_or(0, |t| t.parse::<i64>().unwrap());
                let of = |v: &&Value| if stretch { (first..first + long).contains(&begins(v)) && dice.below(12) > 0 } else { dice.below(most) == 0 };
                list.as_array().into_iter().flatten().filter(of).map(|v| v["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()
            };
            let (clips, layers, cues) = (some(&state["timeline"]["clips"]), some(&state["layers"]), some(&state["timeline"]["captions"]["cues"]));
            let what = format!("seed {seed}, turn {turn}: {clips:?} {layers:?} {cues:?}");
            if clips.is_empty() && layers.is_empty() && cues.is_empty() {
                continue;
            }
            for op in [json!({ "op": "set_sequence", "id": "part", "clips": clips, "layers": layers, "cues": cues }), json!({ "op": "remove_sequence", "id": "part", "apart": true })] {
                let ops: Vec<Op> = serde_json::from_value(json!([op])).unwrap();
                let made = match s.ws.edit_apply(P, s.head, &ops, None, None) {
                    Ok(made) => made,
                    Err(e) => {
                        why.push(format!("{what}: {}", e.message));
                        break;
                    }
                };
                s.head = made.revision;
                *(if op["apart"] == true { &mut apart } else { &mut into }) += 1;
                let now = s.pictures();
                assert_eq!(now.len(), was.len(), "{what}: the length after {}\n{state}", op["op"]);
                // A scene is drawn on a picture of its own first, so a soft edge may be rounded once more: by 1, here and there.
                for k in 0..was.len() {
                    let off = now[k].iter().zip(&was[k]).map(|(a, b)| a.abs_diff(*b)).filter(|d| *d > 0).collect::<Vec<_>>();
                    let most = off.iter().max().copied().unwrap_or(0);
                    assert!(most <= 1 && off.len() * 200 <= was[k].len(), "{what}: frame {k} is another after {}, {} values by {most} at most\n{state}\n{}", op["op"], off.len(), s.state());
                }
            }
            while s.state() != state {
                s.head = s.ws.edit_undo(P, s.head).unwrap().revision;
            }
        }
    }
    println!("{into} into a scene, {apart} apart again; refused:\n{}", why.join("\n"));
    assert!(into >= 6 && apart >= 4, "{into} into a scene and {apart} apart again are too few to say anything:\n{}", why.join("\n"));
}
