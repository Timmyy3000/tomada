//! Another project brought into a film as a scene: it looks and sounds as it did, names in the film go on meaning what
//! they meant, and a file that says what no edit could make is refused whole. Needs ffmpeg and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use rusqlite::{params, Connection};
use serde_json::{json, Value};
use tomada::{state, store, Code, Op, Request, State, Workspace};

const FILM: &str = "film.toma";
const PART: &str = "parts/talk.toma";

struct Desk {
    root: PathBuf,
    ws: Workspace,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn tint(red: f32) -> String {
    format!("/* tomada effect\n{{ \"name\": \"tint\", \"version\": \"1\", \"description\": \"d\", \"use_when\": \"u\", \"fails_when\": \"f\", \"kind\": \"filter\", \"inputs\": [\"picture\"], \"params\": [{{ \"name\": \"much\", \"type\": \"number\", \"label\": \"Much\", \"unit\": \"fraction\", \"min\": 0, \"max\": 1, \"default\": 0.5 }}] }}\n*/\nfn effect(uv: vec2f) -> vec4f {{\n    let c = sample(uv);\n    return vec4f(mix(c.rgb, vec3f({red:?}, 0.0, 0.0) * c.a, params.much), c.a);\n}}\n")
}

impl Desk {
    /// An empty film, and the project of a part in a folder of its own.
    fn new(name: &str) -> Desk {
        let root = std::env::temp_dir().join(format!("tomada-scenes-brought-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("parts/media")).unwrap();
        let root = root.canonicalize().unwrap();
        for (file, source, codec) in [("v.mp4", "testsrc2=s=160x90:r=5:d=8", &["-c:v", "libx264", "-pix_fmt", "yuv420p"][..]), ("t.wav", "aevalsrc='0.4*sin(2*PI*t*(200+40*t))':s=48000:d=8", &["-c:a", "pcm_s16le"])] {
            let done = Command::new("ffmpeg").args(["-hide_banner", "-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", source]).args(codec).arg(root.join("parts/media").join(file)).status().expect("run ffmpeg");
            assert!(done.success());
        }
        let mut d = Desk { ws: Workspace::without_cache(&root).unwrap(), root };
        for p in [FILM, PART] {
            d.call(p, "project_create", json!({ "width": 160, "height": 90, "frame_rate": 5 })).unwrap();
        }
        d
    }

    fn call(&mut self, project: &str, tool: &str, mut args: Value) -> tomada::Result<Value> {
        args["project"] = json!(project);
        self.ws.execute(serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).expect("a call a client may send"))
    }

    fn tip(&mut self, project: &str) -> i64 {
        self.call(project, "project_status", json!({})).unwrap()["head_revision"].as_i64().unwrap()
    }

    #[track_caller]
    fn edit(&mut self, project: &str, ops: Value) -> Value {
        let on = self.tip(project);
        self.call(project, "edit_apply", json!({ "expected_revision": on, "ops": ops })).unwrap()
    }

    /// Everything a part can hold: footage with a transition, a mask and an effect of its own, sound with a duck and a
    /// made sound on a moment, words, a drawing, a 3D scene, groups with keys and captions.
    fn part(&mut self) {
        let video = self.call(PART, "media_import", json!({ "path": "parts/media/v.mp4" })).unwrap()["hash"].clone();
        let tone = self.call(PART, "media_import", json!({ "path": "parts/media/t.wav" })).unwrap()["hash"].clone();
        self.call(PART, "effect_create", json!({ "source": tint(1.0) })).unwrap();
        let clip = |id: &str, track: i64, start: i64, from: i64, long: i64| json!({ "op": "add_clip", "id": id, "media": video, "stream": "video", "track": track, "start": start, "source_in": from, "duration": long });
        self.edit(PART, json!([
            { "op": "set_project_name", "name": "The talk" },
            clip("one", 0, 0, 1, 2),
            clip("two", 0, 2, 4, 4),
            { "op": "add_transition", "id": "fade", "transition": "dissolve", "from": "one", "to": "two", "before": "1/2", "after": "1/2" },
            clip("small", 1, 1, 0, 3),
            { "op": "set_transform", "clip": "small", "scale": 0.4, "x": 30, "y": 10 },
            { "op": "set_mask", "clip": "small", "mask": { "path": "M40 10H120V80H40Z", "feather": 4 } },
            { "op": "add_effect", "id": "red", "clip": "small", "effect": "tint", "params": { "much": 0.7 } },
            { "op": "set_keyframes", "clip": "small", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 1 }] },
            { "op": "add_text", "id": "title", "text": "Scene", "font": "DM Sans 700", "size_px": 24, "x": 8, "y": 20, "color": "#ffffff", "start": 0, "duration": 4 },
            { "op": "add_effect", "id": "soft", "layer": "title", "effect": "glow" },
            { "op": "add_vector", "id": "block", "path": "M0 0H50V40H0Z", "fill": "#3366aa", "x": 90, "y": 40, "start": 1, "duration": 3 },
            { "op": "set_scene", "layer": "ball", "scene": { "parts": { "ball": { "shape": "ball", "color": "#e02020" } } } },
            { "op": "set_layer", "layer": "ball", "start": 3, "duration": 3 },
            { "op": "group_range", "group": "both", "layers": ["title", "block"] },
            { "op": "set_group", "group": "both", "keyframes": [{ "property": "position", "keys": [{ "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 3, "value": { "x": 20, "y": 5 } }] }] },
            { "op": "add_cue", "id": "said", "text": "What is said", "start": 1, "end": 5 },
            { "op": "add_clip", "id": "low", "media": tone, "stream": "audio", "track": 0, "start": 0, "source_in": 1, "duration": 5 },
            { "op": "set_track", "track": 0, "role": "music" },
            { "op": "set_track", "track": 1, "role": "effects" },
            { "op": "set_duck", "track": 0, "by": ["effects"], "depth_db": -12, "attack": "1/5", "recovery": "1/5" },
            { "op": "set_moment", "id": "turn", "at": 2 },
            { "op": "set_sound", "id": "hit", "sound": "whoosh", "track": 1, "start": { "moment": "turn" } }
        ]));
    }

    fn bring(&mut self, id: &str) -> tomada::Result<Value> {
        let on = self.tip(FILM);
        self.call(FILM, "edit_apply", json!({ "expected_revision": on, "batch_id": format!("bring-{id}"), "ops": [{ "op": "set_sequence", "id": id, "file": PART }] }))
    }

    fn state(&mut self, project: &str) -> Value {
        self.call(project, "project_status", json!({ "detail": "full" })).unwrap()["state"].clone()
    }

    fn look(&mut self, project: &str, frame: i64) -> Vec<u8> {
        self.ws.render_frame_pixels_clean(project, None, frame).unwrap().1
    }

    fn hear(&mut self, project: &str) -> Vec<u8> {
        self.call(project, "render_audio", json!({ "output": "heard.wav", "overwrite": true })).unwrap();
        std::fs::read(self.root.join("heard.wav")).unwrap()
    }

    /// The part is refused with all of `says`, asked and done, and neither file has changed.
    #[track_caller]
    fn refuses(&mut self, what: &str, says: &[&str]) {
        let files = |d: &Desk| (std::fs::read(d.root.join(FILM)).unwrap(), std::fs::read(d.root.join(PART)).unwrap());
        let before = files(self);
        let why = self.call(FILM, "project_fits", json!({ "file": PART })).unwrap_or_else(|e| panic!("{what}: {e}"))["why"].as_str().unwrap_or_else(|| panic!("{what}: it fits")).to_string();
        let said = self.bring("bad").expect_err(what);
        for says in says {
            assert!(why.contains(says) && said.message.contains(says), "{what}: {why}\n{said}");
        }
        assert!(said.message.contains("Nothing was committed"), "{what}: {said}");
        assert!(files(self) == before, "{what}: a file has changed");
    }
}

#[test]
fn a_project_looks_and_sounds_as_a_scene_as_it_does_alone() {
    let mut d = Desk::new("same");
    d.part();
    let before = std::fs::read(d.root.join(PART)).unwrap();
    let fits = d.call(FILM, "project_fits", json!({ "file": PART })).unwrap();
    assert_eq!((&fits["why"], &fits["missing"], &fits["name"]), (&Value::Null, &json!([]), &json!("The talk")), "{fits}");
    assert_eq!((&fits["layers"], &fits["clips"], &fits["sounds"], &fits["files"]), (&json!(3), &json!(3), &json!(2), &json!(2)), "{fits}");
    assert_eq!(d.tip(FILM), 0, "asking makes no edit");

    let made = d.bring("talk").unwrap();
    // The reply says how much it is, and not all of it.
    assert!(made["ops"][0]["holds"] == json!("3 layers, 5 clips") && made.to_string().len() < 3_000, "{made}");
    let (part, film) = (d.state(PART), d.state(FILM));
    let scene = &film["sequences"][0];
    assert_eq!((&scene["id"], &scene["name"]), (&json!("talk"), &json!("The talk")));
    for (of, field) in [(&part, "layers"), (&part, "layer_groups"), (&part, "moments"), (&part["timeline"], "clips"), (&part["timeline"], "transitions"), (&part["timeline"], "captions"), (&part["timeline"], "audio_tracks")] {
        assert_eq!(scene[field], of[field], "{field}");
        assert!(!scene[field].is_null(), "{field} is there");
    }

    let long = &fits["duration"];
    let place = |stream: &str| json!({ "op": "add_clip", "id": stream, "media": "sequence:talk", "stream": stream, "track": 0, "start": 0, "duration": long });
    d.edit(FILM, json!([place("video"), place("audio")]));
    for k in 0..30 {
        assert!(d.look(FILM, k) == d.look(PART, k), "frame {k}");
    }
    assert!(d.hear(FILM) == d.hear(PART), "it sounds another way");
    assert!(std::fs::read(d.root.join(PART)).unwrap() == before, "the project was only read");

    // The film is on its own: without the project it shows the same, also to a process that knows nothing yet.
    let was = d.look(FILM, 12);
    std::fs::remove_file(d.root.join(PART)).unwrap();
    store::forget();
    d.ws = Workspace::without_cache(&d.root).unwrap();
    assert!(d.look(FILM, 12) == was);
    assert_eq!(d.call(FILM, "project_replay", json!({})).unwrap()["state_hash"], d.call(FILM, "project_status", json!({})).unwrap()["state_hash"]);
}

#[test]
fn it_is_one_edit_that_is_undone_and_sent_again_like_any_other() {
    let mut d = Desk::new("edit");
    d.part();
    let first = d.bring("talk").unwrap();
    let again = d.bring("talk").unwrap_err();
    assert_eq!(again.code, Code::BatchConflict, "the revision it goes on is another: {again}");
    let retried = d.call(FILM, "edit_apply", json!({ "expected_revision": 0, "batch_id": "bring-talk", "ops": [{ "op": "set_sequence", "id": "talk", "file": PART }] })).unwrap();
    assert_eq!((&retried["revision"], &retried["retried"]), (&first["revision"], &json!(true)));
    let full = d.state(FILM);
    let back = d.call(FILM, "edit_undo", json!({ "expected_revision": 1 })).unwrap();
    assert!(d.state(FILM)["sequences"].is_null());
    d.call(FILM, "edit_redo", json!({ "expected_revision": back["revision"] })).unwrap();
    assert_eq!(d.state(FILM), full);

    // An edit in another scene that was planned before it is no reason to refuse either.
    d.edit(FILM, json!([{ "op": "set_sequence", "id": "other" }]));
    let known = d.tip(FILM);
    d.call(FILM, "edit_apply", json!({ "expected_revision": known, "ops": [{ "op": "set_sequence", "id": "twice", "name": "Again", "file": PART }] })).unwrap();
    let text = json!({ "op": "add_text", "id": "t", "text": "Hi", "font": "DM Sans 700", "size_px": 14, "x": 5, "y": 40 });
    d.call(FILM, "edit_apply", json!({ "expected_revision": known, "sequence": "other", "ops": [text] })).unwrap();
    // Its id has to be free, and only the engine says what a scene holds.
    let on = d.tip(FILM);
    for (op, says) in [
        (json!({ "op": "set_sequence", "id": "twice", "file": PART }), "already"),
        (json!({ "op": "set_sequence", "id": "new", "made": true, "holds": { "id": "new", "name": "new" } }), "set by the engine"),
        (json!({ "op": "set_sequence", "id": "new", "holds": { "id": "new", "name": "new" } }), "set by the engine"),
        (json!({ "op": "set_sequence", "id": "new", "file": "../talk.toma" }), "outside"),
        (json!({ "op": "set_sequence", "id": "new", "file": "parts/media/t.wav" }), "toma"),
    ] {
        let said = d.call(FILM, "edit_apply", json!({ "expected_revision": on, "ops": [op] })).unwrap_err();
        assert!(said.message.contains(says), "{says}: {said}");
    }
    assert_eq!(d.tip(FILM), on);
}

#[test]
fn names_in_the_film_mean_what_they_meant() {
    let mut d = Desk::new("names");
    d.part();
    d.call(FILM, "effect_create", json!({ "source": tint(0.2) })).unwrap();
    let hash = |d: &mut Desk| {
        let on = d.tip(FILM);
        let id = format!("t{on}");
        let made = d.call(FILM, "edit_apply", json!({ "expected_revision": on, "ops": [
            { "op": "add_text", "id": id, "text": "Hi", "font": "DM Sans 700", "size_px": 14, "x": 5, "y": 40 },
            { "op": "add_effect", "layer": id, "effect": "tint" }, { "op": "add_effect", "layer": id, "effect": "glow" }
        ] })).unwrap();
        let ops = made["ops"].as_array().unwrap().clone();
        (ops[0]["font"].clone(), ops[1]["hash"].clone(), ops[2]["hash"].clone())
    };
    let before = hash(&mut d);
    let made = d.bring("talk").unwrap();
    assert!(made["notes"].to_string().contains("effect \\\"tint\\\" is another"), "{made}");
    // The engine's own font is no other than the film's.
    assert!(!made["notes"].to_string().contains("font"), "{made}");
    assert_eq!(hash(&mut d), before);
    let film = d.state(FILM);
    let own = film["sequences"][0]["clips"].as_array().unwrap().iter().find(|c| c["id"] == "small").unwrap()["effects"][0]["hash"].clone();
    assert!(own.is_string() && own != before.1, "the scene keeps its own");
}

#[test]
fn what_no_scene_can_be_is_refused_with_the_reason() {
    for (what, ops, says) in [
        ("another size", json!([{ "op": "set_canvas", "width": 320, "height": 180 }]), &["320 × 180", "160 × 90"][..]),
        ("another rate", json!([{ "op": "set_timeline_rates", "frame_rate": 10 }]), &["10 frames a second", "the film 5"]),
        ("scenes of its own", json!([{ "op": "set_sequence", "id": "in" }]), &["1 scenes of its own"]),
    ] {
        let mut d = Desk::new(&what.replace(' ', "-"));
        d.edit(PART, ops);
        d.refuses(what, says);
    }
    let mut d = Desk::new("gone");
    d.part();
    let (file, aside) = (d.root.join("parts/media/v.mp4"), d.root.join("parts/media/aside.mp4"));
    std::fs::rename(&file, &aside).unwrap();
    d.refuses("a file that is gone", &["\"v.mp4\"", "can't be read here"]);
    assert_eq!(d.call(FILM, "project_fits", json!({ "file": PART })).unwrap()["missing"], json!(["v.mp4"]));
    std::fs::write(&file, b"another").unwrap();
    d.refuses("a file that is another one", &["\"v.mp4\""]);
    // Where the project says its files are doesn't open anything that is closed to this engine.
    std::fs::remove_file(&file).unwrap();
    std::fs::rename(&aside, &file).unwrap();
    for path in ["/etc/hostname", "./../../../../etc/hostname"] {
        let db = Connection::open(d.root.join(PART)).unwrap();
        db.execute("UPDATE media SET info = json_set(info, '$.path', ?1) WHERE json_extract(info, '$.name') = 'v.mp4'", [path]).unwrap();
        drop(db);
        d.refuses("a file outside", &["\"v.mp4\"", "can't be read here"]);
    }
}

/// Write `change` of the newest state into the part as its next revision, with the hashes that belong to it: a file that
/// opens, and that no engine made.
fn forge(d: &Desk, change: impl Fn(&mut Value)) {
    let file = d.root.join(PART);
    let conn = store::open(&file).unwrap();
    let (tip, state, _): (i64, State, String) = store::replay(&conn, None).unwrap();
    drop(conn);
    let mut layers = json!(state);
    change(&mut layers);
    let next: State = serde_json::from_value(layers).unwrap();
    // Whole layers and clips are what a stored undo puts back, with next to nothing asked.
    let mut ops: Vec<Value> = Vec::new();
    for (i, l) in next.layers.iter().enumerate().filter(|(i, l)| state.layers.get(*i) != Some(l)) {
        ops.push(json!({ "op": "restore_layer", "index": i, "layer": l }));
    }
    let clips = |s: &State| s.timeline.as_ref().unwrap().clips.clone();
    let changed: Vec<_> = clips(&next).into_iter().filter(|c| !clips(&state).contains(c)).collect();
    if !changed.is_empty() {
        ops.push(json!({ "op": "replace_clips", "clips": changed }));
    }
    let captions = &next.timeline.as_ref().unwrap().captions;
    if *captions != state.timeline.as_ref().unwrap().captions {
        ops.push(json!({ "op": "set_captions", "captions": captions }));
    }
    assert!(!ops.is_empty(), "nothing was changed");
    let typed: Vec<Op> = serde_json::from_value(json!(ops)).unwrap();
    let mut after = state;
    for (i, op) in typed.iter().enumerate() {
        state::apply(&mut after, op, tip + 1, i, None).unwrap_or_else(|e| panic!("a replay takes it: {e}"));
    }
    let db = Connection::open(&file).unwrap();
    db.execute("INSERT INTO revisions (id, parent, kind, ops, inverse, state_hash) VALUES (?1, ?2, 'edit', ?3, '[]', ?4)", params![tip + 1, tip, json!(typed).to_string(), state::state_hash(&after)]).unwrap();
    db.execute("UPDATE branches SET tip = ?1 WHERE name = 'main'", [tip + 1]).unwrap();
}

#[test]
fn a_project_that_no_edit_could_have_made_is_refused_whole() {
    let layer = |s: &mut Value, id: &str, field: &str, value: Value| s["layers"].as_array_mut().unwrap().iter_mut().find(|l| l["id"] == id).unwrap()[field] = value;
    let clip = |s: &mut Value, id: &str, field: &str, value: Value| s["timeline"]["clips"].as_array_mut().unwrap().iter_mut().find(|c| c["id"] == id).unwrap()[field] = value;
    let none = "0".repeat(64);
    type Change<'a> = Box<dyn Fn(&mut Value) + 'a>;
    let bad: Vec<(&str, Change, &str)> = vec![
        ("a font that is not in it", Box::new(|s| layer(s, "title", "font", json!(none))), "not an imported font"),
        ("letters the font has not", Box::new(|s| layer(s, "title", "text", json!("\u{1F9FF}\u{10330}"))), "title"),
        ("a drawing that is not in it", Box::new(|s| layer(s, "block", "svg", json!(none))), "not an imported SVG"),
        ("a path the drawing has not", Box::new(|s| layer(s, "block", "paths", json!([{ "path": "nothing", "opacity": 0.5 }]))), "no path"),
        ("a drawing far too large", Box::new(|s| layer(s, "block", "scale", json!(9000))), "block"),
        ("a key out of all time", Box::new(|s| layer(s, "title", "keyframes", json!([{ "property": "rotation", "keys": [{ "at": "1/900000000", "value": 1 }] }]))), "key time"),
        ("a key on a moment that is not there", Box::new(|s| layer(s, "title", "keyframes", json!([{ "property": "rotation", "keys": [{ "at": 1, "value": 1, "on": { "moment": "none" } }] }]))), "moment \"none\""),
        ("an effect that is not in it", Box::new(|s| clip(s, "small", "effects", json!([{ "id": "red", "effect": "tint", "hash": none, "params": { "much": 0.7 } }]))), "no effect"),
        ("a value an effect doesn't take", Box::new(|s| {
            let hash = s["timeline"]["clips"].as_array().unwrap().iter().find(|c| c["id"] == "small").unwrap()["effects"][0]["hash"].clone();
            clip(s, "small", "effects", json!([{ "id": "red", "effect": "tint", "hash": hash, "params": { "much": 900 } }]));
        }), "much"),
        ("more of a file than there is", Box::new(|s| clip(s, "small", "source_in", json!(7))), "ends at"),
        ("a sound that is no such sound", Box::new(|s| clip(s, "hit", "gain_db", json!(400))), "hit"),
    ];
    for (n, (what, change, says)) in bad.into_iter().enumerate() {
        let mut d = Desk::new(&format!("forged-{n}"));
        d.part();
        // Good as it is, so that it is this alone.
        assert_eq!(d.call(FILM, "project_fits", json!({ "file": PART })).unwrap()["why"], Value::Null);
        forge(&d, change);
        store::forget();
        d.refuses(what, &[says]);
        assert!(d.state(FILM)["sequences"].is_null() && d.call(FILM, "project_status", json!({ "detail": "full" })).unwrap()["media"].as_array().is_none_or(|m| m.is_empty()), "{what}: nothing of it is left in the film");
    }

    // A file that is no project, and one that runs what it says.
    let mut d = Desk::new("strange");
    let db = Connection::open(d.root.join(PART)).unwrap();
    db.execute_batch("CREATE VIEW extra AS SELECT 1").unwrap();
    drop(db);
    assert_eq!(d.call(FILM, "project_fits", json!({ "file": PART })).unwrap_err().code, Code::Corrupt);
    assert_eq!(d.bring("bad").unwrap_err().code, Code::Corrupt);
    std::fs::write(d.root.join(PART), b"no project").unwrap();
    assert_eq!(d.bring("bad").unwrap_err().code, Code::Corrupt);
    assert_eq!(d.tip(FILM), 0);
}
