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

/// Two shots and what hangs on the first: it lands at 5 s.
fn landing(name: &str) -> Film {
    let mut f = Film::new(name);
    assert!(std::process::Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "color=blue:s=64x36:r=30:d=9", "-c:v", "ffv1"]).arg(f.dir.0.join("shot.mov")).status().unwrap().success());
    let media = f.ws.media_import(P, "shot.mov").unwrap().hash;
    f.edit(json!([
        { "op": "add_clip", "id": "shot", "media": media, "stream": "video", "start": 1, "duration": 8 },
        { "op": "set_moment", "id": "lands", "clip": "shot", "source": 4 },
        { "op": "set_sound", "id": "hit", "sound": "impact", "track": 0, "start": { "moment": "lands" } }
    ]));
    f
}

fn t(a: i64, b: i64) -> Time {
    Time::new(a, b).unwrap()
}

impl Film {
    /// Every step back and forth again is the film it was, and the history plays.
    fn there_and_back(&mut self) {
        let now = self.ws.project_status(P, None).unwrap().state_hash;
        self.head = self.ws.edit_undo(P, self.head).unwrap().revision;
        assert_ne!(self.ws.project_status(P, None).unwrap().state_hash, now);
        self.head = self.ws.edit_redo(P, self.head).unwrap().revision;
        assert_eq!(self.ws.project_status(P, None).unwrap().state_hash, now);
        self.ws.project_replay(P).unwrap();
    }
}

#[test]
fn a_moment_that_goes_leaves_its_sounds_where_they_are() {
    let mut f = landing("removed");
    f.edit(json!([{ "op": "remove_moment", "id": "lands" }]));
    assert_eq!((f.clip("hit").start, f.clip("hit").sound.unwrap().start_on), (t(5, 1), None));
    f.there_and_back();
}

#[test]
fn a_sound_goes_past_another_with_its_moment() {
    let mut f = landing("past");
    let keys = |clip: &str, to: i64| json!({ "op": "set_keyframes", "clip": clip, "property": "gain", "keys": [{ "at": 0, "value": 0 }, { "at": 1, "value": to }] });
    f.edit(json!([{ "op": "set_sound", "id": "far", "sound": "impact", "track": 0, "start": 10 }, keys("hit", -3), keys("far", -9)]));
    f.edit(json!([{ "op": "move_clip", "id": "shot", "start": 16 }]));
    assert_eq!(f.clip("hit").start, t(20, 1));
    f.there_and_back();
}

#[test]
fn a_sound_moved_by_hand_is_where_it_was_put() {
    // After its moment went in the same edit.
    let mut f = landing("by-hand");
    f.edit(json!([{ "op": "move_clip", "id": "shot", "start": 3 }, { "op": "move_clip", "id": "hit", "start": 9 }]));
    assert_eq!(f.clip("hit").start, t(9, 1));
    f.edit(json!([{ "op": "move_clip", "id": "shot", "start": 1 }]));
    assert_eq!(f.clip("hit").start, t(7, 1));
    f.there_and_back();
    // Along with the shot it is linked with.
    f.edit(json!([{ "op": "link_clips", "clips": ["shot", "hit"] }]));
    f.edit(json!([{ "op": "move_clip", "id": "shot", "start": 2 }]));
    assert_eq!(f.clip("hit").start, t(8, 1));
    f.there_and_back();
    // After it was held back for want of room, which is said once.
    let mut f = landing("held-back");
    f.edit(json!([{ "op": "set_sound", "id": "far", "sound": "impact", "track": 0, "start": 20 }]));
    let said = f.edit(json!([{ "op": "move_clip", "id": "shot", "start": 16 }]));
    assert!(said.notes.iter().any(|n| n.contains("has no room")), "{:?}", said.notes);
    let said = f.edit(json!([{ "op": "set_clip_gain", "clip": "far", "gain_db": -3 }]));
    assert!(!said.notes.iter().any(|n| n.contains("has no room")), "{:?}", said.notes);
    f.edit(json!([{ "op": "move_clip", "id": "hit", "start": 10 }]));
    assert_eq!(f.clip("hit").start, t(10, 1));
    f.there_and_back();
}

#[test]
fn what_is_taken_out_of_a_sound_leaves_no_gap() {
    let mut f = landing("taken-out");
    f.edit(json!([{ "op": "set_sound", "id": "heart", "sound": "heartbeat", "track": 1, "start": { "moment": "lands" }, "duration": 10 }]));
    f.edit(json!([{ "op": "take_out", "clips": ["heart"], "stretches": [[7, 8]] }]));
    let mut parts: Vec<(Time, Time)> = f.ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.iter().filter(|c| c.track == 1).map(|c| (c.start, c.duration)).collect();
    parts.sort();
    assert_eq!(parts, [(t(5, 1), t(2, 1)), (t(7, 1), t(7, 1))]);
    f.there_and_back();
}

#[test]
fn a_moment_does_not_follow_what_hangs_on_one() {
    let mut f = landing("round");
    f.refused(json!([{ "op": "set_moment", "id": "m", "clip": "hit", "edge": "start" }]), "itself hangs on the moment");
    f.edit(json!([{ "op": "set_sound", "id": "free", "sound": "impact", "track": 1, "start": 6 }, { "op": "set_moment", "id": "m", "clip": "free", "edge": "start" }]));
    f.refused(json!([{ "op": "set_sound", "id": "free", "start": { "moment": "m", "offset": 1 } }]), "itself hangs on the moment");
    f.refused(json!([{ "op": "set_sound", "id": "free", "start": { "moment": "lands" } }]), "itself hangs on the moment");
}

#[test]
fn a_point_is_found_in_a_sound_that_was_cut() {
    let mut f = Film::new("point");
    f.edit(json!([{ "op": "set_sound", "id": "up", "sound": "rise", "track": 0, "start": 10, "point": "peak" }]));
    assert_eq!(f.clip("up").start, t(7, 1));
    f.edit(json!([{ "op": "trim_clip", "id": "up", "edge": "start", "to": 8 }]));
    f.edit(json!([{ "op": "set_sound", "id": "up", "start": 12 }]));
    assert_eq!(f.clip("up").start, t(10, 1), "a second of it is gone, and its peak comes 2 s into the clip");
    f.edit(json!([{ "op": "set_speed", "clip": "up", "speed": 2 }]));
    f.edit(json!([{ "op": "set_sound", "id": "up", "start": 12 }]));
    assert_eq!(f.clip("up").start, t(11, 1));
    // Another sound in its place, which has no such point, begins where the peak was, with its own values.
    f.edit(json!([{ "op": "set_sound", "id": "air", "sound": "whoosh", "track": 1, "start": 5, "point": "peak", "params": { "duration": 4 } }]));
    f.edit(json!([{ "op": "set_sound", "id": "air", "sound": "impact" }]));
    assert_eq!((f.clip("air").start, f.clip("air").sound.unwrap().point), (t(5, 1), None));
    f.edit(json!([{ "op": "set_sound", "id": "air", "sound": "whoosh" }]));
    assert_eq!(f.clip("air").sound.unwrap().params["duration"], tomada::effects::ParamValue::Number(0.9));
}

#[test]
fn a_lock_or_the_beginning_of_the_film_holds_a_sound_and_says_so() {
    let mut f = landing("locked");
    f.edit(json!([{ "op": "set_track", "track": 0, "locked": true }]));
    let said = f.edit(json!([{ "op": "move_clip", "id": "shot", "start": 3 }]));
    assert!(said.notes.iter().any(|n| n.contains("it is locked")), "{:?}", said.notes);
    assert_eq!(f.clip("hit").start, t(5, 1));
    f.there_and_back();
    let mut f = landing("early");
    f.edit(json!([{ "op": "set_sound", "id": "up", "sound": "rise", "track": 1, "start": { "moment": "lands" }, "point": "peak", "params": { "duration": 4 } }]));
    let said = f.edit(json!([{ "op": "trim_clip", "id": "shot", "edge": "start", "to": 4 }, { "op": "move_clip", "id": "shot", "start": 0 }]));
    assert_eq!(f.clip("up").start, Time::ZERO);
    assert!(said.notes.iter().any(|n| n.contains("before the film")), "{:?}", said.notes);
}

#[test]
fn a_sound_has_no_file_to_look_for_and_peaks_as_far_as_asked() {
    let mut f = Film::new("no-file");
    f.edit(json!([{ "op": "set_sound", "id": "heart", "sound": "heartbeat", "track": 0, "start": 0, "duration": 60 }]));
    assert_eq!(f.ws.media_verify(P, None).unwrap().media, []);
    let media = f.clip("heart").media;
    assert!(f.ws.media_verify(P, Some(&[media.clone()])).unwrap_err().message.contains("no file"));
    let ask: Request = serde_json::from_value(json!({ "tool": "media_peaks", "args": { "project": P, "media": media, "start_s": 40, "end_s": 41, "columns": 10 } })).unwrap();
    assert!(f.ws.execute(ask).is_ok());
    let ask: Request = serde_json::from_value(json!({ "tool": "media_silences", "args": { "project": P, "media": media, "start_s": 40 } })).unwrap();
    f.ws.execute(ask).unwrap();
    // Many long layers that begin again before they are over would keep a player waiting.
    let layer = "{ \"source\": \"noise\", \"every\": 3.75, \"level\": { \"attack\": 0, \"decay\": 30 } }";
    let slow = format!("/* tomada sound {{ \"name\": \"slow\", \"version\": \"1.0.0\", \"description\": \"x\", \"length\": 30, \"layers\": [{}] }} */", vec![layer; 16].join(", "));
    assert!(f.ws.effect_create(P, Some(&slow), None).unwrap_err().message.contains("at most 240"));
}

#[test]
fn what_is_cut_before_its_moment_stays_together() {
    // A rise that ends on the landing, with half a second taken out on the way there.
    let mut f = landing("cut-before");
    f.edit(json!([{ "op": "set_sound", "id": "up", "sound": "rise", "track": 1, "start": { "moment": "lands" }, "point": "peak", "params": { "duration": 3 } }]));
    f.edit(json!([{ "op": "take_out", "clips": ["shot", "up"], "stretches": [[3, "7/2"]] }]));
    let parts = |f: &mut Film| {
        let mut all: Vec<Clip> = f.ws.project_status(P, None).unwrap().state.timeline.unwrap().clips.into_iter().filter(|c| c.stream == Stream::Audio && c.track == 1).collect();
        all.sort_by_key(|c| c.start);
        all.iter().map(|c| (c.start, c.duration)).collect::<Vec<_>>()
    };
    assert_eq!(parts(&mut f), [(t(2, 1), t(1, 1)), (t(3, 1), t(77, 50))]);
    assert_eq!(f.clip("hit").start, t(9, 2));
    f.there_and_back();
    f.edit(json!([{ "op": "set_clip_gain", "clip": "hit", "gain_db": -3 }]));
    assert_eq!(parts(&mut f), [(t(2, 1), t(1, 1)), (t(3, 1), t(77, 50))], "and later edits leave it there");
    // Split in the edit that moves the shot, both parts go along.
    let mut f = landing("split-and-moved");
    f.edit(json!([{ "op": "set_sound", "id": "beat", "sound": "heartbeat", "track": 1, "start": { "moment": "lands" }, "duration": 4 }]));
    f.edit(json!([{ "op": "move_clip", "id": "shot", "start": 11 }, { "op": "split_clip", "id": "beat", "at": 6, "new_id": "rest" }]));
    assert_eq!(parts(&mut f), [(t(15, 1), t(1, 1)), (t(16, 1), t(3, 1))]);
    f.there_and_back();
}

#[test]
fn a_moment_does_not_go_over_to_a_sound_that_hangs() {
    let mut f = landing("goes-over");
    f.edit(json!([{ "op": "set_sound", "id": "one", "sound": "impact", "track": 1, "start": 6 }, { "op": "set_moment", "id": "in", "clip": "one", "source": "1/2" }]));
    let said = f.edit(json!([{ "op": "remove_clip", "id": "one" }]));
    assert!(said.notes.iter().any(|n| n.contains("\"in\" is lost")), "{:?}", said.notes);
}

/// More clips with effects at once than a player keeps blocks of: each block is worked out once
/// by an export, and heard the same by a player.
#[test]
fn many_effects_at_once_are_the_same_too() {
    let mut f = Film::new("many");
    let ops: Vec<Value> = (0..5).flat_map(|i| [json!({ "op": "set_sound", "id": format!("h{i}"), "sound": "heartbeat", "track": i, "start": i, "duration": 40 }), json!({ "op": "add_effect", "clip": format!("h{i}"), "effect": (["phone", "filter", "room"][i % 3]) })]).collect();
    f.edit(json!(ops));
    let whole = f.exported();
    for from in [0, 30 * RATE + 17, 9 * RATE, 39 * RATE - 5, 22 * RATE] {
        assert!(f.window(from, RATE) == whole[from as usize * 2..(from + RATE) as usize * 2], "from {from}");
    }
}

/// Whole clips can be sent as they are, also by somebody who changed them: what a clip says of its sound is what it plays.
#[test]
fn a_whole_clip_plays_the_sound_it_names() {
    let mut f = landing("whole");
    let shot = f.clip("shot");
    assert!(std::process::Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "sine=d=5:r=48000"]).arg(f.dir.0.join("tone.wav")).status().unwrap().success());
    let tone = f.ws.media_import(P, "tone.wav").unwrap().hash;
    f.edit(json!([{ "op": "set_sound", "id": "air", "sound": "whoosh", "track": 1, "start": 0 }]));
    let (hit, air) = (f.clip("hit"), f.clip("air"));
    let made = hit.sound.clone().unwrap();
    let mut wrong: Vec<(&str, Clip)> = vec![
        ("a file", Clip { media: tone, ..hit.clone() }),
        ("another recipe", Clip { media: air.media.clone(), duration: t(1, 2), ..hit.clone() }),
        ("a picture", Clip { sound: Some(made.clone()), ..shot }),
    ];
    let mut say = |what, change: &dyn Fn(&mut tomada::sounds::file::Made)| {
        let mut sound = made.clone();
        change(&mut sound);
        wrong.push((what, Clip { gain_db: -1.0, sound: Some(sound), ..hit.clone() }));
    };
    say("other values", &|s| drop(s.params.insert("weight".into(), tomada::effects::ParamValue::Number(0.9))));
    say("a value out of range", &|s| drop(s.params.insert("weight".into(), tomada::effects::ParamValue::Number(9.0))));
    say("another name", &|s| s.name = "rise".into());
    say("another version", &|s| s.hash = "0".repeat(64));
    say("no such point", &|s| s.point = Some("peak".into()));
    let says = ["does not play it", "does not play it", "is a video clip and names", "does not play it", "from 0 to 1", "is named", "no sound", "has no point"];
    assert_eq!(wrong.len(), says.len());
    for ((what, clip), says) in wrong.into_iter().zip(says) {
        let e = f.try_edit(json!([{ "op": "replace_clips", "clips": [clip] }])).expect_err(what);
        assert!(e.message.contains(says), "{what}: {}", e.message);
    }
    // What is right goes in, and stays what it is through speed, undo and replay.
    f.edit(json!([{ "op": "replace_clips", "clips": [Clip { gain_db: -1.0, ..hit.clone() }] }]));
    assert_eq!(f.clip("hit").sound, hit.sound);
    f.there_and_back();
    f.edit(json!([{ "op": "set_speed", "clip": "hit", "speed": 2 }]));
    assert_eq!(f.clip("hit").sound, hit.sound);
    f.there_and_back();
}

#[test]
fn a_whole_clip_hangs_on_no_moment_that_is_not_there() {
    let hang = |clip: Clip| Clip { sound: clip.sound.map(|s| tomada::sounds::file::Made { start_on: Some(Tie { moment: "nowhere".into(), offset: Time::int(1) }), ..s }), ..clip };
    // In a film with moments, and in one that has none.
    let mut f = landing("no-such-moment");
    let clip = hang(f.clip("hit"));
    f.edit(json!([{ "op": "replace_clips", "clips": [clip] }]));
    assert_eq!((f.clip("hit").start, f.clip("hit").sound.unwrap().start_on), (t(5, 1), None));
    f.there_and_back();
    let mut f = Film::new("no-moment");
    f.edit(json!([{ "op": "set_sound", "id": "hit", "sound": "impact", "track": 0, "start": 3 }]));
    let clip = Clip { gain_db: -1.0, ..hang(f.clip("hit")) };
    f.edit(json!([{ "op": "replace_clips", "clips": [clip] }]));
    assert_eq!((f.clip("hit").start, f.clip("hit").sound.unwrap().start_on), (t(3, 1), None));
    f.there_and_back();
}
