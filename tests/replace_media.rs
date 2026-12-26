//! `replace_media`: another take in a clip, which stays the clip it was.
//! Needs ffmpeg.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};
use tomada::{Code, Commit, Error, Time, Workspace};

const P: &str = "film.toma";

struct Film {
    dir: PathBuf,
    ws: Workspace,
    head: i64,
}

impl Drop for Film {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Film {
    fn new(name: &str) -> Film {
        let dir = std::env::temp_dir().join(format!("tomada-replace-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut ws = Workspace::without_cache(&dir).unwrap();
        ws.project_create_timeline(P, 160, 90, Time::int(24), None).unwrap();
        Film { dir, ws, head: 0 }
    }

    /// A video of `seconds`, in colours of its own, with or without a sound of `hz`, imported.
    fn take(&mut self, file: &str, seconds: u32, hz: Option<u32>) -> String {
        let mut c = Command::new("ffmpeg");
        c.args(["-v", "error", "-y", "-f", "lavfi", "-i", &format!("testsrc2=s=160x90:r=24:d={seconds},hue=h={}", file.bytes().map(u32::from).sum::<u32>() % 360)]);
        if let Some(hz) = hz {
            c.args(["-f", "lavfi", "-i", &format!("sine=frequency={hz}:sample_rate=48000:duration={seconds}"), "-c:a", "pcm_s16le"]);
        }
        assert!(c.args(["-c:v", "qtrle"]).arg(self.dir.join(file)).status().unwrap().success());
        self.ws.media_import(P, file).unwrap().hash
    }

    fn try_edit(&mut self, ops: Value) -> Result<Commit, Error> {
        let ops: Vec<tomada::Op> = serde_json::from_value(ops).unwrap();
        self.ws.edit_apply(P, self.head, &ops, None, None)
    }

    fn edit(&mut self, ops: Value) -> Commit {
        let c = self.try_edit(ops).unwrap();
        self.head = c.revision;
        c
    }

    fn state(&mut self) -> Value {
        serde_json::to_value(self.ws.project_status(P, None).unwrap().state).unwrap()
    }

    fn clip(&mut self, id: &str) -> Value {
        self.state()["timeline"]["clips"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("no {id}")).clone()
    }

    fn hash(&mut self) -> String {
        self.ws.project_status(P, None).unwrap().state_hash
    }

    fn undo(&mut self) {
        self.head = self.ws.edit_undo(P, self.head).unwrap().revision;
    }
}

/// A clip without what names its file.
fn but_file(mut c: Value) -> Value {
    c["media"] = json!(null);
    c
}

#[test]
fn a_take_goes_in_and_all_else_stays() {
    let mut f = Film::new("stays");
    let (old, new) = (f.take("one.mov", 6, Some(300)), f.take("two.mov", 6, Some(500)));
    f.edit(json!([
        { "op": "add_clip", "id": "a", "media": old, "stream": "video", "track": 0, "start": 1, "source_in": "1/2", "duration": 3, "sound": true },
        { "op": "add_clip", "id": "b", "media": old, "stream": "video", "track": 0, "start": 4, "source_in": 2, "duration": 2 },
        { "op": "set_transform", "clip": "a", "scale": 0.8, "x": 10 },
        { "op": "add_effect", "clip": "a", "id": "soft", "effect": "blur", "radius": 2 },
        { "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": 1, "ease": "smooth" }] },
        { "op": "set_mask", "clip": "a", "mask": { "path": "M0 0H100V60H0Z" } },
        { "op": "add_transition", "id": "t", "transition": "dissolve", "from": "a", "to": "b", "before": "1/4", "after": "1/4" }
    ]));
    let sound = f.state()["timeline"]["clips"].as_array().unwrap().iter().find(|c| c["stream"] == "audio").unwrap()["id"].as_str().unwrap().to_string();
    f.edit(json!([{ "op": "set_clip_gain", "clip": sound, "gain_db": -6 }, { "op": "set_fade", "clip": sound, "fade_in": "1/4", "fade_out": "1/2" }, { "op": "group_range", "group": "scene", "clips": ["a", "b"] }]));
    let before = (f.hash(), f.state());
    let (a, s) = (f.clip("a"), f.clip(&sound));

    let said = f.edit(json!([{ "op": "replace_media", "clip": "a", "media": new }]));
    for (id, was) in [("a", &a), (sound.as_str(), &s)] {
        let now = f.clip(id);
        assert_eq!(now["media"], json!(new), "{id}");
        assert_eq!(but_file(now), but_file(was.clone()), "{id}");
    }
    assert_eq!(f.clip("b")["media"], json!(old), "only the clip and what is linked with it");
    let (mut now, mut then) = (f.state(), before.1.clone());
    for s in [&mut now, &mut then] {
        s["timeline"]["clips"] = json!(null);
    }
    assert_eq!(now, then, "{:?}", said.notes);

    // One step back is the film before, to the letter, and forth again. The history plays.
    f.undo();
    assert_eq!(f.hash(), before.0);
    f.ws.project_replay(P).unwrap();
}

#[test]
fn a_shorter_take_ends_the_clip_and_says_so() {
    let mut f = Film::new("shorter");
    let (old, new) = (f.take("one.mov", 6, Some(300)), f.take("two.mov", 2, Some(500)));
    f.edit(json!([
        { "op": "add_clip", "id": "a", "media": old, "stream": "video", "track": 0, "start": 1, "source_in": 1, "duration": 4, "sound": true },
        { "op": "add_clip", "id": "b", "media": old, "stream": "video", "track": 0, "start": 5, "duration": 1 }
    ]));
    let before = f.hash();
    let said = f.edit(json!([{ "op": "replace_media", "clip": "a", "media": new }]));
    assert_eq!((f.clip("a")["duration"].clone(), f.clip("b")["start"].clone()), (json!("1"), json!("5")));
    assert!(f.state()["timeline"]["clips"].as_array().unwrap().iter().filter(|c| c["media"] == json!(new)).all(|c| c["duration"] == "1"));
    assert!(said.notes.iter().any(|n| n.contains("shorter") && n.contains("ends at 2 s and not at 5 s")), "{:?}", said.notes);
    f.undo();
    assert_eq!(f.hash(), before);
    // Twice as fast it needs twice as much.
    f.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "end", "to": 3 }, { "op": "set_speed", "clip": "a", "speed": 2 }]));
    let was = f.clip("a")["duration"].clone();
    f.edit(json!([{ "op": "replace_media", "clip": "a", "media": new }]));
    let now = f.clip("a");
    assert_eq!((&was, &now["duration"], &now["speed"]), (&json!("1"), &json!("1/2"), &json!("2")));
}

#[test]
fn what_does_not_fit_is_refused_or_told() {
    let mut f = Film::new("refused");
    let (old, silent, short) = (f.take("one.mov", 4, Some(300)), f.take("silent.mov", 4, None), f.take("short.mov", 1, None));
    f.edit(json!([{ "op": "add_clip", "id": "a", "media": old, "stream": "video", "track": 0, "start": 0, "source_in": 2, "duration": 2, "sound": true }]));
    let mut no = |clip: &str, media: &str, why: &str| {
        let e = f.try_edit(json!([{ "op": "replace_media", "clip": clip, "media": media }])).unwrap_err();
        assert!(e.code == Code::InvalidOp && e.message.contains(why), "{why}: {e}");
    };
    no("a", &old, "changes nothing");
    no("nobody", &silent, "no clip");
    no("a", "0000", "not imported");
    no("a", &short, "begins at 2 s of its file");
    let sound = f.state()["timeline"]["clips"][1]["id"].as_str().unwrap().to_string();
    let e = f.try_edit(json!([{ "op": "replace_media", "clip": sound, "media": silent }])).unwrap_err();
    assert!(e.message.contains("no sound"), "{e}");
    // A take without sound: the picture is new, the sound is the old one, and that is said.
    let said = f.edit(json!([{ "op": "replace_media", "clip": "a", "media": silent }]));
    assert_eq!((f.clip("a")["media"].clone(), f.clip(&sound)["media"].clone()), (json!(silent), json!(old)));
    assert!(said.notes.iter().any(|n| n.contains("still plays the old file")), "{:?}", said.notes);
}

/// A film from anywhere: the person's own Blender, FFmpeg, a script. Another size, another rate, clear or not.
#[test]
fn a_film_from_another_program_is_as_good_as_any() {
    let mut f = Film::new("others");
    let old = f.take("one.mov", 4, None);
    f.edit(json!([
        { "op": "add_clip", "id": "under", "media": old, "stream": "video", "track": 0, "start": 0, "duration": 4 },
        { "op": "add_clip", "id": "a", "media": old, "stream": "video", "track": 1, "start": 1, "source_in": "1/2", "duration": 2 },
        { "op": "set_transform", "clip": "a", "scale": 0.5 },
    ]));
    // As Blender writes it with FFmpeg, and as people make it of its pictures: QuickTime Animation and ProRes 4444.
    for (file, codec, pixels, size, rate) in [("blender.mov", "qtrle", "argb", "320x180", 25), ("pictures.mov", "prores_ks", "yuva444p10le", "80x44", 30)] {
        let look = format!("color=red@1:s={size}:r={rate}:d=3,format=rgba,geq=r='r(X,Y)':g=0:b=0:a='if(lt(X,W/2),255,0)'");
        assert!(Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", &look, "-c:v", codec, "-pix_fmt", pixels]).arg(f.dir.join(file)).status().unwrap().success());
        let media = f.ws.media_import(P, file).unwrap().hash;
        let was = f.clip("a");
        f.edit(json!([{ "op": "replace_media", "clip": "a", "media": media }]));
        let mut now = f.clip("a");
        assert_eq!(now["clear"], json!(true), "{file} is seen through where it is clear");
        for c in [&mut now, &mut was.clone()] {
            c.as_object_mut().unwrap().remove("clear");
        }
        let mut was = but_file(was);
        was.as_object_mut().unwrap().remove("clear");
        assert_eq!(but_file(now), was, "{file}");
    }
    // Back to one that is not: the clip is a whole picture again.
    f.edit(json!([{ "op": "replace_media", "clip": "a", "media": old }]));
    assert!(f.clip("a").get("clear").is_none());
}

#[test]
fn backwards_held_and_ramped_clips_and_pictures_take_a_new_file_too() {
    let mut f = Film::new("speeds");
    let (old, same, short) = (f.take("one.mov", 6, None), f.take("two.mov", 6, None), f.take("short.mov", 4, None));
    assert!(Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "color=red:s=40x40", "-frames:v", "1"]).arg(f.dir.join("logo.png")).status().unwrap().success());
    let logo = f.ws.media_import(P, "logo.png").unwrap().hash;
    f.edit(json!([
        { "op": "add_clip", "id": "back", "media": old, "stream": "video", "track": 0, "start": 0, "duration": 6 },
        { "op": "add_clip", "id": "held", "media": old, "stream": "video", "track": 1, "start": 0, "duration": 4 },
        { "op": "add_clip", "id": "ramp", "media": old, "stream": "video", "track": 2, "start": 0, "duration": 6 },
    ]));
    f.edit(json!([{ "op": "set_speed", "clip": "back", "speed": -1 }]));
    f.edit(json!([{ "op": "set_speed", "clip": "held", "speed": 0, "at": 4, "duration": 2 }]));
    f.edit(json!([{ "op": "set_speed", "clip": "ramp", "speed": 2, "at": 2, "duration": 1 }]));
    let ids = ["back", "held", "held-hold", "ramp"];
    let was = ids.map(|id| f.clip(id));
    assert_eq!(was[0]["source_in"], json!("6"), "it begins with the end of the file");
    let before = f.hash();
    f.edit(Value::from(ids.map(|id| json!({ "op": "replace_media", "clip": id, "media": same })).to_vec()));
    for (id, was) in ids.iter().zip(&was) {
        let now = f.clip(id);
        assert!(now["media"] == json!(same) && but_file(now) == but_file(was.clone()), "{id}");
    }
    f.undo();
    assert_eq!(f.hash(), before);
    // One that ends two seconds sooner: the ramp plays it to its end, and what begins past it is refused.
    f.edit(json!([{ "op": "replace_media", "clip": "ramp", "media": short }]));
    assert!(f.clip("ramp")["duration"] != was[3]["duration"] && f.clip("ramp")["ramps"] == was[3]["ramps"]);
    assert!(f.try_edit(json!([{ "op": "replace_media", "clip": "back", "media": short }])).unwrap_err().message.contains("begins at 6 s of its file"));
    // A picture in the place of a film, and back.
    let long = f.clip("back")["duration"].clone();
    f.edit(json!([{ "op": "replace_media", "clip": "back", "media": logo }]));
    let now = f.clip("back");
    assert!(now["still"] == json!(true) && now.get("speed").is_none() && now["duration"] == long, "{now}");
    f.edit(json!([{ "op": "replace_media", "clip": "back", "media": same }]));
    assert!(f.clip("back").get("still").is_none());
    f.ws.project_replay(P).unwrap();
}

/// The sound goes on after its picture, as in an L cut: each ends where the new file does, or stays.
#[test]
fn what_is_linked_ends_by_its_own_end() {
    let mut f = Film::new("ends");
    let (old, new) = (f.take("one.mov", 8, Some(300)), f.take("two.mov", 5, Some(500)));
    f.edit(json!([{ "op": "add_clip", "id": "a", "media": old, "stream": "video", "track": 0, "start": 0, "duration": 6, "sound": true }]));
    let sound = f.state()["timeline"]["clips"].as_array().unwrap().iter().find(|c| c["stream"] == "audio").unwrap()["id"].as_str().unwrap().to_string();
    f.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "end", "to": 4, "alone": true }]));
    f.edit(json!([{ "op": "replace_media", "clip": "a", "media": new }]));
    assert_eq!((f.clip("a")["duration"].clone(), f.clip(&sound)["duration"].clone()), (json!("4"), json!("5")));
}

#[test]
fn a_longer_take_says_what_is_left_of_it_and_fine_keys_are_no_hindrance() {
    let mut f = Film::new("longer");
    let (old, long) = (f.take("one.mov", 4, Some(300)), f.take("two.mov", 6, Some(500)));
    // 24 frames a second: a frame off the start makes a key in millionths finer than one may be.
    f.edit(json!([
        { "op": "add_clip", "id": "a", "media": old, "stream": "video", "track": 0, "start": 0, "duration": 4 },
        { "op": "set_keyframes", "clip": "a", "property": "opacity", "keys": [{ "at": "1234567/1000000", "value": 0.5 }] },
    ]));
    f.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "start", "to": "1/24" }]));
    let before = f.hash();
    let said = f.edit(json!([{ "op": "replace_media", "clip": "a", "media": long }]));
    assert!(said.notes.iter().any(|n| n.contains("goes on for 2.00 s") && n.contains("trim_clip")), "{:?}", said.notes);
    f.ws.project_replay(P).unwrap();
    f.undo();
    assert_eq!(f.hash(), before);
    // One that was cut before its end on purpose is cut there again, and nothing is said.
    f.edit(json!([{ "op": "trim_clip", "id": "a", "edge": "end", "to": 2 }]));
    let said = f.edit(json!([{ "op": "replace_media", "clip": "a", "media": long }]));
    assert!(!said.notes.iter().any(|n| n.contains("goes on for")), "{:?}", said.notes);
}
