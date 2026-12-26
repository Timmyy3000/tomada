//! Sounds made from recipes and effects on sound: heard the same from
//! anywhere, changed after the fact, and out of the way of what projects held before.

use serde_json::{json, Value};
use tomada::{contract::*, MixOptions, Request, Workspace};

const P: &str = "sounds.toma";
const RATE: i64 = 48_000;

struct Dir(std::path::PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("tomada-sounds-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Film {
    ws: Workspace,
    head: i64,
    dir: Dir,
}

impl Film {
    fn new(name: &str) -> Film {
        let dir = Dir::new(name);
        let mut ws = Workspace::new(&dir.0).unwrap();
        ws.project_create_timeline(P, 64, 36, Time::int(30), Some(RATE as u32)).unwrap();
        Film { ws, head: 0, dir }
    }

    fn try_edit(&mut self, ops: Value) -> Result<Commit> {
        // As an agent sends them: a time can hang on a moment.
        let asked = serde_json::from_value(json!({ "tool": "edit_apply", "args": { "project": P, "expected_revision": 0, "ops": ops } })).unwrap();
        let Request::EditApply { ops, .. } = asked else { unreachable!() };
        self.ws.edit_apply(P, self.head, &ops, None, None)
    }

    fn edit(&mut self, ops: Value) -> Commit {
        let done = self.try_edit(ops).unwrap();
        self.head = done.revision;
        done
    }

    fn refused(&mut self, ops: Value, says: &str) {
        let e = self.try_edit(ops).unwrap_err();
        assert!(e.message.contains(says), "{says:?} not in {:?}", e.message);
    }

    /// Samples `from .. from + count` as a player asks for them.
    fn window(&mut self, from: i64, count: i64) -> Vec<f32> {
        samples(&self.ws.render_pcm_window(P, self.head, from, count, None, None, false).unwrap().pcm)
    }

    /// All of it, as an export writes it.
    fn exported(&mut self) -> Vec<f32> {
        self.ws.render_audio(P, "all.wav", &MixOptions { overwrite: true, clean: true, ..Default::default() }).unwrap();
        let wav = std::fs::read(self.dir.0.join("all.wav")).unwrap();
        wav[58..].chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
    }

    fn clip(&mut self, id: &str) -> Clip {
        self.ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().find(|c| c.id == id).unwrap()
    }
}

/// What a window holds, which comes as base64.
fn samples(text: &str) -> Vec<f32> {
    let six = |c: u8| b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|b| *b == c).unwrap_or(0) as u32;
    let bytes: Vec<u8> = text.as_bytes().chunks(4).flat_map(|four| four.iter().fold(0, |all, c| all << 6 | six(*c)).to_be_bytes()[1..].to_vec()).collect();
    bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
}

fn loudest(pcm: &[f32], from: f64, to: f64) -> f32 {
    pcm[(from * RATE as f64) as usize * 2..(to * RATE as f64) as usize * 2].iter().fold(0.0, |m, v| m.max(v.abs()))
}

/// Whichever windows a player asks for, and in whichever order, they are the export's samples: also
/// in the middle of a room that rings on after its clip has ended, and with keys on an effect.
#[test]
fn a_player_hears_what_the_export_holds_from_anywhere() {
    let mut f = Film::new("windows");
    f.edit(json!([
        { "op": "set_sound", "id": "hit", "sound": "impact", "track": 0, "start": "1/3", "params": { "weight": 0.8 } },
        { "op": "add_effect", "clip": "hit", "effect": "room", "id": "r", "params": { "size": 0.9, "amount": 0.9 } },
        { "op": "set_fade", "clip": "hit", "fade_out": "1/10" },
        { "op": "set_sound", "id": "heart", "sound": "heartbeat", "track": 1, "start": 2, "duration": 9 },
        { "op": "add_effect", "clip": "heart", "effect": "phone", "id": "p" },
        { "op": "set_keyframes", "clip": "heart", "property": "effect", "effect": "p", "param": "amount", "keys": [{ "at": 1, "value": 0 }, { "at": 5, "value": 1, "ease": "smooth" }] },
        { "op": "add_effect", "clip": "heart", "effect": "filter", "id": "f", "params": { "high_cut": 2000 } },
        { "op": "set_sound", "id": "air", "sound": "whoosh", "track": 2, "start": 8, "params": { "pan": 1 } },
        { "op": "set_track", "track": 0, "gain_db": -4 },
        { "op": "set_track", "track": 1, "role": "voiceover" },
        { "op": "set_duck", "track": 0, "by": ["voiceover"], "depth_db": -9 }
    ]));
    let whole = f.exported();
    assert_eq!(whole.len() as i64, 11 * RATE * 2);
    // The hit is over at 2.6 s, and the room is not.
    assert!(loudest(&whole, 2.65, 2.85) > 1e-4, "the room rings on");
    let end = whole.len() as i64 / 2;
    let mut from = 7919;
    for turn in 0..40 {
        // Backwards and forwards through the film, over the edges of blocks and of clips.
        from = (from * 31 + 104_729 * turn) % (end - 48_000);
        let count = 1 + (from * 7) % 48_000;
        let got = f.window(from, count);
        assert!(got == whole[from as usize * 2..(from + count) as usize * 2], "samples {from} .. {}", from + count);
    }
    // A new engine that begins in the middle of the tail, with nothing kept and no cache.
    for from in [2 * RATE + 30_001, 3 * RATE + 11, 16_000 + 4 * RATE - 3] {
        let mut fresh = Workspace::without_cache(&f.dir.0).unwrap();
        let got = samples(&fresh.render_pcm_window(P, f.head, from, 4801, None, None, false).unwrap().pcm);
        assert!(got == whole[from as usize * 2..(from + 4801) as usize * 2], "from {from}");
    }
    // Moved, it is the same sound in another place.
    f.edit(json!([{ "op": "remove_duck", "track": 0 }, { "op": "remove_clip", "id": "heart" }, { "op": "remove_clip", "id": "air" }]));
    let before = f.window(16_000, RATE);
    f.edit(json!([{ "op": "move_clip", "id": "hit", "start": 4 }]));
    assert!(f.window(4 * RATE, RATE) == before);
}

/// The hit comes half a second later and is heavier: one small operation, and undo takes it back.
#[test]
fn a_sound_is_changed_after_the_fact() {
    let mut f = Film::new("change");
    let made = f.edit(json!([{ "op": "set_sound", "id": "hit", "sound": "impact", "track": 2, "start": 3 }]));
    let was = f.clip("hit");
    assert_eq!((was.start, was.duration, was.sound.as_ref().unwrap().name.as_str()), (Time::int(3), Time::new(7, 4).unwrap(), "impact"));
    let light = f.exported();
    assert!(loudest(&light, 0.0, 2.99) == 0.0 && loudest(&light, 3.0, 3.1) > 0.3);
    f.edit(json!([{ "op": "set_sound", "id": "hit", "start": "7/2", "params": { "weight": 1 } }]));
    let now = f.clip("hit");
    assert!(now.duration > was.duration && now.media != was.media, "it lasts longer, and all of it is heard");
    assert_eq!(serde_json::to_value(&now.sound.as_ref().unwrap().params).unwrap(), json!({ "hard": 0.5, "weight": 1.0 }));
    let heavy = f.exported();
    assert!(loudest(&heavy, 0.0, 3.49) == 0.0 && loudest(&heavy, 5.0, 5.2) > loudest(&light, 4.5, 4.7));
    let undone = f.ws.edit_undo(P, f.head).unwrap();
    assert_eq!(undone.state_hash, made.state_hash);
    f.head = undone.revision;
    assert!(f.exported() == light);
    let again = f.ws.edit_redo(P, f.head).unwrap();
    f.head = again.revision;
    assert!(f.exported() == heavy);
    assert!(f.ws.project_replay(P).unwrap().revisions_verified >= 3);
    // Trimmed, sped up, cut in two: a clip like any other.
    f.edit(json!([{ "op": "trim_clip", "id": "hit", "edge": "end", "to": 5 }, { "op": "set_sound", "id": "hit", "params": { "hard": 1 } }]));
    assert_eq!(f.clip("hit").duration, Time::new(3, 2).unwrap(), "one that was cut short stays so");
    f.edit(json!([{ "op": "split_clip", "id": "hit", "at": 4, "new_id": "rest" }, { "op": "set_speed", "clip": "rest", "speed": "1/2" }]));
    assert!(f.exported().iter().all(|v| v.is_finite()));
    f.refused(json!([{ "op": "set_sound", "id": "hit", "params": { "loud": 1 } }]), "no param \"loud\"");
    f.refused(json!([{ "op": "set_sound", "id": "hit", "params": { "weight": 2 } }]), "from 0 to 1");
    f.refused(json!([{ "op": "set_sound", "sound": "bang", "start": 0 }]), "there is no sound \"bang\"");
    f.refused(json!([{ "op": "set_sound", "id": "hti", "params": { "weight": 1 } }]), "there is no sound \"hti\" to change");
    f.refused(json!([{ "op": "add_effect", "clip": "hit", "effect": "glow" }]), "no effect for sound; there are phone, filter, room");
    f.refused(json!([{ "op": "add_effect", "clip": "hit", "effect": "filter", "id": "f" }, { "op": "set_keyframe", "clip": "hit", "property": "effect", "effect": "f", "param": "low_cut", "at": 0, "value": 100 }]), "only the param amount");
}

/// One of its own, in two versions: a clip keeps the one it has until it is told.
#[test]
fn a_project_has_sounds_of_its_own() {
    let mut f = Film::new("own");
    let file = |version: &str, hz: u32| format!("/* tomada sound\n{{ \"name\": \"ping\", \"version\": \"{version}\", \"description\": \"A ping.\", \"length\": 0.5, \"layers\": [ {{ \"source\": \"sine\", \"pitch\": {hz}, \"level\": {{ \"attack\": 0.001, \"decay\": 0.4 }} }} ] }}\n*/\n");
    let one = f.ws.effect_create(P, Some(&file("1", 880)), None).unwrap();
    f.edit(json!([{ "op": "set_sound", "id": "a", "sound": "ping", "start": 0 }]));
    let first = f.exported();
    let two = f.ws.effect_create(P, Some(&file("2", 440)), None).unwrap();
    assert!(one.hash != two.hash && two.older_in_use.iter().any(|u| u.clip.as_deref() == Some("a")));
    assert!(f.exported() == first, "a new version changes nothing by itself");
    f.edit(json!([{ "op": "set_sound", "id": "a", "sound": "ping" }]));
    assert_eq!(f.clip("a").sound.unwrap().hash, two.hash);
    assert!(f.exported() != first);
    assert!(f.ws.effect_read("ping", Some(P)).unwrap().source.unwrap().contains("440"));
    let shown = f.ws.effect_list(Some(P)).unwrap().effects;
    assert!(["impact", "phone", "ping"].iter().all(|n| shown.iter().any(|e| e.name == *n)));
    let e = f.ws.effect_create(P, Some("/* tomada sound { \"name\": \"x\" } */"), None).unwrap_err();
    assert!(e.message.contains("missing field"), "{}", e.message);
    // The copy for somebody else plays the same.
    f.ws.project_export(P, "copy").unwrap();
    let mut there = Workspace::without_cache(&f.dir.0).unwrap();
    let same = samples(&there.render_pcm_window("copy/copy.toma", f.head, 0, 9600, None, None, false).unwrap().pcm);
    assert!(same == f.window(0, 9600));
}

/// A project that has effects for pictures under the names sound now has too keeps them: they are drawn, listed, read
/// and used on pictures as before, and sound takes its own.
#[test]
fn effects_for_pictures_with_the_same_names_stay_what_they_were() {
    let mut f = Film::new("names");
    let look = |name: &str| format!("/* tomada effect\n{{ \"name\": \"{name}\", \"version\": \"1\", \"description\": \"Turns it red.\", \"use_when\": \"x\", \"fails_when\": \"x\", \"kind\": \"filter\", \"inputs\": [\"picture\"], \"params\": [ {{ \"name\": \"amount\", \"type\": \"number\", \"label\": \"Amount\", \"unit\": \"fraction\", \"min\": 0, \"max\": 1, \"default\": 1 }} ] }}\n*/\nfn effect(uv: vec2f) -> vec4f {{ let c = sample(uv); return vec4f(mix(c.rgb, vec3f(1.0, 0.0, 0.0), params.amount), c.a); }}\n");
    assert!(std::process::Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "color=blue:s=64x36:r=30:d=1", "-c:v", "ffv1"]).arg(f.dir.0.join("blue.mkv")).status().unwrap().success());
    let media = f.ws.media_import(P, "blue.mkv").unwrap().hash;
    f.edit(json!([{ "op": "add_clip", "id": "v", "media": media, "stream": "video", "start": 0, "duration": 1 }]));
    for name in ["phone", "filter", "room", "impact"] {
        let made = f.ws.effect_create(P, Some(&look(name)), None).unwrap();
        f.edit(json!([{ "op": "add_effect", "clip": "v", "effect": name, "id": name }]));
        assert_eq!(f.clip("v").effects.last().unwrap().hash.as_ref(), Some(&made.hash));
        assert_eq!(f.ws.effect_read(name, Some(P)).unwrap().info.hash.as_ref(), Some(&made.hash));
    }
    let red = f.ws.render_frame_pixels(P, None, 3).unwrap().1;
    assert!(red.chunks_exact(3).all(|p| p == [255, 0, 0]));
    // Sound of the same names beside them.
    f.edit(json!([{ "op": "set_sound", "id": "s", "sound": "impact", "start": 0, "duration": 1 }, { "op": "add_effect", "clip": "s", "effect": "phone", "id": "p" }, { "op": "add_effect", "clip": "s", "effect": "room", "id": "r" }]));
    assert!(f.exported().iter().any(|v| *v != 0.0));
    assert!(f.ws.render_frame_pixels(P, None, 3).unwrap().1 == red);
    for name in ["phone", "impact"] {
        assert!(f.ws.effect_read(name, Some(P)).unwrap().source.unwrap().contains("Turns it red"), "{name}");
        // A new version of the look does not take the sound away, nor the other way round.
        f.ws.effect_create(P, Some(&look(name).replace("\"version\": \"1\"", "\"version\": \"2\"")), None).unwrap();
    }
    assert!(f.exported().iter().any(|v| *v != 0.0) && f.ws.render_frame_pixels(P, None, 3).unwrap().1 == red);
}

/// A hit on the landing and a rise that ends there: they stay on it when the shot moves, and the
/// rise when it gets longer.
#[test]
fn sounds_stay_on_the_moment_when_the_edit_moves() {
    let mut f = Film::new("moments");
    assert!(std::process::Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "color=blue:s=64x36:r=30:d=9", "-c:v", "ffv1"]).arg(f.dir.0.join("shot.mov")).status().unwrap().success());
    let media = f.ws.media_import(P, "shot.mov").unwrap().hash;
    let first = f.edit(json!([
        { "op": "add_clip", "id": "shot", "media": media, "stream": "video", "start": 1, "duration": 8 },
        { "op": "set_moment", "id": "lands", "clip": "shot", "source": 4 },
        { "op": "set_sound", "id": "hit", "sound": "impact", "track": 0, "start": { "moment": "lands" } },
        { "op": "set_sound", "id": "up", "sound": "rise", "track": 1, "start": { "moment": "lands" }, "point": "peak", "params": { "duration": 2 } },
        { "op": "set_sound", "id": "by", "sound": "whoosh", "track": 2, "start": { "moment": "lands", "offset": 2 }, "point": "peak" }
    ]));
    let starts = |f: &mut Film| ["hit", "up", "by"].map(|id| f.clip(id).start);
    let t = |a: i64, b: i64| Time::new(a, b).unwrap();
    assert_eq!(starts(&mut f), [t(5, 1), t(3, 1), t(131, 20)]);
    // Longer, it begins sooner and still ends on the landing.
    f.edit(json!([{ "op": "set_sound", "id": "up", "params": { "duration": 3 } }]));
    assert_eq!(starts(&mut f), [t(5, 1), t(2, 1), t(131, 20)]);
    // The shot moves, and all of them with it; its front is cut off, and they stay on the picture.
    f.edit(json!([{ "op": "move_clip", "id": "shot", "start": 3 }]));
    assert_eq!(starts(&mut f), [t(7, 1), t(4, 1), t(171, 20)]);
    let moved = f.edit(json!([{ "op": "trim_clip", "id": "shot", "edge": "start", "to": 4 }, { "op": "move_clip", "id": "shot", "start": 0 }]));
    assert_eq!(starts(&mut f), [t(3, 1), t(0, 1), t(91, 20)]);
    // Moved by hand, one keeps its new distance.
    f.edit(json!([{ "op": "move_clip", "id": "hit", "start": "7/2" }]));
    f.edit(json!([{ "op": "move_clip", "id": "shot", "start": 2 }]));
    assert_eq!(starts(&mut f), [t(11, 2), t(2, 1), t(131, 20)]);
    // Cut in two, the parts hang where they are.
    f.edit(json!([{ "op": "split_clip", "id": "hit", "at": 6, "new_id": "ring" }, { "op": "move_clip", "id": "shot", "start": 3 }]));
    assert_eq!((f.clip("hit").start, f.clip("ring").start), (t(13, 2), t(7, 1)));
    f.edit(json!([{ "op": "join_clips", "id": "hit", "next": "ring" }]));
    // A file in its place is a file's clip, and a sound is never taken for a file.
    std::process::Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "sine=d=5:r=48000"]).arg(f.dir.0.join("tone.wav")).status().unwrap();
    let tone = f.ws.media_import(P, "tone.wav").unwrap().hash;
    let (made, before) = (f.clip("hit"), f.ws.project_status(P, None).unwrap().state_hash);
    f.refused(json!([{ "op": "replace_media", "clip": "shot", "media": made.media }]), "no file");
    f.refused(json!([{ "op": "add_clip", "id": "x", "media": made.media, "stream": "audio", "track": 5, "start": 0, "duration": 1 }]), "no file");
    let done = f.edit(json!([{ "op": "replace_media", "clip": "hit", "media": tone }]));
    assert!(done.notes.iter().any(|n| n.contains("no longer goes along")), "{:?}", done.notes);
    assert_eq!(f.clip("hit"), Clip { media: tone, sound: None, ..made });
    f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    assert_eq!(f.ws.project_status(P, None).unwrap().state_hash, before);
    // Where another sound is in the way it stays, and says so.
    f.edit(json!([{ "op": "set_sound", "id": "far", "sound": "impact", "track": 0, "start": 20 }]));
    let held = f.edit(json!([{ "op": "move_clip", "id": "shot", "start": "33/2" }]));
    assert!(held.notes.iter().any(|n| n.contains("has no room")), "{:?}", held.notes);
    assert_eq!(f.clip("hit").start, t(13, 2));
    for _ in 0..6 {
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    }
    assert_eq!(f.ws.project_status(P, None).unwrap().state_hash, moved.state_hash);
    for _ in 0..3 {
        f.head = f.ws.edit_undo(P, f.head).unwrap().revision;
    }
    assert_eq!(f.ws.project_status(P, None).unwrap().state_hash, first.state_hash);
    f.ws.project_replay(P).unwrap();
}
