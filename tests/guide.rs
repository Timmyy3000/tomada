//! Every example of the guide for agents works as it is written. Needs ffmpeg
//! and a graphics adapter.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::speech::{parakeet::Said, Ear};
use tomada::{Code, Request, SpeechOrder, Time, Workspace};

/// Hears one word, 2 s into the sound.
struct OneWord(bool);

impl Ear for OneWord {
    fn voice(&mut self, audio: &[f32], _: &dyn Fn() -> bool) -> tomada::Result<Vec<f32>> {
        Ok(vec![0.9; audio.chunks(512).len()])
    }

    fn words(&mut self, _: &[f32], _: &dyn Fn() -> bool) -> tomada::Result<Vec<Said>> {
        let first = !std::mem::replace(&mut self.0, true);
        Ok(first.then(|| Said { text: "explosion".into(), first: 25, end: 30, sure: 0.9 }).into_iter().collect())
    }
}

struct Desk {
    ws: Workspace,
    root: PathBuf,
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Desk {
    /// The files the examples speak of, small and short.
    fn new(name: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("tomada-guide-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let ffmpeg = |args: &[&str]| assert!(Command::new("ffmpeg").current_dir(&root).args(["-hide_banner", "-nostdin", "-v", "error", "-y"]).args(args).status().expect("run ffmpeg").success());
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=s=192x108:r=30:d=12", "-f", "lavfi", "-i", "sine=f=330:r=48000:d=12", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "talk.mp4"]);
        ffmpeg(&["-f", "lavfi", "-i", "sine=f=220:r=48000:d=12", "music.wav"]);
        ffmpeg(&["-f", "lavfi", "-i", "color=white:s=192x108:r=30:d=12", "-c:v", "ffv1", "matte.mkv"]);
        ffmpeg(&["-f", "lavfi", "-i", "testsrc2=s=960x585", "-frames:v", "1", "sheet.png"]);
        std::fs::write(root.join("pip.svg"), r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 300"><g id="body"><path id="leg-l" d="M80 200V280" stroke="#333333" stroke-width="16" stroke-linecap="round"/><path id="leg-r" d="M120 200V280" stroke="#333333" stroke-width="16" stroke-linecap="round"/><ellipse cx="100" cy="120" rx="60" ry="90" fill="#ffb020"/><path id="arm-r" d="M140 130V200" stroke="#333333" stroke-width="14" stroke-linecap="round"/><g id="eyes"><circle cx="80" cy="70" r="7"/><circle cx="120" cy="70" r="7"/></g><path id="mouth" d="M85 92Q100 104 115 92Q100 108 85 92Z"/></g></svg>"##).unwrap();
        Desk { ws: Workspace::without_cache(&root).unwrap(), root }
    }

    fn call(&mut self, tool: &str, args: Value) -> tomada::Result<Value> {
        let request: Request = serde_json::from_value(json!({ "tool": tool, "args": args })).unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        self.ws.execute(request)
    }

    fn hash(&mut self, project: &str, file: &str) -> String {
        self.call("media_import", json!({ "project": project, "path": file })).unwrap()["hash"].as_str().unwrap().to_string()
    }

    /// `film.toma` as the topic says it is.
    fn film(&mut self, topic: &str) {
        let p = "film.toma";
        self.ws.project_create_timeline(p, 1920, 1080, Time::int(30), None).unwrap();
        let talk = self.hash(p, "talk.mp4");
        let sound = !matches!(topic, "cutouts" | "titles" | "text");
        let length = if matches!(topic, "cutting" | "zoom" | "speed" | "parts" | "film scenes" | "sound" | "effects") { 8 } else { 6 };
        let mut ops = vec![json!({ "op": "add_clip", "id": "talk", "media": talk, "stream": "video", "start": 0, "duration": length, "sound": sound })];
        match topic {
            "cutting" | "speed" | "parts" | "film scenes" => ops.push(json!({ "op": "add_clip", "id": "next", "media": talk, "stream": "video", "start": 8, "source_in": 2, "duration": 4, "sound": 0 })),
            "checking" | "going back" => ops.push(json!({ "op": "add_text", "id": "title", "text": "Hello", "font": "DM Sans 700", "size_px": 120, "x": 960, "y": 560, "align": "center" })),
            "sounds" => {
                let voice = self.hash(p, "music.wav");
                ops = vec![
                    json!({ "op": "add_clip", "id": "shot", "media": talk, "stream": "video", "start": 0, "duration": 12 }),
                    json!({ "op": "add_clip", "id": "next", "media": talk, "stream": "video", "start": 12, "duration": 8 }),
                    json!({ "op": "add_clip", "id": "voice", "media": voice, "stream": "audio", "track": 0, "start": 15, "duration": 4 }),
                ];
            }
            _ => {}
        }
        self.edit(p, 0, json!(ops));
        if topic == "moments" {
            self.ws.transcribe_with(p, &SpeechOrder { media: Some(talk.clone()), ..Default::default() }, &mut OneWord(false)).unwrap();
        }
        if topic == "going back" {
            for (revision, y) in [(1, 600), (2, 640)] {
                self.edit(p, revision, json!([{ "op": "update_text", "id": "title", "y": y }]));
            }
        }
    }

    fn edit(&mut self, project: &str, revision: i64, ops: Value) {
        self.call("edit_apply", json!({ "project": project, "expected_revision": revision, "ops": ops })).unwrap();
    }
}

/// The calls of the examples: a tool at the start of a line, its arguments up to the next.
fn calls(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for block in text.split("```").skip(1).step_by(2) {
        for line in block.trim().lines() {
            match line.split_once(" {") {
                Some((tool, rest)) if !line.starts_with(' ') => out.push((tool.to_string(), format!("{{{rest}"))),
                _ => out.last_mut().expect("a call begins a block").1.push_str(line),
            }
        }
    }
    out
}

fn topics(desk: &mut Desk) -> Vec<String> {
    let index = desk.call("guide", json!({})).unwrap();
    assert!(index.get("topic").is_none());
    index["text"].as_str().unwrap().lines().filter_map(|l| Some(l.strip_prefix("- ")?.split_once(": ")?.0.to_string())).collect()
}

/// Run the examples of one topic, from the project it says there is.
fn try_out(topic: &str) {
    let mut desk = Desk::new(&topic.replace(' ', "-"));
    let text = desk.call("guide", json!({ "topic": topic })).unwrap()["text"].as_str().unwrap().to_string();
    let calls = calls(&text);
    if topic == "style" {
        // It teaches how to choose, and leaves how to make it to the others.
        return assert!(calls.is_empty());
    }
    assert!(!calls.is_empty(), "{topic} has an example");
    if topic != "first film" {
        desk.film(topic);
    }
    for (tool, args) in calls {
        let project = if topic == "first film" { "first.toma" } else { "film.toma" };
        let mut args = args;
        for (stands, file) in [("<hash of talk.mp4>", "talk.mp4"), ("<hash of music.wav>", "music.wav"), ("<matte>", "matte.mkv"), ("<hash of pip.svg>", "pip.svg"), ("<hash of sheet.png>", "sheet.png")] {
            if args.contains(stands) {
                let hash = match !file.ends_with(".mp4") && !file.ends_with(".wav") && !file.ends_with(".mkv") {
                    true => desk.call("asset_import", json!({ "project": project, "path": file, "kind": if file.ends_with(".svg") { "svg" } else { "image" } })).unwrap()["hash"].as_str().unwrap().to_string(),
                    false => desk.hash(project, file),
                };
                args = args.replace(stands, &hash);
            }
        }
        let args: Value = serde_json::from_str(&args).unwrap_or_else(|e| panic!("{topic}, {tool}: {e}: {args}"));
        if tool == "matte_make" || tool == "shot_make" || tool == "transcribe" || tool == "captions_make" {
            // Their models aren't here: that the call is one, is as far as this goes.
            serde_json::from_value::<Request>(json!({ "tool": tool, "args": args })).unwrap();
            continue;
        }
        match desk.call(&tool, args.clone()) {
            Ok(reply) => {
                let notes = reply["notes"].to_string();
                assert!(!notes.contains("never visible") && !notes.contains("black"), "{topic}: {notes}");
            }
            // The guide says so itself.
            Err(e) => assert!(e.code == Code::NothingToRedo && topic == "going back" && tool == "edit_redo", "{topic}, {tool} {args}: {e}"),
        }
    }
    if topic == "first film" {
        return;
    }
    let clips = desk.ws.project_status("film.toma", None).unwrap().state.timeline.unwrap().clips;
    let at = |id: &str| clips.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("{id}")).start;
    if topic == "speed" {
        assert_eq!((at("next"), at("next-hold"), at("next-after")), (Time::int(4), Time::int(6), Time::int(7)));
    }
    if topic == "moments" {
        let state = desk.ws.project_status("film.toma", None).unwrap().state;
        assert_eq!((state.moments[0].at, state.layers[0].time().unwrap().0), (Time::int(2), Time::int(2)));
    }
    if topic == "effects" {
        let state = desk.ws.project_status("film.toma", None).unwrap().state;
        let staging = state.layers[0].staging().unwrap();
        assert_eq!((staging.start, staging.effects[0].params["color"].clone()), (Time::new(7, 2).unwrap(), tomada::ParamValue::Color(tomada::Rgb::parse("#3a7bff").unwrap())));
    }
    if topic == "sounds" {
        assert_eq!((at("hit"), at("up"), at("heart"), at("call")), (Time::new(7, 2).unwrap(), Time::int(8), Time::new(57, 5).unwrap(), Time::new(35, 2).unwrap()));
    }
    if topic == "parts" {
        // The end of the first clip went along, and the rest of it stayed.
        assert_eq!((at("talk"), at("next"), at("next-sound"), clips.iter().filter(|c| c.group.is_some()).count()), (Time::ZERO, Time::int(10), Time::int(10), 4));
    }
    if topic == "film scenes" {
        let state = desk.ws.project_status("film.toma", None).unwrap().state;
        assert_eq!((at("pause"), at("pause-sound"), at("next"), state.sequences[0].name.as_str()), (Time::int(8), Time::int(8), Time::int(12), "The break"));
    }
    if topic == "cutting" {
        // The middle is gone, the rest has moved up, and the next sound begins half a second early.
        assert_eq!((at("rest"), at("rest-sound"), at("next"), at("next-sound")), (Time::int(3), Time::int(3), Time::int(6), Time::new(11, 2).unwrap()));
    }
}

/// A test for each topic, so that they run beside each other.
macro_rules! each {
    ($($name:ident: $topic:literal,)*) => {
        $(#[test]
        fn $name() {
            try_out($topic);
        })*

        #[test]
        fn every_topic_is_tried() {
            let mut desk = Desk::new("index");
            assert_eq!(topics(&mut desk), [$($topic,)* "trouble"]);
            let trouble = desk.call("guide", json!({ "topic": "trouble" })).unwrap();
            assert!(calls(trouble["text"].as_str().unwrap()).is_empty());
        }
    };
}

each! {
    first_film: "first film",
    style: "style",
    cutting: "cutting",
    music: "music",
    zoom: "zoom",
    speed: "speed",
    moments: "moments",
    parts: "parts",
    film_scenes: "film scenes",
    titles: "titles",
    text: "text",
    effects: "effects",
    solid: "3d",
    copies: "3d copies",
    characters: "characters",
    maths: "maths",
    captions: "captions",
    cutouts: "cutouts",
    shots: "shots",
    sound: "sound",
    sounds: "sounds",
    checking: "checking",
    watching: "watching",
    going_back: "going back",
}
